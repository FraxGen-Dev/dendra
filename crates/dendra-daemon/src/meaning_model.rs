use std::io::Read;
use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use dendra_core::personal::{embed, index};
use dendra_core::{proc, t};
use serde::Serialize;

use crate::session::Sessions;

const SETTING: &str = "meaning_model";
const TICK: Duration = Duration::from_secs(1);
const GET_MOST: Duration = Duration::from_secs(2 * 60 * 60);
const START_MOST: Duration = Duration::from_secs(60);
const SLOW_LOOK: Duration = Duration::from_secs(30);
const TRIES: u32 = 3;

const CURL_CANNOT_WRITE: i32 = 23;

struct Pin {
    name: &'static str,
    url: &'static str,
    size: u64,
    sha256: &'static str,
}

const PROGRAM: Pin = Pin {
    name: "llama-b13804-bin-win-cpu-x64.zip",
    url: "https://github.com/ggml-org/llama.cpp/releases/download/b13804/llama-b13804-bin-win-cpu-x64.zip",
    size: 27_821_824,
    sha256: "b32b097650065181e6dbd0fb34de245bf9823bca13826c38c5d252eea985043a",
};
const PROGRAM_DIR: &str = "llama-b13804";
const MODEL: Pin = Pin {
    name: "embeddinggemma-300M-Q8_0.gguf",
    url: "https://huggingface.co/ggml-org/embeddinggemma-300M-GGUF/resolve/0f741b5a6585bd53aeb15cd1372c56f2a0f65e12/embeddinggemma-300M-Q8_0.gguf",
    size: 333_590_944,
    sha256: "b5ce9d77a3fc4b3b39ccb5643c36777911cc4eb46a66962eadfa3f5f60490d63",
};
pub const TERMS_URL: &str = "https://ai.google.dev/gemma/terms";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum State {
    Unsupported,
    Off,
    Getting { done: u64, total: u64 },
    Preparing,
    Ready,
    Failed { why: String },
}

static ON: AtomicBool = AtomicBool::new(false);
static TURNS: AtomicU64 = AtomicU64::new(0);
static RUN: AtomicU64 = AtomicU64::new(0);
static STATE: Mutex<State> = Mutex::new(State::Off);

fn say(s: State) {
    *STATE.lock().unwrap_or_else(PoisonError::into_inner) = s;
}

const TRIAL: &str = "DENDRA_MEANING_TRIAL";

pub fn supported() -> bool {
    cfg!(all(windows, target_arch = "x86_64")) && opened(std::env::var(TRIAL).ok().as_deref())
}

fn opened(said: Option<&str>) -> bool {
    said == Some("1")
}

pub fn could_help() -> bool {
    supported() && !ON.load(Ordering::Relaxed)
}

pub fn view(dir: Option<&Path>) -> serde_json::Value {
    let got = dir.is_some_and(|d| d.join("meaning").join(MODEL.name).is_file());
    let state = if supported() {
        STATE.lock().unwrap_or_else(PoisonError::into_inner).clone()
    } else {
        State::Unsupported
    };
    serde_json::json!({
        "type": "meaning_model",
        "on": ON.load(Ordering::Relaxed),
        "now": state,
        "got": got,
        "download_mb": (PROGRAM.size + MODEL.size) / 1_000_000,
        "terms": TERMS_URL,
    })
}

pub fn turn(sessions: &Sessions, on: bool) -> Result<(), String> {
    if on && !supported() {
        return Err(t!("이 운영체제에서는 아직 쓸 수 없습니다.").to_string());
    }
    if on {
        sessions.store().set_setting(SETTING, "on")?;
        say(State::Preparing);
    } else {
        sessions.store().remove_setting(SETTING)?;
        embed::set(None);
        say(State::Off);
    }
    ON.store(on, Ordering::SeqCst);
    TURNS.fetch_add(1, Ordering::SeqCst);
    Ok(())
}

pub fn keep(sessions: Arc<Sessions>) {
    if !supported() {
        return;
    }
    let on = sessions.store().setting(SETTING);
    ON.store(matches!(on, Ok(Some(v)) if v == "on"), Ordering::Relaxed);
    std::thread::spawn(move || {
        let (mut failed, mut broken) = (0, false);
        loop {
            if !ON.load(Ordering::Relaxed) {
                failed = 0;
                std::thread::sleep(TICK);
                continue;
            }
            RUN.store(TURNS.load(Ordering::SeqCst), Ordering::SeqCst);
            let began = Instant::now();
            let end = serve(&sessions, &mut broken);
            broken &= failed == 0;
            embed::set(None);
            if !go() {
                failed = 0;
                if !ON.load(Ordering::SeqCst) {
                    say(State::Off);
                }
                continue;
            }
            failed = if began.elapsed() > Duration::from_secs(600) {
                1
            } else {
                failed + 1
            };
            let why = end.err().unwrap_or_default();
            eprintln!("dndr daemon: {why}");
            if failed >= TRIES {
                say(State::Failed { why });
                while go() {
                    std::thread::sleep(TICK);
                }
                failed = 0;
            } else {
                std::thread::sleep(Duration::from_secs(5));
            }
        }
    });
}

fn go() -> bool {
    ON.load(Ordering::SeqCst) && TURNS.load(Ordering::SeqCst) == RUN.load(Ordering::SeqCst)
}

fn serve(sessions: &Sessions, broken: &mut bool) -> Result<(), String> {
    let dir = sessions
        .data_dir()
        .ok_or_else(|| t!("데이터 폴더가 없습니다.").to_string())?
        .join("meaning");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let total = PROGRAM.size + MODEL.size;
    let exe = dir.join(PROGRAM_DIR).join("llama-server.exe");
    if std::mem::take(broken) {
        let _ = std::fs::remove_dir_all(dir.join(PROGRAM_DIR));
    }
    if !exe.is_file() {
        let zip = get(&dir, &PROGRAM, &|n| say(State::Getting { done: n, total }))?;
        if !go() {
            return Ok(());
        }
        unpack(&zip, &dir)?;
    }
    let model = dir.join(MODEL.name);
    if !kept(&model, &MODEL) {
        get(&dir, &MODEL, &|n| {
            say(State::Getting {
                done: PROGRAM.size + n,
                total,
            });
        })?;
    }
    if !go() {
        return Ok(());
    }
    say(State::Preparing);
    *broken = true;
    let key = crate::web::gate::random_hex(32)?;
    let port = free_port()?;
    let (mut child, _job) = proc::spawn_in_job(&mut command(&exe, &model, port, &key))
        .map_err(|e| t!("뜻 모델을 켜지 못했습니다: {e}", e = e))?;
    wait_ready(&mut || child.try_wait().map(|s| s.is_some()), port)?;
    *broken = false;
    let made = Arc::new(embed::Embed::open(
        Box::new(embed::Local::new(port, key)),
        dir.join("lines.bin"),
    ));
    let (mut done, mut asked) = (None, None);
    while go() {
        if let Some(s) = child.try_wait().map_err(|e| e.to_string())? {
            return Err(t!("뜻 모델이 멈췄습니다({code}).", code = s));
        }
        if let Ok(Some(repo)) = sessions.knowledge_repo()
            && let Some(head) = head(&repo, &mut asked)
            && done.as_ref() != Some(&(repo.clone(), head.clone()))
        {
            let lines = index::of(&repo)?;
            embed::set(Some(Arc::clone(&made)));
            made.fill(&lines.items, &go)?;
            if !go() {
                break;
            }
            say(State::Ready);
            done = Some((repo, head));
        }
        std::thread::sleep(TICK);
    }
    Ok(())
}

fn kept(file: &Path, pin: &Pin) -> bool {
    let Ok(m) = std::fs::metadata(file) else {
        return false;
    };
    let same = m.len() == pin.size && sha256(file).map_or(true, |h| h == pin.sha256);
    if !same {
        let _ = std::fs::remove_file(file);
    }
    same
}

fn head(repo: &Path, asked: &mut Option<Instant>) -> Option<String> {
    if let Some(h) = dendra_core::git::quick_head(repo) {
        return Some(h);
    }
    if asked.is_some_and(|t| t.elapsed() < SLOW_LOOK) {
        return None;
    }
    *asked = Some(Instant::now());
    dendra_core::personal::company::Snapshot::head(repo)
        .ok()
        .flatten()
}

fn command(exe: &Path, model: &Path, port: u16, key: &str) -> Command {
    let threads = std::thread::available_parallelism()
        .map_or(2, |p| (p.get() / 2).clamp(1, 6))
        .to_string();
    let mut cmd = Command::new(exe);
    cmd.arg("-m")
        .arg(model)
        .args(["--embeddings", "--no-webui", "--host", "127.0.0.1"])
        .args(["--port", &port.to_string()])
        .args(["-t", &threads, "-tb", &threads])
        .args(["-c", "16384", "-b", "2048", "-ub", "2048", "-np", "16"])
        .env("LLAMA_API_KEY", key)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    if let Some(d) = exe.parent() {
        cmd.current_dir(d);
    }
    cmd
}

fn free_port() -> Result<u16, String> {
    TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .and_then(|l| l.local_addr())
        .map(|a| a.port())
        .map_err(|e| e.to_string())
}

fn wait_ready(ended: &mut dyn FnMut() -> std::io::Result<bool>, port: u16) -> Result<(), String> {
    let till = Instant::now() + START_MOST;
    loop {
        let up = healthy(port);
        if ended().map_err(|e| e.to_string())? {
            return Err(t!("뜻 모델이 켜지다 멈췄습니다.").to_string());
        }
        if up {
            return Ok(());
        }
        if Instant::now() > till || !go() {
            return Err(t!("뜻 모델이 제때 켜지지 않았습니다.").to_string());
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

fn healthy(port: u16) -> bool {
    use std::io::Write;
    let ask = || -> std::io::Result<bool> {
        let to = std::net::SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        let mut s = std::net::TcpStream::connect_timeout(&to, TICK)?;
        s.set_read_timeout(Some(TICK))?;
        s.write_all(b"GET /health HTTP/1.1\r\nHost: 127.0.0.1\r\nConnection: close\r\n\r\n")?;
        let mut head = [0u8; 12];
        s.read_exact(&mut head)?;
        Ok(head.ends_with(b" 200"))
    };
    ask().unwrap_or(false)
}

fn get(dir: &Path, pin: &Pin, at: &dyn Fn(u64)) -> Result<PathBuf, String> {
    let to = dir.join(pin.name);
    let part = dir.join(format!("{}.part", pin.name));
    let mut cmd = Command::new(system("curl.exe")?);
    cmd.args(["--fail", "--silent", "--location"])
        .args(["--proto", "=https", "--proto-redir", "=https"])
        .args(["--connect-timeout", "30", "--retry", "3"])
        .args(["--speed-limit", "1024", "--speed-time", "60"])
        .args(["--max-time", &GET_MOST.as_secs().to_string()])
        .args(["--continue-at", "-", "--output"])
        .arg(&part)
        .arg(pin.url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let size = || std::fs::metadata(&part).map_or(0, |m| m.len());
    let mut code = None;
    if size() < pin.size {
        let (mut child, _job) = proc::spawn_in_job(&mut cmd).map_err(|e| e.to_string())?;
        while code.is_none() {
            if !go() {
                return Err(t!("받기를 그만두었습니다.").to_string());
            }
            at(size());
            std::thread::sleep(Duration::from_millis(500));
            let end = child.try_wait().map_err(|e| e.to_string())?;
            code = end.map(|s| s.code().unwrap_or(-1));
        }
    }
    if size() < pin.size {
        if code == Some(CURL_CANNOT_WRITE) {
            return Err(
                t!("받은 것을 저장하지 못했습니다. 디스크에 남은 자리를 확인해 주세요.")
                    .to_string(),
            );
        }
        return Err(t!("받다가 끊겼습니다. 인터넷 연결을 확인해 주세요.").to_string());
    }
    settle(&part, &to, pin)?;
    Ok(to)
}

fn settle(part: &Path, to: &Path, pin: &Pin) -> Result<(), String> {
    let same = std::fs::metadata(part).is_ok_and(|m| m.len() == pin.size)
        && sha256(part).map_err(|e| e.to_string())? == pin.sha256;
    if !same {
        let _ = std::fs::remove_file(part);
        return Err(t!("받은 파일이 정해 둔 것과 달라 쓰지 않고 지웠습니다.").to_string());
    }
    std::fs::rename(part, to).map_err(|e| e.to_string())
}

fn unpack(zip: &Path, dir: &Path) -> Result<(), String> {
    let part = dir.join(format!("{PROGRAM_DIR}.part"));
    let _ = std::fs::remove_dir_all(&part);
    std::fs::create_dir_all(&part).map_err(|e| e.to_string())?;
    let zip_name = zip.file_name().unwrap_or_default();
    let mut cmd = Command::new(system("tar.exe")?);
    cmd.current_dir(dir)
        .arg("-xf")
        .arg(zip_name)
        .arg("-C")
        .arg(format!("{PROGRAM_DIR}.part"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let (mut child, _job) = proc::spawn_in_job(&mut cmd).map_err(|e| e.to_string())?;
    if !child.wait().map_err(|e| e.to_string())?.success() {
        return Err(t!("받은 프로그램을 풀지 못했습니다.").to_string());
    }
    let to = dir.join(PROGRAM_DIR);
    if to.exists() {
        std::fs::remove_dir_all(&to).map_err(|e| e.to_string())?;
    }
    std::fs::rename(&part, &to).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(zip);
    Ok(())
}

fn system(name: &str) -> Result<PathBuf, String> {
    let root = std::env::var_os("SystemRoot").unwrap_or_default();
    let p = PathBuf::from(root).join("System32").join(name);
    if p.is_absolute() && p.is_file() {
        Ok(p)
    } else {
        Err(t!("Windows에 {name}이(가) 없습니다.", name = name))
    }
}

#[cfg(windows)]
fn sha256(path: &Path) -> std::io::Result<String> {
    use windows_sys::Win32::Security::Cryptography::{
        BCRYPT_SHA256_ALG_HANDLE, BCryptCreateHash, BCryptDestroyHash, BCryptFinishHash,
        BCryptHashData,
    };
    let bad = || std::io::Error::other("SHA-256을 셀 수 없다");
    let mut file = std::fs::File::open(path)?;
    let mut hash = std::ptr::null_mut();
    let st = unsafe {
        BCryptCreateHash(
            BCRYPT_SHA256_ALG_HANDLE,
            &mut hash,
            std::ptr::null_mut(),
            0,
            std::ptr::null(),
            0,
            0,
        )
    };
    if st != 0 {
        return Err(bad());
    }
    let mut run = || -> std::io::Result<String> {
        let mut part = vec![0u8; 1 << 20];
        loop {
            let n = file.read(&mut part)?;
            if n == 0 {
                break;
            }
            if unsafe { BCryptHashData(hash, part.as_ptr(), n as u32, 0) } != 0 {
                return Err(bad());
            }
        }
        let mut out = [0u8; 32];
        if unsafe { BCryptFinishHash(hash, out.as_mut_ptr(), 32, 0) } != 0 {
            return Err(bad());
        }
        Ok(out.iter().map(|b| format!("{b:02x}")).collect())
    };
    let out = run();
    unsafe { BCryptDestroyHash(hash) };
    out
}

#[cfg(not(windows))]
fn sha256(_: &Path) -> std::io::Result<String> {
    Err(std::io::ErrorKind::Unsupported.into())
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    fn place(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("dndr 모델 {name} {}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn it_opens_only_when_asked_for_a_trial() {
        assert!(!opened(None) && !opened(Some("")) && !opened(Some("0")));
        assert!(opened(Some("1")));
    }

    #[test]
    fn only_the_pinned_file_is_kept() {
        let d = place("해시");
        let pin = Pin {
            name: "x",
            url: "",
            size: 3,
            sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        };
        let (part, to) = (d.join("x.part"), d.join("x"));
        for wrong in ["abd", "abcd"] {
            std::fs::write(&part, wrong).unwrap();
            assert!(settle(&part, &to, &pin).is_err());
            assert!(!part.exists() && !to.exists());
        }
        std::fs::write(&part, "abc").unwrap();
        settle(&part, &to, &pin).unwrap();
        assert!(!part.exists() && to.exists());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_damaged_file_is_fetched_again_but_a_good_one_stays() {
        let d = place("깨짐");
        let pin = Pin {
            name: "x",
            url: "",
            size: 3,
            sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        };
        let f = d.join("x");
        assert!(!kept(&f, &pin));
        std::fs::write(&f, "abc").unwrap();
        assert!(kept(&f, &pin) && f.is_file());
        for wrong in ["abd", "ab"] {
            std::fs::write(&f, wrong).unwrap();
            assert!(!kept(&f, &pin) && !f.exists());
        }
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_program_folder_left_without_the_program_is_replaced() {
        let d = place("풀기");
        let left = d.join(PROGRAM_DIR);
        std::fs::create_dir_all(&left).unwrap();
        std::fs::write(left.join("남은 것.dll"), "옛것").unwrap();
        std::fs::create_dir_all(d.join(format!("{PROGRAM_DIR}.part"))).unwrap();
        std::fs::write(d.join("llama-server.exe"), "새것").unwrap();
        let zip = d.join("got.zip");
        let made = Command::new(system("tar.exe").unwrap())
            .current_dir(&d)
            .args(["-a", "-cf", "got.zip", "llama-server.exe"])
            .status()
            .unwrap();
        assert!(made.success());
        unpack(&zip, &d).unwrap();
        assert!(left.join("llama-server.exe").is_file());
        assert!(!left.join("남은 것.dll").exists() && !zip.exists());
        std::fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn a_program_that_ends_while_starting_is_an_error() {
        assert!(wait_ready(&mut || Ok(true), free_port().unwrap()).is_err());
    }

    #[test]
    fn the_key_is_not_on_the_command_line() {
        let c = command(Path::new("a.exe"), Path::new("m"), 1, "비밀열쇠");
        assert!(c.get_args().all(|a| a != "비밀열쇠"));
        assert!(c.get_args().any(|a| a == "127.0.0.1"));
    }
}

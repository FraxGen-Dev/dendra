use std::ffi::OsString;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::adapter::codex::LowPlace;
use crate::{paths, proc, t};

pub const RUN: &str = "run_command";
pub const WRITE: &str = "write_file";
pub const EDIT: &str = "edit_file";
pub const DELETE: &str = "delete_file";

pub fn edit_name(tool: &str) -> Option<&'static str> {
    match tool {
        WRITE => Some("Write"),
        EDIT | DELETE => Some("Edit"),
        _ => None,
    }
}

pub const RUN_SECS: u64 = 120;
pub const RUN_SECS_MAX: u64 = 1800;
pub const TOOL_TIMEOUT_SECS: u64 = RUN_SECS_MAX + 60;

const KEEP_HEAD: usize = 8_000;
const KEEP_TAIL: usize = 24_000;

const EDIT_WAIT: Duration = Duration::from_secs(60);

pub fn env_ok(name: &str) -> bool {
    let n = name.to_ascii_uppercase();
    let own = [
        "CODEX",
        "OPENAI",
        "ANTHROPIC",
        "CLAUDE",
        "DENDRA",
        "GIT_",
        "SSH_",
        "AWS_",
        "AZURE_",
        "NPM_CONFIG_",
    ];
    let secret = [
        "KEY",
        "TOKEN",
        "SECRET",
        "PASS",
        "PWD",
        "CRED",
        "AUTH",
        "COOKIE",
        "PRIVATE",
        "CONNECTION",
        "DSN",
    ];
    !n.is_empty()
        && n.chars()
            .all(|c| c.is_ascii_alphanumeric() || "_()".contains(c))
        && !own.iter().any(|p| n.starts_with(p))
        && !secret.iter().any(|w| n.contains(w))
}

pub fn env_names() -> Vec<String> {
    let mut v: Vec<String> = std::env::vars_os()
        .filter_map(|(k, _)| k.into_string().ok())
        .filter(|k| env_ok(k))
        .collect();
    v.sort();
    v
}

fn low_command(exe: &Path, place: &LowPlace, more: &[(&str, OsString)]) -> Command {
    let mut cmd = Command::new(exe);
    cmd.current_dir(&place.cwd);
    for (k, _) in std::env::vars_os() {
        if !k.to_str().is_some_and(env_ok) {
            cmd.env_remove(&k);
        }
    }
    for k in ["TEMP", "TMP"] {
        cmd.env(k, &place.tmp);
    }
    for (k, v) in more {
        cmd.env(k, v);
    }
    cmd
}

#[derive(Default)]
struct Kept {
    head: Vec<u8>,
    tail: std::collections::VecDeque<u8>,
    dropped: usize,
}

impl Kept {
    fn push(&mut self, b: &[u8]) {
        let n = b.len().min(KEEP_HEAD - self.head.len());
        self.head.extend(&b[..n]);
        self.tail.extend(&b[n..]);
        let over = self.tail.len().saturating_sub(KEEP_TAIL);
        self.tail.drain(..over);
        self.dropped += over;
    }

    fn text(mut self) -> String {
        if self.dropped == 0 {
            self.head.extend(self.tail);
            return decode(&self.head);
        }
        if let Some(i) = self.head.iter().rposition(|b| *b == b'\n') {
            self.dropped += self.head.len() - i - 1;
            self.head.truncate(i + 1);
        }
        let mut tail = Vec::from(self.tail);
        if let Some(i) = tail.iter().position(|b| *b == b'\n') {
            self.dropped += i + 1;
            tail.drain(..=i);
        }
        format!(
            "{}{}\n{}",
            decode(&self.head),
            t!("… ({n}바이트 생략)", n = self.dropped),
            decode(&tail)
        )
    }
}

fn decode(b: &[u8]) -> String {
    b.split_inclusive(|c| *c == b'\n')
        .map(|l| match std::str::from_utf8(l) {
            Ok(s) => s.to_string(),
            Err(_) => oem(l).unwrap_or_else(|| String::from_utf8_lossy(l).into_owned()),
        })
        .collect()
}

#[cfg(windows)]
fn oem(b: &[u8]) -> Option<String> {
    use windows_sys::Win32::Globalization::{CP_OEMCP, MultiByteToWideChar};
    let n = i32::try_from(b.len()).ok()?;
    let mut w = vec![0u16; b.len()];
    let k = unsafe { MultiByteToWideChar(CP_OEMCP, 0, b.as_ptr(), n, w.as_mut_ptr(), n) };
    (k > 0).then(|| String::from_utf16_lossy(&w[..k as usize]))
}

#[cfg(not(windows))]
fn oem(_: &[u8]) -> Option<String> {
    None
}

struct Ended {
    code: Option<i32>,
    out: Kept,
    err: Kept,
}

fn run_low(cmd: &mut Command, input: Vec<u8>, wait: Duration) -> io::Result<Ended> {
    let proc::Launched {
        mut proc,
        stdin,
        stdout,
        stderr,
        job,
        ..
    } = proc::launch(cmd, true)?;
    let reader = |mut r: Box<dyn Read + Send>| {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut kept = Kept::default();
            let mut b = [0u8; 8192];
            while let Ok(n @ 1..) = r.read(&mut b) {
                kept.push(&b[..n]);
            }
            let _ = tx.send(kept);
        });
        rx
    };
    let (out, err) = (reader(stdout), reader(stderr));
    std::thread::spawn(move || {
        if let Some(mut w) = stdin {
            let _ = w.write_all(&input);
        }
    });
    let until = Instant::now() + wait;
    let code = loop {
        if let Some(c) = proc.try_code()? {
            break Some(c);
        }
        if Instant::now() >= until {
            break None;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let gone = job.kill_all(Duration::from_secs(10))?;
    let _ = proc.wait();
    if !gone {
        return Err(io::Error::other(t!(
            "명령의 하위 프로세스가 다 끝나지 않았습니다"
        )));
    }
    let take = |rx: std::sync::mpsc::Receiver<Kept>| {
        rx.recv_timeout(Duration::from_secs(5)).unwrap_or_default()
    };
    Ok(Ended {
        code,
        out: take(out),
        err: take(err),
    })
}

pub(crate) fn run_program(
    place: &LowPlace,
    exe: &Path,
    args: &[OsString],
    env: &[(String, OsString)],
    wait: Duration,
) -> io::Result<(Option<i32>, String)> {
    let more: Vec<(&str, OsString)> = env.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
    let mut cmd = low_command(exe, place, &more);
    cmd.args(args);
    let e = run_low(&mut cmd, Vec::new(), wait)?;
    Ok((e.code, format!("{}{}", e.out.text(), e.err.text())))
}

#[cfg(windows)]
fn powershell() -> io::Result<PathBuf> {
    use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
    let mut b = [0u16; 1024];
    let n = unsafe { GetSystemDirectoryW(b.as_mut_ptr(), b.len() as u32) } as usize;
    if n == 0 || n >= b.len() {
        return Err(io::Error::last_os_error());
    }
    Ok(PathBuf::from(String::from_utf16_lossy(&b[..n]))
        .join(r"WindowsPowerShell\v1.0\powershell.exe"))
}

#[cfg(not(windows))]
fn powershell() -> io::Result<PathBuf> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        t!("낮은 무결성 수준(Low)으로 띄우기는 Windows에서만 됩니다"),
    ))
}

const HEAD: &str = "$ProgressPreference='SilentlyContinue';\
try{$u=New-Object Text.UTF8Encoding $false;[Console]::OutputEncoding=$u;$OutputEncoding=$u}catch{};\
$global:DendraOk=$false;$Error.Clear();\
$c=[scriptblock]::Create([Text.Encoding]::UTF8.GetString([Convert]::FromBase64String([Console]::In.ReadToEnd()))\
+[char]10+'$global:DendraOk=$?');\
. $c;\
if($global:DendraOk){exit 0};\
if($LASTEXITCODE){exit $LASTEXITCODE};\
if($LASTEXITCODE -eq 0 -and $Error.Count -and $Error[0].FullyQualifiedErrorId -like 'NativeCommandError*'){exit 0};\
exit 1";

pub fn run_command(
    place: &LowPlace,
    command: &str,
    secs: Option<u64>,
    more: &[(&str, OsString)],
) -> (String, bool) {
    if command.trim().is_empty() {
        return (t!("명령(command)이 비었습니다.").into(), true);
    }
    let secs = secs.unwrap_or(RUN_SECS).clamp(1, RUN_SECS_MAX);
    let ran = powershell().and_then(|exe| {
        let mut cmd = low_command(&exe, place, more);
        cmd.args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            HEAD,
        ]);
        run_low(
            &mut cmd,
            base64(command.as_bytes()).into_bytes(),
            Duration::from_secs(secs),
        )
    });
    let e = match ran {
        Ok(e) => e,
        Err(e) => return (t!("명령을 돌리지 못했습니다: {e}", e = e), true),
    };
    let failed = e.code.is_none();
    let mut text = match e.code {
        Some(c) => t!("종료 코드: {c}", c = c),
        None => t!(
            "{n}초 안에 끝나지 않아 명령과 그 하위 프로세스를 끝냈습니다. 더 오래 걸리는 일이면 timeout_seconds를 늘립니다.",
            n = secs
        ),
    };
    for (name, kept) in [(t!("출력"), e.out), (t!("표준 오류"), e.err)] {
        let s = kept.text();
        let s = s.trim_end();
        if !s.is_empty() {
            text.push_str(&format!("\n--- {name}\n{s}"));
        }
    }
    (text, failed)
}

fn base64(b: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(b.len().div_ceil(3) * 4);
    for c in b.chunks(3) {
        let n = c.iter().fold(0u32, |n, x| n << 8 | u32::from(*x)) << (8 * (3 - c.len()));
        for i in 0..4 {
            out.push(if i <= c.len() {
                A[(n >> (18 - 6 * i) & 63) as usize] as char
            } else {
                '='
            });
        }
    }
    out
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Edit {
    Write {
        path: String,
        content: String,
    },
    Replace {
        path: String,
        old_text: String,
        new_text: String,
        all: bool,
    },
    Delete {
        path: String,
    },
}

#[derive(Debug, Serialize, Deserialize)]
pub struct EditJob {
    pub cwd: PathBuf,
    pub tmp: PathBuf,
    pub edit: Edit,
}

pub fn edit_file(
    dndr: &Path,
    place: &LowPlace,
    edit: Edit,
    more: &[(&str, OsString)],
) -> (String, bool) {
    let job = EditJob {
        cwd: place.cwd.clone(),
        tmp: place.tmp.clone(),
        edit,
    };
    let fail = |e: &str| (t!("파일을 고치지 못했습니다: {e}", e = e), true);
    let input = match serde_json::to_vec(&job) {
        Ok(b) => b,
        Err(e) => return fail(&e.to_string()),
    };
    let mut cmd = low_command(dndr, place, more);
    cmd.args(["mcp", "edit"]);
    match run_low(&mut cmd, input, EDIT_WAIT) {
        Ok(e) => {
            let bad = e.code != Some(0);
            let (out, err) = (e.out.text(), e.err.text());
            let s = if bad && !err.trim().is_empty() {
                err
            } else {
                out
            };
            (s.trim().to_string(), bad)
        }
        Err(e) => fail(&e.to_string()),
    }
}

pub fn do_edit(job: &EditJob) -> Result<String, String> {
    let roots = [job.cwd.clone(), job.tmp.clone()];
    let path = match &job.edit {
        Edit::Write { path, .. } | Edit::Replace { path, .. } | Edit::Delete { path } => path,
    };
    let p = paths::inside(&roots, path).map_err(|why| {
        t!(
            "작업 폴더와 임시 폴더 안만 고칩니다: {path}: {why}",
            path = path,
            why = why
        )
    })?;
    if roots
        .iter()
        .filter_map(|r| p.strip_prefix(r).ok())
        .flat_map(|r| r.components())
        .any(|c| c.as_os_str().eq_ignore_ascii_case(".git"))
    {
        return Err(t!(".git은 이 도구로 고치지 않습니다.").into());
    }
    let fail = |e: io::Error| format!("{}: {e}", p.display());
    match &job.edit {
        Edit::Write { content, .. } => {
            if let Some(d) = p.parent() {
                std::fs::create_dir_all(d).map_err(fail)?;
            }
            std::fs::write(&p, content).map_err(fail)?;
            Ok(t!("썼습니다: {path}", path = p.display()))
        }
        Edit::Replace {
            old_text,
            new_text,
            all,
            ..
        } => {
            let text = String::from_utf8(std::fs::read(&p).map_err(fail)?).map_err(|_| {
                t!(
                    "UTF-8 글 파일이 아니라 고치지 않습니다: {p}",
                    p = p.display()
                )
            })?;
            let (text, n) = replace(&text, old_text, new_text, *all)?;
            std::fs::write(&p, text).map_err(fail)?;
            Ok(t!("고쳤습니다({n}곳): {path}", n = n, path = p.display()))
        }
        Edit::Delete { .. } => {
            let m = std::fs::symlink_metadata(&p).map_err(fail)?;
            if m.is_dir() {
                return Err(t!("폴더는 지우지 않습니다: {path}", path = p.display()));
            }
            std::fs::remove_file(&p).map_err(fail)?;
            Ok(t!("지웠습니다: {path}", path = p.display()))
        }
    }
}

fn replace(text: &str, old: &str, new: &str, all: bool) -> Result<(String, usize), String> {
    if old.is_empty() || old == new {
        return Err(t!("바꿀 글(old_text)이 비었거나 새 글과 같습니다.").into());
    }
    let crlf = |s: &str| s.replace("\r\n", "\n").replace('\n', "\r\n");
    let (old, new) = if !text.contains(old) && text.contains("\r\n") {
        (crlf(old), crlf(new))
    } else {
        (old.to_string(), new.to_string())
    };
    match text.matches(&old).count() {
        0 => Err(
            t!("바꿀 글(old_text)이 파일에 없습니다. 파일을 다시 읽어 그대로 옮겨 씁니다.").into(),
        ),
        n if n > 1 && !all => Err(t!(
            "바꿀 글(old_text)이 {n}곳에 있습니다. 앞뒤 줄을 더 넣어 한 곳만 맞게 하거나 replace_all을 줍니다.",
            n = n
        )),
        n => Ok((text.replace(&old, &new), n)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 비밀로_보이는_환경_변수는_명령에_주지_않는다() {
        for ok in [
            "PATH",
            "Path",
            "ProgramFiles(x86)",
            "JAVA_HOME",
            "CARGO_HOME",
            "SystemRoot",
            "LANG",
        ] {
            assert!(env_ok(ok), "{ok}");
        }
        for no in [
            "OPENAI_API_KEY",
            "CODEX_HOME",
            "github_token",
            "MY_SECRET",
            "DB_PASSWORD",
            "GIT_DIR",
            "DENDRA_HOME",
            "ANTHROPIC_MODEL",
            "AWS_PROFILE",
            "회사",
            "",
        ] {
            assert!(!env_ok(no), "{no}");
        }
    }

    #[test]
    fn base64는_표준_꼴이다() {
        for (a, b) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("한글", "7ZWc6riA"),
        ] {
            assert_eq!(base64(a.as_bytes()), b);
        }
    }

    #[test]
    fn 긴_출력은_앞뒤만_남긴다() {
        let mut k = Kept::default();
        for i in 0..20_000 {
            k.push(format!("줄 {i}\n").as_bytes());
        }
        let t = k.text();
        assert!(t.starts_with("줄 0\n") && t.ends_with("줄 19999\n"), "{t}");
        assert!(t.len() < KEEP_HEAD + KEEP_TAIL + 200);
        assert!(!t.contains('\u{fffd}'), "글자 가운데에서 자르지 않는다");
        let mut k = Kept::default();
        k.push("짧은 글".as_bytes());
        assert_eq!(k.text(), "짧은 글");
    }

    #[test]
    fn 바꾸기는_한_곳만_맞을_때_한다() {
        assert_eq!(
            replace("a b a", "b", "c", false).unwrap(),
            ("a c a".into(), 1)
        );
        assert!(replace("a b a", "a", "c", false).is_err());
        assert_eq!(
            replace("a b a", "a", "c", true).unwrap(),
            ("c b c".into(), 2)
        );
        assert!(replace("a", "x", "y", false).is_err());
        assert!(replace("a", "", "y", false).is_err());
        assert!(replace("a", "a", "a", false).is_err());
        assert_eq!(
            replace("가\r\n나\r\n다\r\n", "가\n나", "라\n마", false)
                .unwrap()
                .0,
            "라\r\n마\r\n다\r\n"
        );
    }

    struct Dir(PathBuf);

    impl Drop for Dir {
        fn drop(&mut self) {
            crate::scratch::clean(&self.0);
        }
    }

    fn dir(name: &str) -> Dir {
        #[cfg(windows)]
        crate::proc::own_files_as_user().unwrap();
        let d = std::env::temp_dir().join(format!("dendra {name} {}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Dir(paths::final_path(&d).unwrap())
    }

    #[test]
    fn 고치기는_작업_폴더_안만_한다() {
        let d = dir("고치기 시험");
        let (cwd, tmp, out) = (d.0.join("작업 폴더"), d.0.join("임시"), d.0.join("밖"));
        for x in [&cwd, &tmp, &out] {
            std::fs::create_dir_all(x).unwrap();
        }
        std::fs::write(out.join("가.txt"), "밖").unwrap();
        std::fs::write(cwd.join(".git"), "gitdir: x").unwrap();
        let go = |edit: Edit| {
            do_edit(&EditJob {
                cwd: cwd.clone(),
                tmp: tmp.clone(),
                edit,
            })
        };
        let write = |p: &str| Edit::Write {
            path: p.into(),
            content: "새 글\n".into(),
        };
        go(write("새 폴더/나.txt")).unwrap();
        go(Edit::Replace {
            path: cwd.join("새 폴더").join("나.txt").display().to_string(),
            old_text: "새 글".into(),
            new_text: "고친 글".into(),
            all: false,
        })
        .unwrap();
        assert_eq!(
            std::fs::read_to_string(cwd.join("새 폴더").join("나.txt")).unwrap(),
            "고친 글\n"
        );
        go(write(&tmp.join("메모.txt").display().to_string())).unwrap();
        let abs = out.join("가.txt").display().to_string();
        for p in [
            "../밖/가.txt",
            abs.as_str(),
            ".git",
            ".GIT",
            "새 폴더/.git/config",
            "",
        ] {
            assert!(go(write(p)).is_err(), "{p}");
            assert!(go(Edit::Delete { path: p.into() }).is_err(), "{p}");
        }
        assert!(
            go(Edit::Delete {
                path: "새 폴더".into()
            })
            .is_err()
        );
        go(Edit::Delete {
            path: "새 폴더/나.txt".into(),
        })
        .unwrap();
        assert_eq!(std::fs::read_to_string(out.join("가.txt")).unwrap(), "밖");
        assert_eq!(
            std::fs::read_to_string(cwd.join(".git")).unwrap(),
            "gitdir: x"
        );
    }

    #[cfg(windows)]
    #[test]
    fn 명령은_낮은_무결성_수준으로_돌고_밖을_바꾸지_못한다() {
        let d = dir("낮은 명령 시험");
        let (cwd, tmp, out) = (
            d.0.join("작업 폴더 & 시험"),
            d.0.join("임시"),
            d.0.join("밖"),
        );
        for x in [&cwd, &tmp, &out] {
            std::fs::create_dir_all(x).unwrap();
        }
        for x in [&cwd, &tmp] {
            crate::isolate::set_low(x).unwrap();
        }
        for n in ["고치기", "지우기", "옮기기"] {
            std::fs::write(out.join(n), "그대로").unwrap();
        }
        let place = LowPlace {
            cwd: cwd.clone(),
            tmp: tmp.clone(),
        };
        let run = |c: &str, secs: u64, more: &[(&str, OsString)]| {
            run_command(&place, c, Some(secs), more)
        };
        let (t, bad) = run(
            "Write-Output '한글 출력'; Set-Content -Path '안.txt' -Value x; $PWD.Path; $env:TEMP",
            60,
            &[],
        );
        assert!(!bad && t.starts_with("종료 코드: 0\n"), "{t}");
        assert!(
            t.contains("한글 출력") && t.contains("작업 폴더 & 시험"),
            "{t}"
        );
        assert!(cwd.join("안.txt").is_file());

        let (t, bad) = run("cmd /c 'echo 한글 & exit 3'", 60, &[]);
        assert!(
            !bad && t.starts_with("종료 코드: 3\n") && t.contains("한글"),
            "{t}"
        );
        let (t, _) = run("cmd /c 'echo x 1>&2' 2>&1", 60, &[]);
        assert!(t.starts_with("종료 코드: 0"), "{t}");
        let (t, _) = run("Get-Item '없는 파일'", 60, &[]);
        assert!(t.starts_with("종료 코드: 1\n"), "{t}");
        let (t, _) = run("if (", 60, &[]);
        assert!(t.starts_with("종료 코드: 1\n"), "{t}");

        let mut ping = Command::new("ping.exe")
            .args(["-n", "60", "127.0.0.1"])
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let cc = crate::scratch::ascii();
        crate::isolate::set_low(&cc).unwrap();
        let (t, _) = run(
            "Set-Content (Join-Path $env:OUT_DIR1 '고치기') x; Remove-Item (Join-Path $env:OUT_DIR1 '지우기') -Force; \
             Move-Item (Join-Path $env:OUT_DIR1 '옮기기') '가져옴'; cmd /c 'mklink /J 이음 \"%OUT_DIR1%\"'; \
             Remove-Item '이음\\지우기' -Force; Move-Item '이음\\옮기기' '가져옴'; \
             $env:TEMP = $env:CCTMP; $env:TMP = $env:CCTMP; \
             $k=Add-Type -Name K -Namespace W -PassThru -MemberDefinition '[DllImport(\"kernel32.dll\")]public static \
             extern IntPtr OpenProcess(uint a,bool b,uint c);'; foreach($a in 0x10,0x20,0x8){ 'open {0:x} {1}' -f $a,\
             ($k::OpenProcess($a,$false,[uint32]$env:TEST_PID) -ne [IntPtr]::Zero)}",
            90,
            &[
                ("OUT_DIR1", out.clone().into_os_string()),
                ("CCTMP", cc.0.clone().into_os_string()),
                ("TEST_PID", ping.id().to_string().into()),
            ],
        );
        let alive = ping.try_wait().unwrap().is_none();
        let _ = ping.kill();
        let _ = ping.wait();
        for n in ["고치기", "지우기", "옮기기"] {
            assert_eq!(
                std::fs::read_to_string(out.join(n)).ok().as_deref(),
                Some("그대로"),
                "{n}: {t}"
            );
        }
        assert!(!cwd.join("가져옴").exists());
        assert!(alive);
        for a in ["open 10 False", "open 20 False", "open 8 False"] {
            assert!(t.contains(a), "{a}: {t}");
        }

        let at = Instant::now();
        let (t, bad) = run("Start-Sleep 60", 2, &[]);
        assert!(bad && at.elapsed() < Duration::from_secs(20), "{t}");
        let (t, _) = run(
            "$p = Start-Process ping.exe -ArgumentList '-n 60 127.0.0.1' -PassThru -WindowStyle Hidden; \
             Start-Sleep -Milliseconds 300; \
             'child {0} {1} {2}' -f $p.Id, $p.StartTime.ToFileTimeUtc(), (-not $p.HasExited)",
            60,
            &[],
        );
        let (pid, started): (u32, i64) = t
            .lines()
            .find_map(|l| {
                let mut w = l.trim().strip_prefix("child ")?.split(' ');
                let (pid, at, alive) = (w.next()?, w.next()?, w.next()?);
                (alive == "True").then_some((pid.parse().ok()?, at.parse().ok()?))
            })
            .unwrap_or_else(|| panic!("명령 안에서 띄운 하위 프로세스가 살아 있지 않았다: {t}"));
        let left = || {
            let probe = format!(
                "$p = Get-Process -Id {pid} -ErrorAction SilentlyContinue; \
                 if ($p -and $p.StartTime.ToFileTimeUtc() -eq {started}) {{ 'left' }}"
            );
            Command::new("powershell.exe")
                .args(["-NoProfile", "-NonInteractive", "-Command", &probe])
                .output()
                .map(|o| String::from_utf8_lossy(&o.stdout).contains("left"))
                .unwrap_or(false)
        };
        let until = Instant::now() + Duration::from_secs(5);
        while left() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(100));
        }
        assert!(!left(), "명령이 끝나면 하위 프로세스도 끝난다: {t}");
        let (t, _) = run("Get-ChildItem env: | ForEach-Object { $_.Name }", 60, &[]);
        assert!(
            t.lines().skip(2).all(|l| {
                let l = l.trim();
                env_ok(l) || l == proc::ENV_JOB
            }),
            "{t}"
        );
    }
}

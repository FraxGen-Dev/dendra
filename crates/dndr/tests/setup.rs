#![cfg(windows)]

#[path = "../../dendra-core/src/scratch.rs"]
mod scratch;

use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use dendra_core::proc;
use windows_sys::Win32::Foundation::{HWND, LPARAM};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, EnumWindows, GetClassNameW, GetWindowTextW, GetWindowThreadProcessId,
    IsWindowVisible, PostMessageW, WM_CLOSE,
};

struct Root {
    dir: PathBuf,
    reg: String,
}

impl Drop for Root {
    fn drop(&mut self) {
        let k: Vec<u16> = std::ffi::OsStr::new(&self.reg)
            .encode_wide()
            .chain([0])
            .collect();
        unsafe {
            windows_sys::Win32::System::Registry::RegDeleteTreeW(
                windows_sys::Win32::System::Registry::HKEY_CURRENT_USER,
                k.as_ptr(),
            )
        };
        for _ in 0..100 {
            if std::fs::remove_dir_all(&self.dir).is_ok() || !self.dir.exists() {
                return;
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        crate::scratch::clean(&self.dir);
    }
}

fn root(name: &str) -> Root {
    let n = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let pid = std::process::id();
    let dir = std::env::temp_dir().join(format!("dendra 시험 실행기 {name} {pid}-{n}"));
    std::fs::create_dir_all(&dir).unwrap();
    Root {
        dir,
        reg: format!("Software\\Dendra-test-{pid}-{n}"),
    }
}

fn native(s: &str) -> PathBuf {
    PathBuf::from(dendra_core::paths::native(s))
}

struct Stopper(PathBuf);

impl Drop for Stopper {
    fn drop(&mut self) {
        let _ = Command::new(env!("CARGO_BIN_EXE_dndr"))
            .arg("--data-dir")
            .arg(&self.0)
            .args(["--no-start", "daemon", "stop"])
            .output();
    }
}

#[derive(Debug, Clone)]
struct Win {
    hwnd: HWND,
    pid: u32,
    class: String,
    title: String,
}

fn text_of(hwnd: HWND, class: bool) -> String {
    let mut buf = [0u16; 512];
    let n = unsafe {
        if class {
            GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32)
        } else {
            GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32)
        }
    };
    String::from_utf16_lossy(&buf[..n.max(0) as usize])
}

unsafe extern "system" fn collect(hwnd: HWND, l: LPARAM) -> i32 {
    let out = unsafe { &mut *(l as *mut Vec<Win>) };
    if unsafe { IsWindowVisible(hwnd) } != 0 {
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(hwnd, &mut pid) };
        out.push(Win {
            hwnd,
            pid,
            class: text_of(hwnd, true),
            title: text_of(hwnd, false),
        });
    }
    1
}

fn visible_windows() -> Vec<Win> {
    let mut out: Vec<Win> = Vec::new();
    unsafe { EnumWindows(Some(collect), &mut out as *mut Vec<Win> as LPARAM) };
    out
}

unsafe extern "system" fn collect_child(hwnd: HWND, l: LPARAM) -> i32 {
    let out = unsafe { &mut *(l as *mut String) };
    out.push_str(&text_of(hwnd, false));
    out.push('\n');
    1
}

fn dialog_text(hwnd: HWND) -> String {
    let mut s = String::new();
    unsafe { EnumChildWindows(hwnd, Some(collect_child), &mut s as *mut String as LPARAM) };
    s
}

fn family(root: u32) -> Vec<u32> {
    let table = proc::process_table().unwrap();
    let mut pids: Vec<u32> = proc::descendants(&table, root)
        .iter()
        .map(|e| e.pid)
        .collect();
    pids.push(root);
    pids
}

#[test]
fn 실행기는_창_프로그램이고_콘솔_창_없이_웹_화면을_연다() {
    let launcher = Path::new(env!("CARGO_BIN_EXE_dendra"));
    let dndr = Path::new(env!("CARGO_BIN_EXE_dndr"));
    assert_eq!(proc::image_subsystem(launcher), Some(2));
    assert_eq!(proc::image_subsystem(dndr), Some(3));

    let r = root("창 없음");
    let data = r.dir.join(native(r"데이터 폴더\회사 가"));
    let _stop = Stopper(data.clone());
    let old: Vec<HWND> = visible_windows().iter().map(|w| w.hwnd).collect();
    let mut child = Command::new(launcher)
        .env("DENDRA_HOME", &data)
        .env("DENDRA_BROWSER", "none")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let pid = child.id();
    let mut seen: Vec<u32> = vec![pid];
    let mut shown: Vec<Win> = Vec::new();
    let start = Instant::now();
    let status = loop {
        for p in family(pid) {
            if !seen.contains(&p) {
                seen.push(p);
            }
        }
        shown.extend(
            visible_windows()
                .into_iter()
                .filter(|w| seen.contains(&w.pid) && !old.contains(&w.hwnd)),
        );
        if let Some(st) = child.try_wait().unwrap() {
            break st;
        }
        assert!(
            start.elapsed() < Duration::from_secs(60),
            "실행기가 끝나지 않는다"
        );
        std::thread::sleep(Duration::from_millis(20));
    };
    assert!(status.success(), "{status}");
    assert!(seen.len() >= 3, "{seen:?}");
    let o = Command::new(dndr)
        .arg("--data-dir")
        .arg(&data)
        .args(["status", "--json"])
        .output()
        .unwrap();
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    let daemon = v["daemon"]["pid"].as_u64().expect("데몬이 떠 있어야 한다") as u32;
    for p in family(daemon) {
        if !seen.contains(&p) {
            seen.push(p);
        }
    }
    shown.extend(
        visible_windows()
            .into_iter()
            .filter(|w| seen.contains(&w.pid)),
    );
    assert!(shown.is_empty(), "보이는 창: {shown:?}");
}

#[test]
fn 실행기는_dndr가_없으면_한국어_메시지_상자로_알린다() {
    let r = root("dndr 없음");
    let dir = r.dir.join(native(r"Dendra (x64)\한글 폴더"));
    std::fs::create_dir_all(&dir).unwrap();
    let launcher = dir.join("dendra.exe");
    std::fs::copy(env!("CARGO_BIN_EXE_dendra"), &launcher).unwrap();
    let mut child = Command::new(&launcher).spawn().unwrap();
    let pid = child.id();
    let start = Instant::now();
    let dialog = loop {
        if let Some(w) = visible_windows()
            .into_iter()
            .find(|w| w.pid == pid && w.class == "#32770")
        {
            break w;
        }
        if start.elapsed() > Duration::from_secs(20) {
            let _ = child.kill();
            panic!("메시지 상자가 뜨지 않았다");
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let text = dialog_text(dialog.hwnd);
    unsafe { PostMessageW(dialog.hwnd, WM_CLOSE, 0, 0) };
    let st = child.wait().unwrap();
    assert_eq!(dialog.title, "Dendra");
    assert!(text.contains("같은 폴더에 dndr.exe가 없습니다"), "{text}");
    assert!(text.contains("한글 폴더"), "{text}");
    assert!(text.contains("다시 설치하십시오"), "{text}");
    assert_eq!(st.code(), Some(1));
}

fn reg_string(key: &str, name: &str) -> Option<String> {
    let k: Vec<u16> = std::ffi::OsStr::new(key).encode_wide().chain([0]).collect();
    let n: Vec<u16> = std::ffi::OsStr::new(name)
        .encode_wide()
        .chain([0])
        .collect();
    let mut buf = vec![0u16; 2048];
    let mut len = (buf.len() * 2) as u32;
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_SZ, RegGetValueW};
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            k.as_ptr(),
            n.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr() as *mut c_void,
            &mut len,
        )
    };
    (r == 0).then(|| String::from_utf16_lossy(&buf[..(len as usize / 2).saturating_sub(1)]))
}

#[test]
fn 받아_푼_폴더에서_깔고_제거_항목으로_지우면_남는_것이_없다() {
    let r = root("깔고 지우기");
    let user = r.dir.join(native(r"사용자 폴더\홍 길동"));
    let data = r.dir.join(native(r"데이터 폴더\Dendra"));
    let _stop = Stopper(data.clone());
    let src = r.dir.join(native(r"받은 파일\dendra-windows-x86_64"));
    std::fs::create_dir_all(&src).unwrap();
    std::fs::copy(env!("CARGO_BIN_EXE_dndr"), src.join("dndr.exe")).unwrap();
    std::fs::copy(env!("CARGO_BIN_EXE_dendra"), src.join("dendra.exe")).unwrap();
    std::fs::write(src.join("LICENSE"), "Apache-2.0").unwrap();
    std::fs::write(src.join("THIRD-PARTY-NOTICES.md"), "# Third-party notices").unwrap();
    let env = |c: &mut Command| {
        c.env("DENDRA_TEST_SETUP_ROOT", &user)
            .env("DENDRA_TEST_SETUP_REG", &r.reg)
            .env("DENDRA_HOME", &data)
            .env("DENDRA_BROWSER", "none");
    };

    let mut c = Command::new(src.join("dndr.exe"));
    c.args(["setup", "install"]);
    env(&mut c);
    let o = c.output().unwrap();
    let out = String::from_utf8_lossy(&o.stdout);
    assert!(
        o.status.success(),
        "{out}\n{}",
        String::from_utf8_lossy(&o.stderr)
    );
    let dir = user.join(native(r"Programs\Dendra"));
    assert!(
        out.contains(&format!("Dendra를 설치했습니다: {}", dir.display())),
        "{out}"
    );
    for f in [
        "dndr.exe",
        "dendra.exe",
        "LICENSE",
        "THIRD-PARTY-NOTICES.md",
    ] {
        assert!(dir.join(f).is_file(), "{f}");
    }
    let links = [
        user.join(native(r"Start Menu\Programs\Dendra.lnk")),
        user.join(native(r"Desktop\Dendra.lnk")),
    ];
    for l in &links {
        assert!(l.is_file(), "{}", l.display());
        assert_eq!(
            dndr::setup::win::link_target(l).unwrap(),
            dir.join("dendra.exe")
        );
    }
    let key = format!("{}\\Uninstall\\Dendra", r.reg);
    let uninstall = reg_string(&key, "QuietUninstallString").unwrap();
    assert_eq!(
        uninstall,
        format!("\"{}\" uninstall --quiet", dir.join("dendra.exe").display())
    );

    let mut c = Command::new(dir.join("dendra.exe"));
    env(&mut c);
    assert!(c.status().unwrap().success());
    assert!(dendra_core::paths::db_path(&data).is_file());

    let mut c = Command::new(dir.join("dendra.exe"));
    c.args(["uninstall", "--quiet"]);
    env(&mut c);
    assert!(c.status().unwrap().success());
    let start = Instant::now();
    while (dir.exists() || reg_string(&key, "DisplayName").is_some())
        && start.elapsed() < Duration::from_secs(40)
    {
        std::thread::sleep(Duration::from_millis(200));
    }
    assert!(!dir.exists(), "{}", dir.display());
    for l in &links {
        assert!(!l.exists(), "{}", l.display());
    }
    assert_eq!(reg_string(&key, "DisplayName"), None);
    assert!(dendra_core::paths::db_path(&data).is_file());
    let o = Command::new(env!("CARGO_BIN_EXE_dndr"))
        .arg("--data-dir")
        .arg(&data)
        .args(["status", "--json"])
        .output()
        .unwrap();
    assert_eq!(
        o.status.code(),
        Some(3),
        "{}",
        String::from_utf8_lossy(&o.stdout)
    );
}

struct Kill(std::process::Child);

impl Drop for Kill {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn 설치_폴더의_다른_dndr가_돌면_실행기가_지우지_않고_dndr의_오류를_상자로_보인다() {
    use std::os::windows::process::CommandExt as _;
    let r = root("도는 중 %i !x!");
    let user = r.dir.join(native(r"사용자 폴더\홍 길동"));
    let data = r.dir.join(native(r"데이터 폴더\Dendra"));
    let other = r.dir.join(native(r"다른 데이터 폴더"));
    let src = r.dir.join("받은 파일");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::copy(env!("CARGO_BIN_EXE_dndr"), src.join("dndr.exe")).unwrap();
    std::fs::copy(env!("CARGO_BIN_EXE_dendra"), src.join("dendra.exe")).unwrap();
    let env = |c: &mut Command| {
        c.env("DENDRA_TEST_SETUP_ROOT", &user)
            .env("DENDRA_TEST_SETUP_REG", &r.reg)
            .env("DENDRA_HOME", &data)
            .env("DENDRA_BROWSER", "none");
    };
    let mut c = Command::new(src.join("dndr.exe"));
    c.args(["setup", "install"]);
    env(&mut c);
    assert!(c.output().unwrap().status.success());
    let dir = user.join(native(r"Programs\Dendra"));
    let key = format!("{}\\Uninstall\\Dendra", r.reg);

    let _stop = Stopper(other.clone());
    let daemon = Kill(
        Command::new(dir.join("dndr.exe"))
            .arg("--data-dir")
            .arg(&other)
            .args(["daemon", "run"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
            .spawn()
            .unwrap(),
    );

    let mut c = Command::new(dir.join("dendra.exe"));
    c.args(["uninstall", "--quiet"]);
    env(&mut c);
    let mut child = c.spawn().unwrap();
    let pid = child.id();
    let start = Instant::now();
    let dialog = loop {
        if let Some(w) = visible_windows()
            .into_iter()
            .find(|w| w.pid == pid && w.class == "#32770")
        {
            break w;
        }
        if start.elapsed() > Duration::from_secs(30) {
            let _ = child.kill();
            panic!("메시지 상자가 뜨지 않았다");
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let text = dialog_text(dialog.hwnd);
    unsafe { PostMessageW(dialog.hwnd, WM_CLOSE, 0, 0) };
    let st = child.wait().unwrap();
    assert_eq!(st.code(), Some(1));
    assert!(text.contains("Dendra를 제거하지 못했습니다"), "{text}");
    assert!(
        text.contains(&format!("dndr.exe(pid {})", daemon.0.id())),
        "{text}"
    );
    assert!(text.contains("닫은 뒤 다시 제거하십시오"), "{text}");
    assert!(!text.contains("제거했습니다"), "{text}");
    for f in ["dndr.exe", "dendra.exe"] {
        assert!(dir.join(f).is_file(), "{f}");
    }
    assert!(user.join(native(r"Desktop\Dendra.lnk")).is_file());
    assert!(reg_string(&key, "DisplayName").is_some());
    drop(daemon);
}

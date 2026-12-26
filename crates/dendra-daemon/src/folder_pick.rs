use std::ffi::OsString;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, OnceLock, mpsc};
use std::time::{Duration, Instant};

use dendra_core::proto::{FolderPurpose, Response};
use dendra_core::t;
use serde::{Deserialize, Serialize};

pub const CHILD_ARG: &str = "__pick-folder";

pub const LIMIT: Duration = Duration::from_secs(10 * 60);

const TICK: Duration = Duration::from_millis(200);

const OUT_MAX: u64 = 256 * 1024;

const START_MAX: usize = 32_767;

pub const KEEP_ENV: &[&str] = &[
    "SystemRoot",
    "SystemDrive",
    "windir",
    "PATH",
    "PATHEXT",
    "TEMP",
    "TMP",
    "USERPROFILE",
    "USERNAME",
    "USERDOMAIN",
    "HOMEDRIVE",
    "HOMEPATH",
    "APPDATA",
    "LOCALAPPDATA",
    "ProgramData",
    "ALLUSERSPROFILE",
    "PUBLIC",
    "ProgramFiles",
    "ProgramFiles(x86)",
    "ProgramW6432",
    "CommonProgramFiles",
    "CommonProgramFiles(x86)",
    "CommonProgramW6432",
    "COMPUTERNAME",
    "OS",
    "PROCESSOR_ARCHITECTURE",
    "NUMBER_OF_PROCESSORS",
    "OneDrive",
    "OneDriveConsumer",
    "OneDriveCommercial",
    "HOME",
    "USER",
    "LANG",
    "TMPDIR",
    "DISPLAY",
    "WAYLAND_DISPLAY",
    "XDG_RUNTIME_DIR",
];

pub type Closed<'a> = &'a (dyn Fn() -> bool + Sync);

pub trait Dialog: Send + Sync + 'static {
    fn pick(
        &self,
        title: &str,
        start: Option<&str>,
        closed: Closed<'_>,
    ) -> Result<Option<String>, String>;
}

pub struct Picker {
    dialog: Arc<dyn Dialog>,
    busy: Arc<AtomicBool>,
}

impl Picker {
    pub fn new(dialog: Arc<dyn Dialog>) -> Self {
        Picker {
            dialog,
            busy: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn pick(
        &self,
        purpose: FolderPurpose,
        start: Option<&str>,
        closed: Closed<'_>,
    ) -> Response {
        if self.busy.swap(true, Ordering::SeqCst) {
            return Response::Error {
                message: t!(
                    "폴더 고르기 창이 이미 열려 있습니다. 열린 창에서 고르거나 닫은 뒤 다시 누르십시오. 창이 보이지 않으면 작업 표시줄에서 찾으십시오."
                )
                .into(),
            };
        }
        let free = Free(Arc::clone(&self.busy));
        let start = start.map(str::trim).filter(|s| start_ok(s));
        let r = self.dialog.pick(title(purpose), start, closed);
        drop(free);
        match r {
            Ok(Some(path)) => {
                let empty = (purpose == FolderPurpose::New).then(|| is_empty(Path::new(&path)));
                Response::Folder {
                    path: Some(path),
                    empty,
                }
            }
            Ok(None) => Response::Folder {
                path: None,
                empty: None,
            },
            Err(message) => Response::Error { message },
        }
    }
}

struct Free(Arc<AtomicBool>);

impl Drop for Free {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

pub fn start_ok(s: &str) -> bool {
    if s.is_empty() || s.len() > START_MAX || s.contains('\0') {
        return false;
    }
    if cfg!(windows) {
        drive_path(s)
    } else {
        s.starts_with('/') && !s.starts_with("//")
    }
}

pub fn drive_path(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\'
}

fn title(purpose: FolderPurpose) -> &'static str {
    match purpose {
        FolderPurpose::New => t!(
            "회사 지식 저장소를 만들 폴더를 고르십시오. 빈 폴더가 좋습니다. \"새 폴더 만들기\"로 만들어도 됩니다."
        ),
        FolderPurpose::Knowledge => t!("이미 있는 회사 지식 저장소의 맨 위 폴더를 고르십시오."),
        FolderPurpose::Repo => t!("서비스의 코드 저장소(git 폴더)를 고르십시오."),
    }
}

fn is_empty(dir: &Path) -> bool {
    match std::fs::read_dir(dir) {
        Ok(mut d) => d.next().is_none(),
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
    }
}

pub fn answer(purpose: FolderPurpose, start: Option<&str>) -> Response {
    answer_watched(purpose, start, &|| false)
}

pub fn answer_watched(purpose: FolderPurpose, start: Option<&str>, closed: Closed<'_>) -> Response {
    static PICKER: OnceLock<Picker> = OnceLock::new();
    PICKER
        .get_or_init(|| Picker::new(native()))
        .pick(purpose, start, closed)
}

fn native() -> Arc<dyn Dialog> {
    if cfg!(windows)
        && let Ok(exe) = std::env::current_exe()
    {
        return Arc::new(Child::new(exe, vec![CHILD_ARG.into()]));
    }
    Arc::new(Unavailable)
}

struct Unavailable;

impl Dialog for Unavailable {
    fn pick(&self, _: &str, _: Option<&str>, _: Closed<'_>) -> Result<Option<String>, String> {
        Err(t!("이 PC에서는 폴더 고르기 창을 띄우지 못합니다. 경로를 적으십시오.").into())
    }
}

pub fn caption() -> &'static str {
    t!("Dendra: 폴더 고르기")
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "r", rename_all = "snake_case")]
pub enum Out {
    Picked { path: String },
    Cancel,
    NotFolder,
    BadPath,
    Com { code: i32 },
    BadArgs,
    Unsupported,
    NotDaemon,
}

pub struct Child {
    program: PathBuf,
    prefix: Vec<OsString>,
    extra_env: Vec<(OsString, OsString)>,
    limit: Duration,
    last_pid: AtomicU32,
}

impl Child {
    pub fn new(program: PathBuf, prefix: Vec<OsString>) -> Self {
        Child {
            program,
            prefix,
            extra_env: Vec::new(),
            limit: LIMIT,
            last_pid: AtomicU32::new(0),
        }
    }

    fn command(&self, title: &str, start: Option<&str>) -> Command {
        let mut cmd = Command::new(&self.program);
        cmd.env_clear();
        for k in KEEP_ENV {
            if let Some(v) = std::env::var_os(k) {
                cmd.env(k, v);
            }
        }
        for (k, v) in &self.extra_env {
            cmd.env(k, v);
        }
        cmd.args(&self.prefix).arg(caption()).arg(title);
        if let Some(s) = start {
            cmd.arg(s);
        }
        cmd.stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        cmd
    }
}

enum End {
    Out(Vec<u8>),
    Closed,
    Late,
}

impl Dialog for Child {
    fn pick(
        &self,
        title: &str,
        start: Option<&str>,
        closed: Closed<'_>,
    ) -> Result<Option<String>, String> {
        let mut cmd = self.command(title, start);
        let (mut child, job) = dendra_core::proc::spawn_in_job_loose(&mut cmd)
            .map_err(|e| t!("폴더 고르기 창을 띄우지 못했습니다: {e}", e = e))?;
        self.last_pid.store(child.id(), Ordering::SeqCst);
        let stdout = child.stdout.take();
        let (tx, rx) = mpsc::channel();
        let reader = std::thread::Builder::new()
            .name("folder-pick-out".into())
            .spawn(move || {
                let Some(mut o) = stdout else { return };
                let mut chunk = [0u8; 8192];
                let mut total = 0u64;
                while let Ok(n) = o.read(&mut chunk) {
                    if n == 0 || tx.send(chunk[..n].to_vec()).is_err() {
                        break;
                    }
                    total += n as u64;
                    if total >= OUT_MAX {
                        break;
                    }
                }
            });
        if let Err(e) = reader {
            let _ = job.kill_all(Duration::from_secs(5));
            let _ = child.wait();
            return Err(t!("폴더 고르기 창을 띄우지 못했습니다: {e}", e = e));
        }
        let deadline = Instant::now() + self.limit;
        let mut buf: Vec<u8> = Vec::new();
        let mut exited: Option<Instant> = None;
        let end = loop {
            match rx.recv_timeout(TICK) {
                Ok(part) => {
                    buf.extend_from_slice(&part);
                    if buf.len() as u64 >= OUT_MAX {
                        buf.truncate(OUT_MAX as usize);
                        break End::Out(std::mem::take(&mut buf));
                    }
                }
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    break End::Out(std::mem::take(&mut buf));
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {
                    if matches!(child.try_wait(), Ok(Some(_))) {
                        match exited {
                            None => exited = Some(Instant::now()),
                            Some(at) if at.elapsed() >= TICK => {
                                break End::Out(std::mem::take(&mut buf));
                            }
                            Some(_) => {}
                        }
                    }
                    if closed() {
                        break End::Closed;
                    }
                    if Instant::now() >= deadline {
                        break End::Late;
                    }
                }
            }
        };
        if let End::Out(_) = end {
            let until = Instant::now() + Duration::from_secs(2);
            while matches!(child.try_wait(), Ok(None)) && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
        let _ = job.kill_all(Duration::from_secs(5));
        let _ = child.kill();
        let _ = child.wait();
        drop(job);
        match end {
            End::Closed => Ok(None),
            End::Late => Err(t!(
                "폴더 고르기 창이 {minutes}분 동안 닫히지 않아 닫았습니다. 다시 누르거나 경로를 적으십시오.",
                minutes = self.limit.as_secs().div_ceil(60)
            )),
            End::Out(buf) => read_out(&buf),
        }
    }
}

fn read_out(buf: &[u8]) -> Result<Option<String>, String> {
    let out = String::from_utf8_lossy(buf)
        .lines()
        .rev()
        .find_map(|l| serde_json::from_str::<Out>(l.trim()).ok());
    let gone = || t!("폴더 고르기 창이 갑자기 끝났습니다. 경로를 적으십시오.").to_string();
    match out {
        Some(Out::Picked { path }) => {
            if path.is_empty()
                || path.len() > START_MAX
                || path.contains('\0')
                || !Path::new(&path).is_absolute()
            {
                Err(t!("고른 폴더의 경로를 읽지 못했습니다. 경로를 적으십시오.").into())
            } else if cfg!(windows) && !drive_path(&path) {
                Err(t!(
                    "고른 것이 이 PC의 폴더가 아닙니다. 다른 폴더를 고르거나 경로를 적으십시오."
                )
                .into())
            } else {
                Ok(Some(path))
            }
        }
        Some(Out::Cancel) => Ok(None),
        Some(Out::NotFolder) => Err(t!(
            "고른 것이 이 PC의 폴더가 아닙니다. 다른 폴더를 고르거나 경로를 적으십시오."
        )
        .into()),
        Some(Out::BadPath) => {
            Err(t!("고른 폴더의 경로를 읽지 못했습니다. 경로를 적으십시오.").into())
        }
        Some(Out::Com { code }) => Err(t!(
            "폴더 고르기 창을 띄우지 못했습니다(COM {code}). 경로를 적으십시오.",
            code = format!("{:#010x}", code as u32)
        )),
        Some(Out::Unsupported) => {
            Err(t!("이 PC에서는 폴더 고르기 창을 띄우지 못합니다. 경로를 적으십시오.").into())
        }
        Some(Out::BadArgs) | Some(Out::NotDaemon) | None => Err(gone()),
    }
}

pub fn child_main(args: &[OsString]) -> u8 {
    let out = child_run(args);
    let code = if out == Out::BadArgs { 2 } else { 0 };
    let line = serde_json::to_string(&out).unwrap_or_default();
    let mut so = std::io::stdout().lock();
    let _ = writeln!(so, "{line}");
    let _ = so.flush();
    code
}

fn child_run(args: &[OsString]) -> Out {
    let (caption, title, start) = match args {
        [c, t] => (c, t, None),
        [c, t, s] => (c, t, Some(s)),
        _ => return Out::BadArgs,
    };
    let (Some(caption), Some(title)) = (caption.to_str(), title.to_str()) else {
        return Out::BadArgs;
    };
    if caption.contains('\0') || title.contains('\0') {
        return Out::BadArgs;
    }
    let start = start.and_then(|s| s.to_str()).filter(|s| start_ok(s));
    #[cfg(windows)]
    {
        if !spawned_by_daemon() {
            return Out::NotDaemon;
        }
        win::pick(caption, title, start)
    }
    #[cfg(not(windows))]
    {
        let _ = (caption, title, start);
        Out::Unsupported
    }
}

#[cfg(windows)]
fn spawned_by_daemon() -> bool {
    let me = std::process::id();
    let Ok(table) = dendra_core::proc::process_table() else {
        return false;
    };
    let Some(parent) = table.iter().find(|e| e.pid == me).map(|e| e.parent_pid) else {
        return false;
    };
    let (Some(theirs), Ok(mine)) = (
        dendra_core::proc::image_path(parent),
        std::env::current_exe(),
    ) else {
        return false;
    };
    same_file(&theirs, &mine)
}

#[cfg(windows)]
fn same_file(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a
            .to_string_lossy()
            .to_lowercase()
            .eq(&b.to_string_lossy().to_lowercase()),
        _ => false,
    }
}

#[cfg(windows)]
mod win {

    use std::ffi::c_void;
    use std::ptr;

    use windows_sys::Win32::Foundation::{HWND, LPARAM};
    use windows_sys::Win32::System::Com::{
        COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoTaskMemFree,
        CoUninitialize,
    };
    use windows_sys::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
    use windows_sys::Win32::UI::Shell::{
        BFFM_INITIALIZED, BFFM_SETSELECTIONW, BIF_NEWDIALOGSTYLE, BIF_RETURNONLYFSDIRS,
        BROWSEINFOW, GPFIDL_DEFAULT, SHBrowseForFolderW, SHGetPathFromIDListEx,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        BringWindowToTop, GetForegroundWindow, GetWindowThreadProcessId, HWND_TOPMOST, SWP_NOMOVE,
        SWP_NOSIZE, SWP_SHOWWINDOW, SendMessageW, SetForegroundWindow, SetWindowPos,
        SetWindowTextW,
    };

    use super::Out;

    const PATH_MAX: usize = 32_768;
    const NAME_MAX: usize = 260;

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    struct Init {
        caption: Vec<u16>,
        start: Option<Vec<u16>>,
    }

    struct Com;

    impl Drop for Com {
        fn drop(&mut self) {
            unsafe { CoUninitialize() };
        }
    }

    unsafe extern "system" fn on_event(hwnd: HWND, msg: u32, _l: LPARAM, data: LPARAM) -> i32 {
        if msg == BFFM_INITIALIZED && data != 0 {
            let init = unsafe { &*(data as *const Init) };
            unsafe {
                SetWindowTextW(hwnd, init.caption.as_ptr());
                if let Some(s) = &init.start {
                    SendMessageW(hwnd, BFFM_SETSELECTIONW, 1, s.as_ptr() as LPARAM);
                }
                bring_front(hwnd);
            }
        }
        0
    }

    /// # Safety
    unsafe fn bring_front(hwnd: HWND) {
        unsafe {
            SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
            );
            let me = GetCurrentThreadId();
            let fg = GetForegroundWindow();
            let other = if fg.is_null() {
                0
            } else {
                GetWindowThreadProcessId(fg, ptr::null_mut())
            };
            let attached = other != 0 && other != me && AttachThreadInput(me, other, 1) != 0;
            SetForegroundWindow(hwnd);
            BringWindowToTop(hwnd);
            if attached {
                AttachThreadInput(me, other, 0);
            }
        }
    }

    pub fn pick(caption: &str, title: &str, start: Option<&str>) -> Out {
        let hr = unsafe {
            CoInitializeEx(
                ptr::null(),
                (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
            )
        };
        if hr < 0 {
            return Out::Com { code: hr };
        }
        let _com = Com;
        let label = wide(title);
        let init = Init {
            caption: wide(caption),
            start: start.map(wide),
        };
        let mut name = vec![0u16; NAME_MAX];
        let info = BROWSEINFOW {
            hwndOwner: ptr::null_mut(),
            pidlRoot: ptr::null_mut(),
            pszDisplayName: name.as_mut_ptr(),
            lpszTitle: label.as_ptr(),
            ulFlags: BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE,
            lpfn: Some(on_event),
            lParam: &init as *const Init as LPARAM,
            iImage: 0,
        };
        let pidl = unsafe { SHBrowseForFolderW(&info) };
        if pidl.is_null() {
            return Out::Cancel;
        }
        let mut buf = vec![0u16; PATH_MAX];
        let ok = unsafe {
            let ok =
                SHGetPathFromIDListEx(pidl, buf.as_mut_ptr(), buf.len() as u32, GPFIDL_DEFAULT);
            CoTaskMemFree(pidl as *const c_void);
            ok
        };
        if ok == 0 {
            return Out::NotFolder;
        }
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        match String::from_utf16(&buf[..len]) {
            Ok(path) => Out::Picked { path },
            Err(_) => Out::BadPath,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    struct Fake {
        answer: Result<Option<String>, String>,
        seen: Mutex<Vec<(String, Option<String>)>>,
    }

    impl Fake {
        fn new(answer: Result<Option<String>, String>) -> Arc<Self> {
            Arc::new(Fake {
                answer,
                seen: Mutex::new(Vec::new()),
            })
        }
    }

    impl Dialog for Fake {
        fn pick(
            &self,
            title: &str,
            start: Option<&str>,
            _closed: Closed<'_>,
        ) -> Result<Option<String>, String> {
            self.seen
                .lock()
                .unwrap()
                .push((title.to_string(), start.map(str::to_string)));
            self.answer.clone()
        }
    }

    struct Held {
        opened: Mutex<mpsc::Sender<()>>,
        close: Mutex<mpsc::Receiver<Option<String>>>,
    }

    impl Dialog for Held {
        fn pick(&self, _: &str, _: Option<&str>, _: Closed<'_>) -> Result<Option<String>, String> {
            self.opened.lock().unwrap().send(()).unwrap();
            Ok(self.close.lock().unwrap().recv().unwrap())
        }
    }

    fn never() -> bool {
        false
    }

    fn abs(rest: &str) -> String {
        if cfg!(windows) {
            format!(r"C:\{}", rest.replace('/', r"\"))
        } else {
            format!("/{rest}")
        }
    }

    #[test]
    fn 고른_경로를_그대로_돌려준다_한글_띄어쓰기() {
        let s = crate::scratch::Scratch::new("폴더 고르기 한글");
        let full = s.path().join("회사 지식 저장소");
        std::fs::create_dir_all(full.join("안에 있는 폴더")).unwrap();
        let blank = s.path().join("빈 폴더 1");
        std::fs::create_dir_all(&blank).unwrap();
        let path = full.display().to_string();
        assert!(path.contains('\\') || !cfg!(windows));

        let fake = Fake::new(Ok(Some(path.clone())));
        let p = Picker::new(fake.clone());
        let r = p.pick(FolderPurpose::Repo, Some(&path), &never);
        assert_eq!(
            r,
            Response::Folder {
                path: Some(path.clone()),
                empty: None
            }
        );
        let json = serde_json::to_string(&r).unwrap();
        let back: Response = serde_json::from_str(&json).unwrap();
        assert_eq!(back, r);
        assert!(json.contains("회사 지식 저장소"), "{json}");
        assert_eq!(
            fake.seen.lock().unwrap()[0].1.as_deref(),
            Some(path.as_str())
        );

        let p = Picker::new(Fake::new(Ok(Some(path.clone()))));
        assert_eq!(
            p.pick(FolderPurpose::New, None, &never),
            Response::Folder {
                path: Some(path),
                empty: Some(false)
            }
        );
        let b = blank.display().to_string();
        let p = Picker::new(Fake::new(Ok(Some(b.clone()))));
        assert_eq!(
            p.pick(FolderPurpose::New, None, &never),
            Response::Folder {
                path: Some(b),
                empty: Some(true)
            }
        );
    }

    #[test]
    fn 취소하면_경로가_없다() {
        let p = Picker::new(Fake::new(Ok(None)));
        assert_eq!(
            p.pick(FolderPurpose::New, None, &never),
            Response::Folder {
                path: None,
                empty: None
            }
        );
        let p = Picker::new(Fake::new(Err("창 없음".into())));
        assert_eq!(
            p.pick(FolderPurpose::Repo, None, &never),
            Response::Error {
                message: "창 없음".into()
            }
        );
        assert_eq!(
            p.pick(FolderPurpose::Repo, None, &never),
            Response::Error {
                message: "창 없음".into()
            }
        );
    }

    #[test]
    fn 열려_있으면_둘째_요청은_거절한다() {
        let (opened_tx, opened_rx) = mpsc::channel();
        let (close_tx, close_rx) = mpsc::channel();
        let p = Arc::new(Picker::new(Arc::new(Held {
            opened: Mutex::new(opened_tx),
            close: Mutex::new(close_rx),
        })));
        let first = {
            let p = Arc::clone(&p);
            std::thread::spawn(move || p.pick(FolderPurpose::Repo, None, &never))
        };
        opened_rx.recv_timeout(Duration::from_secs(10)).unwrap();
        let second = p.pick(FolderPurpose::Repo, None, &never);
        let Response::Error { message } = second else {
            panic!("둘째는 거절: {second:?}");
        };
        assert!(message.contains("이미 열려"), "{message}");
        close_tx.send(Some(r"C:\일\가 나".into())).unwrap();
        assert_eq!(
            first.join().unwrap(),
            Response::Folder {
                path: Some(r"C:\일\가 나".into()),
                empty: None
            }
        );
        let again = {
            let p = Arc::clone(&p);
            std::thread::spawn(move || p.pick(FolderPurpose::Knowledge, None, &never))
        };
        opened_rx.recv_timeout(Duration::from_secs(10)).unwrap();
        close_tx.send(None).unwrap();
        assert_eq!(
            again.join().unwrap(),
            Response::Folder {
                path: None,
                empty: None
            }
        );
    }

    #[test]
    fn 먼저_골라_둘_폴더와_안내_글() {
        let fake = Fake::new(Ok(None));
        let p = Picker::new(fake.clone());
        let good = abs("가 나/다");
        p.pick(FolderPurpose::New, Some("상대 경로"), &never);
        p.pick(FolderPurpose::Knowledge, Some("  "), &never);
        p.pick(FolderPurpose::Repo, Some(&good), &never);
        for bad in [
            r"\\server\share\가",
            r"\\?\C:\가 나",
            r"\\.\PhysicalDrive0",
            r"C:가 나",
            r"..\가",
            "//server/share",
            "C:\\가\0나",
        ] {
            p.pick(FolderPurpose::Repo, Some(bad), &never);
        }
        let seen = fake.seen.lock().unwrap();
        assert_eq!(seen[0].1, None);
        assert_eq!(seen[1].1, None);
        assert_eq!(seen[2].1.as_deref(), Some(good.as_str()));
        for (i, s) in seen.iter().enumerate().skip(3) {
            assert_eq!(s.1, None, "{i}번째는 넘기면 안 된다");
        }
        assert!(seen[0].0.contains("만들 폴더"), "{}", seen[0].0);
        assert!(seen[1].0.contains("지식 저장소"), "{}", seen[1].0);
        assert!(seen[2].0.contains("코드 저장소"), "{}", seen[2].0);
    }

    #[test]
    fn 드라이브_경로만_받는다() {
        for ok in [r"C:\", r"d:\가 나\다", r"Z:\a b\c.d"] {
            assert!(drive_path(ok), "{ok}");
        }
        for bad in [
            "",
            "C:",
            r"C:가",
            "C:/가",
            r"\\server\share",
            r"\\?\C:\가",
            r"\\.\COM1",
            r"\가",
            "가",
            r"1:\가",
            r"가:\나",
        ] {
            assert!(!drive_path(bad), "{bad}");
        }
        if cfg!(windows) {
            assert!(start_ok(r"C:\가 나"));
            assert!(!start_ok(&format!(r"C:\{}", "가".repeat(START_MAX))));
            assert!(!start_ok(r"\\server\share"));
            assert!(!start_ok("/가"));
        } else {
            assert!(start_ok("/가 나"));
            assert!(!start_ok("//server/share"));
            assert!(!start_ok("가"));
        }
    }

    #[test]
    fn 자식의_출력_읽기() {
        let path = abs("가 나/다");
        let line = serde_json::to_string(&Out::Picked { path: path.clone() }).unwrap();
        let buf = format!("running 1 test\n{{\"r\":\"cancel\"}}\n{line}\r\nok\n");
        assert_eq!(read_out(buf.as_bytes()), Ok(Some(path)));
        assert_eq!(read_out(b"{\"r\":\"cancel\"}\n"), Ok(None));
        for bad in [
            &b""[..],
            b"not json\n",
            b"{\"r\":\"bad_args\"}\n",
            b"{\"r\":\"picked\",\"path\":\"rel\"}\n",
            b"{\"r\":\"picked\",\"path\":\"\"}\n",
        ] {
            assert!(read_out(bad).is_err(), "{}", String::from_utf8_lossy(bad));
        }
        let Err(e) = read_out(b"{\"r\":\"com\",\"code\":-2147221008}\n") else {
            panic!("COM 오류");
        };
        assert!(e.contains("0x800401f0"), "{e}");
    }

    #[test]
    fn 하위_명령_인자가_맞지_않으면_띄우지_않는다() {
        assert_eq!(child_run(&[]), Out::BadArgs);
        assert_eq!(child_run(&["제목".into()]), Out::BadArgs);
        let four: Vec<OsString> = ["a", "b", "c", "d"].iter().map(OsString::from).collect();
        assert_eq!(child_run(&four), Out::BadArgs);
        assert_eq!(child_run(&["제\0목".into(), "글".into()]), Out::BadArgs);
    }

    #[test]
    fn 데몬이_띄운_것이_아니면_창을_띄우지_않는다() {
        let got = child_run(&["Dendra: 폴더 고르기".into(), "폴더를 고르십시오".into()]);
        if cfg!(windows) {
            assert_eq!(got, Out::NotDaemon);
        } else {
            assert_eq!(got, Out::Unsupported);
        }
        assert!(read_out(b"{\"r\":\"not_daemon\"}\n").is_err());
    }

    #[test]
    fn 자식이_준_네트워크_경로는_받지_않는다() {
        for p in [
            r"\\server\share\가",
            r"\\?\C:\가 나",
            r"\\?\UNC\server\share",
            r"\\.\C:\가",
        ] {
            let line = serde_json::to_string(&Out::Picked { path: p.into() }).unwrap();
            let r = read_out(line.as_bytes());
            if cfg!(windows) {
                let Err(e) = r else {
                    panic!("{p}: 받으면 안 된다");
                };
                assert!(e.contains("이 PC의 폴더가 아닙니다"), "{e}");
            }
        }
        if cfg!(windows) {
            let line = serde_json::to_string(&Out::Picked {
                path: r"\\server\share\새 폴더".into(),
            })
            .unwrap();
            assert!(read_out(line.as_bytes()).is_err());
        }
    }

    const FAKE: &str = "DENDRA_TEST_FAKE_PICK";
    const FAKE_PREFIX: &[&str] = &[
        "--exact",
        "folder_pick::tests::fake_child",
        "--ignored",
        "--nocapture",
        "--test-threads=1",
    ];

    fn fake_dialog(mode: &str, limit: Duration) -> Arc<Child> {
        let mut c = Child::new(
            std::env::current_exe().unwrap(),
            FAKE_PREFIX.iter().map(OsString::from).collect(),
        );
        c.extra_env.push((FAKE.into(), mode.into()));
        c.limit = limit;
        Arc::new(c)
    }

    fn print_out(out: &Out) -> ! {
        let mut so = std::io::stdout().lock();
        let _ = writeln!(so, "\n{}", serde_json::to_string(out).unwrap());
        let _ = so.flush();
        std::process::exit(0)
    }

    #[test]
    #[ignore = "폴더 고르기 시험이 띄우는 가짜 자식이다"]
    fn fake_child() {
        let Some(mode) = std::env::var_os(FAKE) else {
            return;
        };
        let args: Vec<String> = std::env::args().skip(1 + FAKE_PREFIX.len()).collect();
        match mode.to_str().unwrap_or_default() {
            "echo" => match args.get(2) {
                Some(s) => print_out(&Out::Picked { path: s.clone() }),
                None => print_out(&Out::Cancel),
            },
            "env" => {
                let leak = std::env::var_os("CARGO_MANIFEST_DIR").is_some()
                    || std::env::var_os("CARGO_PKG_NAME").is_some()
                    || (cfg!(windows) && std::env::var_os(dendra_core::proc::ENV_JOB).is_some());
                let mut buf = Vec::new();
                let stdin_empty = std::io::stdin().read_to_end(&mut buf).is_ok() && buf.is_empty();
                let path = abs(if !leak && stdin_empty {
                    "clean"
                } else {
                    "leak"
                });
                print_out(&Out::Picked { path })
            }
            "spawn" => {
                let mut cmd = std::process::Command::new(std::env::current_exe().unwrap());
                cmd.args(FAKE_PREFIX)
                    .env(FAKE, "linger")
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null());
                #[allow(clippy::zombie_processes)]
                let child = cmd.spawn().unwrap();
                print_out(&Out::Picked {
                    path: abs(&child.id().to_string()),
                })
            }
            "linger" => {
                std::thread::sleep(Duration::from_secs(20));
                std::process::exit(0)
            }
            "die" => std::process::exit(3),
            "hang" => loop {
                std::thread::sleep(Duration::from_secs(1));
            },
            "noise" => {
                println!("not json");
                std::process::exit(0)
            }
            other => panic!("모르는 가짜: {other}"),
        }
    }

    fn alive(pid: u32) -> bool {
        dendra_core::proc::process_table()
            .unwrap()
            .iter()
            .any(|e| e.pid == pid)
    }

    fn wait_gone(pid: u32) {
        let until = Instant::now() + Duration::from_secs(10);
        while alive(pid) {
            assert!(Instant::now() < until, "자식 {pid}이 끝나지 않았다");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    #[test]
    fn 자식_프로세스가_고른_경로를_준다() {
        let start = abs("가 나/다 폴더/회사 지식");
        let c = fake_dialog("echo", Duration::from_secs(120));
        let p = Picker::new(c.clone());
        assert_eq!(
            p.pick(FolderPurpose::Repo, Some(&start), &never),
            Response::Folder {
                path: Some(start.clone()),
                empty: None
            }
        );
        assert_eq!(
            p.pick(FolderPurpose::Repo, None, &never),
            Response::Folder {
                path: None,
                empty: None
            }
        );
        assert_eq!(
            p.pick(FolderPurpose::Repo, Some(r"\\server\share"), &never),
            Response::Folder {
                path: None,
                empty: None
            }
        );
        wait_gone(c.last_pid.load(Ordering::SeqCst));

        let c = fake_dialog("env", Duration::from_secs(120));
        let r = Picker::new(c).pick(FolderPurpose::Repo, None, &never);
        assert_eq!(
            r,
            Response::Folder {
                path: Some(abs("clean")),
                empty: None
            }
        );
    }

    #[test]
    #[cfg(windows)]
    fn 창에서_연_프로그램은_창과_함께_끝나지_않는다() {
        let c = fake_dialog("spawn", Duration::from_secs(120));
        let t0 = Instant::now();
        let Response::Folder {
            path: Some(path), ..
        } = Picker::new(c.clone()).pick(FolderPurpose::Repo, None, &never)
        else {
            panic!("가짜 자식이 번호를 내야 한다");
        };
        let pid: u32 = Path::new(&path)
            .file_name()
            .unwrap()
            .to_string_lossy()
            .parse()
            .unwrap();
        assert!(t0.elapsed() < Duration::from_secs(15), "{:?}", t0.elapsed());
        wait_gone(c.last_pid.load(Ordering::SeqCst));
        assert!(alive(pid), "창과 함께 끝났다");
        let _ = std::process::Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/F"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        wait_gone(pid);
    }

    #[test]
    fn 자식이_죽어도_데몬은_살고_잠금이_풀린다() {
        for mode in ["die", "noise"] {
            let p = Picker::new(fake_dialog(mode, Duration::from_secs(120)));
            for _ in 0..2 {
                let Response::Error { message } = p.pick(FolderPurpose::New, None, &never) else {
                    panic!("{mode}: 오류여야 한다");
                };
                assert!(message.contains("갑자기 끝났"), "{mode}: {message}");
            }
        }
    }

    #[test]
    fn 자식이_멈추면_시간_상한에_끝내고_잠금을_푼다() {
        let c = fake_dialog("hang", Duration::from_secs(1));
        let p = Picker::new(c.clone());
        for _ in 0..2 {
            let t0 = Instant::now();
            let Response::Error { message } = p.pick(FolderPurpose::Repo, None, &never) else {
                panic!("오류여야 한다");
            };
            assert!(message.contains("닫히지 않아"), "{message}");
            assert!(t0.elapsed() < Duration::from_secs(60));
            wait_gone(c.last_pid.load(Ordering::SeqCst));
        }
    }

    #[test]
    fn 웹_연결이_끊기면_창을_닫는다() {
        let c = fake_dialog("hang", Duration::from_secs(600));
        let p = Picker::new(c.clone());
        let t0 = Instant::now();
        let gone = move || t0.elapsed() > Duration::from_millis(500);
        assert_eq!(
            p.pick(FolderPurpose::Knowledge, None, &gone),
            Response::Folder {
                path: None,
                empty: None
            }
        );
        assert!(t0.elapsed() < Duration::from_secs(60));
        wait_gone(c.last_pid.load(Ordering::SeqCst));
        assert_eq!(
            p.pick(FolderPurpose::Knowledge, None, &|| true),
            Response::Folder {
                path: None,
                empty: None
            }
        );
    }
}

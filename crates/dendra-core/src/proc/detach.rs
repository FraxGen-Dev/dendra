use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::ExitStatusExt;
use std::process::{Command, ExitStatus};
use std::ptr;

use crate::t;
use windows_sys::Win32::Foundation::{
    CloseHandle, DUPLICATE_SAME_ACCESS, DuplicateHandle, ERROR_ACCESS_DENIED, HANDLE,
    WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::System::JobObjects::IsProcessInJob;
use windows_sys::Win32::System::Threading::{
    CREATE_BREAKAWAY_FROM_JOB, CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW,
    CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DeleteProcThreadAttributeList,
    EXTENDED_STARTUPINFO_PRESENT, GetCurrentProcess, GetExitCodeProcess, INFINITE,
    InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST,
    PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROCESS_CREATION_FLAGS, PROCESS_INFORMATION,
    STARTF_USESTDHANDLES, STARTUPINFOEXW, TerminateProcess, UpdateProcThreadAttribute,
    WaitForSingleObject,
};

#[derive(Debug)]
pub struct Spawned {
    process: OwnedHandle,
    pid: u32,
}

impl Spawned {
    pub(super) fn from_handle(process: OwnedHandle, pid: u32) -> Spawned {
        Spawned { process, pid }
    }

    pub fn id(&self) -> u32 {
        self.pid
    }

    pub fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        self.wait_ms(0)
    }

    pub fn wait(&mut self) -> io::Result<ExitStatus> {
        self.wait_ms(INFINITE)?
            .ok_or_else(|| io::Error::other(t!("끝나기를 기다리지 못했습니다")))
    }

    pub fn kill(&mut self) -> io::Result<()> {
        if unsafe { TerminateProcess(self.raw(), 1) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    fn raw(&self) -> HANDLE {
        self.process.as_raw_handle() as HANDLE
    }

    fn wait_ms(&mut self, ms: u32) -> io::Result<Option<ExitStatus>> {
        match unsafe { WaitForSingleObject(self.raw(), ms) } {
            WAIT_OBJECT_0 => {
                let mut code = 0u32;
                if unsafe { GetExitCodeProcess(self.raw(), &mut code) } == 0 {
                    return Err(io::Error::last_os_error());
                }
                Ok(Some(ExitStatus::from_raw(code)))
            }
            WAIT_TIMEOUT => Ok(None),
            _ => Err(io::Error::last_os_error()),
        }
    }
}

pub fn spawn_detached(cmd: &mut Command, stderr: Option<&File>) -> io::Result<super::Detached> {
    let null = OpenOptions::new().read(true).write(true).open("NUL")?;
    let input = inheritable(null.as_raw_handle() as HANDLE)?;
    let error = inheritable(stderr.map_or(null.as_raw_handle(), |f| f.as_raw_handle()) as HANDLE)?;
    let handles: [HANDLE; 2] = [
        input.as_raw_handle() as HANDLE,
        error.as_raw_handle() as HANDLE,
    ];

    let program = cmd.get_program().to_os_string();
    let app: Option<Vec<u16>> = std::path::Path::new(&program)
        .is_absolute()
        .then(|| wide(&program));
    let line = command_line(&program, cmd.get_args());
    let env = env_block(cmd);
    let cwd = cmd.get_current_dir().map(|d| wide(d.as_os_str()));

    let mut list = AttributeList::with_handles(&handles)?;
    let mut si = STARTUPINFOEXW::default();
    si.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
    si.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    si.StartupInfo.hStdInput = handles[0];
    si.StartupInfo.hStdOutput = handles[0];
    si.StartupInfo.hStdError = handles[1];
    si.lpAttributeList = list.ptr();

    let base = CREATE_NO_WINDOW
        | CREATE_NEW_PROCESS_GROUP
        | CREATE_UNICODE_ENVIRONMENT
        | EXTENDED_STARTUPINFO_PRESENT;
    let create = |flags: PROCESS_CREATION_FLAGS| -> io::Result<Spawned> {
        let mut line = line.clone();
        let mut pi = PROCESS_INFORMATION::default();
        let ok = unsafe {
            CreateProcessW(
                app.as_ref().map_or(ptr::null(), |a| a.as_ptr()),
                line.as_mut_ptr(),
                ptr::null(),
                ptr::null(),
                1,
                flags,
                env.as_ref().map_or(ptr::null(), |e| e.as_ptr().cast()),
                cwd.as_ref().map_or(ptr::null(), |c| c.as_ptr()),
                &si.StartupInfo,
                &mut pi,
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        unsafe { CloseHandle(pi.hThread) };
        Ok(Spawned {
            process: unsafe { OwnedHandle::from_raw_handle(pi.hProcess as _) },
            pid: pi.dwProcessId,
        })
    };
    let (child, broke_away) = match create(base | CREATE_BREAKAWAY_FROM_JOB) {
        Ok(c) => (c, true),
        Err(e) if e.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32) => (create(base)?, false),
        Err(e) => return Err(e),
    };
    drop(list);
    drop((input, error, null));
    let mut in_job = 0;
    let ok = unsafe { IsProcessInJob(child.raw(), ptr::null_mut(), &mut in_job) };
    Ok(super::Detached {
        child,
        broke_away,
        in_job: ok != 0 && in_job != 0,
    })
}

fn inheritable(h: HANDLE) -> io::Result<OwnedHandle> {
    let mut out: HANDLE = ptr::null_mut();
    let ok = unsafe {
        DuplicateHandle(
            GetCurrentProcess(),
            h,
            GetCurrentProcess(),
            &mut out,
            0,
            1,
            DUPLICATE_SAME_ACCESS,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe { OwnedHandle::from_raw_handle(out as _) })
}

pub(super) struct AttributeList {
    buf: Vec<usize>,
}

impl AttributeList {
    pub(super) fn with_handles(handles: &[HANDLE]) -> io::Result<AttributeList> {
        let mut size = 0usize;
        unsafe { InitializeProcThreadAttributeList(ptr::null_mut(), 1, 0, &mut size) };
        if size == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut list = AttributeList {
            buf: vec![0usize; size.div_ceil(size_of::<usize>())],
        };
        if unsafe { InitializeProcThreadAttributeList(list.ptr(), 1, 0, &mut size) } == 0 {
            list.buf.clear();
            return Err(io::Error::last_os_error());
        }
        let ok = unsafe {
            UpdateProcThreadAttribute(
                list.ptr(),
                0,
                PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
                handles.as_ptr().cast(),
                std::mem::size_of_val(handles),
                ptr::null_mut(),
                ptr::null(),
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(list)
    }

    pub(super) fn ptr(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        self.buf.as_mut_ptr().cast()
    }
}

impl Drop for AttributeList {
    fn drop(&mut self) {
        if !self.buf.is_empty() {
            unsafe { DeleteProcThreadAttributeList(self.ptr()) };
        }
    }
}

pub(super) fn wide(s: &OsStr) -> Vec<u16> {
    s.encode_wide().chain(Some(0)).collect()
}

pub(crate) fn command_line<'a>(program: &OsStr, args: impl Iterator<Item = &'a OsStr>) -> Vec<u16> {
    let mut out = Vec::new();
    push_arg(&mut out, program, true);
    for a in args {
        out.push(b' ' as u16);
        push_arg(&mut out, a, false);
    }
    out.push(0);
    out
}

fn push_arg(out: &mut Vec<u16>, arg: &OsStr, force: bool) {
    const QUOTE: u16 = b'"' as u16;
    const BACKSLASH: u16 = b'\\' as u16;
    let s: Vec<u16> = arg.encode_wide().collect();
    let quote = force
        || s.is_empty()
        || s.iter()
            .any(|&c| matches!(c, 0x20 | 0x09 | 0x0a | 0x0b) || c == QUOTE);
    if !quote {
        out.extend(s);
        return;
    }
    out.push(QUOTE);
    let mut backslashes = 0usize;
    for c in s {
        if c == BACKSLASH {
            backslashes += 1;
        } else {
            if c == QUOTE {
                out.extend(std::iter::repeat_n(BACKSLASH, backslashes + 1));
            }
            backslashes = 0;
        }
        out.push(c);
    }
    out.extend(std::iter::repeat_n(BACKSLASH, backslashes));
    out.push(QUOTE);
}

pub(super) fn env_block(cmd: &Command) -> Option<Vec<u16>> {
    let changes: Vec<(&OsStr, Option<&OsStr>)> = cmd.get_envs().collect();
    if changes.is_empty() {
        return None;
    }
    let upper = |k: &OsStr| k.to_string_lossy().to_uppercase();
    let mut vars: BTreeMap<String, (OsString, OsString)> = std::env::vars_os()
        .map(|(k, v)| (upper(&k), (k, v)))
        .collect();
    for (k, v) in changes {
        match v {
            Some(v) => {
                vars.insert(upper(k), (k.to_os_string(), v.to_os_string()));
            }
            None => {
                vars.remove(&upper(k));
            }
        }
    }
    let mut block = Vec::new();
    for (k, v) in vars.values() {
        block.extend(k.encode_wide());
        block.push(b'=' as u16);
        block.extend(v.encode_wide());
        block.push(0);
    }
    if block.is_empty() {
        block.push(0);
    }
    block.push(0);
    Some(block)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn s(w: &[u16]) -> String {
        String::from_utf16_lossy(&w[..w.len() - 1])
    }

    #[test]
    fn 명령줄은_표준_라이브러리와_같은_규칙으로_싼다() {
        let args = [
            OsStr::new("--data-dir"),
            OsStr::new(r"C:\시험 폴더\데이터 폴더\"),
            OsStr::new(r#"따옴표"안"#),
            OsStr::new(""),
            OsStr::new(r"C:\끝\"),
            OsStr::new("daemon"),
        ];
        let line = command_line(OsStr::new(r"C:\한글 폴더\dndr.exe"), args.into_iter());
        assert_eq!(
            s(&line),
            r#""C:\한글 폴더\dndr.exe" --data-dir "C:\시험 폴더\데이터 폴더\\" "따옴표\"안" "" C:\끝\ daemon"#
        );
    }

    #[test]
    fn 도우미_인자를_적고_기다린다() {
        let Some(out) = std::env::var_os("DENDRA_TEST_DETACH_ARGS") else {
            return;
        };
        let args: Vec<String> = std::env::args().skip(1).collect();
        let text = format!(
            "{}\n{}\n{}\n{}",
            args.join("\u{1f}"),
            std::env::current_dir().unwrap().display(),
            std::env::var("DENDRA_TEST_한글").unwrap_or_default(),
            std::env::var_os("DENDRA_JOB").is_some(),
        );
        eprintln!("도우미 표준 오류 한 줄");
        std::fs::write(&out, text).unwrap();
        std::thread::sleep(Duration::from_secs(30));
    }

    #[test]
    fn 떨어뜨려_띄우면_상속_가능한_다른_핸들은_넘어가지_않는다() {
        use std::io::Read;
        use windows_sys::Win32::Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation};
        use windows_sys::Win32::System::Pipes::CreatePipe;

        let tmp = crate::scratch::Scratch::new("떨어뜨림 한글");
        let dir = tmp.to_path_buf();
        let cwd = dir.join("작업 폴더");
        std::fs::create_dir_all(&cwd).unwrap();
        let out = dir.join("받은 인자.txt");
        let log = dir.join(r"daemon 기록.log");
        let log_file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log)
            .unwrap();

        let (mut r, mut w): (HANDLE, HANDLE) = (ptr::null_mut(), ptr::null_mut());
        assert_ne!(unsafe { CreatePipe(&mut r, &mut w, ptr::null(), 0) }, 0);
        let (r, w) = unsafe {
            (
                OwnedHandle::from_raw_handle(r as _),
                OwnedHandle::from_raw_handle(w as _),
            )
        };
        unsafe {
            SetHandleInformation(
                w.as_raw_handle() as HANDLE,
                HANDLE_FLAG_INHERIT,
                HANDLE_FLAG_INHERIT,
            )
        };

        let mut cmd = Command::new(std::env::current_exe().unwrap());
        cmd.args([
            "--exact",
            "proc::detach::tests::도우미_인자를_적고_기다린다",
            "--nocapture",
            "--test-threads=1",
        ])
        .current_dir(&cwd)
        .env("DENDRA_TEST_DETACH_ARGS", &out)
        .env("DENDRA_TEST_한글", "값 \"따옴표\" 한글")
        .env("DENDRA_JOB", "턴 안");
        struct Kill(Spawned);
        impl Drop for Kill {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }
        let mut d = Kill(
            crate::proc::spawn_detached(&mut cmd, Some(&log_file))
                .unwrap()
                .child,
        );

        let deadline = Instant::now() + Duration::from_secs(30);
        let got = loop {
            if let Ok(t) = std::fs::read_to_string(&out)
                && t.lines().count() >= 4
            {
                break t;
            }
            assert!(Instant::now() < deadline, "도우미가 인자를 적지 못했습니다");
            std::thread::sleep(Duration::from_millis(50));
        };
        let lines: Vec<&str> = got.lines().collect();
        assert!(lines[0].contains("도우미_인자를_적고_기다린다"), "{got}");
        assert_eq!(
            std::fs::canonicalize(lines[1]).unwrap(),
            std::fs::canonicalize(&cwd).unwrap()
        );
        assert_eq!(lines[2], "값 \"따옴표\" 한글");
        assert_eq!(lines[3], "false", "{got}");

        drop(w);
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut f = File::from(r);
            let mut buf = Vec::new();
            let _ = f.read_to_end(&mut buf);
            let _ = tx.send(());
        });
        let ended = rx.recv_timeout(Duration::from_secs(10)).is_ok();
        let alive = d.0.try_wait().unwrap().is_none();
        drop(d);
        drop(log_file);
        let log_text = std::fs::read_to_string(&log).unwrap_or_default();
        assert!(alive, "도우미가 먼저 끝났다");
        assert!(ended, "띄운 프로세스가 바깥 파이프를 물려받았다");
        assert!(log_text.contains("도우미 표준 오류 한 줄"), "{log_text}");
    }
}

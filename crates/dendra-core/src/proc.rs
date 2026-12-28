use std::io;
use std::process::{Child, Command};
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcEntry {
    pub pid: u32,
    pub parent_pid: u32,
    pub exe: String,
}

pub fn descendants(table: &[ProcEntry], root: u32) -> Vec<ProcEntry> {
    let mut found: Vec<ProcEntry> = Vec::new();
    let mut frontier = vec![root];
    while let Some(p) = frontier.pop() {
        for e in table {
            if e.parent_pid == p && e.pid != root && !found.iter().any(|f| f.pid == e.pid) {
                found.push(e.clone());
                frontier.push(e.pid);
            }
        }
    }
    found
}

pub const IMAGE_SUBSYSTEM_WINDOWS_GUI: u16 = 2;
pub const IMAGE_SUBSYSTEM_WINDOWS_CUI: u16 = 3;

pub fn pe_subsystem(read_at: &mut dyn FnMut(u64, &mut [u8]) -> bool) -> Option<u16> {
    let mut mz = [0u8; 2];
    if !read_at(0, &mut mz) || &mz != b"MZ" {
        return None;
    }
    let mut lfanew = [0u8; 4];
    if !read_at(0x3C, &mut lfanew) {
        return None;
    }
    let pe = u32::from_le_bytes(lfanew) as u64;
    let mut sig = [0u8; 4];
    if !read_at(pe, &mut sig) || &sig != b"PE\0\0" {
        return None;
    }
    let mut sub = [0u8; 2];
    read_at(pe + 24 + 68, &mut sub).then(|| u16::from_le_bytes(sub))
}

pub fn image_subsystem(path: &std::path::Path) -> Option<u16> {
    use std::io::{Read, Seek, SeekFrom};
    let mut f = std::fs::File::open(path).ok()?;
    pe_subsystem(&mut |at, buf| f.seek(SeekFrom::Start(at)).is_ok() && f.read_exact(buf).is_ok())
}

pub fn user_name() -> Option<String> {
    let vars: &[&str] = if cfg!(windows) {
        &["USERNAME"]
    } else {
        &["USER", "LOGNAME"]
    };
    vars.iter()
        .filter_map(|v| std::env::var(v).ok())
        .find(|u| !u.trim().is_empty())
        .or_else(passwd_name)
        .or_else(uid_name)
}

#[cfg(windows)]
fn passwd_name() -> Option<String> {
    None
}

#[cfg(windows)]
fn uid_name() -> Option<String> {
    None
}

#[cfg(unix)]
fn uid_name() -> Option<String> {
    Some(format!("uid {}", unsafe { libc::geteuid() }))
}

#[cfg(unix)]
fn passwd_name() -> Option<String> {
    let mut buf = vec![0 as libc::c_char; 16 * 1024];
    let mut pwd: libc::passwd = unsafe { std::mem::zeroed() };
    let mut result: *mut libc::passwd = std::ptr::null_mut();
    let r = unsafe {
        libc::getpwuid_r(
            libc::geteuid(),
            &mut pwd,
            buf.as_mut_ptr(),
            buf.len(),
            &mut result,
        )
    };
    if r != 0 || result.is_null() || pwd.pw_name.is_null() {
        return None;
    }
    let name = unsafe { std::ffi::CStr::from_ptr(pwd.pw_name) }
        .to_string_lossy()
        .into_owned();
    (!name.trim().is_empty()).then_some(name)
}

#[derive(Debug)]
pub struct Detached {
    pub child: Spawned,
    pub broke_away: bool,
    pub in_job: bool,
}

pub const ENV_JOB: &str = "DENDRA_JOB";

pub fn in_dendra_job() -> bool {
    std::env::var_os(ENV_JOB).is_some_and(|v| !v.is_empty())
}

pub fn spawn_detached(cmd: &mut Command, stderr: Option<&std::fs::File>) -> io::Result<Detached> {
    cmd.env_remove(ENV_JOB);
    #[cfg(windows)]
    {
        detach::spawn_detached(cmd, stderr)
    }
    #[cfg(unix)]
    {
        use std::process::Stdio;
        let err = match stderr {
            Some(f) => Stdio::from(f.try_clone()?),
            None => Stdio::null(),
        };
        cmd.stdin(Stdio::null()).stdout(Stdio::null()).stderr(err);
        unix::spawn_detached(cmd)
    }
}

#[cfg(windows)]
mod detach;

#[cfg(windows)]
pub use detach::Spawned;

#[cfg(unix)]
#[derive(Debug)]
pub struct Spawned(Child);

#[cfg(unix)]
impl Spawned {
    pub fn id(&self) -> u32 {
        self.0.id()
    }

    pub fn try_wait(&mut self) -> io::Result<Option<std::process::ExitStatus>> {
        self.0.try_wait()
    }

    pub fn wait(&mut self) -> io::Result<std::process::ExitStatus> {
        self.0.wait()
    }

    pub fn kill(&mut self) -> io::Result<()> {
        self.0.kill()
    }
}

#[cfg(windows)]
pub use win::{
    Job, image_path, process_table, spawn_alone_in_job, spawn_in_job, spawn_in_job_loose,
};

#[cfg(windows)]
mod low;

#[cfg(windows)]
pub use low::{
    LOW_RID, LOW_SID, LowChild, MEDIUM_RID, as_low, is_admin, own_files_as_user, process_rid,
    spawn_low_in_job, token_rid,
};

pub fn wait_most(child: &Child, most: Duration) {
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Foundation::{WAIT_OBJECT_0, WAIT_TIMEOUT};
        use windows_sys::Win32::System::Threading::WaitForSingleObject;
        let ms = u32::try_from(most.as_millis()).unwrap_or(1000);
        let r = unsafe { WaitForSingleObject(child.as_raw_handle().cast(), ms) };
        if !matches!(r, WAIT_OBJECT_0 | WAIT_TIMEOUT) {
            std::thread::sleep(most);
        }
    }
    #[cfg(unix)]
    {
        let _ = child;
        std::thread::sleep(most);
    }
}

pub struct Launched {
    pub pid: u32,
    pub proc: Proc,
    pub stdin: Option<Box<dyn std::io::Write + Send>>,
    pub stdout: Box<dyn std::io::Read + Send>,
    pub stderr: Box<dyn std::io::Read + Send>,
    pub job: Job,
}

pub enum Proc {
    Std(Child),
    #[cfg(windows)]
    Low(Spawned),
}

impl Proc {
    pub fn exited(&mut self) -> io::Result<bool> {
        match self {
            Proc::Std(c) => c.try_wait().map(|s| s.is_some()),
            #[cfg(windows)]
            Proc::Low(c) => c.try_wait().map(|s| s.is_some()),
        }
    }

    pub fn try_code(&mut self) -> io::Result<Option<i32>> {
        let s = match self {
            Proc::Std(c) => c.try_wait()?,
            #[cfg(windows)]
            Proc::Low(c) => c.try_wait()?,
        };
        Ok(s.map(|s| s.code().unwrap_or(-1)))
    }

    pub fn wait(&mut self) -> io::Result<()> {
        match self {
            Proc::Std(c) => c.wait().map(|_| ()),
            #[cfg(windows)]
            Proc::Low(c) => c.wait().map(|_| ()),
        }
    }
}

#[cfg(all(test, windows))]
impl Launched {
    pub fn leave_gate(&mut self) {
        self.job.1 = None;
    }
}

pub fn launch(cmd: &mut Command, low: bool) -> io::Result<Launched> {
    if low {
        #[cfg(windows)]
        {
            let guard = crate::isolate::LowGate::global().enter_low();
            let (c, mut job) = spawn_low_in_job(cmd)?;
            job.1 = Some(guard);
            return Ok(Launched {
                pid: c.child.id(),
                proc: Proc::Low(c.child),
                stdin: Some(Box::new(c.stdin)),
                stdout: Box::new(c.stdout),
                stderr: Box::new(c.stderr),
                job,
            });
        }
        #[cfg(not(windows))]
        return Err(io::Error::new(
            io::ErrorKind::Unsupported,
            crate::t!("낮은 무결성 수준(Low)으로 띄우기는 Windows에서만 됩니다"),
        ));
    }
    use std::process::Stdio;
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let (mut child, job) = spawn_in_job(cmd)?;
    let stdin = child
        .stdin
        .take()
        .map(|s| Box::new(s) as Box<dyn std::io::Write + Send>);
    let stdout = child.stdout.take().expect("stdout은 piped");
    let stderr = child.stderr.take().expect("stderr은 piped");
    Ok(Launched {
        pid: child.id(),
        proc: Proc::Std(child),
        stdin,
        stdout: Box::new(stdout),
        stderr: Box::new(stderr),
        job,
    })
}

#[cfg(unix)]
pub use unix::{Job, process_table, spawn_in_job, start_of};

#[cfg(unix)]
pub fn spawn_alone_in_job(cmd: &mut Command) -> io::Result<(Child, Job)> {
    spawn_in_job(cmd)
}

#[cfg(unix)]
pub fn spawn_in_job_loose(cmd: &mut Command) -> io::Result<(Child, Job)> {
    spawn_in_job(cmd)
}

#[cfg(windows)]
mod win {
    use super::*;
    use std::os::windows::io::AsRawHandle;
    use std::os::windows::process::CommandExt;
    use std::ptr;
    use std::time::Instant;

    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_ACCESS_DENIED, HANDLE, INVALID_HANDLE_VALUE,
    };
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
    };
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, IsProcessInJob,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK,
        JOBOBJECT_BASIC_ACCOUNTING_INFORMATION, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JobObjectBasicAccountingInformation, JobObjectExtendedLimitInformation,
        QueryInformationJobObject, SetInformationJobObject, TerminateJobObject,
    };
    use windows_sys::Win32::System::Threading::{
        CREATE_NO_WINDOW, CREATE_SUSPENDED, DETACHED_PROCESS, OpenThread, ResumeThread,
        THREAD_SUSPEND_RESUME,
    };

    pub struct Job(
        pub(super) HANDLE,
        pub(super) Option<crate::isolate::LowGuard>,
    );

    unsafe impl Send for Job {}
    unsafe impl Sync for Job {}

    impl Job {
        pub(super) fn new() -> io::Result<Self> {
            Self::with_limits(JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE)
        }

        fn with_limits(flags: u32) -> io::Result<Self> {
            let h = unsafe { CreateJobObjectW(ptr::null(), ptr::null()) };
            if h.is_null() {
                return Err(io::Error::last_os_error());
            }
            let job = Job(h, None);
            let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            info.BasicLimitInformation.LimitFlags = flags;
            let ok = unsafe {
                SetInformationJobObject(
                    job.0,
                    JobObjectExtendedLimitInformation,
                    (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                    size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                )
            };
            if ok == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(job)
        }

        pub fn keep_low(&mut self, guard: crate::isolate::LowGuard) {
            self.1 = Some(guard);
        }

        pub fn active_processes(&self) -> io::Result<u32> {
            let mut info = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
            let ok = unsafe {
                QueryInformationJobObject(
                    self.0,
                    JobObjectBasicAccountingInformation,
                    (&mut info as *mut JOBOBJECT_BASIC_ACCOUNTING_INFORMATION).cast(),
                    size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32,
                    ptr::null_mut(),
                )
            };
            if ok == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(info.ActiveProcesses)
        }

        pub fn holds(&self, peer: &crate::ipc::Peer) -> Option<bool> {
            let mut inside = 0;
            let ok = unsafe { IsProcessInJob(peer.raw_handle(), self.0, &mut inside) };
            (ok != 0).then_some(inside != 0)
        }

        pub fn kill_all(&self, timeout: Duration) -> io::Result<bool> {
            if unsafe { TerminateJobObject(self.0, 1) } == 0 {
                return Err(io::Error::last_os_error());
            }
            let deadline = Instant::now() + timeout;
            loop {
                if self.active_processes()? == 0 {
                    return Ok(true);
                }
                if Instant::now() >= deadline {
                    return Ok(false);
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }

    impl Job {
        pub fn pids(&self) -> io::Result<Vec<u32>> {
            use windows_sys::Win32::System::JobObjects::JobObjectBasicProcessIdList;
            let head = 8 / size_of::<usize>();
            let mut cap = 64usize;
            loop {
                let mut buf = vec![0usize; head + cap];
                let bytes = (buf.len() * size_of::<usize>()) as u32;
                let ok = unsafe {
                    QueryInformationJobObject(
                        self.0,
                        JobObjectBasicProcessIdList,
                        buf.as_mut_ptr().cast(),
                        bytes,
                        ptr::null_mut(),
                    )
                };
                let (assigned, listed) = unsafe {
                    let h = buf.as_ptr().cast::<u32>();
                    (*h as usize, *h.add(1) as usize)
                };
                if ok != 0 {
                    let n = listed.min(cap);
                    return Ok(buf[head..head + n].iter().map(|&p| p as u32).collect());
                }
                if assigned <= cap {
                    return Err(io::Error::last_os_error());
                }
                cap = assigned * 2;
                if cap > 1 << 16 {
                    return Err(io::Error::other(crate::t!(
                        "Job의 프로세스가 너무 많습니다"
                    )));
                }
            }
        }

        pub fn kill_console_programs(&self) -> io::Result<usize> {
            use windows_sys::Win32::System::Threading::{
                OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_TERMINATE,
                QueryFullProcessImageNameW, TerminateProcess,
            };
            let mut left = 0;
            for pid in self.pids()? {
                let h = unsafe {
                    OpenProcess(
                        PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION,
                        0,
                        pid,
                    )
                };
                if h.is_null() {
                    if io::Error::last_os_error().raw_os_error() == Some(ERROR_ACCESS_DENIED as i32)
                    {
                        left += 1;
                    }
                    continue;
                }
                let mut inside = 0;
                let ok = unsafe { IsProcessInJob(h, self.0, &mut inside) };
                if ok != 0 && inside != 0 {
                    let mut buf = [0u16; 1024];
                    let mut n = buf.len() as u32;
                    let got = unsafe { QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut n) };
                    let gui = got != 0
                        && image_subsystem(std::path::Path::new(&String::from_utf16_lossy(
                            &buf[..n as usize],
                        ))) == Some(IMAGE_SUBSYSTEM_WINDOWS_GUI);
                    if !gui {
                        unsafe { TerminateProcess(h, 1) };
                        left += 1;
                    }
                }
                unsafe { CloseHandle(h) };
            }
            Ok(left)
        }

        pub fn keep_on_close(&self) -> io::Result<()> {
            let info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            let ok = unsafe {
                SetInformationJobObject(
                    self.0,
                    JobObjectExtendedLimitInformation,
                    (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                    size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                )
            };
            if ok == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        }
    }

    impl Drop for Job {
        fn drop(&mut self) {
            unsafe { CloseHandle(self.0) };
        }
    }

    pub fn spawn_in_job(cmd: &mut Command) -> io::Result<(Child, Job)> {
        let job = Job::new()?;
        cmd.env(ENV_JOB, format!("{}", std::process::id()));
        spawn_into(job, cmd)
    }

    pub fn spawn_alone_in_job(cmd: &mut Command) -> io::Result<(Child, Job)> {
        let job = Job::new()?;
        cmd.env(ENV_JOB, format!("{}", std::process::id()));
        cmd.creation_flags(DETACHED_PROCESS);
        let mut child = cmd.spawn()?;
        if unsafe { AssignProcessToJobObject(job.0, child.as_raw_handle() as HANDLE) } == 0 {
            let e = io::Error::last_os_error();
            if child.try_wait()?.is_none() {
                let _ = child.kill();
                let _ = child.wait();
                return Err(e);
            }
        }
        Ok((child, job))
    }

    pub fn spawn_in_job_loose(cmd: &mut Command) -> io::Result<(Child, Job)> {
        let job = Job::with_limits(
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK,
        )?;
        cmd.env_remove(ENV_JOB);
        spawn_into(job, cmd)
    }

    pub fn image_path(pid: u32) -> Option<std::path::PathBuf> {
        use windows_sys::Win32::System::Threading::{
            OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
        };
        let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if h.is_null() {
            return None;
        }
        let mut buf = vec![0u16; 32_768];
        let mut n = buf.len() as u32;
        let got = unsafe { QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut n) };
        unsafe { CloseHandle(h) };
        (got != 0).then(|| {
            use std::os::windows::ffi::OsStringExt;
            std::path::PathBuf::from(std::ffi::OsString::from_wide(&buf[..n as usize]))
        })
    }

    fn spawn_into(job: Job, cmd: &mut Command) -> io::Result<(Child, Job)> {
        cmd.creation_flags(CREATE_SUSPENDED | CREATE_NO_WINDOW);
        let mut child = cmd.spawn()?;
        let fail = |child: &mut Child, e: io::Error| {
            let _ = child.kill();
            let _ = child.wait();
            Err(e)
        };
        if unsafe { AssignProcessToJobObject(job.0, child.as_raw_handle() as HANDLE) } == 0 {
            return fail(&mut child, io::Error::last_os_error());
        }
        if let Err(e) = resume_threads(child.id()) {
            return fail(&mut child, e);
        }
        Ok((child, job))
    }

    fn resume_threads(pid: u32) -> io::Result<()> {
        let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
        if snap == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        let mut resumed = 0;
        let mut te = THREADENTRY32 {
            dwSize: size_of::<THREADENTRY32>() as u32,
            ..Default::default()
        };
        let mut result = Ok(());
        let mut more = unsafe { Thread32First(snap, &mut te) } != 0;
        while more {
            if te.th32OwnerProcessID == pid {
                let th = unsafe { OpenThread(THREAD_SUSPEND_RESUME, 0, te.th32ThreadID) };
                if th.is_null() {
                    result = Err(io::Error::last_os_error());
                    break;
                }
                let r = unsafe { ResumeThread(th) };
                unsafe { CloseHandle(th) };
                if r == u32::MAX {
                    result = Err(io::Error::last_os_error());
                    break;
                }
                resumed += 1;
            }
            more = unsafe { Thread32Next(snap, &mut te) } != 0;
        }
        unsafe { CloseHandle(snap) };
        result?;
        if resumed == 0 {
            return Err(io::Error::other(crate::t!(
                "프로세스 {pid}의 스레드를 찾지 못해 깨우지 못했습니다",
                pid = pid
            )));
        }
        Ok(())
    }

    pub fn process_table() -> io::Result<Vec<ProcEntry>> {
        let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if snap == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        let mut out = Vec::new();
        let mut pe = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut more = unsafe { Process32FirstW(snap, &mut pe) } != 0;
        while more {
            let n = pe
                .szExeFile
                .iter()
                .position(|c| *c == 0)
                .unwrap_or(pe.szExeFile.len());
            out.push(ProcEntry {
                pid: pe.th32ProcessID,
                parent_pid: pe.th32ParentProcessID,
                exe: String::from_utf16_lossy(&pe.szExeFile[..n]),
            });
            more = unsafe { Process32NextW(snap, &mut pe) } != 0;
        }
        unsafe { CloseHandle(snap) };
        Ok(out)
    }
}

#[cfg(unix)]
mod unix {
    use super::*;
    use std::collections::HashMap;
    use std::os::unix::process::CommandExt;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Instant;

    struct Row {
        pid: u32,
        parent_pid: u32,
        pgid: u32,
        zombie: bool,
        start: u64,
        exe: String,
    }

    #[cfg(target_os = "linux")]
    const ENV_DETACHED: &str = "DENDRA_DETACHED";

    #[derive(Clone, Copy, Default)]
    struct Marks {
        tagged: bool,
        detached: bool,
    }

    pub struct Job {
        inner: Arc<Inner>,
    }

    struct Inner {
        pgid: u32,
        #[cfg(target_os = "linux")]
        tag: Vec<u8>,
        seen: Mutex<HashMap<u32, u64>>,
        emptied: AtomicBool,
    }

    impl Inner {
        fn members(&self, table: &[Row]) -> Vec<u32> {
            let me = std::process::id();
            let by_group = !self.emptied.load(Ordering::SeqCst);
            let mut seen = self.seen.lock().unwrap_or_else(|p| p.into_inner());
            let mut marks: HashMap<u32, Marks> = HashMap::new();
            let mut mark = |pid: u32| *marks.entry(pid).or_insert_with(|| self.marks(pid));
            let mut found: Vec<u32> = Vec::new();
            for r in table {
                if r.zombie || r.pid == me {
                    continue;
                }
                if by_group && r.pgid == self.pgid {
                    found.push(r.pid);
                    continue;
                }
                let m = mark(r.pid);
                if !m.detached && (m.tagged || seen.get(&r.pid) == Some(&r.start)) {
                    found.push(r.pid);
                }
            }
            let mut frontier = found.clone();
            while let Some(p) = frontier.pop() {
                for r in table {
                    if r.parent_pid == p
                        && !r.zombie
                        && r.pid != me
                        && !found.contains(&r.pid)
                        && !mark(r.pid).detached
                    {
                        found.push(r.pid);
                        frontier.push(r.pid);
                    }
                }
            }
            seen.retain(|pid, start| table.iter().any(|r| r.pid == *pid && r.start == *start));
            for r in table.iter().filter(|r| found.contains(&r.pid)) {
                seen.insert(r.pid, r.start);
            }
            found
        }

        #[cfg(target_os = "linux")]
        fn marks(&self, pid: u32) -> Marks {
            let Ok(env) = std::fs::read(format!("/proc/{pid}/environ")) else {
                return Marks::default();
            };
            let detached = format!("{ENV_DETACHED}=1");
            let mut m = Marks::default();
            for e in env.split(|&b| b == 0) {
                m.tagged |= e == self.tag.as_slice();
                m.detached |= e == detached.as_bytes();
            }
            m
        }

        #[cfg(not(target_os = "linux"))]
        fn marks(&self, _pid: u32) -> Marks {
            Marks::default()
        }
    }

    impl Job {
        pub fn active_processes(&self) -> io::Result<u32> {
            Ok(self.inner.members(&rows()?).len() as u32)
        }

        pub fn holds(&self, peer: &crate::ipc::Peer) -> Option<bool> {
            let t = rows().ok()?;
            let alive = t
                .iter()
                .any(|r| r.pid == peer.pid() && r.start == peer.start() && !r.zombie);
            if !alive {
                return None;
            }
            Some(self.inner.members(&t).contains(&peer.pid()))
        }

        pub fn remember(&self) {
            if let Ok(t) = rows() {
                self.inner.members(&t);
            }
        }

        pub fn kill_all(&self, timeout: Duration) -> io::Result<bool> {
            let inner = &self.inner;
            let mut stopped: Vec<u32> = Vec::new();
            for _ in 0..20 {
                let now = inner.members(&rows()?);
                let new: Vec<u32> = now.into_iter().filter(|p| !stopped.contains(p)).collect();
                if new.is_empty() {
                    break;
                }
                for &p in &new {
                    signal(p, libc::SIGSTOP);
                }
                stopped.extend(new);
            }
            if !inner.emptied.load(Ordering::SeqCst) {
                unsafe { libc::kill(-(inner.pgid as libc::pid_t), libc::SIGKILL) };
            }
            for &p in &stopped {
                signal(p, libc::SIGKILL);
            }
            let deadline = Instant::now() + timeout;
            loop {
                let left = inner.members(&rows()?);
                if left.is_empty() {
                    inner.emptied.store(true, Ordering::SeqCst);
                    return Ok(true);
                }
                if Instant::now() >= deadline {
                    return Ok(false);
                }
                for &p in &left {
                    signal(p, libc::SIGKILL);
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }

    impl Drop for Job {
        fn drop(&mut self) {
            if !self.inner.emptied.load(Ordering::SeqCst) {
                unsafe { libc::kill(-(self.inner.pgid as libc::pid_t), libc::SIGKILL) };
            }
        }
    }

    fn signal(pid: u32, sig: libc::c_int) {
        if let Ok(p) = libc::pid_t::try_from(pid)
            && p > 0
        {
            unsafe { libc::kill(p, sig) };
        }
    }

    pub fn spawn_in_job(cmd: &mut Command) -> io::Result<(Child, Job)> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let tag = format!("{}-{nanos}-{n}", std::process::id());
        cmd.env(ENV_JOB, &tag);
        #[cfg(target_os = "linux")]
        cmd.env_remove(ENV_DETACHED);
        cmd.process_group(0);
        let child = cmd.spawn()?;
        let job = Job {
            inner: Arc::new(Inner {
                pgid: child.id(),
                #[cfg(target_os = "linux")]
                tag: format!("{ENV_JOB}={tag}").into_bytes(),
                seen: Mutex::new(HashMap::new()),
                emptied: AtomicBool::new(false),
            }),
        };
        #[cfg(not(target_os = "linux"))]
        {
            let weak = Arc::downgrade(&job.inner);
            let _ = std::thread::Builder::new()
                .name(format!("dendra-job-{tag}"))
                .spawn(move || {
                    loop {
                        std::thread::sleep(Duration::from_millis(500));
                        let Some(inner) = weak.upgrade() else { break };
                        if inner.emptied.load(Ordering::SeqCst) {
                            break;
                        }
                        if let Ok(t) = rows() {
                            inner.members(&t);
                        }
                    }
                });
        }
        Ok((child, job))
    }

    pub(super) fn spawn_detached(cmd: &mut Command) -> io::Result<super::Detached> {
        #[cfg(target_os = "linux")]
        cmd.env_remove(ENV_JOB).env(ENV_DETACHED, "1");
        unsafe {
            cmd.pre_exec(|| {
                if libc::setsid() == -1 {
                    return Err(io::Error::last_os_error());
                }
                Ok(())
            });
        }
        Ok(super::Detached {
            child: super::Spawned(cmd.spawn()?),
            broke_away: true,
            in_job: false,
        })
    }

    pub fn process_table() -> io::Result<Vec<ProcEntry>> {
        Ok(rows()?
            .into_iter()
            .filter(|r| !r.zombie)
            .map(|r| ProcEntry {
                pid: r.pid,
                parent_pid: r.parent_pid,
                exe: r.exe,
            })
            .collect())
    }

    #[cfg(target_os = "linux")]
    pub fn start_of(pid: u32) -> Option<u64> {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        parse_stat(pid, &stat)
            .filter(|r| !r.zombie)
            .map(|r| r.start)
    }

    #[cfg(not(target_os = "linux"))]
    pub fn start_of(pid: u32) -> Option<u64> {
        rows()
            .ok()?
            .into_iter()
            .find(|r| r.pid == pid && !r.zombie)
            .map(|r| r.start)
    }

    /// Linux: `/proc/<pid>/stat`.
    #[cfg(target_os = "linux")]
    fn rows() -> io::Result<Vec<Row>> {
        let mut out = Vec::new();
        for entry in std::fs::read_dir("/proc")? {
            let Ok(entry) = entry else { continue };
            let name = entry.file_name();
            let Some(pid) = name.to_str().and_then(|s| s.parse::<u32>().ok()) else {
                continue;
            };
            let Ok(stat) = std::fs::read_to_string(entry.path().join("stat")) else {
                continue;
            };
            if let Some(r) = parse_stat(pid, &stat) {
                out.push(r);
            }
        }
        Ok(out)
    }

    #[cfg(target_os = "linux")]
    fn parse_stat(pid: u32, stat: &str) -> Option<Row> {
        let open = stat.find('(')?;
        let close = stat.rfind(')')?;
        let exe = stat.get(open + 1..close)?.to_string();
        let mut f = stat.get(close + 1..)?.split_whitespace();
        let state = f.next()?;
        let parent_pid = f.next()?.parse().ok()?;
        let pgid = f.next()?.parse().ok()?;
        let start = f.nth(16)?.parse().ok()?;
        Some(Row {
            pid,
            parent_pid,
            pgid,
            zombie: state == "Z" || state == "X",
            start,
            exe,
        })
    }

    #[cfg(not(target_os = "linux"))]
    fn rows() -> io::Result<Vec<Row>> {
        let out = Command::new("ps")
            .args(["-axo", "pid=,ppid=,pgid=,stat=,lstart=,comm="])
            .env("LC_ALL", "C")
            .stdin(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .output()?;
        if !out.status.success() {
            return Err(io::Error::other(crate::t!(
                "ps 실패: {status}",
                status = out.status
            )));
        }
        let text = String::from_utf8_lossy(&out.stdout);
        let mut rows = Vec::new();
        for line in text.lines() {
            let mut f = line.split_whitespace();
            let (Some(pid), Some(ppid), Some(pgid), Some(stat)) =
                (f.next(), f.next(), f.next(), f.next())
            else {
                continue;
            };
            let (Ok(pid), Ok(parent_pid), Ok(pgid)) = (pid.parse(), ppid.parse(), pgid.parse())
            else {
                continue;
            };
            let lstart: Vec<&str> = f.by_ref().take(5).collect();
            if lstart.len() < 5 {
                continue;
            }
            let start = lstart
                .join(" ")
                .bytes()
                .fold(0xcbf2_9ce4_8422_2325_u64, |h, b| {
                    (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
                });
            let comm = f.collect::<Vec<_>>().join(" ");
            let exe = comm.rsplit('/').next().unwrap_or(&comm).to_string();
            rows.push(Row {
                pid,
                parent_pid,
                pgid,
                zombie: stat.starts_with('Z'),
                start,
                exe,
            });
        }
        Ok(rows)
    }

    #[cfg(all(test, target_os = "linux"))]
    #[test]
    fn stat_줄을_읽는다() {
        let rest = "0 -1 4194304 0 0 0 0 0 0 0 0 20 0 1 0 12345 2310144 0";
        let r = parse_stat(42, &format!("42 (이름 (공백) 있음) S 7 42 42 {rest}")).unwrap();
        assert_eq!(
            (
                r.pid,
                r.parent_pid,
                r.pgid,
                r.zombie,
                r.start,
                r.exe.as_str()
            ),
            (42, 7, 42, false, 12345, "이름 (공백) 있음")
        );
        assert!(
            parse_stat(43, &format!("43 (sh) Z 1 43 43 {rest}"))
                .unwrap()
                .zombie
        );
        assert!(parse_stat(44, "44 (sh").is_none());
        assert!(parse_stat(45, "45 (sh) S 1 45 45 0 -1").is_none());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(pid: u32, parent_pid: u32) -> ProcEntry {
        ProcEntry {
            pid,
            parent_pid,
            exe: format!("p{pid}.exe"),
        }
    }

    #[test]
    fn pe_머리에서_하위_시스템을_읽는다() {
        let mut img = vec![0u8; 0x200];
        img[..2].copy_from_slice(b"MZ");
        img[0x3C..0x40].copy_from_slice(&0x80u32.to_le_bytes());
        img[0x80..0x84].copy_from_slice(b"PE\0\0");
        img[0x80 + 92..0x80 + 94].copy_from_slice(&IMAGE_SUBSYSTEM_WINDOWS_GUI.to_le_bytes());
        let at = |img: &[u8]| {
            let img = img.to_vec();
            move |o: u64, b: &mut [u8]| {
                let o = o as usize;
                img.get(o..o + b.len())
                    .map(|s| b.copy_from_slice(s))
                    .is_some()
            }
        };
        assert_eq!(pe_subsystem(&mut at(&img)), Some(2));
        assert_eq!(pe_subsystem(&mut at(&img[..0xC0])), None, "잘린 파일");
        assert_eq!(pe_subsystem(&mut at(b"#!/bin/sh\n")), None);
        img[0x80] = b'X';
        assert_eq!(pe_subsystem(&mut at(&img)), None);
        if cfg!(windows) {
            let root = std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap());
            assert_eq!(
                image_subsystem(&root.join(r"System32\cmd.exe")),
                Some(IMAGE_SUBSYSTEM_WINDOWS_CUI)
            );
            assert_eq!(
                image_subsystem(&root.join("explorer.exe")),
                Some(IMAGE_SUBSYSTEM_WINDOWS_GUI)
            );
        }
    }

    #[test]
    fn 하위_프로세스는_손자까지_찾고_고리에서_멈춘다() {
        let t = vec![
            e(1, 0),
            e(2, 1),
            e(3, 2),
            e(4, 3),
            e(5, 9),
            e(6, 4),
            e(4, 6),
        ];
        let mut d: Vec<u32> = descendants(&t, 2).iter().map(|p| p.pid).collect();
        d.sort();
        assert_eq!(d, vec![3, 4, 6]);
    }

    #[cfg(windows)]
    #[test]
    fn job을_끝내면_손자_프로세스까지_남지_않는다() {
        use std::process::Stdio;
        use std::time::Instant;

        let mut cmd = Command::new("cmd.exe");
        cmd.args(["/d", "/c", "ping -n 30 127.0.0.1 >nul"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let (mut child, job) = spawn_in_job(&mut cmd).unwrap();
        let root = child.id();

        let deadline = Instant::now() + Duration::from_secs(30);
        let ping = loop {
            let table = process_table().unwrap();
            if let Some(p) = descendants(&table, root)
                .into_iter()
                .find(|p| p.exe.eq_ignore_ascii_case("PING.EXE"))
            {
                break p;
            }
            assert!(Instant::now() < deadline, "ping.exe가 뜨지 않았습니다");
            std::thread::sleep(Duration::from_millis(50));
        };
        assert!(job.active_processes().unwrap() >= 2);

        assert!(job.kill_all(Duration::from_secs(5)).unwrap());
        assert_eq!(job.active_processes().unwrap(), 0);
        let _ = child.wait();
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let table = process_table().unwrap();
            if !table
                .iter()
                .any(|p| p.pid == root || (p.pid == ping.pid && p.exe == ping.exe))
            {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "끝낸 프로세스가 표에 남아 있습니다"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    #[cfg(windows)]
    #[test]
    fn job_핸들을_닫으면_프로세스가_끝난다() {
        use std::process::Stdio;

        let mut cmd = Command::new("cmd.exe");
        cmd.args(["/d", "/c", "ping -n 30 127.0.0.1 >nul"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let (mut child, job) = spawn_in_job(&mut cmd).unwrap();
        drop(job);
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        loop {
            if child.try_wait().unwrap().is_some() {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "프로세스가 끝나지 않았습니다"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[cfg(unix)]
    #[test]
    fn 그룹을_끝내면_빠져나간_손자_프로세스까지_남지_않는다() {
        use std::process::Stdio;
        use std::time::Instant;

        let has_setsid = Command::new("sh")
            .args(["-c", "command -v setsid"])
            .stdout(Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        let script = if has_setsid {
            "sleep 37 & setsid sleep 37 & wait"
        } else {
            "sleep 37 & sleep 37 & wait"
        };
        let mut cmd = Command::new("sh");
        cmd.args(["-c", script])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let (mut child, job) = spawn_in_job(&mut cmd).unwrap();
        let root = child.id();

        let deadline = Instant::now() + Duration::from_secs(30);
        let sleeps = loop {
            let table = process_table().unwrap();
            let s: Vec<ProcEntry> = descendants(&table, root)
                .into_iter()
                .filter(|p| p.exe == "sleep")
                .collect();
            if s.len() == 2 {
                break s;
            }
            assert!(Instant::now() < deadline, "sleep 둘이 뜨지 않았습니다");
            std::thread::sleep(Duration::from_millis(50));
        };
        assert!(job.active_processes().unwrap() >= 3);

        assert!(job.kill_all(Duration::from_secs(5)).unwrap());
        assert_eq!(job.active_processes().unwrap(), 0);
        let _ = child.wait();
        let table = process_table().unwrap();
        for s in &sleeps {
            assert!(
                !table.iter().any(|p| p.pid == s.pid && p.exe == s.exe),
                "남은 프로세스: {s:?}"
            );
        }
        assert!(!table.iter().any(|p| p.pid == root));
    }

    #[cfg(unix)]
    #[test]
    fn 우두머리가_끝난_뒤_고아가_된_손자도_남지_않는다() {
        use std::process::Stdio;
        use std::time::Instant;

        let tmp = crate::scratch::Scratch::new("고아");
        let root = tmp.to_path_buf();
        std::fs::create_dir_all(&root).unwrap();
        let pids = root.join("pid 목록");
        let detach = if cfg!(target_os = "linux") {
            "setsid "
        } else {
            ""
        };
        let script = format!(
            "{detach}sh -c 'sleep 39 & echo $! >> \"$1\"; echo $$ >> \"$1\"; wait' sh \"$1\" </dev/null >/dev/null 2>&1 &\n\
             while [ \"$(wc -l < \"$1\")\" -lt 2 ]; do sleep 0.05; done\n\
             cat >/dev/null\n"
        );
        std::fs::write(&pids, "").unwrap();
        let mut cmd = Command::new("sh");
        cmd.args(["-c", &script, "sh"])
            .arg(&pids)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let (mut child, job) = spawn_in_job(&mut cmd).unwrap();
        let deadline = Instant::now() + Duration::from_secs(30);
        let ids: Vec<u32> = loop {
            let ids: Vec<u32> = std::fs::read_to_string(&pids)
                .unwrap()
                .lines()
                .filter_map(|l| l.trim().parse().ok())
                .collect();
            if ids.len() == 2 {
                break ids;
            }
            assert!(Instant::now() < deadline, "손자가 뜨지 않았습니다");
            std::thread::sleep(Duration::from_millis(50));
        };
        job.remember();
        drop(child.stdin.take());
        child.wait().unwrap();
        let alive = |pid: u32| process_table().unwrap().iter().any(|p| p.pid == pid);
        for &pid in &ids {
            assert!(alive(pid), "끝내기 전에 {pid}가 살아 있어야 합니다");
        }
        assert!(job.kill_all(Duration::from_secs(5)).unwrap());
        for &pid in &ids {
            assert!(!alive(pid), "남은 프로세스: {pid}");
        }
        drop(job);
    }

    #[cfg(unix)]
    #[test]
    fn 그룹을_버리면_프로세스가_끝난다() {
        use std::process::Stdio;

        let mut cmd = Command::new("sh");
        cmd.args(["-c", "sleep 30 & wait"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let (mut child, job) = spawn_in_job(&mut cmd).unwrap();
        drop(job);
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        loop {
            if child.try_wait().unwrap().is_some() {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "프로세스가 끝나지 않았습니다"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn 떨어뜨려_띄우면_새_세션이다() {
        use std::process::Stdio;

        let mut cmd = Command::new("sleep");
        cmd.arg("30")
            .env("DENDRA_JOB", "묶음 안")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let mut d = super::spawn_detached(&mut cmd, None).unwrap();
        let pid = d.child.id();
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap();
        let after = &stat[stat.rfind(')').unwrap() + 1..];
        let f: Vec<&str> = after.split_whitespace().collect();
        // state ppid pgrp session
        assert_eq!(f[2], pid.to_string(), "{stat}");
        assert_eq!(f[3], pid.to_string(), "{stat}");
        let env = std::fs::read(format!("/proc/{pid}/environ")).unwrap();
        assert!(
            !env.split(|&b| b == 0)
                .any(|e| e.starts_with(b"DENDRA_JOB=")),
            "묶음 표시가 넘어갔다"
        );
        assert!(
            env.split(|&b| b == 0).any(|e| e == b"DENDRA_DETACHED=1"),
            "떨어뜨린 표시가 없다"
        );
        let _ = d.child.kill();
        let _ = d.child.wait();
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn 도우미_떨어뜨려_띄우고_기다린다() {
        use std::process::Stdio;
        let Some(out) = std::env::var_os("DENDRA_TEST_DETACH_HELPER") else {
            return;
        };
        let mut cmd = Command::new("sleep");
        cmd.arg("41")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let d = super::spawn_detached(&mut cmd, None).unwrap();
        std::fs::write(&out, d.child.id().to_string()).unwrap();
        let _ = std::io::Read::read_to_end(&mut std::io::stdin(), &mut Vec::new());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn 묶음_안에서_떨어뜨려_띄운_것은_묶음과_함께_끝나지_않는다() {
        use std::process::Stdio;
        use std::time::Instant;

        let tmp = crate::scratch::Scratch::new("떨어뜨림");
        let out = tmp.join("pid");
        let mut cmd = Command::new(std::env::current_exe().unwrap());
        cmd.args([
            "--exact",
            "proc::tests::도우미_떨어뜨려_띄우고_기다린다",
            "--test-threads=1",
        ])
        .env("DENDRA_TEST_DETACH_HELPER", &out)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
        let (mut child, job) = spawn_in_job(&mut cmd).unwrap();
        let deadline = Instant::now() + Duration::from_secs(20);
        let detached: u32 = loop {
            if let Some(pid) = std::fs::read_to_string(&out)
                .ok()
                .and_then(|s| s.trim().parse().ok())
            {
                break pid;
            }
            assert!(Instant::now() < deadline, "도우미가 띄우지 못했습니다");
            std::thread::sleep(Duration::from_millis(50));
        };
        job.remember();
        assert!(job.kill_all(Duration::from_secs(5)).unwrap());
        let _ = child.wait();
        let alive = process_table().unwrap().iter().any(|p| p.pid == detached);
        unsafe { libc::kill(detached as libc::pid_t, libc::SIGKILL) };
        let _ = std::fs::remove_file(&out);
        assert!(alive, "떨어뜨려 띄운 {detached}가 묶음과 함께 끝났다");
    }
}

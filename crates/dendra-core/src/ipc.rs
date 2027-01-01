use std::io;
use std::time::Duration;

use crate::proto::{self, Request, Response};

pub fn request(pipe: &str, req: &Request) -> io::Result<Response> {
    let mut conn = connect(pipe, Duration::from_secs(5))?;
    proto::write_line(&mut conn, req)?;
    proto::read_line(&conn)
}

pub fn request_within(pipe: &str, req: &Request, timeout: Duration) -> io::Result<Response> {
    let (tx, rx) = std::sync::mpsc::channel();
    let (pipe, req) = (pipe.to_string(), req.clone());
    std::thread::Builder::new()
        .name("dendra-ipc-request".into())
        .spawn(move || {
            let _ = tx.send(request(&pipe, &req));
        })?;
    match rx.recv_timeout(timeout) {
        Ok(r) => r,
        Err(_) => Err(io::Error::new(
            io::ErrorKind::TimedOut,
            crate::t!(
                "데몬이 {v}초 안에 응답하지 않았습니다",
                v = timeout.as_secs_f32()
            ),
        )),
    }
}

pub fn is_not_running(e: &io::Error) -> bool {
    e.kind() == io::ErrorKind::NotFound
}

#[doc(hidden)]
pub fn remove_socket_file(data_dir: &std::path::Path) {
    #[cfg(unix)]
    if let Ok(dir) = crate::paths::canonical_data_dir(data_dir) {
        use std::os::unix::fs::FileTypeExt;
        let sock = crate::paths::pipe_name(&dir);
        if std::fs::symlink_metadata(&sock).is_ok_and(|m| m.file_type().is_socket()) {
            let _ = std::fs::remove_file(sock);
        }
    }
    #[cfg(not(unix))]
    let _ = data_dir;
}

#[cfg(windows)]
pub use win::{
    Listener, Peer, Process, before_exit, connect, flush, peer, peer_closed, peer_pid, tcp_peer,
};

#[cfg(target_os = "linux")]
pub use unix::tcp_holders;
#[cfg(unix)]
pub use unix::{Listener, Peer, Process, before_exit, connect, flush, peer, peer_closed, peer_pid};

#[cfg(windows)]
mod win {
    use std::ffi::OsStr;
    use std::fs::{File, OpenOptions};
    use std::io;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::FromRawHandle;
    use std::ptr;
    use std::time::{Duration, Instant};

    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_ACCESS_DENIED, ERROR_BROKEN_PIPE, ERROR_NO_DATA, ERROR_PIPE_BUSY,
        ERROR_PIPE_CONNECTED, ERROR_PIPE_NOT_CONNECTED, HANDLE, INVALID_HANDLE_VALUE, LocalFree,
        WAIT_OBJECT_0, WAIT_TIMEOUT,
    };
    use windows_sys::Win32::Security::Authorization::{
        ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
        SDDL_REVISION_1,
    };
    use windows_sys::Win32::Security::{
        GetTokenInformation, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER,
        TokenUser,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX, SECURITY_IDENTIFICATION,
    };
    use windows_sys::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, GetNamedPipeClientProcessId,
        PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES,
        PIPE_WAIT, PeekNamedPipe,
    };
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
        PROCESS_SYNCHRONIZE, WaitForSingleObject,
    };

    const BUF_SIZE: u32 = 64 * 1024;

    pub struct Listener {
        name: Vec<u16>,
        security: PSECURITY_DESCRIPTOR,
        pending: HANDLE,
    }

    unsafe impl Send for Listener {}

    impl Listener {
        pub fn bind(name: &str) -> io::Result<Self> {
            let name: Vec<u16> = OsStr::new(name).encode_wide().chain(Some(0)).collect();
            let security = current_user_only_descriptor()?;
            let mut l = Listener {
                name,
                security,
                pending: INVALID_HANDLE_VALUE,
            };
            l.pending = l.create_instance(true).map_err(|e| {
                if e.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32) {
                    io::Error::new(
                        io::ErrorKind::AddrInUse,
                        crate::t!("같은 파이프를 쓰는 데몬이 이미 실행 중입니다"),
                    )
                } else {
                    e
                }
            })?;
            Ok(l)
        }

        fn create_instance(&self, first: bool) -> io::Result<HANDLE> {
            let sa = SECURITY_ATTRIBUTES {
                nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: self.security,
                bInheritHandle: 0,
            };
            let open_mode = PIPE_ACCESS_DUPLEX
                | if first {
                    FILE_FLAG_FIRST_PIPE_INSTANCE
                } else {
                    0
                };
            let pipe_mode =
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS;
            let h = unsafe {
                CreateNamedPipeW(
                    self.name.as_ptr(),
                    open_mode,
                    pipe_mode,
                    PIPE_UNLIMITED_INSTANCES,
                    BUF_SIZE,
                    BUF_SIZE,
                    0,
                    &sa,
                )
            };
            if h == INVALID_HANDLE_VALUE {
                return Err(io::Error::last_os_error());
            }
            Ok(h)
        }

        pub fn accept(&mut self) -> io::Result<File> {
            if self.pending == INVALID_HANDLE_VALUE {
                self.pending = self.create_instance(false)?;
            }
            loop {
                let ok = unsafe { ConnectNamedPipe(self.pending, ptr::null_mut()) };
                if ok != 0 {
                    break;
                }
                let e = io::Error::last_os_error();
                match e.raw_os_error() {
                    Some(c) if c == ERROR_PIPE_CONNECTED as i32 => break,
                    Some(c) if c == ERROR_NO_DATA as i32 => {
                        if unsafe { DisconnectNamedPipe(self.pending) } == 0 {
                            let e = io::Error::last_os_error();
                            self.discard_pending();
                            return Err(e);
                        }
                    }
                    _ => {
                        self.discard_pending();
                        return Err(e);
                    }
                }
            }
            let connected = std::mem::replace(&mut self.pending, INVALID_HANDLE_VALUE);
            if let Ok(next) = self.create_instance(false) {
                self.pending = next;
            }
            Ok(unsafe { File::from_raw_handle(connected as _) })
        }

        fn discard_pending(&mut self) {
            if self.pending != INVALID_HANDLE_VALUE {
                unsafe { CloseHandle(self.pending) };
                self.pending = INVALID_HANDLE_VALUE;
            }
        }
    }

    impl Drop for Listener {
        fn drop(&mut self) {
            self.discard_pending();
        }
    }

    pub fn peer_closed(conn: &File) -> io::Result<bool> {
        let ok = unsafe {
            PeekNamedPipe(
                conn.as_raw_handle() as HANDLE,
                ptr::null_mut(),
                0,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
            )
        };
        if ok != 0 {
            return Ok(false);
        }
        let e = io::Error::last_os_error();
        match e.raw_os_error() {
            Some(c)
                if c == ERROR_BROKEN_PIPE as i32
                    || c == ERROR_PIPE_NOT_CONNECTED as i32
                    || c == ERROR_NO_DATA as i32 =>
            {
                Ok(true)
            }
            _ => Err(e),
        }
    }

    pub fn flush(conn: &File) -> io::Result<()> {
        conn.sync_all()
    }

    pub fn peer_pid(conn: &File) -> Option<u32> {
        let mut pid = 0u32;
        let ok = unsafe { GetNamedPipeClientProcessId(conn.as_raw_handle() as HANDLE, &mut pid) };
        (ok != 0 && pid != 0).then_some(pid)
    }

    pub struct Peer {
        pid: u32,
        handle: HANDLE,
        low: bool,
    }

    unsafe impl Send for Peer {}
    unsafe impl Sync for Peer {}

    impl Peer {
        pub fn pid(&self) -> u32 {
            self.pid
        }

        pub fn raw_handle(&self) -> HANDLE {
            self.handle
        }

        pub fn alive(&self) -> bool {
            true
        }

        pub fn is_low(&self) -> bool {
            self.low
        }
    }

    impl Drop for Peer {
        fn drop(&mut self) {
            unsafe { CloseHandle(self.handle) };
        }
    }

    pub fn peer(conn: &File) -> Option<Peer> {
        let pid = peer_pid(conn)?;
        let low = client_low(conn);
        let h = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        (!h.is_null()).then_some(Peer {
            pid,
            handle: h,
            low,
        })
    }

    pub fn tcp_peer(
        client: std::net::SocketAddrV4,
        server: std::net::SocketAddrV4,
    ) -> Option<Peer> {
        use windows_sys::Win32::NetworkManagement::IpHelper::{
            GetExtendedTcpTable, MIB_TCPROW_OWNER_PID, TCP_TABLE_OWNER_PID_CONNECTIONS,
        };
        const AF_INET: u32 = 2;
        let find = || -> Option<u32> {
            let mut len = 64 * 1024u32;
            for _ in 0..8 {
                let mut buf = vec![0u32; (len as usize).div_ceil(4)];
                len = (buf.len() * 4) as u32;
                let r = unsafe {
                    GetExtendedTcpTable(
                        buf.as_mut_ptr().cast(),
                        &mut len,
                        0,
                        AF_INET,
                        TCP_TABLE_OWNER_PID_CONNECTIONS,
                        0,
                    )
                };
                if r == windows_sys::Win32::Foundation::ERROR_INSUFFICIENT_BUFFER {
                    len += 4096;
                    continue;
                }
                if r != 0 {
                    return None;
                }
                let fit = (buf.len() * 4 - 4) / size_of::<MIB_TCPROW_OWNER_PID>();
                let n = (buf[0] as usize).min(fit);
                let rows = unsafe {
                    std::slice::from_raw_parts(
                        buf.as_ptr().add(1).cast::<MIB_TCPROW_OWNER_PID>(),
                        n,
                    )
                };
                let same = |addr: u32, port: u32, a: std::net::SocketAddrV4| {
                    addr.to_ne_bytes() == a.ip().octets() && u16::from_be(port as u16) == a.port()
                };
                return rows
                    .iter()
                    .find(|r| {
                        same(r.dwLocalAddr, r.dwLocalPort, client)
                            && same(r.dwRemoteAddr, r.dwRemotePort, server)
                    })
                    .map(|r| r.dwOwningPid)
                    .filter(|p| *p != 0);
            }
            None
        };
        let pid = find()?;
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if handle.is_null() {
            return None;
        }
        let mut peer = Peer {
            pid,
            handle,
            low: true,
        };
        if find() != Some(pid) {
            return None;
        }
        let rid = crate::proc::process_rid(unsafe {
            std::os::windows::io::BorrowedHandle::borrow_raw(handle as _)
        });
        peer.low = rid.is_none_or(|r| r < 0x2000);
        Some(peer)
    }

    fn client_low(conn: &File) -> bool {
        use windows_sys::Win32::Security::RevertToSelf;
        use windows_sys::Win32::System::Pipes::ImpersonateNamedPipeClient;
        use windows_sys::Win32::System::Threading::{GetCurrentThread, OpenThreadToken};
        if unsafe { ImpersonateNamedPipeClient(conn.as_raw_handle() as HANDLE) } == 0 {
            return true;
        }
        let mut token: HANDLE = ptr::null_mut();
        let rid = if unsafe { OpenThreadToken(GetCurrentThread(), TOKEN_QUERY, 1, &mut token) } != 0
        {
            let r = crate::proc::token_rid(unsafe {
                std::os::windows::io::BorrowedHandle::borrow_raw(token as _)
            });
            unsafe { CloseHandle(token) };
            r
        } else {
            None
        };
        if unsafe { RevertToSelf() } == 0 {
            std::process::abort();
        }
        rid.is_none_or(|r| r < crate::proc::MEDIUM_RID)
    }

    pub fn before_exit() {}

    pub struct Process(HANDLE);

    unsafe impl Send for Process {}

    impl Process {
        pub fn open(pid: u32) -> io::Result<Self> {
            let h = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, pid) };
            if h.is_null() {
                return Err(io::Error::last_os_error());
            }
            Ok(Process(h))
        }

        pub fn wait(&self, timeout: Duration) -> io::Result<bool> {
            let ms = u32::try_from(timeout.as_millis()).unwrap_or(u32::MAX - 1);
            match unsafe { WaitForSingleObject(self.0, ms) } {
                WAIT_OBJECT_0 => Ok(true),
                WAIT_TIMEOUT => Ok(false),
                _ => Err(io::Error::last_os_error()),
            }
        }
    }

    impl Drop for Process {
        fn drop(&mut self) {
            unsafe { CloseHandle(self.0) };
        }
    }

    fn current_user_only_descriptor() -> io::Result<PSECURITY_DESCRIPTOR> {
        let sid = current_user_sid_string()?;
        let sddl: Vec<u16> = format!("D:P(A;;GA;;;{sid})S:(ML;;NW;;;LW)")
            .encode_utf16()
            .chain(Some(0))
            .collect();
        let mut sd: PSECURITY_DESCRIPTOR = ptr::null_mut();
        let ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                SDDL_REVISION_1,
                &mut sd,
                ptr::null_mut(),
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(sd)
    }

    fn current_user_sid_string() -> io::Result<String> {
        let mut token: HANDLE = ptr::null_mut();
        if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let result = (|| {
            let mut len = 0u32;
            unsafe { GetTokenInformation(token, TokenUser, ptr::null_mut(), 0, &mut len) };
            if len == 0 {
                return Err(io::Error::last_os_error());
            }
            let mut buf = vec![0u64; (len as usize).div_ceil(8)];
            if unsafe {
                GetTokenInformation(token, TokenUser, buf.as_mut_ptr().cast(), len, &mut len)
            } == 0
            {
                return Err(io::Error::last_os_error());
            }
            let user = unsafe { &*(buf.as_ptr() as *const TOKEN_USER) };
            let mut wide: *mut u16 = ptr::null_mut();
            if unsafe { ConvertSidToStringSidW(user.User.Sid, &mut wide) } == 0 {
                return Err(io::Error::last_os_error());
            }
            let s = unsafe {
                let mut n = 0;
                while *wide.add(n) != 0 {
                    n += 1;
                }
                let s = String::from_utf16_lossy(std::slice::from_raw_parts(wide, n));
                LocalFree(wide.cast());
                s
            };
            Ok(s)
        })();
        unsafe { CloseHandle(token) };
        result
    }

    pub fn connect(name: &str, timeout: Duration) -> io::Result<File> {
        let deadline = Instant::now() + timeout;
        loop {
            match OpenOptions::new()
                .read(true)
                .write(true)
                .security_qos_flags(SECURITY_IDENTIFICATION)
                .open(name)
            {
                Ok(f) => return Ok(f),
                Err(e)
                    if e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32)
                        && Instant::now() < deadline =>
                {
                    std::thread::sleep(Duration::from_millis(20));
                }
                Err(e) => return Err(e),
            }
        }
    }
}

#[cfg(unix)]
mod unix {
    use std::fs::File;
    use std::io;
    use std::os::fd::{AsRawFd, OwnedFd};
    use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, PermissionsExt};
    use std::os::unix::net::{UnixListener, UnixStream};
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    static MADE: Mutex<Vec<(PathBuf, (u64, u64))>> = Mutex::new(Vec::new());

    fn remove_if_same(path: &Path, id: (u64, u64)) {
        if std::fs::symlink_metadata(path).is_ok_and(|m| (m.dev(), m.ino()) == id) {
            let _ = std::fs::remove_file(path);
        }
    }

    pub fn before_exit() {
        let made = std::mem::take(&mut *MADE.lock().unwrap_or_else(|p| p.into_inner()));
        for (path, id) in made {
            remove_if_same(&path, id);
        }
    }

    #[cfg(target_os = "linux")]
    fn peer_uid(s: &UnixStream) -> io::Result<u32> {
        let mut cred = libc::ucred {
            pid: 0,
            uid: 0,
            gid: 0,
        };
        let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
        let r = unsafe {
            libc::getsockopt(
                s.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_PEERCRED,
                (&raw mut cred).cast(),
                &mut len,
            )
        };
        if r != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(cred.uid)
    }

    #[cfg(not(target_os = "linux"))]
    fn peer_uid(s: &UnixStream) -> io::Result<u32> {
        let mut uid: libc::uid_t = 0;
        let mut gid: libc::gid_t = 0;
        let r = unsafe { libc::getpeereid(s.as_raw_fd(), &mut uid, &mut gid) };
        if r != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(uid)
    }

    #[cfg(target_os = "linux")]
    pub fn peer_pid(conn: &File) -> Option<u32> {
        let mut cred = libc::ucred {
            pid: 0,
            uid: 0,
            gid: 0,
        };
        let mut len = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
        let r = unsafe {
            libc::getsockopt(
                conn.as_raw_fd(),
                libc::SOL_SOCKET,
                libc::SO_PEERCRED,
                (&raw mut cred).cast(),
                &mut len,
            )
        };
        (r == 0 && cred.pid > 0).then_some(cred.pid as u32)
    }

    #[cfg(target_os = "macos")]
    pub fn peer_pid(conn: &File) -> Option<u32> {
        let mut pid: libc::pid_t = 0;
        let mut len = std::mem::size_of::<libc::pid_t>() as libc::socklen_t;
        let r = unsafe {
            libc::getsockopt(
                conn.as_raw_fd(),
                libc::SOL_LOCAL,
                libc::LOCAL_PEERPID,
                (&raw mut pid).cast(),
                &mut len,
            )
        };
        (r == 0 && pid > 0).then_some(pid as u32)
    }

    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    pub fn peer_pid(_conn: &File) -> Option<u32> {
        None
    }

    pub struct Peer {
        pid: u32,
        start: u64,
    }

    impl Peer {
        pub fn pid(&self) -> u32 {
            self.pid
        }

        pub fn start(&self) -> u64 {
            self.start
        }

        pub fn alive(&self) -> bool {
            crate::proc::start_of(self.pid) == Some(self.start)
        }

        pub fn is_low(&self) -> bool {
            false
        }
    }

    pub fn peer(conn: &File) -> Option<Peer> {
        let pid = peer_pid(conn)?;
        let start = crate::proc::start_of(pid)?;
        Some(Peer { pid, start })
    }

    #[cfg(target_os = "linux")]
    pub fn tcp_holders(
        client: std::net::SocketAddrV4,
        server: std::net::SocketAddrV4,
    ) -> Option<(Vec<Peer>, bool)> {
        let hex = |a: std::net::SocketAddrV4| {
            format!(
                "{:08X}:{:04X}",
                u32::from_ne_bytes(a.ip().octets()),
                a.port()
            )
        };
        let (from, to) = (hex(client), hex(server));
        let table = std::fs::read_to_string("/proc/net/tcp").ok()?;
        let inode = table.lines().skip(1).find_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            (f.get(1) == Some(&from.as_str()) && f.get(2) == Some(&to.as_str()))
                .then(|| f.get(9).map(|i| i.to_string()))?
        })?;
        let socket = PathBuf::from(format!("socket:[{inode}]"));
        let (mut held, mut hidden) = (Vec::new(), Vec::new());
        for e in std::fs::read_dir("/proc").ok()?.flatten() {
            let Some(pid) = e.file_name().to_str().and_then(|n| n.parse::<u32>().ok()) else {
                continue;
            };
            let found = match std::fs::read_dir(e.path().join("fd")) {
                Ok(fds) => fds
                    .flatten()
                    .any(|f| std::fs::read_link(f.path()).is_ok_and(|t| t == socket)),
                Err(_) => {
                    hidden.push(pid);
                    false
                }
            };
            if found {
                held.push(pid);
            }
        }
        let sure = !held.is_empty();
        let peers = if sure { held } else { hidden }
            .into_iter()
            .filter_map(|pid| {
                let start = crate::proc::start_of(pid)?;
                Some(Peer { pid, start })
            })
            .collect();
        Some((peers, sure))
    }

    fn euid() -> u32 {
        unsafe { libc::geteuid() }
    }

    pub struct Listener {
        inner: UnixListener,
        path: PathBuf,
        id: (u64, u64),
    }

    impl Listener {
        pub fn bind(name: &str) -> io::Result<Self> {
            let path = PathBuf::from(name);
            prepare_dir(&path)?;
            let inner = match UnixListener::bind(&path) {
                Ok(l) => l,
                Err(e) if e.kind() == io::ErrorKind::AddrInUse => {
                    let is_socket =
                        std::fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_socket());
                    if !is_socket {
                        return Err(io::Error::new(
                            io::ErrorKind::AddrInUse,
                            crate::t!("소켓 자리에 소켓이 아닌 파일이 있습니다"),
                        ));
                    }
                    match UnixStream::connect(&path) {
                        Ok(_) => {
                            return Err(io::Error::new(
                                io::ErrorKind::AddrInUse,
                                crate::t!("같은 소켓을 쓰는 데몬이 이미 실행 중입니다"),
                            ));
                        }
                        Err(c) if c.kind() == io::ErrorKind::ConnectionRefused => {
                            std::fs::remove_file(&path)?;
                            UnixListener::bind(&path)?
                        }
                        Err(c) => return Err(c),
                    }
                }
                Err(e) => return Err(e),
            };
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))?;
            let m = std::fs::symlink_metadata(&path)?;
            let id = (m.dev(), m.ino());
            MADE.lock()
                .unwrap_or_else(|p| p.into_inner())
                .push((path.clone(), id));
            Ok(Listener { inner, path, id })
        }

        pub fn accept(&mut self) -> io::Result<File> {
            loop {
                let (s, _) = self.inner.accept()?;
                if peer_uid(&s).is_ok_and(|u| u == euid()) {
                    return Ok(File::from(OwnedFd::from(s)));
                }
            }
        }
    }

    impl Drop for Listener {
        fn drop(&mut self) {
            MADE.lock()
                .unwrap_or_else(|p| p.into_inner())
                .retain(|(p, id)| !(p == &self.path && *id == self.id));
            remove_if_same(&self.path, self.id);
        }
    }

    fn prepare_dir(sock: &Path) -> io::Result<()> {
        let Some(dir) = sock.parent().filter(|d| !d.as_os_str().is_empty()) else {
            return Ok(());
        };
        if std::fs::symlink_metadata(dir).is_err_and(|e| e.kind() == io::ErrorKind::NotFound) {
            std::fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(dir)?;
        }
        let m = std::fs::symlink_metadata(dir)?;
        let refuse = |why: &str| {
            Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                crate::t!(
                    "소켓을 둘 폴더를 쓸 수 없습니다({why}): {dir}",
                    why = why,
                    dir = dir.display()
                ),
            ))
        };
        if m.file_type().is_symlink() {
            return refuse(crate::t!("심볼릭 링크입니다"));
        }
        if !m.is_dir() {
            return refuse(crate::t!("폴더가 아닙니다"));
        }
        if m.uid() != euid() {
            return refuse(crate::t!("이 사용자의 폴더가 아닙니다"));
        }
        if m.mode() & 0o022 != 0 {
            return refuse(crate::t!(
                "그룹이나 다른 사용자가 쓸 수 있습니다. chmod go-w로 막으십시오"
            ));
        }
        if crate::paths::fallback_dirs().iter().any(|f| f == dir) && m.mode() & 0o077 != 0 {
            return refuse(crate::t!("임시 폴더의 소켓 폴더가 0700이 아닙니다"));
        }
        Ok(())
    }

    #[cfg(target_os = "linux")]
    pub fn peer_closed(conn: &File) -> io::Result<bool> {
        let mut p = libc::pollfd {
            fd: conn.as_raw_fd(),
            events: libc::POLLRDHUP,
            revents: 0,
        };
        let r = unsafe { libc::poll(&mut p, 1, 0) };
        if r < 0 {
            let e = io::Error::last_os_error();
            return if e.kind() == io::ErrorKind::Interrupted {
                Ok(false)
            } else {
                Err(e)
            };
        }
        Ok(r > 0 && p.revents & (libc::POLLRDHUP | libc::POLLHUP | libc::POLLERR) != 0)
    }

    #[cfg(not(target_os = "linux"))]
    pub fn peer_closed(conn: &File) -> io::Result<bool> {
        let mut b = [0u8; 1];
        let n = unsafe {
            libc::recv(
                conn.as_raw_fd(),
                b.as_mut_ptr().cast(),
                1,
                libc::MSG_PEEK | libc::MSG_DONTWAIT,
            )
        };
        if n == 0 {
            return Ok(true);
        }
        if n > 0 {
            return Ok(false);
        }
        let e = io::Error::last_os_error();
        match e.kind() {
            io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted => Ok(false),
            io::ErrorKind::ConnectionReset | io::ErrorKind::BrokenPipe => Ok(true),
            _ => Err(e),
        }
    }

    pub fn flush(_conn: &File) -> io::Result<()> {
        Ok(())
    }

    pub struct Process {
        pid: libc::pid_t,
        fd: Option<OwnedFd>,
    }

    impl Process {
        pub fn open(pid: u32) -> io::Result<Self> {
            let pid = libc::pid_t::try_from(pid)
                .ok()
                .filter(|p| *p > 0)
                .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
            let fd = pidfd(pid)?;
            if fd.is_none() && !alive(pid) {
                return Err(io::Error::from_raw_os_error(libc::ESRCH));
            }
            Ok(Process { pid, fd })
        }

        pub fn wait(&self, timeout: Duration) -> io::Result<bool> {
            let deadline = Instant::now() + timeout;
            if let Some(fd) = &self.fd {
                loop {
                    let left = deadline.saturating_duration_since(Instant::now());
                    let ms = libc::c_int::try_from(left.as_millis()).unwrap_or(libc::c_int::MAX);
                    let mut p = libc::pollfd {
                        fd: fd.as_raw_fd(),
                        events: libc::POLLIN,
                        revents: 0,
                    };
                    let r = unsafe { libc::poll(&mut p, 1, ms) };
                    if r > 0 {
                        return Ok(true);
                    }
                    if r == 0 {
                        return Ok(false);
                    }
                    let e = io::Error::last_os_error();
                    if e.kind() != io::ErrorKind::Interrupted {
                        return Err(e);
                    }
                }
            }
            loop {
                if !alive(self.pid) {
                    return Ok(true);
                }
                if Instant::now() >= deadline {
                    return Ok(false);
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }

    #[cfg(target_os = "linux")]
    fn pidfd(pid: libc::pid_t) -> io::Result<Option<OwnedFd>> {
        use std::os::fd::FromRawFd;
        let r = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) };
        if r >= 0 {
            return Ok(Some(unsafe { OwnedFd::from_raw_fd(r as libc::c_int) }));
        }
        let e = io::Error::last_os_error();
        match e.raw_os_error() {
            Some(libc::ESRCH) => Err(e),
            _ => Ok(None),
        }
    }

    #[cfg(not(target_os = "linux"))]
    fn pidfd(_pid: libc::pid_t) -> io::Result<Option<OwnedFd>> {
        Ok(None)
    }

    fn alive(pid: libc::pid_t) -> bool {
        let r = unsafe { libc::kill(pid, 0) };
        if r != 0 && io::Error::last_os_error().raw_os_error() != Some(libc::EPERM) {
            return false;
        }
        !zombie(pid)
    }

    #[cfg(target_os = "linux")]
    fn zombie(pid: libc::pid_t) -> bool {
        std::fs::read_to_string(format!("/proc/{pid}/stat")).is_ok_and(|s| {
            s.rfind(')')
                .and_then(|i| s[i + 1..].split_whitespace().next())
                .is_some_and(|st| st == "Z" || st == "X")
        })
    }

    #[cfg(not(target_os = "linux"))]
    fn zombie(pid: libc::pid_t) -> bool {
        std::process::Command::new("ps")
            .args(["-o", "stat=", "-p", &pid.to_string()])
            .stderr(std::process::Stdio::null())
            .output()
            .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).trim().starts_with('Z'))
    }

    pub fn connect(name: &str, timeout: Duration) -> io::Result<File> {
        let path = Path::new(name);
        match std::fs::symlink_metadata(path) {
            Ok(m) if m.uid() != euid() => {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    crate::t!("소켓의 주인이 이 사용자가 아닙니다: {name}", name = name),
                ));
            }
            Ok(_) => {}
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Err(e),
            Err(e) if e.raw_os_error() == Some(libc::ENOTDIR) => {
                return Err(io::Error::new(io::ErrorKind::NotFound, e));
            }
            Err(e) => return Err(e),
        }
        let deadline = Instant::now() + timeout;
        loop {
            match UnixStream::connect(path) {
                Ok(s) => {
                    return match peer_uid(&s) {
                        Ok(u) if u == euid() => Ok(File::from(OwnedFd::from(s))),
                        Ok(u) => Err(io::Error::new(
                            io::ErrorKind::PermissionDenied,
                            crate::t!(
                                "소켓에서 받는 프로세스가 이 사용자가 아닙니다(uid {u}): {name}",
                                u = u,
                                name = name
                            ),
                        )),
                        Err(e) => Err(e),
                    };
                }
                Err(e) if e.kind() == io::ErrorKind::ConnectionRefused => {
                    return Err(io::Error::new(
                        io::ErrorKind::NotFound,
                        crate::t!(
                            "소켓 파일은 있지만 받는 데몬이 없습니다: {name}",
                            name = name
                        ),
                    ));
                }
                Err(e) if e.kind() == io::ErrorKind::WouldBlock && Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                Err(e) => return Err(e),
            }
        }
    }
}

#[cfg(all(test, unix))]
mod unix_tests {
    use super::*;
    use std::io::Write;

    static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn serial() -> std::sync::MutexGuard<'static, ()> {
        SERIAL.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn sock(tag: &str) -> (crate::scratch::Scratch, String) {
        let dir = crate::scratch::Scratch::new(tag);
        std::fs::set_permissions(&dir, std::os::unix::fs::PermissionsExt::from_mode(0o700))
            .unwrap();
        let s = dir.join("dendrad.sock").to_str().unwrap().to_string();
        (dir, s)
    }

    #[test]
    fn 클라이언트가_닫으면_peer_closed가_참이다() {
        let _serial = serial();
        let (_dir, name) = sock("끊김");
        let mut l = Listener::bind(&name).unwrap();
        let n = name.clone();
        let client = std::thread::spawn(move || connect(&n, Duration::from_secs(5)).unwrap());
        let server = l.accept().unwrap();
        let mut client = client.join().unwrap();
        assert!(!peer_closed(&server).unwrap());
        client.write_all(b"x").unwrap();
        assert!(!peer_closed(&server).unwrap());
        drop(client);
        if !cfg!(target_os = "linux") {
            let mut b = [0u8; 1];
            std::io::Read::read_exact(&mut &server, &mut b).unwrap();
        }
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        while !peer_closed(&server).unwrap() {
            assert!(std::time::Instant::now() < deadline, "닫힘을 알지 못했다");
            std::thread::sleep(Duration::from_millis(10));
        }
        drop(l);
        assert!(!std::path::Path::new(&name).exists(), "소켓 파일이 남았다");
    }

    #[test]
    fn 데몬이_없으면_not_found이고_남은_소켓은_다시_쓴다() {
        let _serial = serial();
        let (dir, name) = sock("없음");
        let e = connect(&name, Duration::from_millis(100)).unwrap_err();
        assert!(is_not_running(&e), "{e:?}");
        let e = connect(
            dir.join("없는 폴더/dendrad.sock").to_str().unwrap(),
            Duration::from_millis(100),
        )
        .unwrap_err();
        assert!(is_not_running(&e), "{e:?}");

        let stale = std::os::unix::net::UnixListener::bind(&name).unwrap();
        drop(stale);
        assert!(std::path::Path::new(&name).exists());
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        loop {
            match connect(&name, Duration::from_millis(100)) {
                Err(e) if is_not_running(&e) => break,
                other => assert!(
                    std::time::Instant::now() < deadline,
                    "받는 쪽이 없는데 NotFound가 아니다: {other:?}"
                ),
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let l = Listener::bind(&name).unwrap();
        let e = Listener::bind(&name).err().unwrap();
        assert_eq!(e.kind(), io::ErrorKind::AddrInUse, "{e:?}");
        let mode = std::os::unix::fs::PermissionsExt::mode(
            &std::fs::metadata(&name).unwrap().permissions(),
        );
        assert_eq!(mode & 0o777, 0o600);
        drop(l);
    }

    #[test]
    fn 링크이거나_그룹이_쓸_수_있는_폴더에는_소켓을_두지_않는다() {
        let _serial = serial();
        use std::os::unix::fs::PermissionsExt;
        let (dir, _) = sock("폴더 확인");
        let real = dir.join("진짜 폴더");
        std::fs::create_dir(&real).unwrap();
        std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o700)).unwrap();
        let link = dir.join("링크 폴더");
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let e = Listener::bind(link.join("dendrad.sock").to_str().unwrap())
            .err()
            .unwrap();
        assert_eq!(e.kind(), io::ErrorKind::PermissionDenied, "{e:?}");
        assert!(!real.join("dendrad.sock").exists());

        std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o770)).unwrap();
        let e = Listener::bind(real.join("dendrad.sock").to_str().unwrap())
            .err()
            .unwrap();
        assert_eq!(e.kind(), io::ErrorKind::PermissionDenied, "{e:?}");

        let made = dir.join("새 폴더").join("안쪽");
        let l = Listener::bind(made.join("dendrad.sock").to_str().unwrap()).unwrap();
        let mode = std::fs::metadata(&made).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o700);
        drop(l);
    }

    #[test]
    fn 끝내기_전에_자기가_만든_소켓만_지운다() {
        let _serial = serial();
        let (dir, name) = sock("끝내기");
        let l = Listener::bind(&name).unwrap();
        let other = dir.join("남의.sock");
        let _keep = std::os::unix::net::UnixListener::bind(&other).unwrap();
        before_exit();
        assert!(!std::path::Path::new(&name).exists(), "소켓 파일이 남았다");
        assert!(other.exists());
        let again = std::os::unix::net::UnixListener::bind(&name).unwrap();
        drop(l);
        assert!(std::path::Path::new(&name).exists());
        drop(again);
    }

    #[test]
    fn 프로세스가_끝나기를_기다린다() {
        let mut child = std::process::Command::new("sleep")
            .arg("30")
            .spawn()
            .unwrap();
        let p = Process::open(child.id()).unwrap();
        assert!(!p.wait(Duration::from_millis(50)).unwrap());
        child.kill().unwrap();
        assert!(p.wait(Duration::from_secs(5)).unwrap());
        child.wait().unwrap();
        assert!(p.wait(Duration::ZERO).unwrap());
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn 웹에_연결한_프로세스를_찾는다() {
        use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, TcpListener, TcpStream};
        let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let c = TcpStream::connect(l.local_addr().unwrap()).unwrap();
        let (s, _) = l.accept().unwrap();
        let (SocketAddr::V4(client), SocketAddr::V4(server)) =
            (s.peer_addr().unwrap(), s.local_addr().unwrap())
        else {
            panic!("IPv4");
        };
        let p = tcp_peer(client, server).unwrap();
        assert_eq!(p.pid(), std::process::id());
        assert!(!p.is_low());
        let none = SocketAddrV4::new(Ipv4Addr::LOCALHOST, 1);
        assert!(tcp_peer(none, server).is_none());
        drop(c);
    }

    #[test]
    fn 클라이언트가_닫으면_peer_closed가_참이다() {
        let name = format!(
            r"\\.\pipe\dendra-시험-끊김-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let mut l = Listener::bind(&name).unwrap();
        let n = name.clone();
        let client = std::thread::spawn(move || connect(&n, Duration::from_secs(5)).unwrap());
        let server = l.accept().unwrap();
        let client = client.join().unwrap();
        assert!(!peer_closed(&server).unwrap());
        drop(client);
        assert!(peer_closed(&server).unwrap());
    }
}

#[cfg(all(test, target_os = "linux"))]
mod linux_tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn 웹에_연결한_프로세스를_리눅스에서도_찾는다() {
        use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, TcpListener, TcpStream};
        let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let c = TcpStream::connect(l.local_addr().unwrap()).unwrap();
        let (s, _) = l.accept().unwrap();
        let (SocketAddr::V4(client), SocketAddr::V4(server)) =
            (s.peer_addr().unwrap(), s.local_addr().unwrap())
        else {
            panic!("IPv4");
        };
        let (peers, sure) = tcp_holders(client, server).unwrap();
        assert!(sure && peers.iter().any(|p| p.pid() == std::process::id()));
        let none = SocketAddrV4::new(Ipv4Addr::LOCALHOST, 1);
        assert!(tcp_holders(none, server).is_none());
        drop(c);
    }
}

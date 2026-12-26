use std::fs::File;
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::process::Command;
use std::ptr;

use windows_sys::Win32::Foundation::{
    CloseHandle, HANDLE, HANDLE_FLAG_INHERIT, LocalFree, SetHandleInformation,
};
use windows_sys::Win32::Security::Authorization::ConvertStringSidToSidW;
use windows_sys::Win32::Security::{
    CreateRestrictedToken, DISABLE_MAX_PRIVILEGE, GetLengthSid, GetSidSubAuthority,
    GetSidSubAuthorityCount, GetTokenInformation, PSID, SID_AND_ATTRIBUTES, SetTokenInformation,
    TOKEN_ADJUST_DEFAULT, TOKEN_ASSIGN_PRIMARY, TOKEN_DUPLICATE, TOKEN_MANDATORY_LABEL,
    TOKEN_QUERY, TokenIntegrityLevel,
};
use windows_sys::Win32::System::JobObjects::AssignProcessToJobObject;
use windows_sys::Win32::System::Pipes::CreatePipe;
use windows_sys::Win32::System::Threading::{
    CREATE_NO_WINDOW, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessAsUserW,
    EXTENDED_STARTUPINFO_PRESENT, GetCurrentProcess, OpenProcessToken, PROCESS_INFORMATION,
    ResumeThread, STARTF_USESTDHANDLES, STARTUPINFOEXW, TerminateProcess,
};

use super::detach::{AttributeList, Spawned, command_line, env_block, wide};
use super::{ENV_JOB, Job};

pub const LOW_SID: &str = "S-1-16-4096";
pub const LOW_RID: u32 = 0x1000;
pub const MEDIUM_RID: u32 = 0x2000;
const SE_GROUP_INTEGRITY: u32 = 0x20;

pub struct LowChild {
    pub child: Spawned,
    pub stdin: File,
    pub stdout: File,
    pub stderr: File,
}

struct Handle(HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { CloseHandle(self.0) };
        }
    }
}

fn low_token() -> io::Result<Handle> {
    let mut own: HANDLE = ptr::null_mut();
    let ok = unsafe {
        OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_DUPLICATE | TOKEN_QUERY | TOKEN_ASSIGN_PRIMARY | TOKEN_ADJUST_DEFAULT,
            &mut own,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    let own = Handle(own);
    let mut new: HANDLE = ptr::null_mut();
    let ok = unsafe {
        CreateRestrictedToken(
            own.0,
            DISABLE_MAX_PRIVILEGE,
            0,
            ptr::null(),
            0,
            ptr::null(),
            0,
            ptr::null(),
            &mut new,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    let new = Handle(new);
    let text: Vec<u16> = LOW_SID.encode_utf16().chain(Some(0)).collect();
    let mut sid: PSID = ptr::null_mut();
    if unsafe { ConvertStringSidToSidW(text.as_ptr(), &mut sid) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let label = TOKEN_MANDATORY_LABEL {
        Label: SID_AND_ATTRIBUTES {
            Sid: sid,
            Attributes: SE_GROUP_INTEGRITY,
        },
    };
    let ok = unsafe {
        SetTokenInformation(
            new.0,
            TokenIntegrityLevel,
            (&label as *const TOKEN_MANDATORY_LABEL).cast(),
            (size_of::<TOKEN_MANDATORY_LABEL>() as u32) + GetLengthSid(sid),
        )
    };
    let err = io::Error::last_os_error();
    unsafe { LocalFree(sid) };
    if ok == 0 {
        return Err(err);
    }
    Ok(new)
}

pub fn token_rid(token: std::os::windows::io::BorrowedHandle<'_>) -> Option<u32> {
    use std::os::windows::io::AsRawHandle;
    let token: HANDLE = token.as_raw_handle() as HANDLE;
    let mut len = 0u32;
    unsafe { GetTokenInformation(token, TokenIntegrityLevel, ptr::null_mut(), 0, &mut len) };
    if len == 0 {
        return None;
    }
    let mut buf = vec![0u64; (len as usize).div_ceil(8)];
    if unsafe {
        GetTokenInformation(
            token,
            TokenIntegrityLevel,
            buf.as_mut_ptr().cast(),
            len,
            &mut len,
        )
    } == 0
    {
        return None;
    }
    unsafe {
        let label = &*(buf.as_ptr() as *const TOKEN_MANDATORY_LABEL);
        let sid = label.Label.Sid;
        let n = *GetSidSubAuthorityCount(sid);
        if n == 0 {
            return None;
        }
        Some(*GetSidSubAuthority(sid, u32::from(n) - 1))
    }
}

pub fn process_rid(process: std::os::windows::io::BorrowedHandle<'_>) -> Option<u32> {
    let mut token: HANDLE = ptr::null_mut();
    if unsafe { OpenProcessToken(process.as_raw_handle() as HANDLE, TOKEN_QUERY, &mut token) } == 0
    {
        return None;
    }
    let token = Handle(token);
    token_rid(unsafe { std::os::windows::io::BorrowedHandle::borrow_raw(token.0 as _) })
}

pub fn as_low<T: Send>(f: impl FnOnce() -> T + Send) -> io::Result<T> {
    use windows_sys::Win32::Security::{
        DuplicateTokenEx, SecurityImpersonation, TOKEN_IMPERSONATE, TokenImpersonation,
    };
    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, OpenThreadToken, SetThreadToken,
    };
    std::thread::scope(|s| {
        s.spawn(move || {
            let low = low_token()?;
            let mut imp: HANDLE = ptr::null_mut();
            let ok = unsafe {
                DuplicateTokenEx(
                    low.0,
                    TOKEN_IMPERSONATE | TOKEN_QUERY,
                    ptr::null(),
                    SecurityImpersonation,
                    TokenImpersonation,
                    &mut imp,
                )
            };
            if ok == 0 {
                return Err(io::Error::last_os_error());
            }
            let imp = Handle(imp);
            if unsafe { SetThreadToken(ptr::null(), imp.0) } == 0 {
                return Err(io::Error::last_os_error());
            }
            let mut cur: HANDLE = ptr::null_mut();
            if unsafe { OpenThreadToken(GetCurrentThread(), TOKEN_QUERY, 1, &mut cur) } == 0 {
                return Err(io::Error::last_os_error());
            }
            let cur = Handle(cur);
            let rid =
                token_rid(unsafe { std::os::windows::io::BorrowedHandle::borrow_raw(cur.0 as _) });
            if rid != Some(LOW_RID) {
                return Err(io::Error::other(format!(
                    "Low 가장이 걸리지 않았다(무결성 수준 {rid:?})"
                )));
            }
            Ok(f())
        })
        .join()
        .unwrap_or_else(|_| Err(io::Error::other("Low 가장 스레드가 멈췄다")))
    })
}

fn pipe() -> io::Result<(OwnedHandle, OwnedHandle)> {
    let (mut r, mut w): (HANDLE, HANDLE) = (ptr::null_mut(), ptr::null_mut());
    if unsafe { CreatePipe(&mut r, &mut w, ptr::null(), 0) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(unsafe {
        (
            OwnedHandle::from_raw_handle(r as _),
            OwnedHandle::from_raw_handle(w as _),
        )
    })
}

fn set_inherit(h: &OwnedHandle, on: bool) -> io::Result<()> {
    let ok = unsafe {
        SetHandleInformation(
            h.as_raw_handle() as HANDLE,
            HANDLE_FLAG_INHERIT,
            if on { HANDLE_FLAG_INHERIT } else { 0 },
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub fn spawn_low_in_job(cmd: &mut Command) -> io::Result<(LowChild, Job)> {
    let job = Job::new()?;
    cmd.env(ENV_JOB, format!("{}", std::process::id()));
    let token = low_token()?;
    let (in_r, in_w) = pipe()?;
    let (out_r, out_w) = pipe()?;
    let (err_r, err_w) = pipe()?;
    for h in [&in_r, &out_w, &err_w] {
        set_inherit(h, true)?;
    }
    let handles: [HANDLE; 3] = [
        in_r.as_raw_handle() as HANDLE,
        out_w.as_raw_handle() as HANDLE,
        err_w.as_raw_handle() as HANDLE,
    ];
    let program = cmd.get_program().to_os_string();
    let app: Option<Vec<u16>> = std::path::Path::new(&program)
        .is_absolute()
        .then(|| wide(&program));
    let mut line = command_line(&program, cmd.get_args());
    let env = env_block(cmd);
    let cwd = cmd.get_current_dir().map(|d| wide(d.as_os_str()));

    let mut list = AttributeList::with_handles(&handles)?;
    let mut si = STARTUPINFOEXW::default();
    si.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
    si.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    si.StartupInfo.hStdInput = handles[0];
    si.StartupInfo.hStdOutput = handles[1];
    si.StartupInfo.hStdError = handles[2];
    si.lpAttributeList = list.ptr();
    let flags = CREATE_SUSPENDED
        | CREATE_NO_WINDOW
        | CREATE_UNICODE_ENVIRONMENT
        | EXTENDED_STARTUPINFO_PRESENT;
    let mut pi = PROCESS_INFORMATION::default();
    let ok = unsafe {
        CreateProcessAsUserW(
            token.0,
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
    let made = io::Error::last_os_error();
    drop(list);
    drop((in_r, out_w, err_w));
    if ok == 0 {
        return Err(made);
    }
    let thread = Handle(pi.hThread);
    let child = Spawned::from_handle(
        unsafe { OwnedHandle::from_raw_handle(pi.hProcess as _) },
        pi.dwProcessId,
    );
    let fail = |e: io::Error| {
        unsafe { TerminateProcess(pi.hProcess, 1) };
        Err(e)
    };
    if unsafe { AssignProcessToJobObject(job.0, pi.hProcess) } == 0 {
        return fail(io::Error::last_os_error());
    }
    if unsafe { ResumeThread(thread.0) } == u32::MAX {
        return fail(io::Error::last_os_error());
    }
    Ok((
        LowChild {
            child,
            stdin: File::from(in_w),
            stdout: File::from(out_r),
            stderr: File::from(err_r),
        },
        job,
    ))
}

pub struct NoPrivileges;

impl NoPrivileges {
    pub fn on() -> NoPrivileges {
        use std::ptr;
        use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
        use windows_sys::Win32::Security::{
            CreateRestrictedToken, DISABLE_MAX_PRIVILEGE, DuplicateTokenEx, SecurityImpersonation,
            TOKEN_DUPLICATE, TOKEN_IMPERSONATE, TOKEN_QUERY, TokenImpersonation,
        };
        use windows_sys::Win32::System::Threading::{
            GetCurrentProcess, OpenProcessToken, SetThreadToken,
        };
        let (mut own, mut cut, mut imp): (HANDLE, HANDLE, HANDLE) =
            (ptr::null_mut(), ptr::null_mut(), ptr::null_mut());
        unsafe {
            let access = TOKEN_DUPLICATE | TOKEN_QUERY;
            assert_ne!(OpenProcessToken(GetCurrentProcess(), access, &mut own), 0);
            let ok = CreateRestrictedToken(
                own,
                DISABLE_MAX_PRIVILEGE,
                0,
                ptr::null(),
                0,
                ptr::null(),
                0,
                ptr::null(),
                &mut cut,
            );
            assert_ne!(ok, 0);
            let ok = DuplicateTokenEx(
                cut,
                TOKEN_IMPERSONATE | TOKEN_QUERY,
                ptr::null(),
                SecurityImpersonation,
                TokenImpersonation,
                &mut imp,
            );
            assert_ne!(ok, 0);
            assert_ne!(SetThreadToken(ptr::null(), imp), 0);
            for h in [own, cut, imp] {
                CloseHandle(h);
            }
        }
        NoPrivileges
    }
}

impl Drop for NoPrivileges {
    fn drop(&mut self) {
        unsafe {
            windows_sys::Win32::System::Threading::SetThreadToken(
                std::ptr::null(),
                std::ptr::null_mut(),
            )
        };
    }
}

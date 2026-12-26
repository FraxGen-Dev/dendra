use std::fs::OpenOptions;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

pub const LOG_MAX: u64 = 1024 * 1024;

pub fn old_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".old");
    path.with_file_name(name)
}

pub fn rotate_stderr(path: &Path, max: u64) -> io::Result<bool> {
    let Ok(meta) = std::fs::metadata(path) else {
        return Ok(false);
    };
    if meta.len() <= max || !stderr_is(path) {
        return Ok(false);
    }
    let mut err = io::stderr().lock();
    let old = old_path(path);
    std::fs::rename(path, &old)?;
    let new = OpenOptions::new().create(true).append(true).open(path)?;
    os::set_stderr(new)?;
    let _ = writeln!(
        err,
        "--- 기록이 {max}바이트를 넘어 앞의 기록을 {}로 돌렸다(pid {})",
        old.display(),
        std::process::id()
    );
    Ok(true)
}

pub fn stderr_is(path: &Path) -> bool {
    match (
        os::stderr_id(),
        std::fs::File::open(path).and_then(|f| os::id_of(&f)),
    ) {
        (Some(a), Ok(b)) => a == b,
        _ => false,
    }
}

#[cfg(windows)]
mod os {
    use std::fs::File;
    use std::io;
    use std::os::windows::io::{AsRawHandle, IntoRawHandle};

    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
    };
    use windows_sys::Win32::System::Console::{GetStdHandle, STD_ERROR_HANDLE, SetStdHandle};

    pub type Id = (u32, u64);

    fn id(h: HANDLE) -> io::Result<Id> {
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        if unsafe { GetFileInformationByHandle(h, &mut info) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok((
            info.dwVolumeSerialNumber,
            (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow),
        ))
    }

    pub fn id_of(f: &File) -> io::Result<Id> {
        id(f.as_raw_handle() as HANDLE)
    }

    pub fn stderr_id() -> Option<Id> {
        let h = unsafe { GetStdHandle(STD_ERROR_HANDLE) };
        if h.is_null() || h == INVALID_HANDLE_VALUE {
            return None;
        }
        id(h).ok()
    }

    pub fn set_stderr(f: File) -> io::Result<()> {
        let old = unsafe { GetStdHandle(STD_ERROR_HANDLE) };
        let new = f.into_raw_handle() as HANDLE;
        if unsafe { SetStdHandle(STD_ERROR_HANDLE, new) } == 0 {
            let e = io::Error::last_os_error();
            unsafe { CloseHandle(new) };
            return Err(e);
        }
        if !old.is_null() && old != INVALID_HANDLE_VALUE {
            unsafe { CloseHandle(old) };
        }
        Ok(())
    }
}

#[cfg(unix)]
mod os {
    use std::fs::File;
    use std::io;
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::MetadataExt;

    pub type Id = (u64, u64);

    pub fn id_of(f: &File) -> io::Result<Id> {
        let m = f.metadata()?;
        Ok((m.dev(), m.ino()))
    }

    pub fn stderr_id() -> Option<Id> {
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        if unsafe { libc::fstat(2, &mut st) } != 0 {
            return None;
        }
        if st.st_mode & libc::S_IFMT != libc::S_IFREG {
            return None;
        }
        Some((st.st_dev as u64, st.st_ino as u64))
    }

    pub fn set_stderr(f: File) -> io::Result<()> {
        if unsafe { libc::dup2(f.as_raw_fd(), 2) } == -1 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 표준_오류가_그_파일이_아니면_돌리지_않는다() {
        let tmp = crate::scratch::Scratch::new("기록 돌리기");
        let dir = tmp.to_path_buf();
        let path = dir.join(crate::paths::native(r"데이터 폴더\daemon.log"));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, vec![b'x'; 4096]).unwrap();
        assert!(!stderr_is(&path));
        assert!(!rotate_stderr(&path, 10).unwrap());
        assert!(path.exists());
        assert!(!old_path(&path).exists());
        assert_eq!(
            old_path(&path).file_name().unwrap().to_str(),
            Some("daemon.log.old")
        );
        assert!(!rotate_stderr(&dir.join("없는.log"), 10).unwrap());
    }
}

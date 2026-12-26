#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    win::main()
}

#[cfg(not(windows))]
fn main() -> std::process::ExitCode {
    if let Ok(d) = dendra_core::paths::data_dir(None) {
        dendra_core::lang::init(&d);
    }
    eprintln!(
        "{}",
        dendra_core::t!("dendra.exe 실행기는 Windows용입니다. Linux와 macOS에서는 dndr를 씁니다.")
    );
    std::process::ExitCode::from(2)
}

#[cfg(windows)]
mod win {
    use std::fs::File;
    use std::io::{Read as _, Seek as _, SeekFrom};
    use std::os::windows::ffi::OsStrExt as _;
    use std::os::windows::fs::OpenOptionsExt as _;
    use std::path::PathBuf;
    use std::process::{Command, ExitCode};

    use dendra_core::t;

    use windows_sys::Win32::UI::WindowsAndMessaging::{
        AllowSetForegroundWindow, MB_ICONERROR, MB_OK, MB_SETFOREGROUND, MessageBoxW,
    };

    const SHOWN_MAX: usize = 1500;

    pub fn main() -> ExitCode {
        match run() {
            Ok(code) => ExitCode::from(code),
            Err(msg) => {
                show(&msg);
                ExitCode::from(1)
            }
        }
    }

    pub(crate) fn dndr_args(args: &[String]) -> Option<Vec<&'static str>> {
        match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
            [] => Some(vec![]),
            ["uninstall"] => Some(vec!["setup", "uninstall"]),
            ["uninstall", "--quiet"] => Some(vec!["setup", "uninstall", "--quiet"]),
            _ => None,
        }
    }

    fn run() -> Result<u8, String> {
        if let Ok(d) = dendra_core::paths::data_dir(None) {
            dendra_core::lang::init(&d);
        }
        let args: Vec<String> = std::env::args_os()
            .skip(1)
            .map(|a| a.to_string_lossy().into_owned())
            .collect();
        let Some(dndr_args) = dndr_args(&args) else {
            return Err(t!(
                "알 수 없는 인자입니다: {args}\n\n바로가기로 여십시오. 제거는 설정의 \"앱\"에서 합니다.",
                args = args.join(" ")
            ));
        };
        let me = std::env::current_exe()
            .map_err(|e| t!("이 프로그램의 위치를 알 수 없습니다: {e}", e = e))?;
        let exe = me
            .parent()
            .map(|d| d.join("dndr.exe"))
            .unwrap_or_else(|| PathBuf::from("dndr.exe"));
        if !exe.is_file() {
            return Err(t!(
                "같은 폴더에 dndr.exe가 없습니다.\n{path}\n\nDendra를 다시 설치하십시오.",
                path = exe.display()
            ));
        }
        let mut cmd = Command::new(&exe);
        cmd.args(&dndr_args);
        if let Some(home) = std::env::var_os("USERPROFILE").filter(|h| !h.is_empty()) {
            cmd.current_dir(home);
        }
        let mut err_file = stderr_file()?;
        let started =
            dendra_core::proc::spawn_detached(&mut cmd, Some(&err_file)).map_err(|e| {
                t!(
                    "dndr.exe를 띄우지 못했습니다: {e}\n{path}",
                    e = e,
                    path = exe.display()
                )
            })?;
        let mut child = started.child;
        unsafe { AllowSetForegroundWindow(child.id()) };
        let status = child
            .wait()
            .map_err(|e| t!("dndr.exe를 기다리지 못했습니다: {e}", e = e))?;
        if status.success() {
            return Ok(0);
        }
        let err = read_tail(&mut err_file);
        let code = status.code().unwrap_or(1);
        Err(message(!dndr_args.is_empty(), &err, code))
    }

    fn stderr_file() -> Result<File, String> {
        const FILE_SHARE_ALL: u32 = 0x1 | 0x2 | 0x4; // READ | WRITE | DELETE
        const FILE_ATTRIBUTE_TEMPORARY: u32 = 0x100;
        const FILE_FLAG_DELETE_ON_CLOSE: u32 = 0x0400_0000;
        let n = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default();
        let path = std::env::temp_dir().join(format!("dendra-{}-{n}.err", std::process::id()));
        std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .share_mode(FILE_SHARE_ALL)
            .attributes(FILE_ATTRIBUTE_TEMPORARY)
            .custom_flags(FILE_FLAG_DELETE_ON_CLOSE)
            .open(&path)
            .map_err(|e| {
                t!(
                    "임시 파일을 만들지 못했습니다: {path}: {e}",
                    path = path.display(),
                    e = e
                )
            })
    }

    fn read_tail(f: &mut File) -> String {
        const MAX: u64 = 64 * 1024;
        let len = f.metadata().map(|m| m.len()).unwrap_or(0);
        if f.seek(SeekFrom::Start(len.saturating_sub(MAX))).is_err() {
            return String::new();
        }
        let mut buf = Vec::new();
        let _ = f.take(MAX).read_to_end(&mut buf);
        String::from_utf8_lossy(&buf).into_owned()
    }

    pub(crate) fn message(uninstall: bool, stderr: &str, code: i32) -> String {
        let text = stderr.trim();
        let text = if text.chars().count() > SHOWN_MAX {
            let skip = text.chars().count() - SHOWN_MAX;
            format!("…{}", text.chars().skip(skip).collect::<String>())
        } else {
            text.to_string()
        };
        match (uninstall, text.is_empty()) {
            (false, true) => t!("Dendra를 열지 못했습니다(끝 코드 {code}).", code = code),
            (true, true) => t!("Dendra를 제거하지 못했습니다(끝 코드 {code}).", code = code),
            (false, false) => t!("Dendra를 열지 못했습니다.\n\n{text}", text = text),
            (true, false) => t!("Dendra를 제거하지 못했습니다.\n\n{text}", text = text),
        }
    }

    fn wide(s: &str) -> Vec<u16> {
        std::ffi::OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    fn show(msg: &str) {
        let text = wide(msg);
        let title = wide("Dendra");
        unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                text.as_ptr(),
                title.as_ptr(),
                MB_OK | MB_ICONERROR | MB_SETFOREGROUND,
            )
        };
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn s(v: &[&str]) -> Vec<String> {
            v.iter().map(|x| x.to_string()).collect()
        }

        #[test]
        fn 받는_인자는_셋뿐이다() {
            assert_eq!(dndr_args(&[]), Some(vec![]));
            assert_eq!(
                dndr_args(&s(&["uninstall"])),
                Some(vec!["setup", "uninstall"])
            );
            assert_eq!(
                dndr_args(&s(&["uninstall", "--quiet"])),
                Some(vec!["setup", "uninstall", "--quiet"])
            );
            for bad in [
                &["--data-dir", "x"][..],
                &["uninstall", "--remove-data"],
                &["setup", "install"],
                &["daemon", "run"],
                &["uninstall", "--quiet", "x"],
            ] {
                assert_eq!(dndr_args(&s(bad)), None, "{bad:?}");
            }
        }

        #[test]
        fn 실패_글은_표준_오류의_끝을_보인다() {
            assert_eq!(
                message(false, "", 3),
                "Dendra를 열지 못했습니다(끝 코드 3)."
            );
            assert_eq!(
                message(false, "dndr: 데몬을 띄우지 못했습니다\n", 3),
                "Dendra를 열지 못했습니다.\n\ndndr: 데몬을 띄우지 못했습니다"
            );
            assert_eq!(
                message(true, "dndr: 막힘", 1),
                "Dendra를 제거하지 못했습니다.\n\ndndr: 막힘"
            );
            let long = "가".repeat(SHOWN_MAX + 10) + "끝";
            let m = message(false, &long, 1);
            assert!(m.ends_with('끝'), "{m}");
            assert!(m.contains('…'));
            assert!(m.chars().count() < SHOWN_MAX + 40);
        }
    }
}

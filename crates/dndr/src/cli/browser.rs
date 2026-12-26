use dendra_core::t;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::process::Command;

use dendra_core::proc;

use super::Fail;

pub trait Browser {
    fn open(&self, url: &str) -> Result<Opened, Fail>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Opened {
    Edge(PathBuf),
    Default,
    Printed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice {
    Edge,
    Default,
    None,
}

pub const ENV: &str = "DENDRA_BROWSER";

impl Choice {
    pub fn parse(v: Option<&OsStr>) -> Result<Choice, Fail> {
        match v.map(|v| v.to_str()) {
            None | Some(Some("" | "default")) => Ok(Choice::Default),
            Some(Some("edge")) => Ok(Choice::Edge),
            Some(Some("none")) => Ok(Choice::None),
            Some(other) => Err(Fail::usage(t!(
                "{env}는 default, edge, none 중 하나여야 합니다: {value}",
                env = ENV,
                value = other.unwrap_or(t!("(UTF-8이 아님)"))
            ))),
        }
    }
}

pub struct System {
    pub choice: Choice,
    pub profile: PathBuf,
}

pub const PROFILE_DIR: &str = "edge-profile";

impl System {
    pub fn new(choice: Choice, data_dir: &Path) -> System {
        System {
            choice,
            profile: data_dir.join(PROFILE_DIR),
        }
    }
}

impl Browser for System {
    fn open(&self, url: &str) -> Result<Opened, Fail> {
        check_url(url)?;
        match self.choice {
            Choice::None => Ok(Opened::Printed),
            Choice::Default => shell_open(url).map(|()| Opened::Default),
            Choice::Edge => match find_edge() {
                Some(exe) => {
                    launch_edge(&exe, &self.profile, url)?;
                    Ok(Opened::Edge(exe))
                }
                None => shell_open(url).map(|()| Opened::Default),
            },
        }
    }
}

fn check_url(url: &str) -> Result<(), Fail> {
    let ok = url
        .strip_prefix("http://127.0.0.1:")
        .is_some_and(|rest| rest.bytes().all(|b| b.is_ascii_graphic()) && !rest.contains('"'));
    if ok {
        Ok(())
    } else {
        Err(Fail::Other(t!(
            "데몬이 준 화면 주소가 127.0.0.1이 아닙니다: {url}",
            url = url
        )))
    }
}

pub fn edge_args(profile: &Path, url: &str) -> Vec<OsString> {
    let mut dir = OsString::from("--user-data-dir=");
    dir.push(profile.as_os_str());
    vec![
        dir,
        "--no-first-run".into(),
        "--no-default-browser-check".into(),
        format!("--app={url}").into(),
    ]
}

fn launch_edge(exe: &Path, profile: &Path, url: &str) -> Result<(), Fail> {
    std::fs::create_dir_all(profile).map_err(|e| {
        Fail::Other(t!(
            "Edge 프로필 폴더를 만들 수 없습니다: {path}: {e}",
            path = profile.display(),
            e = e
        ))
    })?;
    let mut cmd = Command::new(exe);
    cmd.args(edge_args(profile, url));
    proc::spawn_detached(&mut cmd, None)
        .map(|_| ())
        .map_err(|e| {
            Fail::Other(t!(
                "Edge를 띄울 수 없습니다: {exe}: {e}",
                exe = exe.display(),
                e = e
            ))
        })
}

pub fn find_edge() -> Option<PathBuf> {
    let candidates = os::app_paths("msedge.exe").into_iter().chain(
        ["ProgramFiles(x86)", "ProgramFiles"]
            .into_iter()
            .filter_map(std::env::var_os)
            .map(|p| {
                PathBuf::from(p)
                    .join("Microsoft")
                    .join("Edge")
                    .join("Application")
                    .join("msedge.exe")
            }),
    );
    candidates.into_iter().find(|p| p.is_file())
}

fn shell_open(url: &str) -> Result<(), Fail> {
    os::shell_open(url).map_err(|e| Fail::Other(t!("기본 브라우저로 열 수 없습니다: {e}", e = e)))
}

#[cfg(windows)]
mod os {
    use std::ffi::OsString;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use std::path::PathBuf;

    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ,
        RegGetValueW,
    };
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    fn wide(s: &str) -> Vec<u16> {
        std::ffi::OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    pub fn app_paths(exe: &str) -> Vec<PathBuf> {
        let sub = wide(&format!(
            r"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\{exe}"
        ));
        [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE]
            .into_iter()
            .filter_map(|root| default_value(root, &sub))
            .collect()
    }

    fn default_value(root: HKEY, sub: &[u16]) -> Option<PathBuf> {
        let flags = RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ;
        let mut size: u32 = 0;
        let r = unsafe {
            RegGetValueW(
                root,
                sub.as_ptr(),
                std::ptr::null(),
                flags,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut size,
            )
        };
        if r != 0 || size == 0 {
            return None;
        }
        let mut buf = vec![0u16; (size as usize).div_ceil(2)];
        let r = unsafe {
            RegGetValueW(
                root,
                sub.as_ptr(),
                std::ptr::null(),
                flags,
                std::ptr::null_mut(),
                buf.as_mut_ptr().cast(),
                &mut size,
            )
        };
        if r != 0 {
            return None;
        }
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        let s = OsString::from_wide(&buf[..end]);
        let s = s.to_string_lossy();
        let s = s.trim().trim_matches('"');
        (!s.is_empty()).then(|| PathBuf::from(s))
    }

    pub fn shell_open(url: &str) -> std::io::Result<()> {
        let op = wide("open");
        let file = wide(url);
        let h = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                op.as_ptr(),
                file.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                SW_SHOWNORMAL,
            )
        };
        if h as usize > 32 {
            Ok(())
        } else {
            Err(std::io::Error::other(dendra_core::t!(
                "ShellExecuteW가 {code}을 돌려주었습니다",
                code = h as usize
            )))
        }
    }
}

#[cfg(not(windows))]
mod os {
    use std::path::PathBuf;
    use std::process::Command;

    pub fn app_paths(_exe: &str) -> Vec<PathBuf> {
        Vec::new()
    }

    pub const OPENER: &str = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };

    pub fn shell_open(url: &str) -> std::io::Result<()> {
        let mut cmd = Command::new(OPENER);
        cmd.arg(url);
        dendra_core::proc::spawn_detached(&mut cmd, None)
            .map(|_| ())
            .map_err(|e| std::io::Error::new(e.kind(), format!("{OPENER}: {e}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 고르기는_default_edge_none이다() {
        assert_eq!(Choice::parse(None).unwrap(), Choice::Default);
        assert_eq!(
            Choice::parse(Some(OsStr::new(""))).unwrap(),
            Choice::Default
        );
        assert_eq!(
            Choice::parse(Some(OsStr::new("edge"))).unwrap(),
            Choice::Edge
        );
        assert_eq!(
            Choice::parse(Some(OsStr::new("default"))).unwrap(),
            Choice::Default
        );
        assert_eq!(
            Choice::parse(Some(OsStr::new("none"))).unwrap(),
            Choice::None
        );
        let e = Choice::parse(Some(OsStr::new("크롬"))).unwrap_err();
        assert_eq!(e.code(), 2);
        assert!(e.message().contains("DENDRA_BROWSER"), "{e:?}");
    }

    #[cfg(windows)]
    #[test]
    fn edge_인자는_전용_프로필과_app_창이다() {
        let profile = Path::new(r"C:\시험 폴더\데이터 폴더\edge-profile");
        let a = edge_args(profile, "http://127.0.0.1:5000/?t=ab");
        assert_eq!(
            a,
            [
                OsString::from(r"--user-data-dir=C:\시험 폴더\데이터 폴더\edge-profile"),
                "--no-first-run".into(),
                "--no-default-browser-check".into(),
                "--app=http://127.0.0.1:5000/?t=ab".into(),
            ]
        );
        assert_eq!(
            System::new(Choice::Edge, Path::new(r"C:\시험 폴더\데이터 폴더")).profile,
            profile
        );
    }

    #[test]
    fn 데몬이_준_127_0_0_1_주소만_연다() {
        let s = System::new(Choice::None, Path::new(r"C:\없는 폴더"));
        assert_eq!(
            s.open("http://127.0.0.1:5000/?t=ab").unwrap(),
            Opened::Printed
        );
        for bad in [
            "http://evil.example/",
            "file:///C:/Windows/System32/calc.exe",
            r"C:\Windows\System32\calc.exe",
            "http://127.0.0.1:5000/ \"--x",
            "http://127.0.0.1.evil.example/",
        ] {
            assert!(s.open(bad).is_err(), "{bad}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn 이_pc의_edge를_찾는다() {
        if let Some(p) = find_edge() {
            assert!(p.is_file(), "{}", p.display());
            assert!(
                p.file_name().unwrap().eq_ignore_ascii_case("msedge.exe"),
                "{}",
                p.display()
            );
        }
    }
}

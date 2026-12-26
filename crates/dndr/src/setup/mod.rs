//!   `THIRD-PARTY-NOTICES.md`.

pub mod data;
#[cfg(windows)]
pub mod win;

#[cfg(all(test, windows))]
mod tests;

use dendra_core::t;
use std::path::{Path, PathBuf};

pub const FILES: [&str; 4] = [
    "dndr.exe",
    "dendra.exe",
    "LICENSE",
    "THIRD-PARTY-NOTICES.md",
];
#[cfg(windows)]
const REQUIRED: usize = 2;

pub const LINK: &str = "Dendra.lnk";

pub const ENV_TEST_ROOT: &str = "DENDRA_TEST_SETUP_ROOT";
pub const ENV_TEST_REG: &str = "DENDRA_TEST_SETUP_REG";
pub const TEST_REG_PREFIX: &str = "Software\\Dendra-test-";

pub const UNINSTALL_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Dendra";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    pub dir: PathBuf,
    pub start_menu: PathBuf,
    pub desktop: PathBuf,
    pub reg_key: String,
}

impl Layout {
    pub fn under(root: &Path, reg_parent: &str) -> Layout {
        Layout {
            dir: root.join("Programs").join("Dendra"),
            start_menu: root.join("Start Menu").join("Programs"),
            desktop: root.join("Desktop"),
            reg_key: format!("{reg_parent}\\Uninstall\\Dendra"),
        }
    }

    pub fn links(&self) -> [PathBuf; 2] {
        [self.start_menu.join(LINK), self.desktop.join(LINK)]
    }

    pub fn launcher(&self) -> PathBuf {
        self.dir.join(FILES[1])
    }
}

pub fn shown(p: &Path) -> String {
    let s = p.display().to_string();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{rest}")
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        rest.to_string()
    } else {
        s
    }
}

#[derive(Debug)]
pub struct Installed {
    pub dir: PathBuf,
    pub links: Vec<PathBuf>,
}

pub trait Ask {
    fn proceed(&self) -> bool;
    fn remove_data(&self, q: &DataQuestion) -> bool;
    fn done(&self, report: &Report);
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataQuestion {
    pub dir: PathBuf,
    pub knowledge: Option<PathBuf>,
    pub not_default: Option<PathBuf>,
}

pub struct Hooks<'a> {
    pub stop_daemon: &'a dyn Fn() -> Result<(), String>,
    pub others_running: &'a dyn Fn(&Path) -> Vec<(u32, String)>,
    pub default_data_dir: Option<PathBuf>,
}

const LIST_MAX: usize = 8;

#[derive(Debug, Default)]
pub struct Report {
    pub data_dir: PathBuf,
    pub data_found: bool,
    pub data_removed: bool,
    pub removed: data::Removed,
    pub knowledge: Option<PathBuf>,
    pub deferred: bool,
}

impl Report {
    pub fn text(&self) -> String {
        let mut s = String::from(t!("Dendra를 제거했습니다."));
        if self.deferred {
            s.push_str(t!(" 프로그램 파일은 이 창을 닫으면 곧 지워집니다."));
        }
        if self.data_found {
            if self.data_removed {
                s.push_str(&t!(
                    "\n\n데이터 폴더에서 Dendra가 만든 것을 지웠습니다: {dir}",
                    dir = shown(&self.data_dir)
                ));
                let lines = self
                    .removed
                    .kept
                    .iter()
                    .map(|(p, why)| t!("- 남김: {path} ({why})", path = shown(p), why = why))
                    .chain(self.removed.failed.iter().map(|(p, why)| {
                        t!("- 지우지 못함: {path} ({why})", path = shown(p), why = why)
                    }))
                    .collect::<Vec<_>>();
                for l in lines.iter().take(LIST_MAX) {
                    s.push('\n');
                    s.push_str(l);
                }
                if lines.len() > LIST_MAX {
                    s.push_str(&t!("\n- 그 밖에 {n}개", n = lines.len() - LIST_MAX));
                }
            } else {
                s.push_str(&t!(
                    "\n\n데이터 폴더는 남겼습니다: {dir}",
                    dir = shown(&self.data_dir)
                ));
            }
        }
        if let Some(k) = &self.knowledge {
            s.push_str(&t!(
                "\n\n지식 저장소는 그대로 있습니다: {path}",
                path = shown(k)
            ));
        }
        s
    }
}

#[cfg(windows)]
pub fn install(
    src: &Path,
    layout: &Layout,
    stop_daemon: &dyn Fn() -> Result<(), String>,
) -> Result<Installed, String> {
    for name in &FILES[..REQUIRED] {
        if !src.join(name).is_file() {
            return Err(t!(
                "{name}가 같은 폴더에 없습니다: {dir}. 받은 묶음을 모두 푼 뒤 다시 하십시오.",
                name = name,
                dir = shown(src)
            ));
        }
    }
    std::fs::create_dir_all(&layout.dir).map_err(|e| {
        t!(
            "설치 폴더를 만들 수 없습니다: {dir}: {e}",
            dir = shown(&layout.dir),
            e = e
        )
    })?;
    let same = match (
        std::fs::canonicalize(src),
        std::fs::canonicalize(&layout.dir),
    ) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    };
    if !same {
        if layout.dir.join(FILES[0]).exists() {
            stop_daemon()?;
        }
        for name in FILES {
            let from = src.join(name);
            if !from.is_file() {
                continue;
            }
            copy_in(&from, &layout.dir.join(name))?;
        }
    }
    let target = layout.launcher();
    let mut links = Vec::new();
    for link in layout.links() {
        if let Some(parent) = link.parent() {
            std::fs::create_dir_all(parent).map_err(|e| {
                t!(
                    "폴더를 만들 수 없습니다: {dir}: {e}",
                    dir = shown(parent),
                    e = e
                )
            })?;
        }
        win::make_link(&link, &target, t!("Dendra: 질문 하나가 가지를 뻗는다"))?;
        links.push(link);
    }
    win::register(&layout.reg_key, &entry(layout))?;
    Ok(Installed {
        dir: layout.dir.clone(),
        links,
    })
}

#[cfg(windows)]
fn copy_in(from: &Path, to: &Path) -> Result<(), String> {
    let mut tmp = to.as_os_str().to_owned();
    tmp.push(".new");
    let tmp = PathBuf::from(tmp);
    std::fs::copy(from, &tmp).map_err(|e| {
        t!(
            "복사하지 못했습니다: {from} → {to}: {e}",
            from = shown(from),
            to = shown(&tmp),
            e = e
        )
    })?;
    std::fs::rename(&tmp, to).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        t!(
            "{path}를 바꾸지 못했습니다: {e}. Dendra가 아직 돌고 있으면 작업 관리자에서 dndr.exe를 끝낸 뒤 다시 하십시오.",
            path = shown(to),
            e = e
        )
    })
}

#[cfg(windows)]
pub fn entry(layout: &Layout) -> Vec<(&'static str, win::Value)> {
    use win::Value::{Dword, Str};
    let dir = shown(&layout.dir);
    let launcher = shown(&layout.launcher());
    let size_kb: u64 = FILES
        .iter()
        .filter_map(|n| std::fs::metadata(layout.dir.join(n)).ok())
        .map(|m| m.len().div_ceil(1024))
        .sum();
    vec![
        ("DisplayName", Str("Dendra".into())),
        ("DisplayVersion", Str(dendra_daemon::VERSION.into())),
        ("Publisher", Str("Dendra".into())),
        ("DisplayIcon", Str(format!("{launcher},0"))),
        ("InstallLocation", Str(dir)),
        ("UninstallString", Str(format!("\"{launcher}\" uninstall"))),
        (
            "QuietUninstallString",
            Str(format!("\"{launcher}\" uninstall --quiet")),
        ),
        ("NoModify", Dword(1)),
        ("NoRepair", Dword(1)),
        (
            "EstimatedSize",
            Dword(u32::try_from(size_kb).unwrap_or(u32::MAX)),
        ),
    ]
}

#[cfg(windows)]
pub fn uninstall(
    layout: &Layout,
    data_dir: &Path,
    ask: &dyn Ask,
    hooks: &Hooks,
) -> Result<Option<Report>, String> {
    if !ask.proceed() {
        return Ok(None);
    }
    (hooks.stop_daemon)()?;
    let others = (hooks.others_running)(&layout.dir);
    if !others.is_empty() {
        return Err(busy_text(&others));
    }
    let mut report = Report {
        data_dir: data_dir.to_path_buf(),
        data_found: data::is_data_dir(data_dir),
        ..Report::default()
    };
    report.knowledge = knowledge_repo(data_dir);
    if report.data_found {
        let not_default = hooks.default_data_dir.as_ref().filter(|d| {
            match (std::fs::canonicalize(d), std::fs::canonicalize(data_dir)) {
                (Ok(a), Ok(b)) => a != b,
                _ => true,
            }
        });
        report.data_removed = ask.remove_data(&DataQuestion {
            dir: data_dir.to_path_buf(),
            knowledge: report.knowledge.clone(),
            not_default: not_default.cloned(),
        });
    }
    for link in layout.links() {
        match std::fs::remove_file(&link) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                return Err(t!(
                    "바로가기를 지우지 못했습니다: {path}: {e}",
                    path = shown(&link),
                    e = e
                ));
            }
        }
    }
    if report.data_removed {
        let protect: Vec<PathBuf> = report.knowledge.iter().cloned().collect();
        report.removed = data::remove_data(data_dir, &protect)?;
    }
    report.deferred = remove_files(&layout.dir)?;
    if !report.deferred {
        win::unregister(&layout.reg_key)?;
    }
    ask.done(&report);
    if report.deferred {
        win::delete_later(&layout.dir, &layout.reg_key)?;
    }
    Ok(Some(report))
}

pub fn busy_text(others: &[(u32, String)]) -> String {
    let list = others
        .iter()
        .map(|(pid, exe)| format!("{exe}(pid {pid})"))
        .collect::<Vec<_>>()
        .join(", ");
    t!(
        "Dendra가 아직 열려 있어 제거하지 않았습니다: {list}\n\n\
         Dendra 화면과 명령 창의 dndr을 모두 닫은 뒤 다시 제거하십시오. 아무것도 지우지 않았습니다.",
        list = list
    )
}

#[cfg(windows)]
fn remove_files(dir: &Path) -> Result<bool, String> {
    if !dir.exists() {
        return Ok(false);
    }
    let mut busy = false;
    for name in FILES {
        let p = dir.join(name);
        match std::fs::remove_file(&p) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e)
                if e.kind() == std::io::ErrorKind::PermissionDenied
                    || e.raw_os_error() == Some(32) =>
            {
                busy = true;
            }
            Err(e) => {
                return Err(t!(
                    "지우지 못했습니다: {path}: {e}",
                    path = shown(&p),
                    e = e
                ));
            }
        }
    }
    if busy {
        return Ok(true);
    }
    let _ = std::fs::remove_dir(dir);
    Ok(false)
}

#[cfg(windows)]
fn knowledge_repo(data_dir: &Path) -> Option<PathBuf> {
    let db = dendra_core::paths::db_path(data_dir);
    if !db.is_file() {
        return None;
    }
    let store = dendra_core::store::Store::open(&db).ok()?;
    store
        .setting(dendra_core::store::SETTING_KNOWLEDGE_REPO)
        .ok()
        .flatten()
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
}

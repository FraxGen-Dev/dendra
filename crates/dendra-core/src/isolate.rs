use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::paths::final_path;

pub const LOW_TMP: &str = "low-tmp";

pub const WORKTREES: &str = "worktrees";

pub const BRANCH_DIR: &str = "dendra";

pub const CARD_GIT: &str = "card-git";

pub fn card_repo(wt: &Path) -> Option<PathBuf> {
    let card = wt.file_name()?;
    let svc_dir = wt.parent()?;
    let svc = svc_dir.file_name()?;
    let trees = svc_dir.parent()?;
    let named = trees
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|n| n.eq_ignore_ascii_case(WORKTREES));
    if !named {
        return None;
    }
    Some(
        trees
            .parent()?
            .join(CARD_GIT)
            .join(svc)
            .join(short_name(card))
            .join(CARD_REPO_DIR),
    )
}

pub const CARD_REPO_DIR: &str = ".git";

fn short_name(card: &std::ffi::OsStr) -> String {
    let name = card.to_string_lossy().to_lowercase();
    let mut h: u32 = 0x811c_9dc5;
    for b in name.bytes() {
        h ^= u32::from(b);
        h = h.wrapping_mul(0x0100_0193);
    }
    let num: String = name.chars().take_while(char::is_ascii_digit).collect();
    if num.is_empty() {
        format!("{h:08x}")
    } else {
        format!("{num}-{h:08x}")
    }
}

pub fn own_repo(wt: &Path) -> Option<PathBuf> {
    let m = card_repo(wt)?;
    if m.join("config").is_file() {
        return Some(m);
    }
    m.parent()
        .map(Path::to_path_buf)
        .filter(|old| old.join("config").is_file())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Low,
    Medium,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LowPlan {
    pub cwd: PathBuf,
    pub tmp: PathBuf,
    pub projects: PathBuf,
    pub git: Option<GitDirs>,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitDirs {
    pub admin: PathBuf,
    pub common: PathBuf,
    pub service: PathBuf,
}

impl GitDirs {
    pub fn own(&self) -> bool {
        self.common != self.service
    }
}

pub const CARD_LOW_DIRS: [&str; 3] = ["objects", "refs", "logs"];

pub const CARD_REFS_DIR: &str = "low-refs";

pub const CARD_LOW_DIRS_REFS: [&str; 2] = ["objects", CARD_REFS_DIR];

pub fn ref_store(m: &Path) -> bool {
    repo_format(m).ref_store
}

pub fn card_low_dirs(m: &Path) -> &'static [&'static str] {
    if ref_store(m) {
        &CARD_LOW_DIRS_REFS
    } else {
        &CARD_LOW_DIRS
    }
}

impl LowPlan {
    pub fn dirs(&self) -> Vec<PathBuf> {
        let mut v = vec![self.cwd.clone(), self.tmp.clone(), self.projects.clone()];
        if let Some(g) = &self.git {
            v.push(g.admin.clone());
            v.extend(card_low_dirs(&g.common).iter().map(|d| g.common.join(d)));
        }
        v
    }

    pub fn env(&self) -> Vec<(String, OsString)> {
        let t = self.tmp.clone().into_os_string();
        vec![
            ("TEMP".into(), t.clone()),
            ("TMP".into(), t.clone()),
            ("CLAUDE_CODE_TMPDIR".into(), t),
            (POWERSHELL_TOOL_ENV.into(), "1".into()),
        ]
    }
}

pub const POWERSHELL_TOOL_ENV: &str = "CLAUDE_CODE_USE_POWERSHELL_TOOL";

pub fn own_path(p: &Path) -> PathBuf {
    #[cfg(windows)]
    if let Ok(f) = win::own_final(p) {
        return crate::paths::strip_verbatim(f);
    }
    match (p.parent().and_then(|d| final_path(d).ok()), p.file_name()) {
        (Some(d), Some(n)) => d.join(n),
        _ => p.to_path_buf(),
    }
}

fn folded(p: &Path) -> PathBuf {
    if cfg!(windows) {
        PathBuf::from(p.to_string_lossy().to_lowercase())
    } else {
        p.to_path_buf()
    }
}

fn moved(at: &Path, to: Option<&Path>) -> String {
    if to.is_none() && std::fs::symlink_metadata(at).is_err() {
        return crate::t!("작업 폴더가 없습니다: {cwd}", cwd = at.display());
    }
    crate::t!(
        "카드 작업 폴더가 링크(정션 등)로 바뀌어 다른 곳으로 이어집니다: {path} -> {to}. 낮은 무결성 수준의 에이전트가 \
         바꿨을 수 있어 이 폴더에서는 세션도 git도 띄우지 않습니다. 그 링크를 지운 뒤 카드를 다시 열면 카드 브랜치에서 \
         폴더를 다시 만듭니다.",
        path = at.display(),
        to = to.map_or_else(|| "?".into(), |t| t.display().to_string())
    )
}

pub fn real_top(top: &Path) -> Result<(), String> {
    if !cfg!(windows) {
        return Ok(());
    }
    let to = final_path(top).ok();
    if to.as_deref().map(folded) == Some(folded(&own_path(top))) {
        return Ok(());
    }
    Err(moved(top, to.as_deref()))
}

pub fn card_top(data: &Path, cwd: &Path) -> Result<Option<PathBuf>, String> {
    let Some(root) = cards_root(data) else {
        return Ok(None);
    };
    let deep = |r: &Path| r.components().count() >= 2;
    let real = final_path(cwd).ok();
    let in_real = real
        .as_deref()
        .and_then(|c| c.strip_prefix(&root).ok())
        .filter(|r| deep(r));
    let in_text = text_below(&root, cwd).filter(|r| deep(r));
    let rel = match (&in_text, in_real) {
        (None, None) => return Ok(None),
        (Some(t), Some(r)) => {
            let mut at = root.clone();
            for c in t.components() {
                let next = at.join(c);
                at = own_path(&next);
                let to = final_path(&next).ok();
                if to.as_deref().map(folded) != Some(folded(&at)) {
                    return Err(moved(&at, to.as_deref()));
                }
            }
            if folded(&at) != folded(&root.join(r)) {
                return Err(moved(cwd, real.as_deref()));
            }
            r
        }
        _ => return Err(moved(cwd, real.as_deref())),
    };
    Ok(Some(
        root.join(rel.components().take(2).collect::<PathBuf>()),
    ))
}

fn text_below(root: &Path, p: &Path) -> Option<PathBuf> {
    let p = crate::paths::strip_verbatim(std::path::absolute(p).ok()?);
    let want = folded(root);
    let ups: Vec<&Path> = p.ancestors().collect();
    ups.into_iter()
        .rev()
        .find(|a| final_path(a).is_ok_and(|f| folded(&f) == want))
        .and_then(|a| p.strip_prefix(a).ok())
        .map(Path::to_path_buf)
}

pub fn session_dir(data: &Path, dir: &Path) -> Result<PathBuf, String> {
    let real = || {
        final_path(dir).map_err(|e| {
            crate::t!(
                "작업 폴더의 최종 경로를 얻을 수 없습니다: {cwd}: {e}",
                cwd = dir.display(),
                e = e
            )
        })
    };
    if !cfg!(windows) {
        return real();
    }
    ready(dir, false)?;
    let root = cards_root(data);
    let in_text = root
        .as_deref()
        .and_then(|r| text_below(r, dir))
        .is_some_and(|r| r.components().count() >= 2);
    if in_text {
        let top = card_top(data, dir)?.ok_or_else(|| moved(dir, None))?;
        let real = real()?;
        if !folded(&real).starts_with(folded(&top)) {
            return Err(moved(dir, Some(&real)));
        }
        return Ok(real);
    }
    let real = real()?;
    ready(&real, false)?;
    card_top(data, &real)?;
    Ok(real)
}

fn cards_root(data: &Path) -> Option<PathBuf> {
    let root = final_path(data).ok()?.join(WORKTREES);
    Some(final_path(&root).unwrap_or(root))
}

pub fn card_place(data: &Path, top: &Path) -> bool {
    cards_root(data).is_some_and(|root| {
        folded(&own_path(top))
            .strip_prefix(folded(&root))
            .is_ok_and(|r| r.components().count() == 2)
    })
}

pub fn not_moved(dir: &Path) -> Result<(), String> {
    match find(dir)? {
        Some(Entry {
            hold: Hold::No(why),
            ..
        }) => Err(why),
        _ => Ok(()),
    }
}

pub fn plan(
    data: &Path,
    repo: Option<&Path>,
    cwd: &Path,
    projects_root: &Path,
) -> Result<LowPlan, String> {
    let data_f = final_path(data).map_err(|e| {
        crate::t!(
            "데이터 폴더의 최종 경로를 얻지 못함: {path}: {e}",
            path = data.display(),
            e = e
        )
    })?;
    let found = ready(cwd, true)?;
    card_top(data, cwd)?;
    let cwd_f = final_path(cwd).map_err(|e| {
        crate::t!(
            "작업 폴더의 최종 경로를 얻지 못함: {path}: {e}",
            path = cwd.display(),
            e = e
        )
    })?;
    let rel = cwd_f
        .strip_prefix(data_f.join(WORKTREES))
        .ok()
        .filter(|r| r.components().count() >= 2)
        .ok_or_else(|| {
            crate::t!(
                "작업 폴더가 Dendra가 만든 카드 worktree(<데이터 폴더>\\worktrees\\<서비스>\\<카드>)가 아님: {path}",
                path = cwd.display()
            )
        })?
        .to_path_buf();
    if let Some(r) = repo
        && let Ok(r) = final_path(r)
        && (cwd_f.starts_with(&r) || r.starts_with(&cwd_f))
    {
        return Err(crate::t!(
            "작업 폴더가 지식 저장소와 겹침: {path}",
            path = cwd.display()
        ));
    }
    let mut notes = Vec::new();
    let git = match found.and_then(|e| Some((e.top, e.dirs?))) {
        Some((top, g)) if folded(&top) == folded(&cwd_f) => {
            let knowledge = repo.and_then(|r| final_path(r).ok());
            if knowledge.as_ref().is_some_and(|k| {
                [&g.common, &g.service]
                    .iter()
                    .any(|c| c.starts_with(k) || k.starts_with(c))
            }) {
                return Err(crate::t!(
                    "작업 폴더가 지식 저장소의 worktree임: {path}",
                    path = cwd.display()
                ));
            }
            if worktree_config_on(&g.common) {
                return Err(crate::t!(
                    "저장소 설정에 extensions.worktreeConfig가 켜져 있어 Low가 쓴 config.worktree를 데몬의 git이 \
                     읽는다({path}). 켠 까닭(git sparse-checkout 등)이 없으면 `git config --unset extensions.worktreeConfig`로 끈다",
                    path = g.common.display()
                ));
            }
            if let Some(d) = shared_low(&g.service) {
                let left = crate::t!(
                    "서비스 저장소의 공용 git 자리에 Low 레이블이 남아 있다(거두지 못함): {path}",
                    path = d.display()
                );
                return Err(match rights_gap(&d) {
                    Some(r) => format!("{left}. {r}"),
                    None => left,
                });
            }
            if cfg!(windows) {
                let why = match service_mark(&g.service) {
                    None => Some(crate::t!(
                        "서비스 저장소의 공용 git 자리를 아직 끝까지 거두지 못했다(Dendra의 다른 명령 실행 프로세스가 살아 있어 \
                         미뤘거나, 아직 거둔 적이 없거나, 그 경로의 저장소가 바뀌었다): {path}. Dendra가 턴이 끝날 때, \
                         카드를 만들 때, 다시 시작할 때 거둔다",
                        path = g.service.display()
                    )),
                    Some(Mark::Labels) => shared_plant(&g.service),
                    Some(Mark::Clean) => alternates_note(&g.service),
                };
                if let Some(why) = why {
                    return Err(why);
                }
            }
            if g.own() {
                if g.common.file_name() != Some(std::ffi::OsStr::new(CARD_REPO_DIR)) {
                    notes.push(
                        crate::t!(
                            "이 카드의 작업 폴더는 예전 꼴의 git 저장소에 이어져 있어 Claude Code가 에이전트의 git 명령마다 \
                             승인을 요구한다(묻지 않고 띄운 세션에서는 거절된다). 카드를 닫아 정리한 뒤 다시 열거나 작업 폴더를 \
                             지우면 새 꼴로 다시 만든다."
                        )
                        .to_string(),
                    );
                }
                Some(g)
            } else {
                notes.push(
                    crate::t!(
                        "이 worktree는 예전 판의 Dendra가 서비스 저장소에 바로 이어 만들었다. 서비스 저장소의 git 자리에는 Low \
                         레이블을 주지 않으므로 명령으로 하는 커밋은 OS가 거절한다(파일 도구와 명령의 파일 쓰기는 된다). \
                         카드를 닫아 정리한 뒤 다시 열거나 worktree 폴더를 지우면 카드 저장소로 다시 만든다."
                    )
                    .into(),
                );
                None
            }
        }
        _ => {
            notes.push(
                crate::t!(
                    "Dendra 기록에 이 worktree의 git 자리가 없어 git 자리에는 레이블을 주지 않는다(명령으로 하는 커밋은 OS가 \
                     거절한다)."
                )
                .into(),
            );
            None
        }
    };
    let p = LowPlan {
        tmp: data_f.join(LOW_TMP).join(&rel),
        projects: projects_root.join(crate::adapter::claude::project_folder_name(cwd)),
        cwd: cwd_f,
        git,
        notes,
    };
    if let Some(r) = p.dirs().iter().find_map(|d| rights_gap(d)) {
        return Err(r);
    }
    Ok(p)
}

pub fn record_id(top: &Path, repo: &Path) -> Result<String, String> {
    real_top(top)?;
    if cfg!(windows) && label(top) != Some(Level::Medium) {
        return Err(format!(
            "Low 프로세스가 쓸 수 있는 worktree라 git 자리를 새로 읽지 않는다: {}",
            top.display()
        ));
    }
    let dot = top.join(".git");
    let text = std::fs::read_to_string(&dot)
        .map_err(|e| format!(".git 파일을 읽지 못함: {}: {e}", dot.display()))?;
    let raw = text
        .lines()
        .next()
        .and_then(|l| l.strip_prefix("gitdir:"))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!(".git 파일이 gitdir 꼴이 아님: {}", dot.display()))?;
    let admin =
        final_path(&top.join(raw)).map_err(|e| format!("관리 폴더를 찾지 못함: {raw}: {e}"))?;
    let common = match own_repo(top) {
        Some(m) => {
            final_path(&m).map_err(|e| format!("카드 저장소를 찾지 못함: {}: {e}", m.display()))?
        }
        None => common_of(repo)?,
    };
    let id = admin
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|_| admin.parent() == Some(common.join(WORKTREES).as_path()))
        .ok_or_else(|| {
            format!(
                "관리 폴더가 저장소 {}의 worktrees 아래가 아님: {}",
                common.display(),
                admin.display()
            )
        })?;
    let back = std::fs::read_to_string(admin.join("gitdir")).unwrap_or_default();
    let back = back.trim();
    let same = !back.is_empty()
        && match (final_path(&admin.join(back)), final_path(&dot)) {
            (Ok(a), Ok(b)) => a == b,
            _ => false,
        };
    if !same {
        return Err(format!(
            "관리 폴더 {}의 gitdir이 이 작업 폴더를 가리키지 않음",
            admin.display()
        ));
    }
    Ok(id)
}

pub fn common_of(repo: &Path) -> Result<PathBuf, String> {
    let dot = repo.join(".git");
    let m = std::fs::metadata(&dot)
        .map_err(|e| format!("저장소의 .git을 찾지 못함: {}: {e}", dot.display()))?;
    let dir = if m.is_dir() {
        dot
    } else {
        let text = std::fs::read_to_string(&dot)
            .map_err(|e| format!(".git 파일을 읽지 못함: {}: {e}", dot.display()))?;
        let raw = text
            .lines()
            .next()
            .and_then(|l| l.strip_prefix("gitdir:"))
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| format!(".git 파일이 gitdir 꼴이 아님: {}", dot.display()))?;
        repo.join(raw)
    };
    final_path(&dir).map_err(|e| format!("저장소 폴더를 찾지 못함: {}: {e}", dir.display()))
}

pub fn git_dirs(repo: &Path, id: &str, top: &Path) -> Result<GitDirs, String> {
    if id.is_empty() || id.contains(['/', '\\']) || id == "." || id == ".." {
        return Err(format!("worktree 이름이 잘못됨: {id}"));
    }
    let service = common_of(repo)?;
    if let Some(m) = own_repo(top) {
        let m =
            final_path(&m).map_err(|e| format!("카드 저장소를 찾지 못함: {}: {e}", m.display()))?;
        medium_common(&m)?;
        let admin = m.join(WORKTREES).join(id);
        if admin.is_dir() {
            return Ok(GitDirs {
                admin,
                common: m,
                service,
            });
        }
    }
    let admin = service.join(WORKTREES).join(id);
    if !admin.is_dir() {
        return Err(format!("관리 폴더가 없음: {}", admin.display()));
    }
    Ok(GitDirs {
        admin,
        common: service.clone(),
        service,
    })
}

#[derive(Clone)]
struct Entry {
    top: PathBuf,
    at: PathBuf,
    dirs: Option<GitDirs>,
    hold: Hold,
}

#[derive(Clone)]
enum Hold {
    Noted,
    On(std::sync::Arc<pin::Pins>),
    Off,
    No(String),
}

type Registry = Vec<Entry>;

fn registry() -> std::sync::MutexGuard<'static, Registry> {
    static R: std::sync::Mutex<Registry> = std::sync::Mutex::new(Vec::new());
    R.lock().unwrap_or_else(|e| e.into_inner())
}

fn put(e: Entry) {
    let mut r = registry();
    let old: Vec<Entry> = r.extract_if(.., |o| o.at == e.at).collect();
    r.push(e);
    drop(r);
    drop(old);
}

fn key(p: &Path) -> PathBuf {
    folded(&final_path(p).unwrap_or_else(|_| p.to_path_buf()))
}

pub fn remember(top: &Path, dirs: GitDirs) {
    let top = own_path(top);
    put(Entry {
        at: folded(&top),
        top,
        dirs: Some(dirs),
        hold: Hold::Noted,
    });
}

pub fn hold(top: &Path, dirs: GitDirs) -> Result<(), String> {
    hold_by(top, dirs, false)
}

fn hold_by(top: &Path, dirs: GitDirs, fix: bool) -> Result<(), String> {
    if !cfg!(windows) {
        remember(top, dirs);
        return Ok(());
    }
    let top = own_path(top);
    let at = folded(&top);
    let one = one_at_a_time(&at);
    let _one = one.lock().unwrap_or_else(|e| e.into_inner());
    let now = registry().iter().find(|e| e.at == at).cloned();
    match now {
        Some(Entry {
            hold: Hold::No(why),
            ..
        }) => return Err(why),
        Some(Entry {
            hold: Hold::On(_),
            dirs: Some(d),
            ..
        }) if d == dirs => return Ok(()),
        _ => {}
    }
    let entry = |hold| Entry {
        top: top.clone(),
        at: at.clone(),
        dirs: Some(dirs.clone()),
        hold,
    };
    put(entry(Hold::Off));
    let got = {
        let (top, dirs) = (top.clone(), dirs.clone());
        within(&at, move || pin::pin(&top, &dirs, fix, true))
    };
    put(entry(Hold::On(std::sync::Arc::new(got?))));
    Ok(())
}

fn one_at_a_time(at: &Path) -> std::sync::Arc<std::sync::Mutex<()>> {
    type Locks = std::collections::HashMap<PathBuf, std::sync::Arc<std::sync::Mutex<()>>>;
    static L: std::sync::OnceLock<std::sync::Mutex<Locks>> = std::sync::OnceLock::new();
    let mut l = L
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    std::sync::Arc::clone(l.entry(at.to_path_buf()).or_default())
}

pub fn refuse(top: &Path, why: &str) {
    let top = own_path(top);
    put(Entry {
        at: folded(&top),
        top,
        dirs: None,
        hold: Hold::No(why.to_string()),
    });
}

pub fn let_go(top: &Path) {
    let at = folded(&own_path(top));
    let mut r = registry();
    let old = r
        .iter_mut()
        .find(|e| e.at == at && matches!(e.hold, Hold::On(_)))
        .map(|e| std::mem::replace(&mut e.hold, Hold::Off));
    drop(r);
    drop(old);
}

pub fn forget(top: &Path) {
    let at = folded(&own_path(top));
    let old: Vec<Entry> = registry().extract_if(.., |e| e.at == at).collect();
    drop(old);
}

fn find(dir: &Path) -> Result<Option<Entry>, String> {
    if !cfg!(windows) {
        return Ok(trusted_entry(&key(dir)));
    }
    let list: Vec<Entry> = registry().clone();
    if list.is_empty() {
        return Ok(None);
    }
    let dir = std::path::absolute(dir).unwrap_or_else(|_| dir.to_path_buf());
    let real = final_path(&dir).ok();
    let ups: Vec<&Path> = dir.ancestors().collect();
    for a in ups.into_iter().rev() {
        let own = folded(&own_path(a));
        if let Some(e) = list.iter().find(|e| e.at == own) {
            return if real.as_deref().is_some_and(|r| folded(r).starts_with(&own)) {
                Ok(Some(e.clone()))
            } else {
                Err(moved(a, real.as_deref()))
            };
        }
    }
    Ok(real.and_then(|r| {
        let r = folded(&r);
        list.into_iter().find(|e| r.starts_with(&e.at))
    }))
}

fn trusted_entry(k: &Path) -> Option<Entry> {
    registry().iter().find(|e| k.starts_with(&e.at)).cloned()
}

fn ready(dir: &Path, low: bool) -> Result<Option<Entry>, String> {
    let Some(e) = find(dir)? else {
        return Ok(None);
    };
    match (&e.hold, &e.dirs) {
        (Hold::No(why), _) => Err(why.clone()),
        (Hold::Off, Some(d)) => match hold(&e.top, d.clone()) {
            Ok(()) => find(dir),
            Err(_) if !low && medium_folder(&e.top) => Ok(Some(e)),
            Err(why) => Err(crate::t!(
                "카드 작업 폴더의 git 연결 파일(.git, commondir)을 쥐지 못해 이 폴더에서는 세션도 git도 띄우지 않습니다: \
                 {why}. 그 파일을 연 프로그램을 닫고 다시 하십시오. 낮은 무결성 수준의 에이전트가 바꾼 것이면 카드를 다시 \
                 열 때 고치거나 까닭을 알립니다.",
                why = why
            )),
        },
        _ => Ok(Some(e)),
    }
}

pub fn trusted(dir: &Path) -> Option<(PathBuf, GitDirs)> {
    find(dir)
        .ok()
        .flatten()
        .and_then(|e| Some((e.top, e.dirs?)))
}

pub fn worktree_config_on(common: &Path) -> bool {
    repo_format(common).worktree_config
}

fn extensions(all: &str) -> RepoFormat {
    let last = |name: &str| {
        all.split('\0')
            .map(|r| r.trim_start_matches('\n'))
            .filter_map(|r| match r.split_once('\n') {
                Some((k, v)) => (k == name).then_some(Some(v)),
                None => (r == name).then_some(None),
            })
            .next_back()
    };
    let no = |v: &str| {
        ["false", "no", "off", "0", ""]
            .iter()
            .any(|n| v.eq_ignore_ascii_case(n))
    };
    RepoFormat {
        worktree_config: match last("extensions.worktreeconfig") {
            Some(Some(v)) => !no(v),
            Some(None) => true,
            None => false,
        },
        sha256: matches!(last("extensions.objectformat"), Some(Some(v)) if v.eq_ignore_ascii_case("sha256")),
        ref_store: matches!(last("extensions.refstorage"), Some(Some(v)) if v.starts_with("files://")),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RepoFormat {
    worktree_config: bool,
    sha256: bool,
    ref_store: bool,
}

fn repo_format(common: &Path) -> RepoFormat {
    const CLOSED: RepoFormat = RepoFormat {
        worktree_config: true,
        sha256: false,
        ref_store: false,
    };
    let file = common.join("config");
    let Ok(m) = std::fs::metadata(&file) else {
        return CLOSED;
    };
    if !m.is_file() {
        return CLOSED;
    }
    let stamp = (m.len(), m.modified().ok());
    type Cache = std::sync::Mutex<Vec<(PathBuf, (u64, Option<std::time::SystemTime>), RepoFormat)>>;
    static C: std::sync::OnceLock<Cache> = std::sync::OnceLock::new();
    let cache = C.get_or_init(Default::default);
    if let Some((_, _, f)) = cache
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .find(|(p, s, _)| *p == file && *s == stamp)
    {
        return *f;
    }
    let f = match config_file_get(&file, &["-z", "--get-regexp", r"^extensions\."]) {
        Some(all) => extensions(&all.unwrap_or_default()),
        None => CLOSED,
    };
    let mut c = cache.lock().unwrap_or_else(|e| e.into_inner());
    c.retain(|(p, _, _)| *p != file);
    c.push((file, stamp, f));
    f
}

pub(crate) fn config_file_get(file: &Path, args: &[&str]) -> Option<Option<String>> {
    type Memo = std::sync::Mutex<Vec<(Vec<u8>, Vec<String>, Option<String>)>>;
    static MEMO: Memo = std::sync::Mutex::new(Vec::new());
    let content = || {
        use std::io::Read;
        let mut bytes = Vec::new();
        let f = std::fs::File::open(file).ok()?;
        f.take(CONFIG_MEMO_BYTES + 1).read_to_end(&mut bytes).ok()?;
        (bytes.len() as u64 <= CONFIG_MEMO_BYTES).then_some(bytes)
    };
    let before = content();
    if let Some(bytes) = &before
        && let Some((_, _, v)) = MEMO
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .find(|(b, a, _)| b == bytes && a == args)
    {
        return Some(v.clone());
    }
    let got = config_file_git(file, args);
    if let (Some(v), Some(bytes)) = (&got, before)
        && content().as_ref() == Some(&bytes)
    {
        let mut memo = MEMO.lock().unwrap_or_else(|e| e.into_inner());
        if memo.len() >= CONFIG_MEMO {
            memo.remove(0);
        }
        let args = args.iter().map(|a| a.to_string()).collect();
        memo.push((bytes, args, v.clone()));
    }
    got
}

const CONFIG_MEMO: usize = 32;
const CONFIG_MEMO_BYTES: u64 = 64 * 1024;

#[cfg(test)]
thread_local! {
    static CONFIG_STARTED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

fn config_file_git(file: &Path, args: &[&str]) -> Option<Option<String>> {
    #[cfg(test)]
    CONFIG_STARTED.with(|n| n.set(n.get() + 1));
    let mut c = std::process::Command::new("git");
    c.arg("config")
        .arg("--file")
        .arg(file)
        .args(args)
        .stdin(std::process::Stdio::null())
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_TERMINAL_PROMPT", "0");
    for v in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_COMMON_DIR",
        "GIT_CONFIG",
        "GIT_CONFIG_PARAMETERS",
        "GIT_CONFIG_COUNT",
    ] {
        c.env_remove(v);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    let out = c.output().ok()?;
    match out.status.code() {
        Some(0) => Some(Some(
            String::from_utf8_lossy(&out.stdout).trim().to_string(),
        )),
        Some(1) => Some(None),
        _ => None,
    }
}

pub(crate) fn is_sha256(common: &Path) -> bool {
    repo_format(common).sha256
}

pub(crate) fn empty_tree(common: &Path) -> &'static str {
    if repo_format(common).sha256 {
        "6ef19b41225c5369f1c104d45d8d85efa9b057b53b14b4b9b939dd74decc5321"
    } else {
        "4b825dc642cb6eb9a060e54bf8d69288fbee4904"
    }
}

///   `status.submoduleSummary=false`, `fetch.recurseSubmodules=false`.
pub const LOW_TREE_CONFIG: [(&str, &str); 6] = [
    ("core.hooksPath", "NUL"),
    ("core.fsmonitor", "false"),
    ("diff.ignoreSubmodules", "all"),
    ("submodule.recurse", "false"),
    ("status.submoduleSummary", "false"),
    ("fetch.recurseSubmodules", "false"),
];

#[cfg(all(test, windows))]
pub fn set_low(d: &Path) -> std::io::Result<()> {
    win::set_label(d, Some(Level::Low))
}

pub fn apply(p: &LowPlan) -> Result<(), String> {
    #[cfg(windows)]
    {
        let made = |d: &Path, e: std::io::Error| {
            crate::t!("폴더를 만들지 못함: {path}: {e}", path = d.display(), e = e)
        };
        for d in [&p.tmp, &p.projects] {
            std::fs::create_dir_all(d).map_err(|e| made(d, e))?;
        }
        let big: Vec<PathBuf> = std::iter::once(p.cwd.clone())
            .chain(p.git.iter().map(|g| g.common.join("objects")))
            .collect();
        for d in p.dirs() {
            if !d.exists() {
                std::fs::create_dir_all(&d).map_err(|e| made(&d, e))?;
            }
            if big.contains(&d) && own_label(&d) == Some(Level::Low) {
                continue;
            }
            win::set_label(&d, Some(Level::Low)).map_err(|e| {
                if denied(&e) {
                    rights_note(&d)
                } else {
                    crate::t!(
                        "Low 레이블을 주지 못함: {path}: {e}",
                        path = d.display(),
                        e = e
                    )
                }
            })?;
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = p;
        Err(crate::t!("이 OS에서는 낮은 무결성 수준을 쓰지 않는다").into())
    }
}

pub fn release(data: &Path, worktree: &Path, projects_root: &Path) -> Vec<String> {
    let mut out = Vec::new();
    let Ok(data_f) = final_path(data) else {
        return out;
    };
    let rel = worktree
        .strip_prefix(data_f.join(WORKTREES))
        .or_else(|_| worktree.strip_prefix(data.join(WORKTREES)))
        .ok()
        .filter(|r| r.components().count() >= 2);
    if let Some(rel) = rel {
        let tmp = data_f.join(LOW_TMP).join(rel);
        if tmp.exists()
            && let Err(e) = std::fs::remove_dir_all(&tmp)
        {
            out.push(crate::t!(
                "세션 임시 폴더를 지우지 못함: {path}: {e}",
                path = tmp.display(),
                e = e
            ));
        }
    }
    forget(worktree);
    let projects = projects_root.join(crate::adapter::claude::project_folder_name(worktree));
    if projects.is_dir() && label(&projects) == Some(Level::Low) {
        #[cfg(windows)]
        if let Err(e) = win::set_label(&projects, None) {
            out.push(crate::t!(
                "대화 기록 폴더의 Low 레이블을 거두지 못함: {path}: {e}",
                path = projects.display(),
                e = e
            ));
        }
    }
    out
}

#[cfg_attr(not(windows), allow(dead_code))]
fn denied(e: &std::io::Error) -> bool {
    e.kind() == std::io::ErrorKind::PermissionDenied
}

#[cfg_attr(not(windows), allow(dead_code))]
fn rights_note(p: &Path) -> String {
    crate::t!(
        "Dendra가 이 폴더의 무결성 레이블을 바꾸지 못합니다: {path}. 그러려면 내 계정에 이 폴더의 '모든 권한'(소유권 \
         바꾸기 WRITE_OWNER 포함)이 있어야 하는데 '수정' 권한만 있습니다. 사용자 폴더(%USERPROFILE%) 밖에 만든 폴더가 흔히 \
         그렇습니다. 할 일(둘 중 하나): 그 폴더를 사용자 폴더 안에 둡니다(Dendra 데이터 폴더의 기본 자리 \
         %LOCALAPPDATA%\\Dendra는 안입니다). 또는 `icacls \"<폴더>\" /grant \"%USERNAME%:(OI)(CI)F\"`로 '모든 권한'을 줍니다. \
         Dendra는 폴더 권한을 바꾸지 않습니다. 고치면 다음 턴부터 명령 실행과 함께 뜹니다.",
        path = p.display()
    )
}

fn rights_gap(p: &Path) -> Option<String> {
    #[cfg(windows)]
    {
        let at = p
            .ancestors()
            .find(|a| std::fs::symlink_metadata(a).is_ok())?;
        match win::can_relabel(at) {
            Err(e) if denied(&e) => Some(rights_note(at)),
            _ => None,
        }
    }
    #[cfg(not(windows))]
    {
        let _ = p;
        None
    }
}

pub fn low_rights_notice(data: &Path, repo: Option<&Path>) -> Option<String> {
    if !cfg!(windows) {
        return None;
    }
    let mut at: Vec<PathBuf> = [WORKTREES, CARD_GIT, LOW_TMP]
        .iter()
        .map(|d| data.join(d))
        .collect();
    if let Some(service) = repo.and_then(|r| common_of(r).ok()) {
        at.extend(
            shared_dirs(&service)
                .into_iter()
                .filter(|d| d.exists() && label(d) != Some(Level::Medium)),
        );
    }
    let why = at.iter().find_map(|d| rights_gap(d))?;
    Some(crate::t!(
        "폴더 권한이 모자라, 고치기 전까지 명령 실행 역할은 명령 실행 없이 뜹니다. {why}",
        why = why
    ))
}

pub fn label(path: &Path) -> Option<Level> {
    #[cfg(windows)]
    {
        Some(win::get_label(path, true))
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        None
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
fn own_label(path: &Path) -> Option<Level> {
    #[cfg(windows)]
    {
        Some(win::get_label(path, false))
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        None
    }
}

fn medium_folder(path: &Path) -> bool {
    #[cfg(windows)]
    {
        win::medium_folder(path)
    }
    #[cfg(not(windows))]
    {
        let _ = path;
        false
    }
}

pub fn git_env(dir: &Path) -> Result<Vec<(String, OsString)>, String> {
    if !cfg!(windows) {
        return Ok(Vec::new());
    }
    if let Some((top, g)) = ready(dir, false)?.and_then(|e| Some((e.top, e.dirs?))) {
        if worktree_config_on(&g.common) && label(&g.admin) != Some(Level::Medium) {
            return Err(format!(
                "저장소에 extensions.worktreeConfig가 켜져 있고 관리 폴더를 Low가 쓸 수 있어 git을 부르지 않습니다: {}",
                g.admin.display()
            ));
        }
        let mut v: Vec<(String, OsString)> = vec![
            ("GIT_DIR".into(), admin_text(&g.admin, &g.common)),
            ("GIT_WORK_TREE".into(), top.into_os_string()),
        ];
        v.extend(closed_vars(&g.common));
        v.push(("GIT_COMMON_DIR".into(), g.common.into_os_string()));
        return Ok(v);
    }
    let mut cur = Some(dir);
    while let Some(d) = cur {
        if std::fs::symlink_metadata(d).is_ok_and(|m| is_link(&m))
            && own_label(d) != Some(Level::Medium)
        {
            return Err(moved(d, final_path(d).ok().as_deref()));
        }
        let dot = d.join(".git");
        if std::fs::symlink_metadata(&dot).is_ok() {
            let low = label(&dot) != Some(Level::Medium) || label(d) != Some(Level::Medium);
            return if low {
                Err(format!(
                    "Low 프로세스가 바꿀 수 있는 .git이고 Dendra 기록이 없어 git을 부르지 않습니다: {}",
                    dot.display()
                ))
            } else {
                Ok(Vec::new())
            };
        }
        cur = d.parent();
    }
    Ok(Vec::new())
}

/// commit and PR workflow instructions and the git status snapshot from Claude's context").
pub const NO_GIT_SNAPSHOT_ENV: &str = "CLAUDE_CODE_DISABLE_GIT_INSTRUCTIONS";

pub fn medium_env(data: &Path, cwd: &Path) -> Result<Vec<(String, OsString)>, String> {
    let mut v: Vec<(String, OsString)> = vec![(NO_GIT_SNAPSHOT_ENV.into(), "1".into())];
    if !cfg!(windows) {
        return Ok(v);
    }
    let top = card_top(data, cwd)?.ok_or_else(|| {
        format!(
            "작업 폴더가 카드 worktree(<데이터 폴더>\\{WORKTREES}\\<서비스>\\<카드>) 안이 아님: {}",
            cwd.display()
        )
    })?;
    if key(&top) != key(cwd) {
        return Err(format!(
            "작업 폴더가 카드 worktree의 맨 위({})가 아니다: {}",
            top.display(),
            cwd.display()
        ));
    }
    if let Some((t, g)) = ready(cwd, false)?.and_then(|e| Some((e.top, e.dirs?))) {
        if folded(&t) != folded(&top) {
            return Err(format!(
                "Dendra 기록의 worktree({})가 작업 폴더와 다르다: {}",
                t.display(),
                cwd.display()
            ));
        }
        linked(&top, &g, false)?;
    } else if !medium_folder(&top) {
        return Err(format!(
            "Low 프로세스가 쓸 수 있는 worktree인데 Dendra 기록이 없다: {}",
            top.display()
        ));
    }
    v.extend(git_env(cwd)?);
    Ok(v)
}

pub fn medium_session_env(data: &Path, cwd: &Path) -> Result<Vec<(String, OsString)>, String> {
    let (d, c) = (data.to_path_buf(), cwd.to_path_buf());
    within(&folded(&own_path(cwd)), move || medium_env(&d, &c)).map_err(|why| {
        crate::t!(
            "카드 작업 폴더의 git 연결이 Dendra 기록과 달라(낮은 무결성 수준의 에이전트가 바꿨을 수 있다) 보통 수준 세션을 \
             띄우지 않습니다: {why}. 카드를 닫아 정리한 뒤 다시 열거나 작업 폴더를 지우면 다시 만듭니다.",
            why = why
        )
    })
}

const LINK_WAIT: std::time::Duration =
    std::time::Duration::from_secs(if cfg!(test) { 10 } else { 20 });

fn within<T: Send + 'static>(
    at: &Path,
    f: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    use std::collections::HashSet;
    use std::sync::Mutex;
    static STUCK: Mutex<Option<HashSet<PathBuf>>> = Mutex::new(None);
    let stuck = || STUCK.lock().unwrap_or_else(|e| e.into_inner());
    let held = || {
        Err(crate::t!("다른 프로그램이 그 파일의 열기를 붙잡고 있어 기다리다 그만둠").to_string())
    };
    if stuck().as_ref().is_some_and(|s| s.contains(at)) {
        return held();
    }
    let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (tx, rx) = std::sync::mpsc::channel();
    let (k, d) = (at.to_path_buf(), std::sync::Arc::clone(&done));
    std::thread::spawn(move || {
        let _ = tx.send(f());
        let mut s = STUCK.lock().unwrap_or_else(|e| e.into_inner());
        d.store(true, std::sync::atomic::Ordering::SeqCst);
        if let Some(s) = s.as_mut() {
            s.remove(&k);
        }
    });
    rx.recv_timeout(LINK_WAIT).unwrap_or_else(|_| {
        let mut s = stuck();
        if !done.load(std::sync::atomic::Ordering::SeqCst) {
            s.get_or_insert_default().insert(at.to_path_buf());
        }
        held()
    })
}

const COMMONDIR_TEXT: &str = "../..";

fn linked(top: &Path, g: &GitDirs, exact: bool) -> Result<(), String> {
    real_top(top)?;
    let dot = top.join(".git");
    let m = std::fs::symlink_metadata(&dot)
        .map_err(|e| format!(".git을 읽지 못함: {}: {e}", dot.display()))?;
    if !m.is_file() || is_link(&m) {
        return Err(format!(
            ".git이 Dendra가 만든 파일이 아니다(폴더나 링크): {}",
            dot.display()
        ));
    }
    let bytes = std::fs::read(&dot)
        .map_err(|e| format!(".git 파일을 읽지 못함: {}: {e}", dot.display()))?;
    let raw = std::str::from_utf8(&bytes)
        .ok()
        .and_then(|t| t.strip_prefix("gitdir: "))
        .map(|t| t.strip_suffix('\n').unwrap_or(t))
        .filter(|p| plain_abs(p))
        .ok_or_else(|| {
            format!(
                ".git 파일이 git이 쓰는 꼴(`gitdir: <절대 경로>`와 끝 줄바꿈 하나)이 아님: {}",
                dot.display()
            )
        })?;
    let worktrees = g.common.join(WORKTREES);
    let same = same_text(raw, &g.admin.to_string_lossy())
        || (!exact && same_admin(Path::new(raw), &g.admin, &worktrees));
    if !same {
        return Err(format!(
            ".git 파일이 Dendra 기록의 관리 폴더({})가 아닌 곳을 가리킨다: {raw}",
            g.admin.display()
        ));
    }
    if g.admin.parent() != Some(worktrees.as_path()) {
        return Err(format!(
            "관리 폴더가 Dendra 기록의 저장소 폴더({}) 아래가 아니다: {}",
            g.common.display(),
            g.admin.display()
        ));
    }
    for d in [&g.admin, &worktrees, &g.common] {
        let m = std::fs::symlink_metadata(d)
            .map_err(|e| format!("git 폴더를 읽지 못함: {}: {e}", d.display()))?;
        if !m.is_dir() || is_link(&m) {
            return Err(format!(
                "git 폴더가 링크(정션 등)이거나 폴더가 아니다(관리 폴더를 바꿨을 수 있다): {}",
                d.display()
            ));
        }
    }
    let file = g.admin.join("commondir");
    let common = std::fs::read(&file)
        .map_err(|e| format!("관리 폴더의 commondir을 읽지 못함: {}: {e}", file.display()))?;
    let want = COMMONDIR_TEXT.as_bytes();
    if common != want && common.strip_suffix(b"\n") != Some(want) {
        return Err(format!(
            "관리 폴더의 commondir이 git이 쓰는 글({COMMONDIR_TEXT})과 다르다: {}",
            file.display()
        ));
    }
    Ok(())
}

fn same_admin(raw: &Path, admin: &Path, worktrees: &Path) -> bool {
    let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().to_lowercase());
    name(raw).is_some()
        && name(raw) == name(admin)
        && raw
            .parent()
            .and_then(|p| final_path(p).ok())
            .is_some_and(|p| same_text(&p.to_string_lossy(), &worktrees.to_string_lossy()))
}

fn same_text(a: &str, b: &str) -> bool {
    let n = |s: &str| s.replace('/', "\\").to_lowercase();
    n(a) == n(b)
}

fn plain_abs(p: &str) -> bool {
    let b = p.as_bytes();
    if b.len() < 4
        || !b[0].is_ascii_alphabetic()
        || b[1] != b':'
        || !(b[2] == b'/' || b[2] == b'\\')
    {
        return false;
    }
    if p.chars()
        .any(|c| c.is_control() || c == '\u{feff}' || "<>\"|?*".contains(c))
    {
        return false;
    }
    p[3..].split(['/', '\\']).all(|seg| {
        !seg.is_empty()
            && seg != "."
            && seg != ".."
            && !seg.contains(':')
            && !seg.starts_with(char::is_whitespace)
            && !seg.ends_with(|c: char| c == '.' || c.is_whitespace())
    })
}

pub struct WorktreeGate {
    st: std::sync::Mutex<std::collections::HashMap<PathBuf, GateEntry>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Turn {
    Low,
    Closed,
    Open,
    Codex { writes: bool },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Low,
    Medium,
    Alone,
}

#[derive(Default)]
struct GateEntry {
    low: usize,
    medium: usize,
    alone: bool,
    stuck: bool,
    pins: std::sync::Arc<std::sync::Mutex<Option<pin::Pins>>>,
}

impl Default for WorktreeGate {
    fn default() -> Self {
        Self::new()
    }
}

impl WorktreeGate {
    pub fn new() -> Self {
        WorktreeGate {
            st: std::sync::Mutex::new(std::collections::HashMap::new()),
        }
    }

    pub fn global() -> &'static WorktreeGate {
        static G: std::sync::OnceLock<WorktreeGate> = std::sync::OnceLock::new();
        G.get_or_init(WorktreeGate::new)
    }

    pub fn enter_cwd(
        &'static self,
        data: &Path,
        cwd: &Path,
        turn: Turn,
    ) -> Result<Option<WorktreeGuard>, String> {
        if !cfg!(windows) {
            return Ok(None);
        }
        let codex = matches!(turn, Turn::Codex { .. });
        let found = ready(cwd, turn == Turn::Low)?;
        let top = card_top(data, cwd)?;
        if let Some(t) = &top {
            match &found {
                Some(e) if e.at != folded(t) => return Err(moved(cwd, Some(&e.top))),
                Some(e) if codex && !matches!(e.hold, Hold::On(_)) => {
                    return Err(crate::t!(
                        "카드 작업 폴더의 git 연결 파일을 쥐고 있지 않아 Codex를 띄우지 않습니다: {path}. 그 파일을 연 \
                         프로그램을 닫고 다시 보내십시오.",
                        path = t.display()
                    ));
                }
                Some(_) => {}
                None if medium_folder(t) && !codex => {}
                None => {
                    return Err(crate::t!(
                        "낮은 무결성 수준의 에이전트가 쓸 수 있는 카드 작업 폴더인데 Dendra 기록이 없어 띄우지 않습니다: \
                         {path}. 카드를 닫아 정리한 뒤 다시 열거나 작업 폴더를 지우면 다시 만듭니다.",
                        path = t.display()
                    ));
                }
            }
            if folded(&own_path(cwd)) != folded(t) {
                return Err(crate::t!(
                    "카드 작업 폴더의 하위 폴더에서는 세션을 띄우지 않습니다: {path}. 카드 작업 폴더의 맨 위({top})에서 \
                     세션을 여십시오.",
                    path = cwd.display(),
                    top = t.display()
                ));
            }
        }
        let side = match turn {
            Turn::Low => Side::Low,
            Turn::Closed | Turn::Codex { writes: false } => Side::Medium,
            Turn::Codex { writes: true } => Side::Alone,
            Turn::Open => Side::Medium,
        };
        let top = match (top, turn) {
            (None, Turn::Open | Turn::Codex { writes: false }) => return Ok(None),
            (Some(t), Turn::Low | Turn::Closed | Turn::Codex { .. }) => t,
            _ => {
                return Err(crate::t!(
                    "작업 폴더가 세션 설정을 만든 뒤 카드 작업 폴더가 아닌 곳으로 바뀌어 띄우지 않습니다: {path}",
                    path = cwd.display()
                ));
            }
        };
        let mut g = self.enter(&top, side)?;
        g.held = found.and_then(|e| match e.hold {
            Hold::On(p) => Some(p),
            _ => None,
        });
        if side != Side::Low {
            medium_session_env(data, cwd)?;
            g.pin()?;
        }
        if card_top(data, cwd)?.as_deref() != Some(top.as_path()) {
            return Err(crate::t!(
                "작업 폴더가 세션 설정을 만든 뒤 카드 작업 폴더가 아닌 곳으로 바뀌어 띄우지 않습니다: {path}",
                path = cwd.display()
            ));
        }
        Ok(Some(g))
    }

    pub fn enter(&'static self, top: &Path, side: Side) -> Result<WorktreeGuard, String> {
        let k = folded(&own_path(top));
        let mut st = self.st.lock().unwrap_or_else(|e| e.into_inner());
        let e = st.entry(k.clone()).or_default();
        let other = match side {
            Side::Low => e.medium,
            Side::Medium if e.alone => e.medium,
            Side::Medium => e.low,
            Side::Alone => e.low + e.medium,
        };
        if other > 0 && e.stuck {
            return Err(crate::t!(
                "이 카드의 작업 폴더에서 앞서 돈 에이전트 프로세스가 다 끝나지 않아 다른 수준의 세션을 띄우지 않습니다. \
                 Dendra를 다시 시작하십시오."
            )
            .to_string());
        }
        if other > 0 && e.alone {
            return Err(crate::t!(
                "이 카드의 작업 폴더에서 파일을 고치는 Codex 턴이 돌고 있어 다른 세션을 띄우지 않습니다. 그 턴이 끝난 뒤 \
                 다시 보내십시오."
            )
            .to_string());
        }
        if other > 0 && side == Side::Alone {
            return Err(crate::t!(
                "이 카드의 작업 폴더에서 다른 세션의 턴이 돌고 있어 파일을 고치는 Codex를 띄우지 않습니다. 그 턴이 끝난 뒤 \
                 다시 보내십시오."
            )
            .to_string());
        }
        if other > 0 && side == Side::Low {
            return Err(crate::t!(
                "이 카드의 작업 폴더에서 보통 수준 세션(검토 등)의 턴이 돌고 있어 낮은 무결성 수준의 에이전트를 띄우지 \
                 않습니다. 그 턴이 끝난 뒤 다시 보내십시오."
            )
            .to_string());
        }
        if other > 0 {
            return Err(crate::t!(
                "이 카드의 작업 폴더에서 낮은 무결성 수준의 에이전트 턴이 돌고 있어 보통 수준 세션(검토 등)을 띄우지 \
                 않습니다. 그 턴이 끝난 뒤 다시 보내십시오."
            )
            .to_string());
        }
        if side == Side::Low {
            e.low += 1;
        } else {
            e.medium += 1;
            e.alone = side == Side::Alone;
        }
        Ok(WorktreeGuard {
            gate: self,
            top: top.to_path_buf(),
            key: k,
            low: side == Side::Low,
            held: None,
        })
    }
}

pub struct WorktreeGuard {
    gate: &'static WorktreeGate,
    top: PathBuf,
    key: PathBuf,
    low: bool,
    held: Option<std::sync::Arc<pin::Pins>>,
}

impl WorktreeGuard {
    pub fn pin(&self) -> Result<(), String> {
        if self.low || self.held.is_some() {
            return Ok(());
        }
        let pins = {
            let mut st = self.gate.st.lock().unwrap_or_else(|e| e.into_inner());
            std::sync::Arc::clone(&st.entry(self.key.clone()).or_default().pins)
        };
        let mut pins = pins.lock().unwrap_or_else(|e| e.into_inner());
        if pins.is_none() {
            let top = self.top.clone();
            *pins = within(&self.key, move || pin::for_turn(&top)).map_err(|why| {
                crate::t!(
                    "카드 작업 폴더의 git 연결 파일(.git, commondir)을 쥐지 못해 보통 수준 세션을 띄우지 않습니다: {why}. \
                     그 파일을 연 프로그램이나 다른 카드의 에이전트가 끝난 뒤 다시 보내십시오.",
                    why = why
                )
            })?;
        }
        Ok(())
    }

    pub fn keep(self) {
        let mut st = self.gate.st.lock().unwrap_or_else(|e| e.into_inner());
        st.entry(self.key.clone()).or_default().stuck = true;
        drop(st);
        std::mem::forget(self);
    }
}

impl Drop for WorktreeGuard {
    fn drop(&mut self) {
        let mut st = self.gate.st.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(e) = st.get_mut(&self.key) {
            if self.low {
                e.low = e.low.saturating_sub(1);
            } else {
                e.medium = e.medium.saturating_sub(1);
                e.alone = false;
            }
            if e.low == 0 && e.medium == 0 {
                st.remove(&self.key);
            }
        }
    }
}

pub fn repo_env(repo: &Path, checkout: bool) -> Result<Vec<(String, OsString)>, String> {
    if !cfg!(windows) {
        return Ok(Vec::new());
    }
    common_env(&common_of(repo)?, checkout)
}

pub fn common_env(common: &Path, checkout: bool) -> Result<Vec<(String, OsString)>, String> {
    if !cfg!(windows) {
        return Ok(Vec::new());
    }
    medium_common(common)?;
    let mut v = if checkout {
        Vec::new()
    } else {
        closed_vars(common)
    };
    v.push(("GIT_COMMON_DIR".into(), common.as_os_str().to_owned()));
    Ok(v)
}

pub fn tree_env(
    common: &Path,
    admin: &Path,
    top: &Path,
) -> Result<Vec<(String, OsString)>, String> {
    medium_common(common)?;
    if cfg!(windows) && worktree_config_on(common) && label(admin) != Some(Level::Medium) {
        return Err(format!(
            "저장소에 extensions.worktreeConfig가 켜져 있고 관리 폴더를 Low가 쓸 수 있어 git을 부르지 않습니다: {}",
            admin.display()
        ));
    }
    let mut v: Vec<(String, OsString)> = vec![
        ("GIT_DIR".into(), admin_text(admin, common)),
        ("GIT_WORK_TREE".into(), top.as_os_str().to_owned()),
    ];
    v.extend(closed_vars(common));
    v.push(("GIT_COMMON_DIR".into(), common.as_os_str().to_owned()));
    Ok(v)
}

pub fn card_env(m: &Path, checkout: bool) -> Result<Vec<(String, OsString)>, String> {
    medium_common(m)?;
    let mut v: Vec<(String, OsString)> = vec![("GIT_DIR".into(), m.as_os_str().to_owned())];
    if cfg!(windows) {
        if !checkout {
            v.extend(closed_vars(m));
        }
        v.push(("GIT_COMMON_DIR".into(), m.as_os_str().to_owned()));
    }
    Ok(v)
}

/// `logs\refs\heads\dendra`).
fn shared_dirs(service: &Path) -> [PathBuf; 3] {
    [
        service.join("objects"),
        service.join("refs").join("heads").join(BRANCH_DIR),
        service
            .join("logs")
            .join("refs")
            .join("heads")
            .join(BRANCH_DIR),
    ]
}

fn shared_low(service: &Path) -> Option<PathBuf> {
    if !cfg!(windows) {
        return None;
    }
    shared_dirs(service)
        .into_iter()
        .find(|d| d.exists() && label(d) != Some(Level::Medium))
}

pub(crate) fn is_link(m: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        if m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return true;
        }
    }
    m.file_type().is_symlink()
}

enum Found {
    Link(PathBuf),
    Unread(PathBuf, std::io::Error),
}

fn scan_shared(p: &Path) -> Option<Found> {
    let gone = |e: &std::io::Error| e.kind() == std::io::ErrorKind::NotFound;
    let mut stack = match std::fs::symlink_metadata(p) {
        Ok(m) => vec![(p.to_path_buf(), m)],
        Err(e) if gone(&e) => return None,
        Err(e) => return Some(Found::Unread(p.to_path_buf(), e)),
    };
    while let Some((d, meta)) = stack.pop() {
        if is_link(&meta) {
            return Some(Found::Link(d));
        }
        if !meta.is_dir() {
            continue;
        }
        let rd = match std::fs::read_dir(&d) {
            Ok(rd) => rd,
            Err(e) if gone(&e) => continue,
            Err(e) => return Some(Found::Unread(d, e)),
        };
        for e in rd {
            let e = match e {
                Ok(e) => e,
                Err(err) => return Some(Found::Unread(d, err)),
            };
            match e.metadata() {
                Ok(m) => stack.push((e.path(), m)),
                Err(err) if gone(&err) => {}
                Err(err) => return Some(Found::Unread(e.path(), err)),
            }
        }
    }
    None
}

fn alternates_note(service: &Path) -> Option<String> {
    let info = service.join("objects").join("info");
    ["alternates", "http-alternates"]
        .iter()
        .map(|name| info.join(name))
        .find(|f| std::fs::symlink_metadata(f).is_ok())
        .map(|f| {
            crate::t!(
                "서비스 저장소의 {path}가 있다. Dendra는 이 파일을 쓰지 않는다. 공용 git 자리에 Low 레이블을 주던 예전 판 동안 명령 실행 역할의 에이전트가 \
                 써 두었으면 그 경로의 객체가 `main`의 내용이 된다(Low가 바꿀 수 있다). 할 일: 안의 경로를 확인한다. \
                 일부러 둔 것(`git clone --reference` 등)이면 `git repack -a -d`로 객체를 들여온 뒤 파일을 지우고, \
                 모르는 것이면 지운 뒤 `git fsck --full`로 빠진 객체를 확인한다(빠진 것은 원격에서 다시 받는다). {after}",
                path = f.display(),
                after = after_fsck()
            )
        })
}

const AFTER_FSCK: &str = crate::ko!(
    "fsck가 깨끗하면 `git repack -a -d`로 pack과 그 색인(`.idx`, `.bitmap`, `multi-pack-index`)을 \
     새로 쓴다(fsck는 `.bitmap`을 보지 않는다). 그다음 Dendra를 다시 시작한다"
);

fn after_fsck() -> &'static str {
    crate::lang::text(crate::lang::ui(), AFTER_FSCK)
}

fn shared_plant(service: &Path) -> Option<String> {
    if let Some(a) = alternates_note(service) {
        return Some(a);
    }
    shared_dirs(service)
        .iter()
        .find_map(|d| scan_shared(d))
        .map(|f| match f {
            Found::Link(l) => link_note(&l),
            Found::Unread(p, e) => crate::t!(
                "서비스 저장소의 공용 git 자리를 다 읽지 못해 링크(junction 등)가 없는지 모른다: {path}: {e}. 할 일: 그 폴더의 \
                 권한을 확인한다(사람의 git이 읽을 수 있어야 한다). 그다음 Dendra를 다시 시작한다",
                path = p.display(),
                e = e
            ),
        })
}

fn link_note(l: &Path) -> String {
    crate::t!(
        "서비스 저장소의 공용 git 자리에 링크(junction 등)가 있다: {path}. Dendra는 만들지 않는다. 공용 git 자리에 Low 레이블을 주던 예전 판 동안 명령 실행 \
         역할의 에이전트가 만들었으면 링크 너머의 객체나 참조를 Low가 바꿀 수 있다. 할 일: 링크가 가리키는 곳을 \
         확인하고 링크만 지운다(`rmdir \"<링크>\"`, 가리키는 폴더는 남는다). 그 저장소에서 `git fsck --full`로 빠지거나 \
         바뀐 객체가 없는지 본다(빠진 것은 원격에서 다시 받는다). {after}",
        path = l.display(),
        after = after_fsck()
    )
}

pub struct LowGate {
    st: std::sync::Mutex<GateState>,
    cv: std::sync::Condvar,
}

#[derive(Default)]
struct GateState {
    low: usize,
    revoking: bool,
}

impl Default for LowGate {
    fn default() -> Self {
        Self::new()
    }
}

impl LowGate {
    pub const fn new() -> Self {
        LowGate {
            st: std::sync::Mutex::new(GateState {
                low: 0,
                revoking: false,
            }),
            cv: std::sync::Condvar::new(),
        }
    }

    pub fn global() -> &'static LowGate {
        static G: LowGate = LowGate::new();
        &G
    }

    fn state(&self) -> std::sync::MutexGuard<'_, GateState> {
        self.st.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn enter_low(&'static self) -> LowGuard {
        let mut s = self.state();
        while s.revoking {
            s = self.cv.wait(s).unwrap_or_else(|e| e.into_inner());
        }
        s.low += 1;
        LowGuard(self)
    }

    pub fn live(&self) -> usize {
        self.state().low
    }

    pub fn quiet(&self, wait: std::time::Duration) -> Option<Quiet<'_>> {
        let until = std::time::Instant::now() + wait;
        let mut s = self.state();
        while s.low > 0 || s.revoking {
            let left = until.checked_duration_since(std::time::Instant::now())?;
            s = self
                .cv
                .wait_timeout(s, left)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
        s.revoking = true;
        Some(Quiet {
            _g: RevokeGuard(self),
        })
    }

    #[cfg_attr(not(windows), allow(dead_code))]
    fn try_revoke(&self) -> Option<RevokeGuard<'_>> {
        let mut s = self.state();
        if s.low > 0 || s.revoking {
            return None;
        }
        s.revoking = true;
        Some(RevokeGuard(self))
    }
}

pub struct LowGuard(&'static LowGate);

impl Drop for LowGuard {
    fn drop(&mut self) {
        self.0.state().low -= 1;
        self.0.cv.notify_all();
    }
}

pub struct Quiet<'a> {
    _g: RevokeGuard<'a>,
}

struct RevokeGuard<'a>(&'a LowGate);

impl Drop for RevokeGuard<'_> {
    fn drop(&mut self) {
        self.0.state().revoking = false;
        self.0.cv.notify_all();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mark {
    Labels,
    Clean,
}

impl Mark {
    pub fn as_str(self) -> &'static str {
        match self {
            Mark::Labels => "labels",
            Mark::Clean => "clean",
        }
    }

    pub fn parse(s: &str) -> Option<Mark> {
        match s {
            "labels" => Some(Mark::Labels),
            "clean" => Some(Mark::Clean),
            _ => None,
        }
    }
}

type Marks = std::collections::HashMap<PathBuf, (Mark, String)>;

fn marks() -> std::sync::MutexGuard<'static, Marks> {
    static M: std::sync::OnceLock<std::sync::Mutex<Marks>> = std::sync::OnceLock::new();
    M.get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

fn repo_ident(service: &Path) -> Option<String> {
    #[cfg(windows)]
    {
        win::ident(service).ok()
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata(service)
            .ok()
            .map(|m| format!("{:x}-{:x}", m.dev(), m.ino()))
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = service;
        None
    }
}

pub fn mark_key(repo: &Path) -> Result<String, String> {
    Ok(key(&common_of(repo)?).to_string_lossy().into_owned())
}

pub fn set_mark(repo: &Path, m: Option<Mark>) -> Result<(), String> {
    let s = common_of(repo)?;
    mark_service(&s, m);
    Ok(())
}

pub fn load_mark(repo: &Path, text: Option<&str>) -> Result<(), String> {
    let s = common_of(repo)?;
    let k = key(&s);
    let now = repo_ident(&s);
    let got = text.and_then(|t| {
        let (m, id) = t.split_once(' ')?;
        let m = Mark::parse(m)?;
        (now.as_deref() == Some(id)).then(|| (m, id.to_string()))
    });
    let mut g = marks();
    match got {
        Some(v) => {
            g.insert(k, v);
        }
        None => {
            g.remove(&k);
        }
    }
    Ok(())
}

pub fn mark_record(repo: &Path) -> Option<String> {
    let s = common_of(repo).ok()?;
    let m = service_mark(&s)?;
    let id = repo_ident(&s)?;
    Some(format!("{} {id}", m.as_str()))
}

pub fn forget_mark(k: &str) {
    marks().remove(Path::new(k));
}

pub fn mark_of(repo: &Path) -> Option<Mark> {
    common_of(repo).ok().and_then(|s| service_mark(&s))
}

fn mark_service(service: &Path, m: Option<Mark>) {
    let k = key(service);
    let v = m.and_then(|m| Some((m, repo_ident(service)?)));
    let mut g = marks();
    match v {
        Some(v) => {
            g.insert(k, v);
        }
        None => {
            g.remove(&k);
        }
    }
}

fn service_mark(service: &Path) -> Option<Mark> {
    let k = key(service);
    let now = repo_ident(service);
    let mut g = marks();
    let (m, id) = g.get(&k)?;
    if now.as_deref() == Some(id.as_str()) {
        return Some(*m);
    }
    g.remove(&k);
    None
}

#[cfg_attr(not(windows), allow(dead_code))]
const REVOKE_PASSES: usize = 6;

#[derive(Debug, PartialEq, Eq)]
pub enum Revoke {
    Nothing,
    Done(String),
    Deferred(String),
    Problem(String),
}

impl Revoke {
    pub fn notice(self) -> Option<String> {
        match self {
            Revoke::Nothing => None,
            Revoke::Done(s) | Revoke::Deferred(s) | Revoke::Problem(s) => Some(s),
        }
    }
}

pub fn revoke_shared(repo: &Path) -> Revoke {
    revoke_shared_in(LowGate::global(), repo)
}

pub fn revoke_shared_in(gate: &LowGate, repo: &Path) -> Revoke {
    #[cfg(not(windows))]
    {
        let _ = (gate, repo);
        Revoke::Nothing
    }
    #[cfg(windows)]
    {
        let service = match common_of(repo) {
            Ok(s) => s,
            Err(e) => {
                return Revoke::Problem(crate::t!(
                    "서비스 저장소 {repo}: {e}",
                    repo = repo.display(),
                    e = e
                ));
            }
        };
        let refused = |why: String| {
            Revoke::Problem(crate::t!(
                "서비스 저장소 {repo}: 그 서비스의 명령 실행 역할은 명령 실행 없이 뜬다. {why}",
                repo = repo.display(),
                why = why
            ))
        };
        let tops_low = shared_low(&service).is_some();
        match service_mark(&service) {
            Some(Mark::Clean) if !tops_low => {
                return alternates_note(&service).map_or(Revoke::Nothing, refused);
            }
            Some(Mark::Labels) if !tops_low => {
                return match shared_plant(&service) {
                    Some(why) => refused(why),
                    None => {
                        mark_service(&service, Some(Mark::Clean));
                        Revoke::Nothing
                    }
                };
            }
            _ => {}
        }
        mark_service(&service, None);
        let Some(_closed) = gate.try_revoke() else {
            return Revoke::Deferred(crate::t!(
                "서비스 저장소 {repo}: 공용 git 자리를 끝까지 거두지 못하고 미뤘습니다(Dendra가 띄운 명령 실행 역할의 프로세스가 \
                 {n}개 살아 있어, 거두는 동안 그것이 새로 만드는 것을 다 거둘 수 없습니다). 그 프로세스가 모두 끝나면(턴이 \
                 끝날 때, 카드를 만들 때, Dendra를 다시 시작할 때) 다시 거둡니다. 그때까지 이 서비스의 명령 실행 역할은 \
                 명령 실행 없이 뜹니다.",
                repo = repo.display(),
                n = gate.live()
            ));
        };
        let dirs: Vec<PathBuf> = shared_dirs(&service)
            .into_iter()
            .filter(|d| std::fs::symlink_metadata(d).is_ok())
            .collect();
        let mut n = 0usize;
        let mut with_root = false;
        let mut converged = false;
        let mut left = win::Left::default();
        for _ in 0..REVOKE_PASSES {
            left = win::Left::default();
            let mut k = 0;
            for d in &dirs {
                k += win::clear_tree(d, with_root, &mut left);
            }
            n += k;
            if !left.errors.is_empty() {
                break;
            }
            if k == 0 && (with_root || shared_low(&service).is_none()) {
                converged = shared_low(&service).is_none();
                break;
            }
            if k == 0 {
                with_root = true;
            }
        }
        if let Some((p, e)) = left.errors.first() {
            let head = crate::t!(
                "Low 레이블을 다 거두지 못했다(맨 위는 Low로 남기고 다음에 다시 거둔다. 못 거둔 곳 {n}개): {path}: {e}",
                n = left.errors.len(),
                path = p.display(),
                e = e
            );
            return refused(if denied(e) {
                format!("{head}. {}", rights_note(p))
            } else {
                format!(
                    "{head}. {}",
                    crate::t!("그 폴더의 권한을 확인한다(사람의 git이 읽고 쓸 수 있어야 한다)")
                )
            });
        }
        if !converged {
            return refused(crate::t!(
                "Low 레이블을 {passes}번 훑어도 새로 생기는 것이 있어 다 거두지 못했다(맨 위는 Low로 남긴다). Dendra \
                 밖의 낮은 무결성 프로세스가 그 자리에 쓰고 있을 수 있다. 그 프로그램을 끝내고 Dendra를 다시 시작한다",
                passes = REVOKE_PASSES
            ));
        }
        if let Some(l) = left.links.first() {
            mark_service(&service, Some(Mark::Labels));
            let mut why = crate::t!(
                "Low 레이블은 링크를 빼고 모두 거뒀다({n}곳. 링크는 따라가지 않고 그대로 두어, 지금 Low가 바꿀 수 있는 곳은 \
                 링크 너머뿐이다. 링크 {links}개). {note}",
                n = n,
                links = left.links.len(),
                note = link_note(l)
            );
            if let Some(a) = alternates_note(&service) {
                why = format!("{why} {a}");
            }
            return refused(why);
        }
        if let Some(why) = shared_plant(&service) {
            mark_service(&service, Some(Mark::Labels));
            return refused(why);
        }
        mark_service(&service, Some(Mark::Clean));
        revoked_note(repo, n).map_or(Revoke::Nothing, Revoke::Done)
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
fn revoked_note(repo: &Path, n: usize) -> Option<String> {
    (n > 0).then(|| {
        crate::t!(
            "서비스 저장소 {repo}의 공용 git 자리(objects, refs\\heads\\dendra)에서 예전 판이 준 Low 레이블을 거뒀습니다({n}곳). \
             그동안 명령 실행 역할의 에이전트가 공용 객체를 바꿨을 수 있으니 그 저장소에서 `git fsck --full`로 \
             한 번 확인하십시오(이름과 내용이 다른 객체, 빠진 객체, commit-graph 이상을 잡습니다. 거둔 뒤로는 에이전트가 \
             그 파일을 새로 열어 바꾸지 못합니다). fsck가 깨끗하면 이어서 `git repack -a -d`로 pack과 그 색인(`.idx`, \
             `.bitmap`, `multi-pack-index`)을 새로 쓰십시오(fsck는 `.bitmap`을 보지 않습니다).",
            repo = repo.display(),
            n = n
        )
    })
}

fn admin_text(admin: &Path, common: &Path) -> OsString {
    if cfg!(windows) && ref_store(common) {
        admin.to_string_lossy().replace('\\', "/").into()
    } else {
        admin.as_os_str().to_owned()
    }
}

fn medium_common(common: &Path) -> Result<(), String> {
    if cfg!(windows) && label(common) != Some(Level::Medium) {
        return Err(format!(
            "저장소의 git 폴더를 Low 프로세스가 쓸 수 있어 git을 부르지 않습니다: {}",
            common.display()
        ));
    }
    Ok(())
}

fn closed_vars(common: &Path) -> Vec<(String, OsString)> {
    let mut v: Vec<(String, OsString)> = vec![
        ("GIT_ATTR_SOURCE".into(), empty_tree(common).into()),
        (
            "GIT_CONFIG_COUNT".into(),
            LOW_TREE_CONFIG.len().to_string().into(),
        ),
    ];
    for (i, (k, val)) in LOW_TREE_CONFIG.iter().enumerate() {
        v.push((format!("GIT_CONFIG_KEY_{i}"), (*k).into()));
        v.push((format!("GIT_CONFIG_VALUE_{i}"), (*val).into()));
    }
    v
}

pub fn relink(top: &Path) -> Result<bool, String> {
    real_top(top)?;
    if !cfg!(windows) || label(top) == Some(Level::Medium) {
        return Ok(false);
    }
    let k = folded(&own_path(top));
    let Some((t, g, hold)) = find(top)?
        .filter(|e| e.at == k)
        .and_then(|e| Some((e.top, e.dirs?, e.hold)))
    else {
        return Err(format!(
            "Low 프로세스가 쓸 수 있는 worktree인데 Dendra 기록이 없어 다시 잇지 않는다: {}",
            top.display()
        ));
    };
    let slash = |p: &Path| p.to_string_lossy().replace('\\', "/");
    match hold {
        Hold::Noted => replace_file(&t.join(".git"), &format!("gitdir: {}\n", slash(&g.admin)))?,
        _ => hold_by(&t, g.clone(), true)?,
    }
    replace_file(
        &g.admin.join("gitdir"),
        &format!("{}\n", slash(&t.join(".git"))),
    )?;
    Ok(true)
}

pub fn clear_held(top: &Path) -> Result<bool, String> {
    let Some(e) = ready(top, false)?.filter(|e| e.at == folded(&own_path(top))) else {
        return Ok(false);
    };
    if !matches!(e.hold, Hold::On(_)) {
        return Ok(false);
    }
    let fail = |p: &Path, e: std::io::Error| {
        crate::t!("지우지 못함: {path}: {e}", path = p.display(), e = e)
    };
    for c in std::fs::read_dir(&e.top).map_err(|x| fail(&e.top, x))? {
        let c = c.map_err(|x| fail(&e.top, x))?;
        if c.file_name().eq_ignore_ascii_case(".git") {
            continue;
        }
        let p = c.path();
        let m = std::fs::symlink_metadata(&p).map_err(|x| fail(&p, x))?;
        if is_link(&m) {
            std::fs::remove_dir(&p).or_else(|_| std::fs::remove_file(&p))
        } else if m.is_dir() {
            std::fs::remove_dir_all(&p)
        } else {
            remove_file(&p)
        }
        .map_err(|x| fail(&p, x))?;
    }
    let dirs = e.dirs.clone();
    drop(e.hold);
    let_go(&e.top);
    let dot = e.top.join(".git");
    #[cfg(windows)]
    let gone = win::delete_at(&dot);
    #[cfg(not(windows))]
    let gone = remove_file(&dot);
    let gone = gone
        .map_err(|x| fail(&dot, x))
        .and_then(|()| std::fs::remove_dir(&e.top).map_err(|x| fail(&e.top, x)));
    if let (Err(_), Some(d)) = (&gone, dirs) {
        let _ = hold_by(&e.top, d, true);
    }
    gone.map(|()| true)
}

fn remove_file(p: &Path) -> std::io::Result<()> {
    std::fs::remove_file(p).or_else(|e| {
        let mut perm = std::fs::symlink_metadata(p)?.permissions();
        if !perm.readonly() {
            return Err(e);
        }
        #[allow(clippy::permissions_set_readonly_false)]
        perm.set_readonly(false);
        std::fs::set_permissions(p, perm)?;
        std::fs::remove_file(p)
    })
}

pub fn only_dot_git(top: &Path) -> bool {
    let held = find(top)
        .ok()
        .flatten()
        .is_some_and(|e| e.at == folded(&own_path(top)) && matches!(e.hold, Hold::On(_)));
    held && std::fs::read_dir(top)
        .is_ok_and(|mut d| d.all(|c| c.is_ok_and(|c| c.file_name().eq_ignore_ascii_case(".git"))))
}

pub(crate) fn replace_file(p: &Path, text: &str) -> Result<(), String> {
    use std::io::Write;
    match std::fs::symlink_metadata(p) {
        Ok(m) if m.is_dir() => {
            return Err(format!("파일 자리에 폴더가 있음: {}", p.display()));
        }
        Ok(_) => std::fs::remove_file(p)
            .or_else(|_| std::fs::remove_dir(p))
            .map_err(|e| format!("지우지 못함: {}: {e}", p.display()))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("읽지 못함: {}: {e}", p.display())),
    }
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(p)
        .and_then(|mut f| f.write_all(text.as_bytes()))
        .map_err(|e| format!("쓰지 못함: {}: {e}", p.display()))
}

mod pin;

#[cfg(windows)]
mod win {
    use super::Level;
    use std::io;
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Path, PathBuf};
    use std::ptr;

    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE, LocalFree};
    use windows_sys::Win32::Security::Authorization::{
        ConvertSecurityDescriptorToStringSecurityDescriptorW,
        ConvertStringSecurityDescriptorToSecurityDescriptorW, GetNamedSecurityInfoW,
        GetSecurityInfo, SDDL_REVISION_1, SE_FILE_OBJECT, SetNamedSecurityInfoW,
    };
    use windows_sys::Win32::Security::{
        ACL, GetSecurityDescriptorSacl, LABEL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR,
        SECURITY_ATTRIBUTES, SetKernelObjectSecurity,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, CREATE_NEW, CreateFileW, DELETE, FILE_ATTRIBUTE_DIRECTORY,
        FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_REPARSE_POINT,
        FILE_DISPOSITION_INFO, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
        FILE_READ_ATTRIBUTES, FILE_READ_DATA, FILE_RENAME_INFO, FILE_SHARE_DELETE, FILE_SHARE_READ,
        FILE_SHARE_WRITE, FILE_WRITE_DATA, FileDispositionInfo, FileRenameInfoEx,
        GetFileInformationByHandle, GetFinalPathNameByHandleW, OPEN_EXISTING, READ_CONTROL,
        SYNCHRONIZE, SetFileInformationByHandle, WRITE_OWNER, WriteFile,
    };

    fn wide(p: &Path) -> Vec<u16> {
        const BS: u16 = b'\\' as u16;
        let raw: Vec<u16> = p
            .as_os_str()
            .encode_wide()
            .map(|c| if c == u16::from(b'/') { BS } else { c })
            .collect();
        let prefix: &str = if raw.starts_with(&[BS, BS, u16::from(b'?'), BS])
            || raw.starts_with(&[BS, BS, u16::from(b'.'), BS])
        {
            ""
        } else if raw.starts_with(&[BS, BS]) {
            "\\\\?\\UNC"
        } else if raw.get(1) == Some(&u16::from(b':')) {
            "\\\\?\\"
        } else {
            ""
        };
        let skip = if prefix.ends_with("UNC") { 1 } else { 0 };
        prefix
            .encode_utf16()
            .chain(raw.into_iter().skip(skip))
            .chain(Some(0))
            .collect()
    }

    pub fn set_label(path: &Path, level: Option<Level>) -> io::Result<()> {
        set_sddl(
            path,
            match level {
                Some(Level::Low) => "S:(ML;OICI;NW;;;LW)",
                Some(Level::Medium) => "S:(ML;OICI;NW;;;ME)",
                None => "S:",
            },
        )
    }

    pub fn set_sddl(path: &Path, sddl: &str) -> io::Result<()> {
        let text: Vec<u16> = sddl.encode_utf16().chain(Some(0)).collect();
        let mut sd: PSECURITY_DESCRIPTOR = ptr::null_mut();
        let ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                text.as_ptr(),
                SDDL_REVISION_1,
                &mut sd,
                ptr::null_mut(),
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut present = 0;
        let mut defaulted = 0;
        let mut sacl: *mut ACL = ptr::null_mut();
        let ok = unsafe { GetSecurityDescriptorSacl(sd, &mut present, &mut sacl, &mut defaulted) };
        let result = if ok == 0 {
            Err(io::Error::last_os_error())
        } else {
            let name = wide(path);
            let r = unsafe {
                SetNamedSecurityInfoW(
                    name.as_ptr(),
                    SE_FILE_OBJECT,
                    LABEL_SECURITY_INFORMATION,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    ptr::null(),
                    sacl,
                )
            };
            if r == 0 {
                Ok(())
            } else {
                Err(io::Error::from_raw_os_error(r as i32))
            }
        };
        unsafe { LocalFree(sd) };
        result
    }

    #[derive(Default)]
    pub struct Left {
        pub links: Vec<PathBuf>,
        pub errors: Vec<(PathBuf, io::Error)>,
    }

    struct Handle(HANDLE);

    impl Drop for Handle {
        fn drop(&mut self) {
            unsafe { CloseHandle(self.0) };
        }
    }

    const READ: u32 = READ_CONTROL;
    const RELABEL: u32 = READ_CONTROL | WRITE_OWNER;

    /// `BACKUP_SEMANTICS`).
    fn open_self(p: &Path, access: u32) -> io::Result<Handle> {
        open_with(
            p,
            access,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
        )
    }

    fn open_with(p: &Path, access: u32, share: u32) -> io::Result<Handle> {
        let name = wide(p);
        let h = unsafe {
            CreateFileW(
                name.as_ptr(),
                access,
                share,
                ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS,
                ptr::null_mut(),
            )
        };
        if h == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        Ok(Handle(h))
    }

    pub fn own_final(p: &Path) -> io::Result<PathBuf> {
        final_of(&open_self(p, 0)?)
    }

    fn final_of(h: &Handle) -> io::Result<PathBuf> {
        let mut buf = vec![0u16; 512];
        loop {
            let n = unsafe { GetFinalPathNameByHandleW(h.0, buf.as_mut_ptr(), buf.len() as u32, 0) }
                as usize;
            if n == 0 {
                return Err(io::Error::last_os_error());
            }
            if n < buf.len() {
                buf.truncate(n);
                return Ok(PathBuf::from(std::ffi::OsString::from_wide(&buf)));
            }
            buf.resize(n + 1, 0);
        }
    }

    fn open_checked(p: &Path, top: &Path, access: u32) -> io::Result<Option<Handle>> {
        let h = open_self(p, access)?;
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        if unsafe { GetFileInformationByHandle(h.0, &mut info) } == 0 {
            return Err(io::Error::last_os_error());
        }
        if info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Ok(None);
        }
        Ok(final_of(&h)?.starts_with(top).then_some(h))
    }

    /// [`super::medium_folder`].
    pub fn medium_folder(p: &Path) -> bool {
        let Ok(h) = open_self(p, READ_CONTROL) else {
            return false;
        };
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        if unsafe { GetFileInformationByHandle(h.0, &mut info) } == 0 {
            return false;
        }
        info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT == 0
            && info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0
            && level_of_handle(&h) == Level::Medium
    }

    pub fn ident(p: &Path) -> io::Result<String> {
        let name = wide(p);
        let h = unsafe {
            CreateFileW(
                name.as_ptr(),
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS,
                ptr::null_mut(),
            )
        };
        if h == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        ident_of(&Handle(h))
    }

    fn ident_of(h: &Handle) -> io::Result<String> {
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        if unsafe { GetFileInformationByHandle(h.0, &mut info) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(format!(
            "{:08x}-{:08x}{:08x}-{:08x}{:08x}",
            info.dwVolumeSerialNumber,
            info.nFileIndexHigh,
            info.nFileIndexLow,
            info.ftCreationTime.dwHighDateTime,
            info.ftCreationTime.dwLowDateTime
        ))
    }

    #[cfg(test)]
    pub fn accepts(p: &Path, root: &Path) -> io::Result<bool> {
        let top = final_of(&open_self(root, READ)?)?;
        Ok(open_checked(p, &top, RELABEL)?.is_some())
    }

    pub fn can_relabel(p: &Path) -> io::Result<()> {
        let name = wide(p);
        let h = unsafe {
            CreateFileW(
                name.as_ptr(),
                RELABEL,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS,
                ptr::null_mut(),
            )
        };
        if h == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        drop(Handle(h));
        Ok(())
    }

    fn clear_handle(h: &Handle) -> io::Result<bool> {
        if level_of_handle(h) == Level::Medium {
            return Ok(false);
        }
        set_handle(h, "S:")?;
        Ok(true)
    }

    fn set_handle(h: &Handle, sddl: &str) -> io::Result<()> {
        let sd = Sd::parse(sddl)?;
        if unsafe { SetKernelObjectSecurity(h.0, LABEL_SECURITY_INFORMATION, sd.0) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    struct Sd(PSECURITY_DESCRIPTOR);

    impl Sd {
        fn parse(sddl: &str) -> io::Result<Sd> {
            let text: Vec<u16> = sddl.encode_utf16().chain(Some(0)).collect();
            let mut sd: PSECURITY_DESCRIPTOR = ptr::null_mut();
            let ok = unsafe {
                ConvertStringSecurityDescriptorToSecurityDescriptorW(
                    text.as_ptr(),
                    SDDL_REVISION_1,
                    &mut sd,
                    ptr::null_mut(),
                )
            };
            if ok == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(Sd(sd))
        }
    }

    impl Drop for Sd {
        fn drop(&mut self) {
            unsafe { LocalFree(self.0) };
        }
    }

    pub const PIN_TMP: &str = ".dendra-pin-";

    pub struct Held {
        h: Handle,
        low: bool,
    }

    unsafe impl Send for Held {}
    unsafe impl Sync for Held {}

    impl Drop for Held {
        fn drop(&mut self) {
            if self.low {
                let _ = set_handle(&self.h, "S:(ML;;NW;;;LW)");
            }
        }
    }

    impl Held {
        pub fn keep_medium(mut self) -> Held {
            self.low = false;
            self
        }
    }

    #[cfg(test)]
    impl Held {
        pub fn crash(mut self) {
            self.low = false;
        }
    }

    pub fn put_held(dir: &Path, name: &str, bytes: &[u8], low: bool) -> io::Result<Held> {
        use std::os::windows::fs::MetadataExt;
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let at = dir.join(name);
        let hidden = std::fs::symlink_metadata(&at)
            .is_ok_and(|m| m.file_attributes() & FILE_ATTRIBUTE_HIDDEN != 0);
        for e in std::fs::read_dir(dir)?.flatten() {
            if e.file_name().to_string_lossy().starts_with(PIN_TMP) {
                let _ = std::fs::remove_file(e.path());
            }
        }
        let tmp = dir.join(format!(
            "{PIN_TMP}{}-{}",
            std::process::id(),
            N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        let new = create_held(&tmp, hidden, low)?;
        let made = (|| {
            in_place(&new, &tmp)?;
            if level_of_handle(&new) != Level::Medium {
                return Err(io::Error::other(crate::t!(
                    "새로 만든 파일이 보통 무결성 수준이 아님"
                )));
            }
            write_all(&new, bytes)?;
            retry(|| rename_over(&new, &at))?;
            ident_of(&new)
        })();
        let id = match made {
            Ok(id) => id,
            Err(e) => {
                let gone = FILE_DISPOSITION_INFO { DeleteFile: 1 };
                unsafe {
                    SetFileInformationByHandle(
                        new.0,
                        FileDispositionInfo,
                        (&raw const gone).cast(),
                        size_of::<FILE_DISPOSITION_INFO>() as u32,
                    )
                };
                return Err(e);
            }
        };
        drop(new);
        let mut held = Held {
            h: retry(|| {
                open_with(
                    &at,
                    FILE_READ_DATA
                        | FILE_READ_ATTRIBUTES
                        | READ_CONTROL
                        | SYNCHRONIZE
                        | if low { WRITE_OWNER } else { 0 },
                    FILE_SHARE_READ,
                )
            })?,
            low: false,
        };
        in_place(&held.h, &at)?;
        if ident_of(&held.h)? != id {
            return Err(io::Error::other(crate::t!("쥐는 사이에 다른 파일로 바뀜")));
        }
        held.low = low;
        Ok(held)
    }

    fn create_held(p: &Path, hidden: bool, medium: bool) -> io::Result<Handle> {
        let sd = if medium {
            Some(Sd::parse("S:(ML;;NW;;;ME)")?)
        } else {
            None
        };
        let sa = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd.as_ref().map_or(ptr::null_mut(), |s| s.0),
            bInheritHandle: 0,
        };
        let name = wide(p);
        let h = unsafe {
            CreateFileW(
                name.as_ptr(),
                FILE_WRITE_DATA | FILE_READ_ATTRIBUTES | READ_CONTROL | DELETE | SYNCHRONIZE,
                FILE_SHARE_READ,
                &sa,
                CREATE_NEW,
                FILE_FLAG_OPEN_REPARSE_POINT
                    | if hidden {
                        FILE_ATTRIBUTE_HIDDEN
                    } else {
                        FILE_ATTRIBUTE_NORMAL
                    },
                ptr::null_mut(),
            )
        };
        if h == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        Ok(Handle(h))
    }

    pub fn delete_at(p: &Path) -> io::Result<()> {
        let h = retry(|| open_self(p, DELETE | FILE_READ_ATTRIBUTES | SYNCHRONIZE))?;
        in_place(&h, p)?;
        let gone = FILE_DISPOSITION_INFO { DeleteFile: 1 };
        let ok = unsafe {
            SetFileInformationByHandle(
                h.0,
                FileDispositionInfo,
                (&raw const gone).cast(),
                size_of::<FILE_DISPOSITION_INFO>() as u32,
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    fn in_place(h: &Handle, p: &Path) -> io::Result<()> {
        let at = crate::paths::strip_verbatim(final_of(h)?);
        if super::same_text(&at.to_string_lossy(), &p.to_string_lossy()) {
            return Ok(());
        }
        Err(io::Error::other(format!(
            "{} -> {}",
            p.display(),
            at.display()
        )))
    }

    fn write_all(h: &Handle, bytes: &[u8]) -> io::Result<()> {
        let mut n = 0u32;
        let ok = unsafe {
            WriteFile(
                h.0,
                bytes.as_ptr(),
                bytes.len() as u32,
                &mut n,
                ptr::null_mut(),
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        if n as usize != bytes.len() {
            return Err(io::ErrorKind::WriteZero.into());
        }
        Ok(())
    }

    fn rename_over(h: &Handle, to: &Path) -> io::Result<()> {
        // FILE_RENAME_FLAG_REPLACE_IF_EXISTS | POSIX_SEMANTICS | IGNORE_READONLY_ATTRIBUTE
        const FLAGS: u32 = 0x1 | 0x2 | 0x40;
        let mut name = wide(to);
        name.pop();
        let at = std::mem::offset_of!(FILE_RENAME_INFO, FileName);
        let len = (at + name.len() * 2 + 2).max(size_of::<FILE_RENAME_INFO>());
        let mut buf = vec![0u64; len.div_ceil(8)];
        let info = buf.as_mut_ptr().cast::<FILE_RENAME_INFO>();
        let ok = unsafe {
            (*info).Anonymous.Flags = FLAGS;
            (*info).RootDirectory = ptr::null_mut();
            (*info).FileNameLength = (name.len() * 2) as u32;
            ptr::copy_nonoverlapping(
                name.as_ptr(),
                buf.as_mut_ptr().cast::<u8>().add(at).cast::<u16>(),
                name.len(),
            );
            SetFileInformationByHandle(h.0, FileRenameInfoEx, buf.as_ptr().cast(), len as u32)
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    fn retry<T>(mut f: impl FnMut() -> io::Result<T>) -> io::Result<T> {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(2);
        loop {
            match f() {
                Err(e)
                    if matches!(e.raw_os_error(), Some(5 | 32))
                        && std::time::Instant::now() < until =>
                {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
                r => return r,
            }
        }
    }

    fn level_of_handle(h: &Handle) -> Level {
        let mut sd: PSECURITY_DESCRIPTOR = ptr::null_mut();
        let r = unsafe {
            GetSecurityInfo(
                h.0,
                SE_FILE_OBJECT,
                LABEL_SECURITY_INFORMATION,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
                &mut sd,
            )
        };
        if r != 0 {
            return Level::Low;
        }
        level_of_sd(sd, true)
    }

    pub fn clear_tree(root: &Path, with_root: bool, left: &mut Left) -> usize {
        let top = match open_self(root, READ).and_then(|h| final_of(&h)) {
            Ok(t) => t,
            Err(e) => {
                left.errors.push((root.to_path_buf(), e));
                return 0;
            }
        };
        let mut n = 0;
        let mut stack = vec![(root.to_path_buf(), false)];
        while let Some((p, below_done)) = stack.pop() {
            let h = match open_checked(&p, &top, READ) {
                Ok(Some(h)) => h,
                Ok(None) => {
                    left.links.push(p);
                    continue;
                }
                Err(e) => {
                    left.errors.push((p, e));
                    continue;
                }
            };
            if !below_done {
                let is_dir = match std::fs::symlink_metadata(&p) {
                    Ok(m) => m.is_dir() && !super::is_link(&m),
                    Err(e) => {
                        left.errors.push((p, e));
                        continue;
                    }
                };
                if is_dir {
                    match std::fs::read_dir(&p) {
                        Ok(rd) => {
                            stack.push((p.clone(), true));
                            for e in rd {
                                match e {
                                    Ok(e) => stack.push((e.path(), false)),
                                    Err(err) => left.errors.push((p.clone(), err)),
                                }
                            }
                        }
                        Err(e) => left.errors.push((p, e)),
                    }
                    continue;
                }
            }
            if p == root && !with_root {
                continue;
            }
            if level_of_handle(&h) == Level::Medium {
                continue;
            }
            drop(h);
            let h = match open_checked(&p, &top, RELABEL) {
                Ok(Some(h)) => h,
                Ok(None) => {
                    left.links.push(p);
                    continue;
                }
                Err(e) => {
                    left.errors.push((p, e));
                    continue;
                }
            };
            match clear_handle(&h) {
                Ok(true) => n += 1,
                Ok(false) => {}
                Err(e) => left.errors.push((p, e)),
            }
        }
        n
    }

    pub fn get_label(path: &Path, held: bool) -> Level {
        let name = wide(path);
        let mut sd: PSECURITY_DESCRIPTOR = ptr::null_mut();
        let r = unsafe {
            GetNamedSecurityInfoW(
                name.as_ptr(),
                SE_FILE_OBJECT,
                LABEL_SECURITY_INFORMATION,
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
                ptr::null_mut(),
                &mut sd,
            )
        };
        if r != 0 {
            return Level::Low;
        }
        level_of_sd(sd, held)
    }

    fn level_of_sd(sd: PSECURITY_DESCRIPTOR, held: bool) -> Level {
        let mut s: *mut u16 = ptr::null_mut();
        let ok = unsafe {
            ConvertSecurityDescriptorToStringSecurityDescriptorW(
                sd,
                SDDL_REVISION_1,
                LABEL_SECURITY_INFORMATION,
                &mut s,
                ptr::null_mut(),
            )
        };
        let text = if ok == 0 {
            None
        } else {
            let t = unsafe {
                let mut n = 0;
                while *s.add(n) != 0 {
                    n += 1;
                }
                String::from_utf16_lossy(std::slice::from_raw_parts(s, n))
            };
            unsafe { LocalFree(s.cast()) };
            Some(t)
        };
        unsafe { LocalFree(sd) };
        text.map_or(Level::Low, |t| {
            if held {
                parse_held(&t)
            } else {
                parse_label(&t)
            }
        })
    }

    pub fn parse_label(sddl: &str) -> Level {
        parse(sddl, false)
    }

    pub fn parse_held(sddl: &str) -> Level {
        parse(sddl, true)
    }

    fn parse(sddl: &str, held: bool) -> Level {
        for ace in sddl.split('(').skip(1) {
            let ace = ace.trim_end_matches([')', ' ']);
            let f: Vec<&str> = ace.split(';').collect();
            if f.len() < 6 || f[0] != "ML" {
                continue;
            }
            if f[1].contains("IO") && !held {
                continue;
            }
            let low =
                !matches!(rid(f[5].trim_end_matches(')')), Some(r) if r >= crate::proc::MEDIUM_RID);
            if low {
                return Level::Low;
            }
            if !held {
                return Level::Medium;
            }
        }
        Level::Medium
    }

    fn rid(sid: &str) -> Option<u32> {
        match sid.to_ascii_uppercase().as_str() {
            "LW" => Some(0x1000),
            "ME" => Some(0x2000),
            "MP" => Some(0x2100),
            "HI" => Some(0x3000),
            "SI" => Some(0x4000),
            s => {
                let n = s.strip_prefix("S-1-16-")?;
                if let Some(h) = n.strip_prefix("0X") {
                    u32::from_str_radix(h, 16).ok()
                } else {
                    n.parse().ok()
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;

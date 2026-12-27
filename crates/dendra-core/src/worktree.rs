use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::git::{self, Opts};
use crate::paths;
use crate::t;

mod card;
pub mod putin;
pub use card::{import, service_of};

const LOOK: Duration = Duration::from_secs(20);
const WRITE: Duration = Duration::from_secs(300);

const SERVICE_DIR_MAX: usize = 24;
const CARD_DIR_SLUG_MAX: usize = 20;
const BRANCH_SLUG_MAX: usize = 30;

fn look(dir: &Path, args: &[&str]) -> Result<String, String> {
    git::text(dir, args, &Opts::new(LOOK).read_only())
}

fn in_repo(
    repo: &Path,
    args: &[&str],
    timeout: Duration,
    read_only: bool,
    checkout: bool,
) -> Result<String, String> {
    let mut o = Opts::new(timeout).env(crate::isolate::repo_env(repo, checkout)?);
    if read_only {
        o = o.read_only();
    }
    git::text(repo, args, &o)
}

fn look_repo(repo: &Path, args: &[&str]) -> Result<String, String> {
    in_repo(repo, args, LOOK, true, false)
}

fn look_kept(repo: &Path, args: &[&str]) -> Result<String, String> {
    let o = Opts::new(LOOK)
        .env(crate::isolate::repo_env(repo, false)?)
        .read_only();
    git::text_kept(repo, args, &o)
}

fn write_repo(repo: &Path, args: &[&str]) -> Result<String, String> {
    in_repo(repo, args, WRITE, false, false)
}

fn not_reserved(name: String) -> String {
    let lower = name.to_ascii_lowercase();
    let reserved = ["con", "prn", "aux", "nul"].contains(&lower.as_str())
        || ((lower.starts_with("com") || lower.starts_with("lpt"))
            && lower.len() == 4
            && lower.as_bytes()[3].is_ascii_digit());
    if reserved { format!("{name}-") } else { name }
}

fn cut(s: &str, max: usize) -> String {
    let c: String = s.chars().take(max).collect();
    c.trim_matches(['-', '.']).to_string()
}

pub fn service_dir(service: &str) -> String {
    service_dir_cut(service, SERVICE_DIR_MAX)
}

fn service_dir_cut(service: &str, max: usize) -> String {
    let s = cut(&crate::board::slug(service), max);
    if s.is_empty() {
        "service".into()
    } else {
        not_reserved(s)
    }
}

pub fn card_dir(number: u32, title: &str) -> String {
    card_dir_cut(number, title, CARD_DIR_SLUG_MAX)
}

fn card_dir_cut(number: u32, title: &str, max: usize) -> String {
    let s = cut(&crate::board::slug(title), max);
    if s.is_empty() {
        format!("{number:03}")
    } else {
        format!("{number:03}-{s}")
    }
}

pub fn folder(worktrees_root: &Path, service: &str, number: u32, title: &str) -> PathBuf {
    worktrees_root
        .join(service_dir(service))
        .join(card_dir(number, title))
}

pub fn admin_len(wt: &Path) -> Option<usize> {
    let m = crate::isolate::card_repo(wt)?;
    let name = wt.file_name()?;
    Some(m.join("worktrees").join(name).to_string_lossy().len())
}

pub fn folder_fit(
    worktrees_root: &Path,
    service: &str,
    number: u32,
    title: &str,
) -> Result<PathBuf, String> {
    let max = if cfg!(windows) {
        paths::GIT_DIR_MAX - paths::GIT_DIR_SPARE
    } else {
        usize::MAX
    };
    folder_within(worktrees_root, service, number, title, max)
}

#[doc(hidden)]
pub fn folder_within(
    worktrees_root: &Path,
    service: &str,
    number: u32,
    title: &str,
    max: usize,
) -> Result<PathBuf, String> {
    let fits = |p: &Path| admin_len(p).is_none_or(|n| n <= max);
    let full = folder(worktrees_root, service, number, title);
    if fits(&full) {
        return Ok(full);
    }
    let svc = service_dir(service);
    for n in (0..CARD_DIR_SLUG_MAX).rev() {
        let p = worktrees_root
            .join(&svc)
            .join(card_dir_cut(number, title, n));
        if fits(&p) {
            return Ok(p);
        }
    }
    let card = card_dir_cut(number, title, 0);
    for n in (1..SERVICE_DIR_MAX).rev() {
        let p = worktrees_root.join(service_dir_cut(service, n)).join(&card);
        if fits(&p) {
            return Ok(p);
        }
    }
    Err(t!(
        "데이터 폴더 경로가 길어 카드 {num}의 작업 폴더를 만들 수 없습니다. git은 {max}바이트(한글은 한 글자에 3바이트)가 \
         넘는 git 자리를 받지 않는데, 폴더 이름을 가장 짧게 줄여도 넘습니다: {root}. 더 짧은 데이터 폴더(예: C:\\Dendra)를 \
         쓰십시오. 데이터 폴더는 DENDRA_HOME 환경 변수나 --data-dir로 정합니다.",
        num = format!("{number:03}"),
        max = paths::GIT_DIR_MAX,
        root = worktrees_root.display()
    ))
}

pub fn branch_name(number: u32, title: &str) -> String {
    let mut s = String::new();
    for c in title.chars() {
        if c.is_ascii_alphanumeric() {
            s.push(c.to_ascii_lowercase());
        } else if !s.ends_with('-') {
            s.push('-');
        }
    }
    let s = cut(s.trim_matches('-'), BRANCH_SLUG_MAX);
    if s.is_empty() {
        format!("dendra/{number:03}")
    } else {
        format!("dendra/{number:03}-{s}")
    }
}

fn same_dir(a: &Path, b: &Path) -> bool {
    let fa = paths::final_path(a).unwrap_or_else(|_| a.to_path_buf());
    let fb = paths::final_path(b).unwrap_or_else(|_| b.to_path_buf());
    let (sa, sb) = (fa.to_string_lossy(), fb.to_string_lossy());
    if cfg!(windows) {
        sa.to_lowercase() == sb.to_lowercase()
    } else {
        sa == sb
    }
}

fn rev_parse_paths(dir: &Path, what: &[&str]) -> Result<Vec<PathBuf>, String> {
    let mut args = vec!["rev-parse", "--path-format=absolute"];
    args.extend_from_slice(what);
    Ok(look(dir, &args)?
        .lines()
        .map(|l| PathBuf::from(l.trim()))
        .collect())
}

pub fn repo_top(path: &Path) -> Result<PathBuf, String> {
    if !path.is_absolute() {
        return Err(t!(
            "저장소 경로는 절대 경로여야 합니다: {path}",
            path = path.display()
        ));
    }
    if !path.is_dir() {
        return Err(t!("저장소 폴더가 없습니다: {path}", path = path.display()));
    }
    let at_once = look(
        path,
        &[
            "rev-parse",
            "--is-inside-work-tree",
            "--path-format=absolute",
            "--show-toplevel",
            "--git-dir",
            "--git-common-dir",
        ],
    )
    .ok()
    .and_then(|out| {
        let mut l = out.lines().map(str::trim);
        (l.next() == Some("true")).then(|| l.map(PathBuf::from).collect::<Vec<_>>())
    })
    .filter(|p| p.len() == 3);
    let p = match at_once {
        Some(p) => p,
        None => top_paths(path)?,
    };
    let [top, git_dir, common] = p.as_slice() else {
        return Err(t!(
            "저장소 정보를 읽을 수 없습니다: {path}",
            path = path.display()
        ));
    };
    if !same_dir(git_dir, common) {
        return Err(t!(
            "{top}은(는) 다른 저장소의 worktree입니다. 원래 작업 트리의 폴더를 주십시오(저장소: {v}).",
            top = top.display(),
            v = common.parent().unwrap_or(common).display()
        ));
    }
    paths::final_path(top).map_err(|e| {
        t!(
            "저장소 폴더의 최종 경로를 얻을 수 없습니다: {top}: {e}",
            top = top.display(),
            e = e
        )
    })
}

fn top_paths(path: &Path) -> Result<Vec<PathBuf>, String> {
    let inside = look(path, &["rev-parse", "--is-inside-work-tree"]).map_err(|e| {
        t!(
            "git 작업 트리가 아닙니다: {path}. 코드 저장소의 폴더를 주십시오. ({e})",
            path = path.display(),
            e = e
        )
    })?;
    if inside.trim() != "true" {
        return Err(t!(
            "git 작업 트리가 아닙니다(bare 저장소이거나 .git 폴더 안입니다): {path}",
            path = path.display()
        ));
    }
    rev_parse_paths(path, &["--show-toplevel", "--git-dir", "--git-common-dir"])
}

fn common_dir(dir: &Path) -> Result<PathBuf, String> {
    rev_parse_paths(dir, &["--git-common-dir"])?
        .into_iter()
        .next()
        .ok_or_else(|| t!("git 폴더를 읽을 수 없습니다").to_string())
}

fn ref_exists(repo: &Path, full_ref: &str) -> bool {
    look_kept(
        repo,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("{full_ref}^{{commit}}"),
        ],
    )
    .is_ok()
}

fn symbolic(repo: &Path, full_ref: &str) -> bool {
    look_repo(repo, &["symbolic-ref", "-q", full_ref]).is_ok()
}

fn plain_branch(repo: &Path, full_ref: &str) -> Result<(), String> {
    if symbolic(repo, full_ref) {
        return Err(t!(
            "카드의 작업 줄기 {full_ref}이(가) 다른 곳을 가리키고 있어 손대지 않았습니다(에이전트가 만들었을 수 있습니다). 코드를 맡은 사람에게 알려 주십시오.",
            full_ref = full_ref
        ));
    }
    Ok(())
}

pub fn default_base(repo: &Path) -> Result<String, String> {
    if let Ok(r) = look_repo(repo, &["symbolic-ref", "-q", "refs/remotes/origin/HEAD"]) {
        let r = r.trim();
        if let Some(name) = r.strip_prefix("refs/remotes/origin/") {
            let local = format!("refs/heads/{name}");
            if ref_exists(repo, &local) {
                return Ok(local);
            }
            if ref_exists(repo, r) {
                return Ok(r.to_string());
            }
        }
    }
    let head = crate::isolate::repo_env(repo, false).ok().and_then(|env| {
        git::head_ref(repo, &Opts::new(LOOK).read_only().env(env))
            .ok()
            .flatten()
    });
    let head = head.ok_or_else(|| {
        t!("저장소의 기본 줄기를 정할 수 없습니다: {repo}이(가) 어느 줄기에도 있지 않습니다(detached). 코드를 맡은 사람이 원래 줄기로 돌려놓은 뒤 다시 누르십시오.", repo = repo.display())
    })?;
    if !ref_exists(repo, &head) {
        return Err(t!(
            "저장소 {repo}의 기본 브랜치 {head}에 커밋이 없어 worktree를 만들 수 없습니다. 첫 커밋을 한 뒤 다시 하십시오.",
            repo = repo.display(),
            head = head
        ));
    }
    Ok(head)
}

pub fn branch_of(worktree: &Path, repo: &Path, recorded: Option<&str>) -> Option<String> {
    let (Ok(a), Ok(b)) = (common_dir(worktree), common_dir(repo)) else {
        return None;
    };
    let own =
        crate::isolate::own_repo(worktree).filter(|m| same_dir(&a, m) && card::linked_to(m, repo));
    if !same_dir(&a, &b) && own.is_none() {
        return None;
    }
    let r = git::head_ref(worktree, &Opts::new(LOOK).read_only())
        .ok()
        .flatten()?;
    if let Some(want) = recorded
        && r != format!("refs/heads/{want}")
    {
        return None;
    }
    if own.is_some() {
        import(repo, worktree, recorded?).ok()?;
    }
    ref_exists(repo, &r).then_some(r)
}

#[derive(Debug, Clone)]
pub struct Target {
    pub repo: PathBuf,
    pub path: PathBuf,
    pub branch: String,
    pub base: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ensured {
    Existing,
    Created,
    Recreated,
    Repaired,
}

pub fn is_worktree_of(path: &Path, repo: &Path) -> bool {
    let Ok(p) = rev_parse_paths(path, &["--show-toplevel", "--git-common-dir"]) else {
        return false;
    };
    let [top, common] = p.as_slice() else {
        return false;
    };
    let Ok(repo_common) = common_dir(repo) else {
        return false;
    };
    if !same_dir(top, path) {
        return false;
    }
    if same_dir(common, &repo_common) {
        return true;
    }
    crate::isolate::own_repo(path)
        .is_some_and(|m| same_dir(common, &m) && card::linked_to(&m, repo))
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Presence {
    Here,
    Missing,
    Unreadable(String),
}

fn presence(p: &Path) -> Presence {
    match std::fs::symlink_metadata(p) {
        Ok(_) => Presence::Here,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let root: PathBuf = p
                .components()
                .take_while(|c| {
                    matches!(
                        c,
                        std::path::Component::Prefix(_) | std::path::Component::RootDir
                    )
                })
                .collect();
            if root.as_os_str().is_empty() || root.is_dir() {
                Presence::Missing
            } else {
                Presence::Unreadable(t!("{root}이(가) 보이지 않는다", root = root.display()))
            }
        }
        Err(e) => Presence::Unreadable(e.to_string()),
    }
}

fn forget(repo: &Path, path: &Path) -> Result<(), String> {
    let want = path_key(path);
    let list = look_repo(repo, &["worktree", "list", "--porcelain"])?;
    let registered = list
        .lines()
        .filter_map(|l| l.strip_prefix("worktree "))
        .any(|w| path_key(Path::new(w)) == want);
    if !registered {
        return Ok(());
    }
    let p = path.to_string_lossy().into_owned();
    write_repo(repo, &["worktree", "remove", "--", &p])
        .map(|_| ())
        .map_err(|e| t!("git worktree remove 실패: {e}", e = e))
}

fn path_key(p: &Path) -> String {
    let p = PathBuf::from(if cfg!(windows) {
        p.to_string_lossy().replace('/', "\\")
    } else {
        p.to_string_lossy().into_owned()
    });
    let mut tail = Vec::new();
    let mut cur = p.as_path();
    let full = loop {
        if let Ok(f) = paths::final_path(cur) {
            break tail.iter().rev().fold(f, |acc: PathBuf, t| acc.join(t));
        }
        match (cur.parent(), cur.file_name()) {
            (Some(up), Some(name)) => {
                tail.push(name.to_os_string());
                cur = up;
            }
            _ => break p.clone(),
        }
    };
    let k = full
        .to_string_lossy()
        .trim_end_matches(['\\', '/'])
        .to_string();
    if cfg!(windows) { k.to_lowercase() } else { k }
}

pub fn repair(repo: &Path, worktrees: &[PathBuf]) -> Result<(), String> {
    let mut errors = Vec::new();
    let mut by_git = Vec::new();
    for p in worktrees.iter().filter(|p| p.is_dir()) {
        if let Some(m) = crate::isolate::own_repo(p) {
            let r = crate::isolate::common_of(repo)
                .and_then(|s| card::link(&m, &s))
                .and_then(|()| match crate::isolate::relink(p) {
                    Ok(true) => Ok(()),
                    Ok(false) => card::repair_worktree(&m, p),
                    Err(e) => Err(e),
                });
            if let Err(e) = r {
                errors.push(e);
            }
            continue;
        }
        match crate::isolate::relink(p) {
            Ok(true) => {}
            Ok(false) => by_git.push(p.to_string_lossy().into_owned()),
            Err(e) => errors.push(e),
        }
    }
    if !by_git.is_empty() {
        let mut args = vec!["worktree", "repair"];
        args.extend(by_git.iter().map(String::as_str));
        if let Err(e) = write_repo(repo, &args) {
            errors.push(e);
        }
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join(". "))
    }
}

pub fn ensure(t: &Target, known: bool) -> Result<Ensured, String> {
    let how = ensure_tree(t, known)?;
    if let Some(m) = crate::isolate::own_repo(&t.path).filter(|m| card::linked_to(m, &t.repo)) {
        let _ = card::sync_refs(&m, &t.repo, &format!("refs/heads/{}", t.branch));
    }
    Ok(how)
}

fn ensure_tree(t: &Target, known: bool) -> Result<Ensured, String> {
    let branch_ref = format!("refs/heads/{}", t.branch);
    let fresh = crate::isolate::card_repo(&t.path).ok_or_else(|| {
        t!(
            "worktree 자리가 <데이터 폴더>\\worktrees\\<서비스>\\<카드> 꼴이 아닙니다: {v}",
            v = t.path.display()
        )
    })?;
    let mut m = crate::isolate::own_repo(&t.path).unwrap_or_else(|| fresh.clone());
    let own = |m: &Path| m.join("config").is_file();
    let here = match presence(&t.path) {
        Presence::Here => true,
        Presence::Missing => {
            if own(&m) {
                if m != fresh
                    && let Ok(moved) = card::migrate(&m)
                {
                    m = moved;
                }
                card::relink_store(&m)?;
                card::prune(&m)?;
            } else {
                forget(&t.repo, &t.path)?;
            }
            false
        }
        Presence::Unreadable(why) => {
            return Err(t!(
                "worktree 폴더를 읽을 수 없습니다: {v} ({why}). 드라이브가 빠졌으면 다시 이은 뒤 하십시오. \
                 기록과 폴더는 그대로 두었습니다.",
                v = t.path.display(),
                why = why
            ));
        }
    };
    if here
        && known
        && crate::isolate::only_dot_git(&t.path)
        && is_worktree_of(&t.path, &t.repo)
        && look(&t.path, &["ls-files", "-z"]).is_ok_and(|o| !o.is_empty())
        && crate::isolate::clear_held(&t.path)?
    {
        return ensure_tree(t, known);
    }
    if here {
        crate::isolate::real_top(&t.path)?;
        if is_worktree_of(&t.path, &t.repo) {
            if !known {
                let head = look(&t.path, &["symbolic-ref", "-q", "HEAD"]).unwrap_or_default();
                let head = head.trim();
                if head != format!("refs/heads/{}", t.branch) {
                    return Err(t!(
                        "worktree 폴더 {v}이(가) 이미 다른 카드의 브랜치({head})로 있어 이어받지 않았습니다. 이 카드의 브랜치는 \
                         {branch}입니다. 그 폴더가 필요 없으면 지운 뒤 다시 하십시오.",
                        v = t.path.display(),
                        head = if head.is_empty() {
                            "HEAD"
                        } else {
                            head.trim_start_matches("refs/heads/")
                        },
                        branch = t.branch
                    ));
                }
            }
            return Ok(Ensured::Existing);
        }
        if known {
            let r = repair(&t.repo, std::slice::from_ref(&t.path));
            if is_worktree_of(&t.path, &t.repo) {
                return Ok(Ensured::Repaired);
            }
            return Err(t!(
                "worktree 폴더 {v}이(가) 저장소 {v2}의 worktree로 이어지지 않습니다{v3}. 폴더는 지우지 않았습니다. \
                 안의 변경을 옮긴 뒤 폴더를 지우면 브랜치 {branch}에서 다시 만듭니다.",
                v = t.path.display(),
                v2 = t.repo.display(),
                v3 = r.err().map(|e| format!("({e})")).unwrap_or_default(),
                branch = t.branch
            ));
        }
        return Err(t!(
            "worktree를 만들 자리에 폴더가 이미 있습니다: {v}. Dendra가 만든 것이 아니라 지우지 않았습니다. \
             필요 없으면 지운 뒤 다시 하십시오.",
            v = t.path.display()
        ));
    }
    if let Some(parent) = t.path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| {
            t!(
                "worktree 폴더의 윗폴더를 만들 수 없습니다: {parent}: {e}",
                parent = parent.display(),
                e = e
            )
        })?;
    }
    plain_branch(&t.repo, &branch_ref)?;
    let service = crate::isolate::common_of(&t.repo)?;
    if own(&m) {
        if !known {
            return Err(t!(
                "카드 저장소가 이미 있습니다: {m}. Dendra가 이 카드에 만든 기록이 없어 쓰지 않았습니다. 필요 없으면 \
                 지운 뒤 다시 하십시오.",
                m = m.display()
            ));
        }
        if !card::linked_to(&m, &t.repo) || !card::store_linked(&m) {
            card::link(&m, &service)?;
        }
        if card::tip(&m, &branch_ref)?.is_some() {
            card::add_worktree_again(&m, &t.path, &t.branch)?;
            return Ok(Ensured::Recreated);
        }
        card::delete(&m)?;
        m = fresh;
    }
    if let Some(id) = branch_id(&t.repo, &branch_ref) {
        if !known {
            return Err(t!(
                "저장소 {v}에 브랜치 {branch}이(가) 이미 있습니다. Dendra가 이 카드에 만든 기록이 없어 쓰지 않았습니다. \
                 필요 없는 브랜치면 지우고, 아니면 이름을 바꾼 뒤 다시 하십시오.",
                v = t.repo.display(),
                branch = t.branch
            ));
        }
        card::create(&m, &service, &branch_ref, &id)?;
        if let Err(e) = card::add_worktree(&m, &t.path, &t.branch) {
            let _ = card::delete(&m);
            return Err(e);
        }
        return Ok(Ensured::Recreated);
    }
    let Some(base_id) = branch_id(&t.repo, &t.base) else {
        return Err(t!(
            "부모 브랜치 {base}이(가) 저장소 {v}에 없습니다.",
            base = t.base,
            v = t.repo.display()
        ));
    };
    write_repo(&t.repo, &["update-ref", &branch_ref, &base_id, ""])?;
    let made = card::create(&m, &service, &branch_ref, &base_id)
        .and_then(|()| card::add_worktree(&m, &t.path, &t.branch));
    if let Err(e) = made {
        if m.exists() {
            let _ = card::delete(&m);
        }
        let _ = write_repo(
            &t.repo,
            &["update-ref", "--no-deref", "-d", &branch_ref, &base_id],
        );
        return Err(e);
    }
    Ok(Ensured::Created)
}

fn ahead(repo: &Path, id: &str, base: &str) -> Result<Option<u64>, String> {
    if !ref_exists(repo, base) {
        return Ok(None);
    }
    let n = look_kept(repo, &["rev-list", "--count", id, "--not", base, "--"])?;
    n.trim()
        .parse()
        .map(Some)
        .map_err(|_| t!("커밋 수를 읽을 수 없습니다: {n}", n = n))
}

pub fn not_in_base(repo: &Path, branch: &str, base: &str) -> Option<u64> {
    let id = branch_id(repo, &format!("refs/heads/{branch}"))?;
    ahead(repo, &id, base).ok().flatten()
}

pub fn missing_from(repo: &Path, branch: &str, base: &str) -> Option<u64> {
    let id = branch_id(repo, base)?;
    ahead(repo, &id, &format!("refs/heads/{branch}"))
        .ok()
        .flatten()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BranchCommit {
    pub short: String,
    pub subject: String,
    pub files: Vec<String>,
}

pub fn branch_commits(
    repo: &Path,
    branch: &str,
    base: &str,
    max: usize,
) -> Result<Option<Vec<BranchCommit>>, String> {
    let branch_ref = format!("refs/heads/{branch}");
    if branch_id(repo, &branch_ref).is_none() || !ref_exists(repo, base) {
        return Ok(None);
    }
    let n = format!("-n{}", max + 1);
    let out = look_repo(
        repo,
        &[
            "log",
            "--no-color",
            "--no-renames",
            "--no-merges",
            "--name-only",
            "--format=%x1e%h%x1f%s%x1f",
            &n,
            &branch_ref,
            "--not",
            base,
            "--",
        ],
    )?;
    Ok(Some(
        out.split('\u{1e}')
            .filter_map(|c| {
                let mut p = c.splitn(3, '\u{1f}');
                let short = p.next()?.trim().to_string();
                if short.is_empty() {
                    return None;
                }
                let subject = p.next().unwrap_or_default().trim().to_string();
                let files = p
                    .next()
                    .unwrap_or_default()
                    .lines()
                    .map(str::trim)
                    .filter(|l| !l.is_empty())
                    .map(str::to_string)
                    .collect();
                Some(BranchCommit {
                    short,
                    subject,
                    files,
                })
            })
            .collect(),
    ))
}

fn branch_id(repo: &Path, branch_ref: &str) -> Option<String> {
    look_kept(
        repo,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("{branch_ref}^{{commit}}"),
        ],
    )
    .ok()
    .map(|s| s.trim().to_string())
    .filter(|s| !s.is_empty())
}

pub fn delete_branch(repo: &Path, branch: &str, id: &str) -> Result<(), String> {
    let branch_ref = format!("refs/heads/{branch}");
    plain_branch(repo, &branch_ref)?;
    let list = look_repo(repo, &["worktree", "list", "--porcelain"])?;
    if list
        .lines()
        .any(|l| l.strip_prefix("branch ") == Some(branch_ref.as_str()))
    {
        return Err(t!(
            "어느 worktree가 브랜치 {branch}에 있다",
            branch = branch
        ));
    }
    write_repo(repo, &["update-ref", "--no-deref", "-d", &branch_ref, id]).map(|_| ())
}

fn dirty(worktree: &Path) -> Result<Vec<String>, String> {
    let out = look(
        worktree,
        &[
            "status",
            "--porcelain=v1",
            "-z",
            "--untracked-files=all",
            "--no-renames",
        ],
    )?;
    Ok(out
        .split('\0')
        .filter(|r| r.len() > 3)
        .map(|r| r[3..].to_string())
        .collect())
}

pub fn current_branch(worktree: &Path) -> Result<String, String> {
    look(worktree, &["symbolic-ref", "--quiet", "--short", "HEAD"]).map(|s| s.trim().to_string())
}

pub fn uncommitted(worktree: &Path) -> Result<Vec<String>, String> {
    dirty(worktree)
}

pub fn secret_like(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
    let env = (name == ".env" || name.starts_with(".env.")) && !name.ends_with(".example");
    env || [".pem", ".key", ".pfx", ".p12"]
        .iter()
        .any(|e| name.ends_with(e))
        || ["id_rsa", "id_ed25519", "id_ecdsa", "credentials"]
            .iter()
            .any(|e| name.starts_with(e))
        || [".npmrc", ".netrc", ".pypirc", ".git-credentials"].contains(&name.as_str())
}

pub fn commit_left(
    worktree: &Path,
    files: &[String],
    author: &str,
    message: &str,
) -> Result<String, String> {
    crate::isolate::real_top(worktree)?;
    if files.is_empty() {
        return Err(t!("커밋할 파일이 없습니다.").into());
    }
    if files.iter().map(|f| f.len() + 14).sum::<usize>() > 20_000 {
        return Err(t!("파일이 너무 많아 한 번에 커밋할 수 없습니다.").into());
    }
    let filtered = git::run(
        worktree,
        &[
            "grep",
            "--untracked",
            "-q",
            "-e",
            "filter=",
            "--",
            ":(glob)**/.gitattributes",
        ],
        &Opts::new(LOOK).read_only(),
    )
    .map_err(|_| t!("git 속성을 확인하지 못해 커밋하지 않았습니다.").to_string())?;
    if filtered.success {
        return Err(t!(
            "이 저장소는 git filter(Git LFS 등)를 써서 Dendra가 커밋하지 않습니다. 대화에서 에이전트에게 커밋해 달라고 \
             하십시오."
        )
        .into());
    }
    let lit: Vec<String> = files.iter().map(|f| format!(":(literal){f}")).collect();
    let name = format!("user.name={}", crate::board::git_name(author));
    let mut add = vec!["add".to_string(), "--".into()];
    add.extend(lit.iter().cloned());
    let mut commit: Vec<String> = vec!["-c".into(), name];
    if look(worktree, &["config", "user.email"]).map_or(true, |e| e.trim().is_empty()) {
        commit.extend(["-c".into(), "user.email=dendra@localhost".into()]);
    }
    commit.extend(["commit", "--quiet", "-m", message, "--"].map(String::from));
    commit.extend(lit);
    let low =
        cfg!(windows) && crate::isolate::label(worktree) != Some(crate::isolate::Level::Medium);
    let no_hooks = if cfg!(windows) {
        "core.hooksPath=NUL"
    } else {
        "core.hooksPath=/dev/null"
    };
    for mut args in [add, commit] {
        args.splice(0..0, ["-c".to_string(), no_hooks.to_string()]);
        let done = if low {
            let mut all: Vec<std::ffi::OsString> = [
                "-c",
                "core.quotepath=false",
                "-c",
                "core.longpaths=true",
                "-c",
                "core.fsmonitor=false",
            ]
            .iter()
            .map(Into::into)
            .collect();
            all.extend(args.iter().map(Into::into));
            let mut env = crate::isolate::git_env(worktree)?;
            env.push(("GIT_TERMINAL_PROMPT".into(), "0".into()));
            env.push(("GIT_EDITOR".into(), "true".into()));
            let place = crate::adapter::codex::LowPlace {
                cwd: worktree.to_path_buf(),
                tmp: worktree.to_path_buf(),
            };
            match crate::low_run::run_program(&place, Path::new("git"), &all, &env, git::TIMEOUT) {
                Ok((Some(0), _)) => Ok(()),
                Ok((_, out)) => Err(out.trim().to_string()),
                Err(e) => Err(e.to_string()),
            }
        } else {
            let a: Vec<&str> = args.iter().map(String::as_str).collect();
            git::text(worktree, &a, &Opts::new(git::TIMEOUT)).map(|_| ())
        };
        done.map_err(|e| t!("커밋하지 못했습니다: {e}", e = e))?;
    }
    look(worktree, &["rev-parse", "--short", "HEAD"]).map(|s| s.trim().to_string())
}

pub fn remove_checked(common: &Path, admin: &Path, wt: &Path, shown: &str) -> Result<(), String> {
    crate::isolate::real_top(wt)?;
    let env = crate::isolate::tree_env(common, admin, wt)?;
    let see =
        |args: &[&str]| git::text(common, args, &Opts::new(LOOK).read_only().env(env.clone()));
    let changed = see(&[
        "status",
        "--porcelain=v1",
        "-z",
        "--untracked-files=all",
        "--no-renames",
    ])?
    .split('\0')
    .filter(|r| r.len() > 3)
    .count();
    if changed > 0 {
        return Err(t!(
            "커밋하지 않은 변경 {changed}개가 있다",
            changed = changed
        ));
    }
    let gitlinks = see(&["ls-files", "--stage", "-z"])?
        .split('\0')
        .filter(|e| e.starts_with("160000 "))
        .count();
    if gitlinks > 0 {
        return Err(t!("하위 모듈 {gitlinks}개가 있다", gitlinks = gitlinks));
    }
    let o = Opts::new(WRITE).env(crate::isolate::common_env(common, false)?);
    crate::isolate::real_top(wt)?;
    git::text(common, &["worktree", "remove", "--force", "--", shown], &o).map(|_| ())
}

fn submodules(worktree: &Path) -> Result<usize, String> {
    let out = look(worktree, &["ls-files", "--stage", "-z"])?;
    Ok(out.split('\0').filter(|e| e.starts_with("160000 ")).count())
}

fn ignored(worktree: &Path) -> Result<Vec<String>, String> {
    let out = look(
        worktree,
        &[
            "ls-files",
            "-z",
            "--others",
            "--ignored",
            "--exclude-standard",
            "--directory",
        ],
    )?;
    let mut items: Vec<String> = out
        .split('\0')
        .filter(|e| !e.is_empty())
        .map(str::to_string)
        .collect();
    items.sort();
    let mut kept: Vec<String> = Vec::new();
    for e in items {
        if !kept
            .iter()
            .any(|d| d.ends_with('/') && e.starts_with(d.as_str()))
        {
            kept.push(e);
        }
    }
    Ok(kept)
}

fn unused(base: &Path) -> PathBuf {
    if !base.exists() {
        return base.to_path_buf();
    }
    let name = base
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    (2..)
        .map(|i| base.with_file_name(format!("{name}-{i}")))
        .find(|p| !p.exists())
        .expect("끝없는 수열")
}

fn is_link(m: &std::fs::Metadata) -> bool {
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

fn link_on_way(root: &Path, item: &str) -> Option<String> {
    let parts: Vec<&str> = item.split('/').filter(|p| !p.is_empty()).collect();
    let mut cur = root.to_path_buf();
    for (i, part) in parts.iter().enumerate().take(parts.len().saturating_sub(1)) {
        cur.push(part);
        if std::fs::symlink_metadata(&cur).is_ok_and(|m| is_link(&m)) {
            return Some(parts[..=i].join("/"));
        }
    }
    None
}

fn move_items(from: &Path, to: &Path, items: &[String]) -> Result<(), String> {
    let behind: Vec<String> = items
        .iter()
        .filter_map(|e| link_on_way(from, e).map(|l| t!("{e}(링크 {l} 너머)", e = e, l = l)))
        .collect();
    if !behind.is_empty() {
        return Err(t!(
            "junction이나 심볼릭 링크 너머에 있어 worktree 밖의 파일일 수 있는 항목 {behind_len}개가 있어 아무것도 옮기지 \
             않았다: {v}. 링크를 확인해 지우거나 옮긴 뒤 `dndr card cleanup <번호>`를 한다",
            behind_len = behind.len(),
            v = list(&behind)
        ));
    }
    let mut moved: Vec<String> = Vec::new();
    for e in items {
        let rel = e.trim_end_matches('/');
        let (src, dst) = (from.join(rel), to.join(rel));
        let r = dst
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|_| std::fs::rename(&src, &dst));
        if let Err(err) = r {
            let left = move_back(to, from, &moved);
            let mut msg = t!(
                "{rel}을(를) 옮기지 못했다: {err}. 옮긴 것은 되돌렸다",
                rel = rel,
                err = err
            );
            push_left(&mut msg, to, &left);
            return Err(msg);
        }
        moved.push(e.clone());
    }
    Ok(())
}

fn move_back(archive: &Path, worktree: &Path, items: &[String]) -> Vec<String> {
    let mut left = Vec::new();
    for e in items.iter().rev() {
        let rel = e.trim_end_matches('/');
        let (src, dst) = (archive.join(rel), worktree.join(rel));
        let ok = std::fs::symlink_metadata(&dst).is_err()
            && dst
                .parent()
                .is_none_or(|d| std::fs::create_dir_all(d).is_ok())
            && std::fs::rename(&src, &dst).is_ok();
        if !ok {
            left.push(e.clone());
        }
    }
    left.reverse();
    let mut dirs: Vec<PathBuf> = items
        .iter()
        .flat_map(|e| {
            archive
                .join(e.trim_end_matches('/'))
                .ancestors()
                .skip(1)
                .take_while(|a| a.starts_with(archive))
                .map(Path::to_path_buf)
                .collect::<Vec<_>>()
        })
        .collect();
    dirs.sort_by_key(|d| std::cmp::Reverse(d.components().count()));
    dirs.dedup();
    for d in dirs {
        let _ = std::fs::remove_dir(&d);
    }
    let _ = std::fs::remove_dir(archive);
    left
}

fn push_left(msg: &mut String, archive: &Path, left: &[String]) {
    if !left.is_empty() {
        msg.push_str(&t!(
            ". 되돌리지 못해 보관 폴더 {archive}에 남은 것 {left_len}개: {v}",
            archive = archive.display(),
            left_len = left.len(),
            v = list(left)
        ));
    }
}

fn list(items: &[String]) -> String {
    const SHOW: usize = 5;
    let mut s = items
        .iter()
        .take(SHOW)
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    if items.len() > SHOW {
        s.push_str(&t!(" 외 {v}개", v = items.len() - SHOW));
    }
    s
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Cleanup {
    pub gone: bool,
    pub branch_deleted: bool,
    pub archived: Option<PathBuf>,
    pub message: String,
}

pub fn cleanup(
    repo: Option<&Path>,
    path: &Path,
    branch: &str,
    base: &str,
    archive: &Path,
) -> Cleanup {
    let keep = |why: String| Cleanup {
        gone: false,
        branch_deleted: false,
        archived: None,
        message: t!(
            "worktree를 지우지 않고 남겼다: {path}. {why}",
            path = path.display(),
            why = why
        ),
    };
    let Some(repo) = repo.filter(|r| r.is_dir()) else {
        return keep(
            t!(
                "서비스의 코드 저장소를 찾을 수 없다. 저장소를 옮겼으면 `dndr svc add <서비스> <새 경로>`로 \
                 다시 잇고 `dndr card cleanup <번호>`를 하면 된다."
            )
            .into(),
        );
    };
    let branch_ref = format!("refs/heads/{branch}");
    let base_short = base
        .strip_prefix("refs/heads/")
        .or_else(|| base.strip_prefix("refs/remotes/"))
        .unwrap_or(base);
    let check_branch = |what: &str| -> Result<Option<String>, String> {
        plain_branch(repo, &branch_ref)?;
        let Some(id) = branch_id(repo, &branch_ref) else {
            return Ok(None);
        };
        match ahead(repo, &id, base) {
            Ok(Some(0)) => Ok(Some(id)),
            Ok(Some(n)) => Err(t!(
                "브랜치 {branch}에 부모 브랜치 {base_short}에 없는 커밋 {n}개가 있다{what}. 아직 회사 원본 폴더에 \
                 넣지 않았다. 끝낸 카드는 사람이 화면의 \"회사 자료에 넣기\"로 넣는다. 넣거나 버린 뒤 \
                 `dndr card cleanup <번호>`로 정리한다.",
                branch = branch,
                base_short = base_short,
                n = n,
                what = what
            )),
            Ok(None) => Err(t!(
                "부모 브랜치 {base_short}이(가) 없어 브랜치 {branch}이(가) 합쳐졌는지 알 수 없다{what}.",
                base_short = base_short,
                branch = branch,
                what = what
            )),
            Err(e) => Err(t!(
                "브랜치를 확인하지 못했다{what}: {e}",
                what = what,
                e = e
            )),
        }
    };
    let drop_branch = |id: Option<String>, msg: &mut String| -> bool {
        let Some(id) = id else { return false };
        match delete_branch(repo, branch, &id) {
            Ok(()) => {
                msg.push_str(&t!(
                    " 비었거나 {base_short}에 합쳐진 브랜치 {branch}도 지웠다.",
                    base_short = base_short,
                    branch = branch
                ));
                true
            }
            Err(e) => {
                msg.push_str(&t!(
                    " 브랜치 {branch}은(는) 지우지 않았다(확인한 뒤 바뀌었거나 지울 수 없다): {e}",
                    branch = branch,
                    e = e
                ));
                false
            }
        }
    };

    match presence(path) {
        Presence::Here => {}
        Presence::Unreadable(why) => {
            return keep(t!(
                "worktree 폴더를 읽을 수 없다({why}). 드라이브가 빠졌으면 다시 이은 뒤 `dndr card cleanup <번호>`를 \
                 한다. 기록은 그대로 두었다.",
                why = why
            ));
        }
        Presence::Missing => {
            let own = crate::isolate::own_repo(path);
            let forgot = match &own {
                Some(m) => card::prune(m),
                None => forget(repo, path),
            };
            if let Err(e) = forgot {
                return keep(t!(
                    "폴더는 없지만 저장소의 기록을 지우지 못했다: {e}",
                    e = e
                ));
            }
            if own.is_some()
                && let Err(e) = import(repo, path, branch)
            {
                return keep(t!("폴더는 없고, 카드 저장소는 남겼다. {e}", e = e));
            }
            let mut msg = t!(
                "worktree 폴더는 이미 없었다(손으로 지운 것으로 본다): {path}. 저장소의 그 기록을 지웠다.",
                path = path.display()
            );
            let branch_deleted = match check_branch(t!("어 브랜치는 남겼다")) {
                Ok(id) => drop_branch(id, &mut msg),
                Err(e) => {
                    msg.push(' ');
                    msg.push_str(&e);
                    false
                }
            };
            if let Some(m) = &own {
                card::finish(m, &branch_ref, &mut msg);
            }
            return Cleanup {
                gone: true,
                branch_deleted,
                archived: None,
                message: msg,
            };
        }
    }

    let real = || crate::isolate::real_top(path);
    if let Err(e) = real() {
        return keep(e);
    }
    if !is_worktree_of(path, repo) {
        let _ = repair(repo, &[path.to_path_buf()]);
        if !is_worktree_of(path, repo) {
            return keep(t!(
                "이 폴더가 저장소 {repo}의 worktree로 이어지지 않는다.",
                repo = repo.display()
            ));
        }
    }
    let own = crate::isolate::own_repo(path);
    if own.is_some()
        && let Err(e) = import(repo, path, branch)
    {
        return keep(e);
    }
    match dirty(path) {
        Ok(d) if !d.is_empty() => {
            return keep(t!(
                "커밋하지 않은 변경 {d_len}개가 있다: {v}.",
                d_len = d.len(),
                v = list(&d)
            ));
        }
        Ok(_) => {}
        Err(e) => return keep(t!("변경을 확인하지 못했다: {e}", e = e)),
    }
    match submodules(path) {
        Ok(0) => {}
        Ok(n) => {
            return keep(t!(
                "하위 모듈 {n}개가 있어 작업 폴더를 지우지 않았습니다. 코드를 맡은 사람이 하위 모듈의 커밋을 확인한 뒤 손으로 정리합니다.",
                n = n
            ));
        }
        Err(e) => return keep(t!("하위 모듈을 확인하지 못했다: {e}", e = e)),
    }
    match look(path, &["symbolic-ref", "-q", "HEAD"]) {
        Ok(h) if h.trim() == branch_ref => {}
        Ok(h) => {
            return keep(t!(
                "worktree가 카드 브랜치 {branch}이(가) 아닌 {h}에 있다.",
                branch = branch,
                h = h.trim()
            ));
        }
        Err(_) => {
            return keep(t!(
                "worktree가 카드 브랜치 {branch}이(가) 아닌 커밋에 있다(detached HEAD).",
                branch = branch
            ));
        }
    }
    let id = match check_branch("") {
        Ok(id) => id,
        Err(e) => return keep(e),
    };
    let items = match ignored(path) {
        Ok(i) => i,
        Err(e) => return keep(t!("무시 파일을 확인하지 못했다: {e}", e = e)),
    };
    let archived = if items.is_empty() {
        None
    } else {
        let dest = unused(archive);
        if let Err(e) = real().and_then(|()| move_items(path, &dest, &items)) {
            return keep(t!(
                "무시 파일 {items_len}개({v})를 보관 폴더 {dest}로 옮기지 못했다: {e}",
                items_len = items.len(),
                v = list(&items),
                dest = dest.display(),
                e = e
            ));
        }
        Some(dest)
    };
    let p = path.to_string_lossy().into_owned();
    let removed = real()
        .and_then(|()| crate::isolate::clear_held(path))
        .and_then(|cleared| match (&own, cleared) {
            (Some(m), true) => card::prune(m),
            (None, true) => forget(repo, path),
            (Some(m), false) => card::remove_worktree(m, path),
            (None, false) => {
                write_repo(repo, &["worktree", "remove", "--force", "--", &p]).map(|_| ())
            }
        });
    if let Err(e) = removed {
        let mut why = t!("git worktree remove가 실패했다: {e}", e = e);
        if let Some(dest) = &archived {
            let left = move_back(dest, path, &items);
            why.push_str(t!(" 옮긴 무시 파일은 되돌렸다"));
            push_left(&mut why, dest, &left);
            why.push('.');
        }
        return keep(why);
    }
    if presence(path) != Presence::Missing {
        let rest: Vec<String> = std::fs::read_dir(path)
            .map(|d| {
                d.filter_map(Result::ok)
                    .map(|e| {
                        let name = e.file_name().to_string_lossy().into_owned();
                        if std::fs::symlink_metadata(e.path()).is_ok_and(|m| is_link(&m)) {
                            t!("{name}(링크)", name = name)
                        } else {
                            name
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();
        let mut msg = t!(
            "worktree 폴더가 남았다: {path}. git worktree remove는 성공해 저장소의 worktree 기록은 지워졌지만 폴더 안에 \
             {rest}이(가) 남았다. junction이나 링크는 git이 따라가 지우지 않는다(가리키는 worktree 밖의 파일은 건드리지 \
             않았다). 남은 것을 확인해 폴더를 지운 뒤 `dndr card cleanup <번호>`로 Dendra 기록과 브랜치 {branch}을(를) \
             정리한다.",
            path = path.display(),
            rest = if rest.is_empty() {
                t!("무엇인가").to_string()
            } else {
                list(&rest)
            },
            branch = branch
        );
        if let Some(dest) = &archived {
            msg.push_str(&t!(
                " 무시 파일 {items_len}개({v})는 {dest}에 옮겨 두었다(자동으로 지우지 않는다).",
                items_len = items.len(),
                v = list(&items),
                dest = dest.display()
            ));
        }
        return Cleanup {
            gone: false,
            branch_deleted: false,
            archived,
            message: msg,
        };
    }
    if let Some(parent) = path.parent() {
        let _ = std::fs::remove_dir(parent);
    }
    let mut msg = t!("worktree를 지웠다: {path}.", path = path.display());
    if let Some(dest) = &archived {
        msg.push_str(&t!(
            " 무시 파일 {items_len}개({v})는 {dest}에 옮겨 두었다(자동으로 지우지 않는다).",
            items_len = items.len(),
            v = list(&items),
            dest = dest.display()
        ));
    }
    let branch_deleted = match &own {
        Some(m) => match import(repo, path, branch) {
            Ok(_) => {
                let d = drop_branch(id, &mut msg);
                card::finish(m, &branch_ref, &mut msg);
                d
            }
            Err(e) => {
                msg.push_str(&t!(
                    " 카드 저장소 {m}와 브랜치 {branch}은(는) 남겼다: {e}",
                    m = m.display(),
                    branch = branch,
                    e = e
                ));
                false
            }
        },
        None => drop_branch(id, &mut msg),
    };
    Cleanup {
        gone: true,
        branch_deleted,
        archived,
        message: msg,
    }
}

#[cfg(test)]
mod tests;

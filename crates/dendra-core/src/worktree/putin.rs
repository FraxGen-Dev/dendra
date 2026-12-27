use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::git::{self, Opts, Out};
use crate::t;

use super::{LOOK, WRITE, secret_like};

const SNAPSHOT_MAX: u64 = 512 << 20;

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Remove,
    Change,
    Add,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct FileChange {
    pub path: String,
    pub kind: Kind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub base_id: String,
    pub tip: String,
    pub tree: String,
    pub commits: u64,
    pub changes: Vec<FileChange>,
    pub runs: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Look {
    Nothing,
    Conflict(Vec<String>),
    Ready(Plan),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Inject {
    #[default]
    None,
    AfterCommit,
    AfterCheckout,
}

fn git_env(repo: &Path) -> Result<Vec<(String, OsString)>, String> {
    let mut env = crate::isolate::repo_env(repo, true)?;
    let fixed: [(&str, &str); 3] = [
        ("GIT_NO_LAZY_FETCH", "1"),
        ("GIT_NO_REPLACE_OBJECTS", "1"),
        ("GIT_ASK_YESNO", "false"),
    ];
    env.extend(fixed.iter().map(|(k, v)| (k.to_string(), v.into())));
    let no_hooks = if cfg!(windows) { "NUL" } else { "/dev/null" };
    let mut conf: Vec<(String, String)> = [
        ("core.hooksPath", no_hooks),
        ("core.fsmonitor", "false"),
        ("core.protectNTFS", "true"),
        ("core.protectHFS", "true"),
        ("submodule.recurse", "false"),
        ("fetch.recurseSubmodules", "false"),
        ("gc.auto", "0"),
        ("maintenance.auto", "false"),
        ("commit.gpgSign", "false"),
        ("merge.default", "text"),
        ("merge.renormalize", "false"),
    ]
    .iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();
    let o = Opts::new(LOOK).read_only().env(env.clone());
    let out = git::run(
        repo,
        &[
            "config",
            "-z",
            "--name-only",
            "--get-regexp",
            r"^(filter|merge|hook)\..*\.",
        ],
        &o,
    )
    .map_err(|_| t!("저장소의 git 설정을 읽지 못했습니다.").to_string())?;
    if !matches!(out.code, Some(0 | 1)) {
        return Err(t!("저장소의 git 설정을 읽지 못했습니다.").into());
    }
    let mut seen = HashSet::new();
    for key in out.stdout_text().split('\0').filter(|k| !k.is_empty()) {
        let Some((section, rest)) = key.split_once('.') else {
            continue;
        };
        let Some((name, _)) = rest.rsplit_once('.') else {
            continue;
        };
        if !seen.insert((section.to_string(), name.to_string())) {
            continue;
        }
        match section {
            "filter" => {
                for k in ["clean", "smudge", "process"] {
                    conf.push((format!("filter.{name}.{k}"), String::new()));
                }
                conf.push((format!("filter.{name}.required"), "false".into()));
            }
            "merge" => conf.push((format!("merge.{name}.driver"), "false".into())),
            "hook" => conf.push((format!("hook.{name}.enabled"), "false".into())),
            _ => {}
        }
    }
    env.push(("GIT_CONFIG_COUNT".into(), conf.len().to_string().into()));
    for (i, (k, v)) in conf.into_iter().enumerate() {
        env.push((format!("GIT_CONFIG_KEY_{i}"), k.into()));
        env.push((format!("GIT_CONFIG_VALUE_{i}"), v.into()));
    }
    Ok(env)
}

thread_local! {
    static SHARED: std::cell::RefCell<Option<Vec<(PathBuf, Repo)>>> =
        const { std::cell::RefCell::new(None) };
}

pub fn sharing<T>(look: impl FnOnce() -> T) -> T {
    struct Close;
    impl Drop for Close {
        fn drop(&mut self) {
            SHARED.set(None);
        }
    }
    SHARED.set(Some(Vec::new()));
    let _close = Close;
    look()
}

#[derive(Clone)]
struct Repo {
    top: PathBuf,
    git_dir: PathBuf,
    env: Vec<(String, OsString)>,
}

impl Repo {
    fn open(repo: &Path) -> Result<Repo, String> {
        let known = SHARED.with_borrow(|s| {
            let (_, r) = s.as_ref()?.iter().find(|(p, _)| p == repo)?;
            Some(r.clone())
        });
        if let Some(r) = known {
            return Ok(r);
        }
        let r = Repo::check(repo)?;
        SHARED.with_borrow_mut(|s| {
            if let Some(s) = s {
                s.push((repo.to_path_buf(), r.clone()));
            }
        });
        Ok(r)
    }

    fn check(repo: &Path) -> Result<Repo, String> {
        git_new_enough()?;
        let top = super::repo_top(repo)?;
        if !super::same_dir(&top, repo) {
            return Err(t!(
                "서비스에 이어 둔 폴더가 저장소의 맨 위 폴더가 아닙니다: {v}",
                v = repo.display()
            ));
        }
        let git_dir = crate::isolate::common_of(&top)?;
        let env = git_env(&top)?;
        Ok(Repo { top, git_dir, env })
    }

    fn run(&self, args: &[&str], stdin: Option<Vec<u8>>, write: bool) -> Result<Out, String> {
        self.run_with(args, stdin, write, &[])
    }

    fn run_with(
        &self,
        args: &[&str],
        stdin: Option<Vec<u8>>,
        write: bool,
        extra: &[(String, OsString)],
    ) -> Result<Out, String> {
        let mut env = self.env.clone();
        env.extend_from_slice(extra);
        let lock = self.git_dir.join("index.lock");
        let mut o = Opts::new(if write { WRITE } else { LOOK * 3 }).env(env);
        if write {
            o = o.index_lock(&lock);
        } else {
            o = o.read_only();
        }
        o.stdin = stdin;
        git::run(&self.top, args, &o).map_err(|e| match e {
            git::Fail::Spawn(e) => t!("git을 실행하지 못했습니다: {e}", e = e),
            git::Fail::TimedOut { lock } => t!(
                "git이 시간 안에 끝나지 않았습니다. {v}",
                v = lock.unwrap_or_default()
            ),
        })
    }

    fn text(&self, args: &[&str]) -> Result<String, String> {
        let out = self.run(args, None, false)?;
        if !out.success {
            return Err(t!("git이 실패했습니다: {e}", e = out.detail()));
        }
        String::from_utf8(out.stdout)
            .map_err(|_| t!("읽을 수 없는 글자가 든 파일 이름이 있습니다.").to_string())
    }

    fn write(&self, args: &[&str]) -> Result<(), String> {
        let out = self.run(args, None, true)?;
        if out.success {
            Ok(())
        } else {
            Err(out.detail())
        }
    }

    fn looking(&self) -> Opts<'static> {
        Opts::new(LOOK * 3).read_only().env(self.env.clone())
    }

    fn id(&self, name: &str) -> Option<String> {
        if let Some(id) = git::peek_ref(&self.top, name, &self.looking()) {
            return Some(id);
        }
        let args = ["rev-parse", "--verify", "--quiet", "--end-of-options", name];
        git::text_kept(&self.top, &args, &self.looking())
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    }

    fn head_ref(&self) -> Option<String> {
        git::head_ref(&self.top, &self.looking()).ok().flatten()
    }

    fn is_ancestor(&self, a: &str, b: &str) -> Result<bool, String> {
        let args = ["merge-base", "--is-ancestor", a, b];
        let out = git::run_kept(&self.top, &args, &self.looking())
            .map_err(|_| t!("git을 실행하지 못했습니다.").to_string())?;
        match out.code {
            Some(0) => Ok(true),
            Some(1) => Ok(false),
            _ => Err(t!("git이 실패했습니다: {e}", e = out.detail())),
        }
    }

    fn files(&self, rev: &str) -> Result<Vec<String>, String> {
        let args = ["ls-tree", "-r", "-z", "--name-only", "--full-tree", rev];
        let out = git::run_kept(&self.top, &args, &self.looking())
            .map_err(|_| t!("git을 실행하지 못했습니다.").to_string())?;
        if !out.success {
            return Err(t!("git이 실패했습니다: {e}", e = out.detail()));
        }
        Ok(String::from_utf8(out.stdout)
            .map_err(|_| t!("읽을 수 없는 글자가 든 파일 이름이 있습니다.").to_string())?
            .split('\0')
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect())
    }
}

fn git_new_enough() -> Result<(), String> {
    static SEEN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if SEEN.load(std::sync::atomic::Ordering::Relaxed) {
        return Ok(());
    }
    let out = git::run(Path::new("."), &["--version"], &Opts::new(LOOK).read_only())
        .map_err(|_| t!("git을 실행하지 못했습니다.").to_string())?;
    let text = out.stdout_text();
    let mut n = text
        .split_whitespace()
        .nth(2)
        .unwrap_or_default()
        .split('.')
        .map(|x| x.parse::<u32>().unwrap_or(0));
    let (major, minor) = (n.next().unwrap_or(0), n.next().unwrap_or(0));
    if (major, minor) < (2, 41) {
        return Err(t!(
            "이 PC의 git이 낡아 넣지 않습니다. git 2.41 이상으로 올린 뒤 다시 누르십시오."
        )
        .into());
    }
    SEEN.store(true, std::sync::atomic::Ordering::Relaxed);
    Ok(())
}

fn diff(r: &Repo, from: &str, to: &str) -> Result<Vec<(FileChange, String, String)>, String> {
    let out = r.text(&[
        "diff-tree",
        "-r",
        "-z",
        "--no-renames",
        "--no-ext-diff",
        "--no-textconv",
        "--ignore-submodules=none",
        "--end-of-options",
        from,
        to,
    ])?;
    let mut parts = out.split('\0');
    let mut list = Vec::new();
    while let Some(head) = parts.next() {
        let Some(head) = head.strip_prefix(':') else {
            continue;
        };
        let f: Vec<&str> = head.split(' ').collect();
        let (Some(old), Some(new), Some(st)) = (f.first(), f.get(1), f.get(4)) else {
            return Err(t!("바뀐 파일을 읽지 못했습니다.").into());
        };
        let path = parts.next().unwrap_or_default().to_string();
        let kind = match st.chars().next() {
            Some('A') => Kind::Add,
            Some('D') => Kind::Remove,
            _ => Kind::Change,
        };
        list.push((FileChange { path, kind }, old.to_string(), new.to_string()));
    }
    list.sort_by(|a, b| (a.0.kind, &a.0.path).cmp(&(b.0.kind, &b.0.path)));
    Ok(list)
}

fn special(mode: &str) -> bool {
    mode == "120000" || mode == "160000"
}

pub fn runs_something(path: &str) -> bool {
    let p = path.to_lowercase();
    let parts: Vec<&str> = p.split('/').collect();
    let name = parts.last().copied().unwrap_or_default();
    let dirs = &parts[..parts.len().saturating_sub(1)];
    dirs.iter().any(|d| {
        [
            ".github",
            ".vscode",
            ".idea",
            ".vs",
            ".devcontainer",
            ".cargo",
            ".husky",
            ".claude",
            ".codex",
        ]
        .contains(d)
    }) || name.starts_with(".gitlab-ci")
        || name.starts_with("dockerfile")
        || [
            "package.json",
            "makefile",
            ".gitattributes",
            ".gitmodules",
            ".mcp.json",
            "claude.md",
            "agents.md",
            ".envrc",
            ".pre-commit-config.yaml",
            "lefthook.yml",
            "justfile",
            "build.rs",
            "setup.py",
            "conftest.py",
        ]
        .contains(&name)
        || [
            ".cmd", ".bat", ".ps1", ".psm1", ".sh", ".exe", ".dll", ".com", ".scr", ".msi", ".vbs",
            ".wsf", ".hta", ".reg", ".lnk", ".url", ".jar", ".xlsm", ".xlsb", ".docm", ".pptm",
        ]
        .iter()
        .any(|e| name.ends_with(e))
}

fn odd_name(path: &str) -> bool {
    path.split('/').any(|c| {
        c.is_empty()
            || c.chars()
                .any(|x| x.is_control() || (cfg!(windows) && "<>:\"|?*\\".contains(x)))
            || (cfg!(windows) && (c.ends_with('.') || c.ends_with(' ') || reserved(c)))
    })
}

fn reserved(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).to_ascii_lowercase();
    ["con", "prn", "aux", "nul"].contains(&stem.as_str())
        || (stem.len() == 4
            && (stem.starts_with("com") || stem.starts_with("lpt"))
            && stem.as_bytes()[3].is_ascii_digit())
}

fn some(list: &[String]) -> String {
    const SHOW: usize = 8;
    let mut s = list
        .iter()
        .take(SHOW)
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    if list.len() > SHOW {
        s.push_str(&t!(" 밖 {n}개", n = list.len() - SHOW));
    }
    s
}

fn refuse_filters(r: &Repo, paths: &[String], sources: &[&str]) -> Result<(), String> {
    if paths.is_empty() {
        return Ok(());
    }
    let input: Vec<u8> = paths
        .iter()
        .flat_map(|p| p.bytes().chain(std::iter::once(0)))
        .collect();
    let mut looks: Vec<Vec<String>> = vec![
        vec![
            "check-attr".into(),
            "-z".into(),
            "--stdin".into(),
            "filter".into(),
        ],
        vec![
            "check-attr".into(),
            "--cached".into(),
            "-z".into(),
            "--stdin".into(),
            "filter".into(),
        ],
    ];
    for s in sources {
        looks.push(vec![
            "check-attr".into(),
            format!("--source={s}"),
            "-z".into(),
            "--stdin".into(),
            "filter".into(),
        ]);
    }
    for args in looks {
        let a: Vec<&str> = args.iter().map(String::as_str).collect();
        let out = r.run(&a, Some(input.clone()), false)?;
        if !out.success || out.cut {
            return Err(t!("git 속성을 확인하지 못했습니다.").into());
        }
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        let f: Vec<&str> = text.split('\0').collect();
        for c in f.chunks(3) {
            if let [path, _, value] = c
                && !["unspecified", "unset"].contains(value)
            {
                return Err(t!(
                    "이 폴더는 git filter(Git LFS 등)를 써서 Dendra가 넣지 않습니다({file}). 코드를 맡은 사람에게 \
                     부탁하십시오.",
                    file = path
                ));
            }
        }
    }
    Ok(())
}

pub fn look(repo: &Path, base_ref: &str, branch: &str) -> Result<Look, String> {
    let r = Repo::open(repo)?;
    look_in(&r, base_ref, branch)
}

fn look_in(r: &Repo, base_ref: &str, branch: &str) -> Result<Look, String> {
    if !base_ref.starts_with("refs/heads/")
        || base_ref.starts_with(&format!("refs/heads/{}/", crate::isolate::BRANCH_DIR))
    {
        return Err(t!(
            "이 일은 이 PC의 기본 가지가 아닌 {base}에서 이어 만든 것이라 여기서 넣지 않습니다. 코드를 맡은 사람에게 \
             부탁하십시오.",
            base = base_ref
        ));
    }
    let base_id = r.id(&format!("{base_ref}^{{commit}}")).ok_or_else(|| {
        t!(
            "원본 폴더에 {base} 가지가 없습니다.",
            base = short(base_ref)
        )
    })?;
    let full = format!("refs/heads/{branch}");
    super::plain_branch(&r.top, &full)?;
    let Some(tip) = r.id(&format!("{full}^{{commit}}")) else {
        return Ok(Look::Nothing);
    };
    if r.is_ancestor(&tip, &base_id)? {
        return Ok(Look::Nothing);
    }
    let count = ["rev-list", "--count", &tip, "--not", &base_id, "--"];
    let commits = git::text_kept(&r.top, &count, &r.looking())?
        .trim()
        .parse()
        .map_err(|_| t!("git이 실패했습니다: {e}", e = "rev-list"))?;

    let history = r.text(&[
        "log",
        "--raw",
        "-z",
        "-m",
        "--no-renames",
        "--no-color",
        "--no-ext-diff",
        "--no-textconv",
        "--ignore-submodules=none",
        "--format=",
        &tip,
        "--not",
        &base_id,
        "--",
    ])?;
    let mut bad_names = Vec::new();
    let mut bad_modes = Vec::new();
    let mut parts = history.split('\0');
    while let Some(head) = parts.next() {
        let Some(head) = head.trim_start_matches('\n').strip_prefix(':') else {
            continue;
        };
        let f: Vec<&str> = head.split(' ').collect();
        let path = parts.next().unwrap_or_default().to_string();
        if secret_like(&path) {
            bad_names.push(path.clone());
        }
        if f.iter().take(2).any(|m| special(m)) {
            bad_modes.push(path);
        }
    }
    bad_names.sort();
    bad_names.dedup();
    bad_modes.sort();
    bad_modes.dedup();
    if !bad_names.is_empty() {
        return Err(t!(
            "비밀이 들었을 수 있는 이름의 파일이 있어 넣지 않습니다: {files}. 코드를 맡은 사람에게 확인하십시오.",
            files = some(&bad_names)
        ));
    }
    if !bad_modes.is_empty() {
        return Err(t!(
            "바로 가기(링크)나 하위 모듈이 있어 넣지 않습니다: {files}. 코드를 맡은 사람에게 부탁하십시오.",
            files = some(&bad_modes)
        ));
    }

    let empty = crate::isolate::empty_tree(&r.git_dir).to_string();
    let merged = r.run_with(
        &[
            "merge-tree",
            "--write-tree",
            "--no-messages",
            "--name-only",
            "-z",
            &base_id,
            &tip,
        ],
        None,
        false,
        &[("GIT_ATTR_SOURCE".into(), empty.into())],
    )?;
    let text = String::from_utf8_lossy(&merged.stdout).into_owned();
    let mut out = text.split('\0').filter(|s| !s.is_empty());
    let tree = out.next().unwrap_or_default().to_string();
    match merged.code {
        Some(0) if !tree.is_empty() => {}
        Some(1) if !tree.is_empty() => {
            let mut files: Vec<String> = out.map(str::to_string).collect();
            files.sort();
            files.dedup();
            return Ok(Look::Conflict(files));
        }
        _ => {
            return Err(t!(
                "원본과 합칠 수 있는지 확인하지 못했습니다: {e}",
                e = merged.detail()
            ));
        }
    }
    let listed = diff(r, &format!("{base_id}^{{tree}}"), &tree)?;
    if listed.is_empty() {
        return Ok(Look::Nothing);
    }
    let changes: Vec<FileChange> = listed.iter().map(|x| x.0.clone()).collect();
    let odd: Vec<String> = changes
        .iter()
        .filter(|c| c.kind != Kind::Remove && odd_name(&c.path))
        .map(|c| c.path.clone())
        .collect();
    if !odd.is_empty() {
        return Err(t!(
            "이 PC에서 쓸 수 없는 파일 이름이 있어 넣지 않습니다: {files}",
            files = some(&odd)
        ));
    }
    let mut all = r.files(&base_id)?;
    let after = r.files(&tree)?;
    if cfg!(windows) {
        let mut seen = HashMap::new();
        for p in &after {
            if let Some(other) = seen.insert(p.to_lowercase(), p) {
                return Err(t!(
                    "대소문자만 다른 파일 이름이 있어 넣지 않습니다: {a}, {b}",
                    a = other,
                    b = p
                ));
            }
        }
    }
    all.extend(after);
    all.sort();
    all.dedup();
    refuse_filters(r, &all, &[&tree, &base_id])?;
    let runs = changes
        .iter()
        .filter(|c| runs_something(&c.path))
        .map(|c| c.path.clone())
        .collect();
    Ok(Look::Ready(Plan {
        base_id,
        tip,
        tree,
        commits,
        changes,
        runs,
    }))
}

/// `refs/heads/main` → `main`.
pub fn short(base_ref: &str) -> &str {
    base_ref.strip_prefix("refs/heads/").unwrap_or(base_ref)
}

fn is_link(m: &std::fs::Metadata) -> bool {
    crate::isolate::is_link(m)
}

fn folder_ready(r: &Repo, base_ref: &str, changes: &[FileChange]) -> Result<(), String> {
    let head = r.head_ref();
    if head.as_deref() != Some(base_ref) {
        return Err(t!(
            "원본 폴더가 {base}가 아닌 {now}에 있습니다. {base}(으)로 돌려놓은 뒤 다시 누르십시오.",
            base = short(base_ref),
            now = head
                .as_deref()
                .map(short)
                .unwrap_or_else(|| t!("가지 밖의 옛 상태"))
        ));
    }
    let going = [
        "MERGE_HEAD",
        "CHERRY_PICK_HEAD",
        "REVERT_HEAD",
        "BISECT_LOG",
        "BISECT_START",
        "rebase-merge",
        "rebase-apply",
        "sequencer",
    ];
    if going.iter().any(|f| r.git_dir.join(f).exists()) {
        return Err(t!(
            "원본 폴더에서 합치기나 되돌리기 같은 git 작업이 끝나지 않았습니다. 마치거나 그만둔 뒤 다시 누르십시오."
        )
        .into());
    }
    if r.git_dir.join("index.lock").exists() {
        return Err(t!(
            "원본 폴더에서 다른 git 프로그램이 일하는 중입니다(index.lock). 끝난 뒤 다시 누르십시오."
        )
        .into());
    }
    let sparse = r.run(
        &["config", "--type=bool", "core.sparseCheckout"],
        None,
        false,
    )?;
    if sparse.stdout_text().trim() == "true" {
        return Err(
            t!("원본 폴더는 일부 파일만 꺼내 둔 저장소(sparse checkout)라 넣지 않습니다.").into(),
        );
    }
    let status = r.text(&[
        "status",
        "--porcelain=v1",
        "-z",
        "--untracked-files=no",
        "--no-renames",
        "--ignore-submodules=all",
    ])?;
    let dirty: Vec<String> = status
        .split('\0')
        .filter(|l| l.len() > 3)
        .map(|l| l[3..].to_string())
        .collect();
    if !dirty.is_empty() {
        return Err(t!(
            "원본 폴더에 변경 기록(git)에 아직 남기지 않은 바뀜이 {n}개 있습니다: {files}. 편집기에서 저장한 것도 기록에는 \
             남지 않았습니다. 기록에 남기거나 버린 뒤 다시 누르십시오. git을 모르면 코드를 맡은 사람에게 부탁하십시오.",
            n = dirty.len(),
            files = some(&dirty)
        ));
    }
    let want: HashSet<&str> = changes.iter().map(|c| c.path.as_str()).collect();
    let flags = r.text(&["ls-files", "-v", "-z"])?;
    let hidden: Vec<String> = flags
        .split('\0')
        .filter_map(|l| {
            let (tag, path) = l.split_once(' ')?;
            let marked = tag == "S" || tag.chars().any(|c| c.is_ascii_lowercase());
            (marked && want.contains(path)).then(|| path.to_string())
        })
        .collect();
    if !hidden.is_empty() {
        return Err(t!(
            "원본 폴더에서 바뀜을 보지 않게 표시해 둔 파일이 있어 넣지 않습니다: {files}",
            files = some(&hidden)
        ));
    }
    let gone: HashSet<String> = changes
        .iter()
        .filter(|c| c.kind == Kind::Remove)
        .map(|c| c.path.to_lowercase())
        .collect();
    let mut in_way = Vec::new();
    let mut linked = Vec::new();
    let mut locked = Vec::new();
    for c in changes {
        let parts: Vec<&str> = c.path.split('/').collect();
        let mut dir = r.top.clone();
        let mut rel = String::new();
        for p in &parts[..parts.len() - 1] {
            dir.push(p);
            if !rel.is_empty() {
                rel.push('/');
            }
            rel.push_str(p);
            let Ok(m) = std::fs::symlink_metadata(&dir) else {
                break;
            };
            if is_link(&m) {
                linked.push(rel.clone());
                break;
            }
            if !m.is_dir() {
                if c.kind == Kind::Add && !gone.contains(&rel.to_lowercase()) {
                    in_way.push(rel.clone());
                }
                break;
            }
            if std::fs::symlink_metadata(dir.join(".git")).is_ok() {
                linked.push(rel.clone());
                break;
            }
        }
        let file = r.top.join(&c.path);
        let Ok(m) = std::fs::symlink_metadata(&file) else {
            continue;
        };
        if is_link(&m) {
            linked.push(c.path.clone());
        } else if c.kind == Kind::Add {
            if m.is_dir() {
                if !only_gone(&r.top, &c.path, &gone) {
                    in_way.push(c.path.clone());
                }
            } else if !gone.contains(&c.path.to_lowercase()) {
                in_way.push(c.path.clone());
            }
        } else if !m.is_file() {
            in_way.push(c.path.clone());
        } else if held_open(&file) {
            locked.push(c.path.clone());
        }
    }
    linked.sort();
    linked.dedup();
    if !linked.is_empty() {
        return Err(t!(
            "원본 폴더의 {files}은(는) 다른 곳으로 이어지는 폴더나 다른 저장소라 넣지 않습니다.",
            files = some(&linked)
        ));
    }
    in_way.sort();
    in_way.dedup();
    if !in_way.is_empty() {
        return Err(t!(
            "원본 폴더에 아직 변경 기록에 남기지 않은 같은 이름의 파일이 있어 덮어쓰게 됩니다: {files}. 옮기거나 이름을 바꾼 뒤 다시 \
             누르십시오.",
            files = some(&in_way)
        ));
    }
    if !locked.is_empty() {
        return Err(t!(
            "다른 프로그램에서 열려 있는 파일이 있습니다: {files}. 닫은 뒤 다시 누르십시오.",
            files = some(&locked)
        ));
    }
    Ok(())
}

fn only_gone(top: &Path, rel: &str, gone: &HashSet<String>) -> bool {
    let Ok(rd) = std::fs::read_dir(top.join(rel)) else {
        return false;
    };
    for e in rd {
        let Ok(e) = e else { return false };
        let name = format!("{rel}/{}", e.file_name().to_string_lossy());
        let Ok(m) = std::fs::symlink_metadata(e.path()) else {
            return false;
        };
        let ok = if m.is_dir() && !is_link(&m) {
            only_gone(top, &name, gone)
        } else {
            gone.contains(&name.to_lowercase())
        };
        if !ok {
            return false;
        }
    }
    true
}

fn held_open(file: &Path) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const DELETE: u32 = 0x0001_0000;
        std::fs::OpenOptions::new()
            .access_mode(DELETE)
            .share_mode(7)
            .open(file)
            .is_err_and(|e| e.raw_os_error() == Some(32))
    }
    #[cfg(not(windows))]
    {
        let _ = file;
        false
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Preview {
    pub look: Look,
    pub blocked: Option<String>,
    pub remote: bool,
}

pub fn preview(repo: &Path, base_ref: &str, branch: &str) -> Result<Preview, String> {
    let r = Repo::open(repo)?;
    let look = look_in(&r, base_ref, branch)?;
    let (blocked, remote) = match &look {
        Look::Ready(p) => (
            folder_ready(&r, base_ref, &p.changes).err(),
            r.text(&["remote"]).map_or(true, |s| !s.trim().is_empty()),
        ),
        _ => (None, false),
    };
    Ok(Preview {
        look,
        blocked,
        remote,
    })
}

struct Snapshot {
    index: Vec<u8>,
    files: Vec<(PathBuf, Vec<u8>, std::fs::Permissions)>,
    new: Vec<PathBuf>,
    new_dirs: Vec<PathBuf>,
}

impl Snapshot {
    fn take(r: &Repo, changes: &[FileChange]) -> Result<Snapshot, String> {
        let read = |p: &Path| {
            std::fs::read(p).map_err(|e| {
                t!(
                    "파일을 읽지 못해 아무것도 바꾸지 않았습니다: {path}: {e}",
                    path = p.display(),
                    e = e
                )
            })
        };
        let index = read(&r.git_dir.join("index"))?;
        let mut total = 0u64;
        let mut files = Vec::new();
        let mut new = Vec::new();
        let mut new_dirs = BTreeMap::new();
        for c in changes {
            let p = r.top.join(&c.path);
            match std::fs::symlink_metadata(&p) {
                Ok(m) if m.is_file() => {
                    total += m.len();
                    if total > SNAPSHOT_MAX {
                        return Err(t!(
                            "바뀌는 파일이 너무 커서 넣지 않습니다. 코드를 맡은 사람에게 부탁하십시오."
                        )
                        .into());
                    }
                    files.push((p.clone(), read(&p)?, m.permissions()));
                }
                Ok(_) => {}
                Err(_) => new.push(p.clone()),
            }
            let mut d = p.parent();
            while let Some(x) = d.filter(|x| *x != r.top && !x.exists()) {
                new_dirs.insert((usize::MAX - x.components().count(), x.to_path_buf()), ());
                d = x.parent();
            }
        }
        Ok(Snapshot {
            index,
            files,
            new,
            new_dirs: new_dirs.into_keys().map(|k| k.1).collect(),
        })
    }

    fn restore(&self, r: &Repo, to: &str, changes: &[FileChange], moved: bool) -> Vec<String> {
        let mut left = Vec::new();
        for p in &self.new {
            let kept = self.files.iter().any(|(f, _, _)| same_name(f, p));
            if kept || !p.is_file() {
                continue;
            }
            if !wrote(r, to, changes, p) || std::fs::remove_file(p).is_err() {
                left.push(p.display().to_string());
            }
        }
        for d in &self.new_dirs {
            let _ = std::fs::remove_dir(d);
        }
        for (p, bytes, perm) in &self.files {
            if std::fs::read(p).is_ok_and(|now| now == *bytes) {
                continue;
            }
            if std::fs::symlink_metadata(p).is_ok() && !wrote(r, to, changes, p) {
                left.push(p.display().to_string());
                continue;
            }
            let done = p
                .parent()
                .map_or(Ok(()), std::fs::create_dir_all)
                .and_then(|()| std::fs::write(p, bytes))
                .and_then(|()| std::fs::set_permissions(p, perm.clone()));
            if done.is_err() {
                left.push(p.display().to_string());
            }
        }
        let index = r.git_dir.join("index");
        if !std::fs::read(&index).is_ok_and(|now| now == self.index) {
            let ours = r
                .run(
                    &[
                        "diff-index",
                        "--cached",
                        "--quiet",
                        "--ignore-submodules=all",
                        to,
                    ],
                    None,
                    false,
                )
                .is_ok_and(|o| o.success);
            let failed = if ours {
                std::fs::write(&index, &self.index).is_err()
            } else {
                moved
            };
            if failed {
                left.push(index.display().to_string());
            }
        }
        left
    }
}

fn wrote(r: &Repo, to: &str, changes: &[FileChange], p: &Path) -> bool {
    let Ok(now) = std::fs::read(p) else {
        return false;
    };
    changes
        .iter()
        .filter(|c| c.kind != Kind::Remove && same_name(&r.top.join(&c.path), p))
        .any(|c| {
            r.run(
                &["cat-file", "--filters", &format!("{to}:{}", c.path)],
                None,
                false,
            )
            .is_ok_and(|o| o.success && o.stdout.starts_with(&now))
        })
}

fn same_name(a: &Path, b: &Path) -> bool {
    if cfg!(windows) {
        a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
    } else {
        a == b
    }
}

fn move_to(
    r: &Repo,
    base_ref: &str,
    from: &str,
    to: &str,
    changes: &[FileChange],
    note: &str,
    inject: Inject,
) -> Result<(), String> {
    folder_ready(r, base_ref, changes)?;
    if r.id(base_ref).as_deref() != Some(from) {
        return Err(t!("그사이 원본이 바뀌었습니다. 화면을 다시 보고 누르십시오.").into());
    }
    let before = Snapshot::take(r, changes)?;
    let moved = std::cell::Cell::new(false);
    let step = || -> Result<(), String> {
        if inject == Inject::AfterCommit {
            return Err("inject".into());
        }
        r.write(&["update-index", "-q", "--refresh"])?;
        r.write(&["read-tree", "-m", "-u", from, to])?;
        moved.set(true);
        r.write(&["update-index", "-q", "--refresh"])?;
        for c in changes.iter().filter(|c| c.kind == Kind::Remove) {
            let renamed = changes
                .iter()
                .any(|a| a.kind == Kind::Add && a.path.to_lowercase() == c.path.to_lowercase());
            if !renamed && std::fs::symlink_metadata(r.top.join(&c.path)).is_ok_and(|m| m.is_file())
            {
                return Err(t!("지우지 못한 파일이 있습니다: {files}", files = c.path));
            }
        }
        r.write(&["diff-files", "--quiet", "--ignore-submodules=all"])?;
        r.write(&[
            "diff-index",
            "--cached",
            "--quiet",
            "--ignore-submodules=all",
            to,
        ])?;
        if inject == Inject::AfterCheckout {
            return Err("inject".into());
        }
        if r.head_ref().as_deref() != Some(base_ref) {
            return Err(t!("그사이 원본이 바뀌었습니다. 화면을 다시 보고 누르십시오.").into());
        }
        r.write(&["update-ref", "-m", note, base_ref, to, from])
    };
    if let Err(e) = step() {
        if moved.get() && r.id(base_ref).as_deref() == Some(to) {
            return Ok(());
        }
        let left = before.restore(r, to, changes, moved.get());
        return Err(if left.is_empty() {
            t!(
                "넣는 중에 실패해 원본 폴더를 처음대로 돌려놓았습니다. 파일을 연 프로그램이 있으면 닫고 다시 누르십시오. \
                 ({e})",
                e = e
            )
        } else {
            t!(
                "넣는 중에 실패했고 다음 파일은 처음대로 돌려놓지 못했습니다. 코드를 맡은 사람에게 알려 주십시오: \
                 {files} ({e})",
                files = some(&left),
                e = e
            )
        });
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Done {
    pub merge: String,
    pub before: String,
    pub tip: String,
    pub changes: Vec<FileChange>,
}

#[allow(clippy::too_many_arguments)]
pub fn put_in(
    repo: &Path,
    base_ref: &str,
    branch: &str,
    base_id: &str,
    tip: &str,
    author: &str,
    message: &str,
    inject: Inject,
) -> Result<Done, String> {
    let r = Repo::open(repo)?;
    let plan = match look_in(&r, base_ref, branch)? {
        Look::Ready(p) => p,
        Look::Conflict(files) => {
            return Err(t!(
                "원본과 같은 곳을 다르게 고쳐 넣지 않았습니다: {files}",
                files = some(&files)
            ));
        }
        Look::Nothing => return Err(t!("넣을 것이 없습니다.").into()),
    };
    if plan.base_id != base_id || plan.tip != tip {
        return Err(
            t!("그사이 원본이나 이 일의 내용이 바뀌었습니다. 다시 보고 누르십시오.").into(),
        );
    }
    folder_ready(&r, base_ref, &plan.changes)?;
    let name = crate::board::git_name(author);
    let mut who: Vec<(String, OsString)> = Vec::new();
    for k in ["GIT_AUTHOR_NAME", "GIT_COMMITTER_NAME"] {
        who.push((k.into(), name.clone().into()));
    }
    let email = r.run(&["config", "user.email"], None, false)?.stdout_text();
    if email.trim().is_empty() {
        for k in ["GIT_AUTHOR_EMAIL", "GIT_COMMITTER_EMAIL"] {
            who.push((k.into(), "dendra@localhost".into()));
        }
    }
    let out = r.run_with(
        &[
            "commit-tree",
            "--no-gpg-sign",
            &plan.tree,
            "-p",
            &plan.base_id,
            "-p",
            &plan.tip,
            "-m",
            message,
        ],
        None,
        false,
        &who,
    )?;
    let merge = out.stdout_text().trim().to_string();
    if !out.success || merge.is_empty() {
        return Err(t!("커밋하지 못했습니다: {e}", e = out.detail()));
    }
    move_to(
        &r,
        base_ref,
        &plan.base_id,
        &merge,
        &plan.changes,
        "dendra: put in",
        inject,
    )?;
    Ok(Done {
        merge,
        before: plan.base_id,
        tip: plan.tip,
        changes: plan.changes,
    })
}

pub fn can_undo(
    repo: &Path,
    base_ref: &str,
    merge: &str,
    before: &str,
) -> Result<Vec<FileChange>, String> {
    let r = Repo::open(repo)?;
    can_undo_in(&r, base_ref, merge, before)
}

fn can_undo_in(
    r: &Repo,
    base_ref: &str,
    merge: &str,
    before: &str,
) -> Result<Vec<FileChange>, String> {
    let pushed = r.text(&[
        "for-each-ref",
        "--count=1",
        "--format=%(refname:short)",
        &format!("--contains={merge}"),
        "refs/remotes",
    ])?;
    if !pushed.trim().is_empty() {
        return Err(t!(
            "이미 원격({v})에 올라가 되돌리지 않습니다. 되돌리려면 코드를 맡은 사람에게 부탁하십시오.",
            v = pushed.trim()
        ));
    }
    if r.id(base_ref).as_deref() != Some(merge) {
        return Err(t!(
            "넣은 뒤에 원본에 다른 저장(커밋)이 생겨 되돌리지 않습니다. 코드를 맡은 사람에게 부탁하십시오."
        )
        .into());
    }
    let first = r.id(&format!("{merge}^1"));
    if first.as_deref() != Some(before) {
        return Err(t!("넣은 기록이 저장소와 맞지 않아 되돌리지 않습니다.").into());
    }
    let changes: Vec<FileChange> = diff(r, merge, before)?.into_iter().map(|x| x.0).collect();
    let mut all = r.files(merge)?;
    all.extend(r.files(before)?);
    all.sort();
    all.dedup();
    refuse_filters(r, &all, &[merge, before])?;
    folder_ready(r, base_ref, &changes)?;
    Ok(changes)
}

pub fn undo(
    repo: &Path,
    base_ref: &str,
    branch: &str,
    tip: &str,
    merge: &str,
    before: &str,
    inject: Inject,
) -> Result<(), String> {
    let r = Repo::open(repo)?;
    let changes = can_undo_in(&r, base_ref, merge, before)?;
    let full = format!("refs/heads/{branch}");
    super::plain_branch(&r.top, &full)?;
    if r.id(&full).is_none() {
        r.write(&["update-ref", &full, tip, ""])?;
    }
    move_to(
        &r,
        base_ref,
        merge,
        before,
        &changes,
        "dendra: undo put in",
        inject,
    )
}

pub fn contains(repo: &Path, base_ref: &str, commit: &str) -> bool {
    Repo::open(repo)
        .and_then(|r| r.is_ancestor(commit, base_ref))
        .unwrap_or(false)
}

pub fn only_in(repo: &Path, base: &str, mine: &str) -> Result<Vec<String>, String> {
    let out = super::look_repo(
        repo,
        &["rev-list", "--topo-order", base, &format!("^{mine}"), "--"],
    )?;
    Ok(out.lines().map(|l| l.trim().to_string()).collect())
}

pub fn not_in(repo: &Path, base: &str) -> Result<HashSet<String>, String> {
    let out = super::look_repo(
        repo,
        &[
            "for-each-ref",
            "--format=%(refname)",
            &format!("--no-merged={base}"),
            &format!("refs/heads/{}/", crate::isolate::BRANCH_DIR),
        ],
    )?;
    Ok(out
        .lines()
        .filter_map(|l| l.trim().strip_prefix("refs/heads/"))
        .map(str::to_string)
        .collect())
}

pub fn merged_in(repo: &Path, base: &str) -> Result<HashSet<String>, String> {
    let out = super::look_repo(
        repo,
        &[
            "for-each-ref",
            "--format=%(refname)",
            &format!("--merged={base}"),
            &format!("refs/heads/{}/", crate::isolate::BRANCH_DIR),
        ],
    )?;
    Ok(out
        .lines()
        .filter_map(|l| l.trim().strip_prefix("refs/heads/"))
        .map(str::to_string)
        .collect())
}

pub fn card_tip(wt: &Path, branch: &str) -> Result<Option<String>, String> {
    match crate::isolate::own_repo(wt) {
        Some(m) => super::card::tip(&m, &format!("refs/heads/{branch}")),
        None => Ok(None),
    }
}

#[cfg(test)]
#[path = "putin_tests.rs"]
mod tests;

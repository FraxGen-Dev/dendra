//!   (`dendra_core::personal::promote_hosted`).

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use dendra_core::git::{self, Opts};
use dendra_core::hosting::{self as h, Commit, Host, RequestState, me, words};
use dendra_core::lang::{self, Lang};
use dendra_core::proto::Response;
use dendra_core::proto::hosting::{Conflict, HostingOp, RepoView, Share, View};
use dendra_core::t;
use serde::{Deserialize, Serialize};

use crate::ready::{self, Ran, Runner};
use crate::session::Sessions;

static LOCK: Mutex<()> = Mutex::new(());

pub const NET_TIMEOUT: Duration = Duration::from_secs(180);
const GIT_TIMEOUT: Duration = git::TIMEOUT;
pub const MAIN: &str = dendra_core::ko!("회사");

fn main_name() -> String {
    lang::text(lang::ui(), MAIN).to_string()
}

fn is_main(name: &str) -> bool {
    let n = name.trim();
    lang::ALL
        .iter()
        .any(|l| n.eq_ignore_ascii_case(lang::text(*l, MAIN)))
}

fn repo_lang(c: &Ctx, r: &Repo) -> Lang {
    if r.main || r.folder.join(lang::REPO_RECORD).is_file() {
        return lang::repo(&r.folder);
    }
    match c.main_repo() {
        Ok(Some(m)) => lang::repo(&m),
        _ => lang::repo(&r.folder),
    }
}

#[derive(Debug, Clone)]
pub struct Out {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

impl Out {
    fn ok(&self) -> bool {
        self.code == 0
    }
    fn detail(&self) -> String {
        let e = self.stderr.trim();
        let t = if e.is_empty() { self.stdout.trim() } else { e };
        t.chars().take(600).collect()
    }
}

pub trait Cli: Sync {
    fn find(&self, host: Host) -> Option<PathBuf>;
    fn status(&self, exe: &Path, host: Host) -> Option<i32>;
    fn run(
        &self,
        exe: &Path,
        args: &[String],
        cwd: &Path,
        input: Option<&str>,
    ) -> Result<Out, String>;
}

pub struct System;

impl Cli for System {
    fn find(&self, host: Host) -> Option<PathBuf> {
        ready::Env::current().which(host.cli())
    }

    fn status(&self, exe: &Path, host: Host) -> Option<i32> {
        match ready::System.run(exe, &host.status_args(), false) {
            Ran::Exit(c, _) => Some(c),
            Ran::Failed(_) => None,
        }
    }

    fn run(
        &self,
        exe: &Path,
        args: &[String],
        cwd: &Path,
        input: Option<&str>,
    ) -> Result<Out, String> {
        let mut cmd = Command::new(exe);
        cmd.args(args)
            .current_dir(cwd)
            .stdin(if input.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .env("GH_PROMPT_DISABLED", "1")
            .env("NO_PROMPT", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("NO_COLOR", "1");
        for (k, _) in std::env::vars_os() {
            if k.to_str()
                .is_some_and(dendra_core::adapter::claude::is_parent_session_var)
            {
                cmd.env_remove(&k);
            }
        }
        let (mut child, job) = dendra_core::proc::spawn_in_job(&mut cmd).map_err(|e| {
            t!(
                "{exe}을(를) 띄우지 못했습니다: {e}",
                exe = exe.display(),
                e = e
            )
        })?;
        if let (Some(text), Some(mut w)) = (input, child.stdin.take()) {
            let text = text.to_string();
            std::thread::spawn(move || {
                let _ = w.write_all(text.as_bytes());
            });
        }
        let read = |r: Option<Box<dyn Read + Send>>| {
            r.map(|mut r| {
                std::thread::spawn(move || {
                    let mut v = Vec::new();
                    let _ = (&mut r).take(1 << 20).read_to_end(&mut v);
                    let mut sink = [0u8; 4096];
                    while matches!(r.read(&mut sink), Ok(n) if n > 0) {}
                    v
                })
            })
        };
        let out = read(
            child
                .stdout
                .take()
                .map(|r| Box::new(r) as Box<dyn Read + Send>),
        );
        let err = read(
            child
                .stderr
                .take()
                .map(|r| Box::new(r) as Box<dyn Read + Send>),
        );
        let end = Instant::now() + NET_TIMEOUT;
        let status = loop {
            match child.try_wait() {
                Ok(Some(st)) => break Some(st),
                Ok(None) if Instant::now() < end => std::thread::sleep(Duration::from_millis(20)),
                _ => break None,
            }
        };
        let Some(status) = status else {
            let _ = job.kill_all(Duration::from_secs(2));
            let _ = child.kill();
            let _ = child.wait();
            return Err(t!(
                "{exe}이(가) {secs}초 안에 끝나지 않았습니다",
                exe = exe.display(),
                secs = NET_TIMEOUT.as_secs()
            ));
        };
        drop(job);
        let text = |h: Option<std::thread::JoinHandle<Vec<u8>>>| {
            h.and_then(|h| h.join().ok())
                .map(|b| String::from_utf8_lossy(&b).into_owned())
                .unwrap_or_default()
        };
        Ok(Out {
            code: status.code().unwrap_or(-1),
            stdout: text(out),
            stderr: text(err),
        })
    }
}

pub fn handle(sessions: &Sessions, op: &HostingOp) -> Response {
    handle_with(sessions, op, &System)
}

pub fn handle_with(sessions: &Sessions, op: &HostingOp, cli: &dyn Cli) -> Response {
    let _g = LOCK.lock().unwrap_or_else(|p| p.into_inner());
    match run(sessions, op, cli) {
        Ok(mut view) => {
            for s in view
                .done
                .iter_mut()
                .chain(view.notices.iter_mut())
                .chain(view.repos.iter_mut().flat_map(|r| r.lines.iter_mut()))
            {
                *s = hide_userinfo(s);
            }
            Response::Hosting {
                view: Box::new(view),
            }
        }
        Err(message) => Response::Error {
            message: hide_userinfo(&message),
        },
    }
}

#[derive(Debug, Clone)]
struct Repo {
    name: String,
    folder: PathBuf,
    main: bool,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Extras {
    #[serde(default)]
    repos: Vec<Extra>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Extra {
    name: String,
    folder: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Shares {
    #[serde(default)]
    shares: Vec<Stored>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Stored {
    folder: String,
    #[serde(flatten)]
    share: Share,
}

struct Ctx<'a> {
    sessions: &'a Sessions,
    data: PathBuf,
    cli: &'a dyn Cli,
}

impl Ctx<'_> {
    fn dir(&self) -> PathBuf {
        self.data.join("hosting")
    }

    fn load<T: for<'de> Deserialize<'de> + Default>(&self, name: &str) -> Result<T, String> {
        let p = self.dir().join(name);
        match std::fs::read_to_string(&p) {
            Ok(t) => serde_json::from_str(&t).map_err(|e| {
                t!(
                    "호스팅 기록을 읽을 수 없습니다: {p}: {e}",
                    p = p.display(),
                    e = e
                )
            }),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(T::default()),
            Err(e) => Err(t!(
                "호스팅 기록을 읽을 수 없습니다: {p}: {e}",
                p = p.display(),
                e = e
            )),
        }
    }

    fn save<T: Serialize>(&self, name: &str, v: &T) -> Result<(), String> {
        let text = serde_json::to_string_pretty(v).map_err(|e| e.to_string())?;
        dendra_core::personal::store::write_atomic(&self.dir().join(name), text.as_bytes())
    }

    fn main_repo(&self) -> Result<Option<PathBuf>, String> {
        self.sessions.knowledge_repo()
    }

    fn repos(&self) -> Result<Vec<Repo>, String> {
        let mut v = Vec::new();
        if let Some(m) = self.main_repo()? {
            v.push(Repo {
                name: main_name(),
                folder: m,
                main: true,
            });
        }
        let ex: Extras = self.load("repos.json")?;
        for e in ex.repos {
            v.push(Repo {
                name: e.name,
                folder: PathBuf::from(e.folder),
                main: false,
            });
        }
        Ok(v)
    }

    fn resolve(&self, name: Option<&str>) -> Result<Repo, String> {
        let want = name.map(str::trim).filter(|n| !n.is_empty());
        let all = self.repos()?;
        match want {
            None => all.into_iter().find(|r| r.main).ok_or_else(words::no_repo),
            Some(w) if is_main(w) => all.into_iter().find(|r| r.main).ok_or_else(words::no_repo),
            Some(w) => all
                .into_iter()
                .find(|r| !r.main && r.name == w)
                .ok_or_else(|| words::unknown_repo(w)),
        }
    }

    fn shares(&self) -> Result<Shares, String> {
        self.load("shares.json")
    }

    fn last_share(&self, folder: &Path) -> Result<Option<Share>, String> {
        let key = folder.to_string_lossy();
        Ok(self
            .shares()?
            .shares
            .into_iter()
            .rev()
            .find(|s| s.folder == key)
            .map(|s| s.share))
    }

    fn put_share(&self, folder: &Path, share: Share) -> Result<(), String> {
        let key = folder.to_string_lossy().into_owned();
        let mut all = self.shares()?;
        match all
            .shares
            .iter_mut()
            .rev()
            .find(|s| s.folder == key && s.share.branch == share.branch)
        {
            Some(s) => s.share = share,
            None => all.shares.push(Stored { folder: key, share }),
        }
        let mut keep: Vec<Stored> = Vec::new();
        for s in all.shares.into_iter().rev() {
            if keep.iter().filter(|k| k.folder == s.folder).count() < 20 {
                keep.push(s);
            }
        }
        keep.reverse();
        self.save("shares.json", &Shares { shares: keep })
    }

    fn ready(&self, host: Host, notices: &mut Vec<String>) -> Result<PathBuf, String> {
        let exe = self.cli.find(host).ok_or_else(|| words::no_cli(host))?;
        match (host, self.cli.status(&exe, host)) {
            (_, Some(0)) => {}
            (Host::Github, _) => return Err(words::need_login(host)),
            (Host::Gitlab, _) => notices.push(words::login_unknown(host)),
        }
        Ok(exe)
    }
}

fn run(sessions: &Sessions, op: &HostingOp, cli: &dyn Cli) -> Result<View, String> {
    let data = sessions
        .data_dir()
        .ok_or(t!("데몬이 데이터 폴더를 모릅니다"))?
        .to_path_buf();
    let c = Ctx {
        sessions,
        data,
        cli,
    };
    let mut done = Vec::new();
    let mut notices = Vec::new();
    let mut conflict = None;
    let mut preview = None;
    let mut check = false;
    if let Err(e) = do_op(
        &c,
        op,
        &mut done,
        &mut notices,
        &mut conflict,
        &mut preview,
        &mut check,
    ) {
        return Err(if notices.is_empty() {
            e
        } else {
            format!("{e}\n{}", notices.join("\n"))
        });
    }
    let mut repos = Vec::new();
    for r in c.repos()? {
        repos.push(view_of(&c, &r, check)?);
    }
    Ok(View {
        repos,
        done,
        notices,
        conflict,
        preview,
        guide: words::split_guide().into(),
        me: me::load(&c.data),
        me_help: words::me_help().into(),
    })
}

#[allow(clippy::too_many_arguments)]
fn do_op(
    c: &Ctx,
    op: &HostingOp,
    done: &mut Vec<String>,
    notices: &mut Vec<String>,
    conflict: &mut Option<Conflict>,
    preview: &mut Option<String>,
    check: &mut bool,
) -> Result<(), String> {
    match op {
        HostingOp::Status { check: k } => *check = *k,
        HostingOp::Create { host, path } => {
            create(c, *host, path, done, notices)?;
        }
        HostingOp::Link { host, path } => {
            link(c, *host, path, done, notices)?;
            crate::board_sync::auto_on(c.sessions, done, notices);
        }
        HostingOp::Clone {
            host,
            path,
            dest,
            extra,
        } => {
            clone(
                c,
                *host,
                path,
                dest.as_deref(),
                extra.as_deref(),
                done,
                notices,
            )?;
            if extra.is_none() {
                crate::board_sync::auto_on(c.sessions, done, notices);
            }
        }
        HostingOp::Sync { repo, keep_theirs } => {
            let r = c.resolve(repo.as_deref())?;
            *conflict = sync(c, &r, *keep_theirs, done, notices)?;
        }
        HostingOp::Share { repo, title } => {
            let r = c.resolve(repo.as_deref())?;
            share(c, &r, title.as_deref(), done, notices)?;
        }
        HostingOp::Protect {
            repo,
            owners,
            reviews,
            yes,
        } => {
            let r = c.resolve(repo.as_deref())?;
            *preview = protect(c, &r, owners, *reviews, *yes, done, notices)?;
        }
        HostingOp::Me { role } => {
            if let Some(role) = role {
                me::save(
                    &c.data,
                    &me::Me {
                        role: *role,
                        source: me::Source::Person,
                        at: dendra_core::clock::utc_now(),
                    },
                )?;
                done.push(words::me_set(*role));
            }
            notices.push(words::me_line(&me::load(&c.data)));
        }
    }
    Ok(())
}

// ------------------------------------------------------------------------------------------------
// git

fn g(dir: &Path, args: &[&str]) -> Result<String, String> {
    git::text(dir, args, &Opts::new(GIT_TIMEOUT))
}

fn g_net(dir: &Path, args: &[&str]) -> Result<String, String> {
    git::text(dir, args, &Opts::new(NET_TIMEOUT))
}

fn g_read(dir: &Path, args: &[&str]) -> Result<String, String> {
    git::text(dir, args, &Opts::new(GIT_TIMEOUT).read_only())
}

fn config_get(dir: &Path, key: &str) -> Option<String> {
    g_read(dir, &["config", "--local", "--get", key])
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn origin(dir: &Path) -> Option<String> {
    g_read(dir, &["remote", "get-url", h::REMOTE])
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

fn branch(dir: &Path) -> Result<String, String> {
    let b = g_read(dir, &["symbolic-ref", "--quiet", "--short", "HEAD"])
        .map_err(|_| t!("지식 저장소가 갈래 위에 있지 않습니다(detached HEAD).").to_string())?;
    h::check_branch(b.trim())
}

fn has_ref(dir: &Path, r: &str) -> bool {
    git::succeeds(
        dir,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            &format!("{r}^{{commit}}"),
        ],
        GIT_TIMEOUT,
    )
}

fn tracking(b: &str) -> String {
    format!("refs/remotes/{}/{b}", h::REMOTE)
}

fn counts(dir: &Path, b: &str) -> (usize, usize) {
    let t = tracking(b);
    if !has_ref(dir, &t) {
        let n = g_read(dir, &["rev-list", "--count", "HEAD"])
            .ok()
            .and_then(|s| s.trim().parse().ok())
            .unwrap_or(0);
        return (n, 0);
    }
    let out = g_read(
        dir,
        &[
            "rev-list",
            "--left-right",
            "--count",
            &format!("HEAD...{t}"),
        ],
    )
    .unwrap_or_default();
    let mut it = out
        .split_whitespace()
        .map(|n| n.parse::<usize>().unwrap_or(0));
    (it.next().unwrap_or(0), it.next().unwrap_or(0))
}

fn ahead_commits(dir: &Path, b: &str) -> Vec<Commit> {
    let t = tracking(b);
    let range = if has_ref(dir, &t) {
        format!("{t}..HEAD")
    } else {
        "HEAD".into()
    };
    g_read(
        dir,
        &["log", "--reverse", "--format=%H%x1f%s%x1f%an <%ae>", &range],
    )
    .unwrap_or_default()
    .lines()
    .filter_map(|l| {
        let mut p = l.split('\u{1f}');
        Some(Commit {
            hash: p.next()?.to_string(),
            subject: p.next().unwrap_or_default().to_string(),
            author: p.next().unwrap_or_default().to_string(),
        })
    })
    .collect()
}

fn ahead_files(dir: &Path, b: &str) -> Vec<String> {
    let t = tracking(b);
    let out = if has_ref(dir, &t) {
        g_read(
            dir,
            &[
                "diff",
                "--name-only",
                "-z",
                "--no-renames",
                &format!("{t}...HEAD"),
            ],
        )
    } else {
        g_read(dir, &["ls-tree", "-r", "-z", "--name-only", "HEAD"])
    };
    out.unwrap_or_default()
        .split('\0')
        .filter(|s| !s.is_empty())
        .map(String::from)
        .collect()
}

fn dirty(dir: &Path) -> bool {
    g_read(dir, &["status", "--porcelain", "--untracked-files=no"])
        .map(|s| !s.trim().is_empty())
        .unwrap_or(true)
}

fn in_progress(dir: &Path) -> bool {
    [
        "rebase-merge",
        "rebase-apply",
        "MERGE_HEAD",
        "CHERRY_PICK_HEAD",
    ]
    .iter()
    .any(|p| {
        g_read(
            dir,
            &["rev-parse", "--path-format=absolute", "--git-path", p],
        )
        .map(|s| Path::new(s.trim()).exists())
        .unwrap_or(false)
    })
}

fn owners(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    for name in [
        "CODEOWNERS",
        ".github/CODEOWNERS",
        ".gitlab/CODEOWNERS",
        "docs/CODEOWNERS",
    ] {
        let Ok(t) = std::fs::read_to_string(dir.join(name)) else {
            continue;
        };
        for l in t.lines() {
            let l = l.trim();
            if l.starts_with('#') {
                continue;
            }
            for w in l.split_whitespace().skip(1) {
                if w.starts_with('@') && !v.iter().any(|x| x == w) {
                    v.push(w.to_string());
                }
            }
        }
        break;
    }
    v
}

fn stamp() -> String {
    let d: String = dendra_core::clock::utc_now()
        .chars()
        .filter(char::is_ascii_digit)
        .collect();
    if d.len() >= 14 {
        format!("{}-{}", &d[..8], &d[8..14])
    } else {
        d
    }
}

fn shown(url: &str) -> String {
    hide_userinfo(url)
}

pub(crate) fn hide_userinfo(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find("://") {
        out.push_str(&rest[..i + 3]);
        let after = &rest[i + 3..];
        let end = after
            .find(|ch: char| {
                matches!(ch, '/' | '?' | '#' | '\'' | '"' | '(' | ')' | '<' | '>')
                    || ch.is_whitespace()
            })
            .unwrap_or(after.len());
        match after[..end].rfind('@') {
            Some(at) => out.push_str(&after[at + 1..end]),
            None => out.push_str(&after[..end]),
        }
        rest = &after[end..];
    }
    out.push_str(rest);
    out
}

fn ensure_private(
    c: &Ctx,
    exe: &Path,
    host: Host,
    path: &str,
    cwd: &Path,
) -> Result<h::View, String> {
    match view_repo(c, exe, host, path, cwd) {
        Ok(v) if v.private => Ok(v),
        Ok(_) => Err(words::public_refused(host, path)),
        Err(e) => Err(words::private_unknown(host, path, &e)),
    }
}

fn untracked_in_way(dir: &Path, target: &str) -> Result<Vec<String>, String> {
    let others = g_read(dir, &["ls-files", "--others", "-z"])?;
    if others.trim_matches('\0').is_empty() {
        return Ok(Vec::new());
    }
    let theirs = g_read(dir, &["ls-tree", "-r", "--name-only", "-z", target])?;
    Ok(in_way(&others, &theirs))
}

fn in_way(others: &str, theirs: &str) -> Vec<String> {
    fn ups(p: &str) -> impl Iterator<Item = &str> {
        p.match_indices('/').map(|(i, _)| &p[..i])
    }
    let fold = |s: &str| {
        if cfg!(any(windows, target_os = "macos")) {
            s.to_lowercase()
        } else {
            s.to_string()
        }
    };
    let theirs = fold(theirs);
    let files: std::collections::HashSet<&str> =
        theirs.split('\0').filter(|f| !f.is_empty()).collect();
    let dirs: std::collections::HashSet<&str> = files.iter().flat_map(|f| ups(f)).collect();
    others
        .split('\0')
        .filter(|f| !f.is_empty())
        .filter(|f| {
            let f = fold(f);
            let f = f.trim_end_matches('/');
            files.contains(f) || dirs.contains(f) || ups(f).any(|d| files.contains(d))
        })
        .map(str::to_string)
        .collect()
}

pub(crate) fn has_secret_userinfo(url: &str) -> bool {
    let Some(i) = url.find("://") else {
        return false;
    };
    let scheme = url[..i].to_ascii_lowercase();
    let after = &url[i + 3..];
    let end = after
        .find(|ch: char| matches!(ch, '/' | '?' | '#') || ch.is_whitespace())
        .unwrap_or(after.len());
    let Some(at) = after[..end].rfind('@') else {
        return false;
    };
    let user = &after[..at];
    user.contains(':') || !matches!(scheme.as_str(), "ssh" | "git+ssh" | "ssh+git")
}

pub(crate) fn same_remote(a: &str, b: &str) -> bool {
    fn norm(s: &str) -> String {
        let s = s.trim().replace('\\', "/");
        let rest = match s.find("://") {
            Some(i) => {
                let after = &s[i + 3..];
                let (auth, path) = after.split_at(after.find('/').unwrap_or(after.len()));
                let host = auth.rsplit('@').next().unwrap_or(auth);
                let host = host.split(':').next().unwrap_or(host);
                format!("{host}{path}")
            }
            None => match s.split_once(':') {
                Some((h, p)) if h.chars().count() > 1 && !h.contains('/') => {
                    let host = h.rsplit('@').next().unwrap_or(h);
                    format!("{host}/{}", p.trim_start_matches('/'))
                }
                _ => s.clone(),
            },
        };
        rest.trim_end_matches('/')
            .trim_end_matches(".git")
            .trim_end_matches('/')
            .to_ascii_lowercase()
    }
    norm(a) == norm(b)
}

fn same_url(a: &str, b: &str) -> bool {
    let n = |s: &str| {
        s.trim()
            .trim_end_matches('/')
            .trim_end_matches(".git")
            .replace('\\', "/")
            .to_ascii_lowercase()
    };
    n(a) == n(b)
}

pub(crate) fn check_private(sessions: &Sessions, dir: &Path) -> Result<String, String> {
    let host = h::hosted(dir).ok_or_else(words::no_repo)?;
    let path = config_get(dir, h::CONFIG_PATH).ok_or_else(words::no_repo)?;
    let path = h::check_path(host, &path)?;
    let data = sessions
        .data_dir()
        .ok_or(t!("데몬이 데이터 폴더를 모릅니다"))?
        .to_path_buf();
    let c = Ctx {
        sessions,
        data,
        cli: &System,
    };
    let exe = System.find(host).ok_or_else(|| words::no_cli(host))?;
    ensure_private(&c, &exe, host, &path, dir).map(|v| v.url)
}

// ------------------------------------------------------------------------------------------------

fn view_repo(c: &Ctx, exe: &Path, host: Host, path: &str, cwd: &Path) -> Result<h::View, String> {
    let o = c.cli.run(exe, &h::view_args(host, path), cwd, None)?;
    if !o.ok() {
        return Err(t!(
            "{host} 저장소 {path}를 볼 수 없습니다: {detail}",
            host = host.label(),
            path = path,
            detail = o.detail()
        ));
    }
    h::parse_view(host, &o.stdout)
}

fn create(
    c: &Ctx,
    host: Host,
    path: &str,
    done: &mut Vec<String>,
    notices: &mut Vec<String>,
) -> Result<(), String> {
    let path = h::check_path(host, path)?;
    let repo = c.main_repo()?.ok_or_else(words::no_repo)?;
    if let Some(o) = origin(&repo) {
        return Err(words::origin_differs(&shown(&o)));
    }
    if dirty(&repo) {
        return Err(words::dirty());
    }
    let b = branch(&repo)?;
    let exe = c.ready(host, notices)?;
    let cwd = c.dir();
    std::fs::create_dir_all(&cwd).map_err(|e| format!("{}: {e}", cwd.display()))?;
    let o = c
        .cli
        .run(&exe, &h::create_args(host, &path, &b), &cwd, None)?;
    if !o.ok() {
        return Err(t!(
            "{host} 저장소 {path}를 만들지 못했습니다: {detail}",
            host = host.label(),
            path = path,
            detail = o.detail()
        ));
    }
    let v = ensure_private(c, &exe, host, &path, &cwd)?;
    g(&repo, &["remote", "add", h::REMOTE, &v.url])?;
    g(&repo, &["config", "--local", h::CONFIG_HOST, host.id()])?;
    g(&repo, &["config", "--local", h::CONFIG_PATH, &path])?;
    g_net(
        &repo,
        &[
            "push",
            "--quiet",
            "--set-upstream",
            h::REMOTE,
            &format!("refs/heads/{b}:refs/heads/{b}"),
        ],
    )
    .map_err(|e| words::push_failed(&e))?;
    done.push(words::created(host, &path, &v.url));
    Ok(())
}

fn link(
    c: &Ctx,
    host: Host,
    path: &str,
    done: &mut Vec<String>,
    notices: &mut Vec<String>,
) -> Result<(), String> {
    let path = h::check_path(host, path)?;
    let repo = c.main_repo()?.ok_or_else(words::no_repo)?;
    let exe = c.ready(host, notices)?;
    let v = ensure_private(c, &exe, host, &path, &c.data)?;
    match origin(&repo) {
        Some(o) if !same_url(&o, &v.url) => return Err(words::origin_differs(&shown(&o))),
        Some(_) => {}
        None => {
            g(&repo, &["remote", "add", h::REMOTE, &v.url])?;
        }
    }
    g(&repo, &["config", "--local", h::CONFIG_HOST, host.id()])?;
    g(&repo, &["config", "--local", h::CONFIG_PATH, &path])?;
    done.push(words::linked(host, &path));
    let heads =
        g_net(&repo, &["ls-remote", "--heads", h::REMOTE]).map_err(|e| words::fetch_failed(&e))?;
    if heads.trim().is_empty() {
        let b = branch(&repo)?;
        ensure_private(c, &exe, host, &path, &c.data)?;
        g_net(
            &repo,
            &[
                "push",
                "--quiet",
                "--set-upstream",
                h::REMOTE,
                &format!("refs/heads/{b}:refs/heads/{b}"),
            ],
        )
        .map_err(|e| words::push_failed(&e))?;
        done.push(words::first_push(host, &path));
    } else {
        notices.push(words::link_not_empty());
    }
    Ok(())
}

fn check_name(s: &str) -> Result<String, String> {
    let t = s.trim();
    let ok = !t.is_empty()
        && t.chars().count() <= 40
        && !is_main(t)
        && t.chars().all(|ch| {
            ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_') || ('가'..='힣').contains(&ch)
        });
    if ok {
        Ok(t.to_string())
    } else {
        Err(words::bad_name(s))
    }
}

#[allow(clippy::too_many_arguments)]
fn clone(
    c: &Ctx,
    host: Host,
    path: &str,
    dest: Option<&str>,
    extra: Option<&str>,
    done: &mut Vec<String>,
    notices: &mut Vec<String>,
) -> Result<(), String> {
    let path = h::check_path(host, path)?;
    let extra = extra.map(check_name).transpose()?;
    let mut ex: Extras = c.load("repos.json")?;
    let dest: PathBuf = match (&extra, dest) {
        (_, Some(d)) => PathBuf::from(d),
        (Some(n), None) => c.data.join("repos").join(n),
        (None, None) => {
            return Err(t!("지식 저장소로 받을 폴더를 주십시오(`--to <폴더>`).").into());
        }
    };
    if !dest.is_absolute() {
        return Err(t!(
            "받을 폴더는 절대 경로여야 합니다: {dest}",
            dest = dest.display()
        ));
    }
    match &extra {
        None if c.main_repo()?.is_some() => {
            return Err(t!(
                "이미 지식 저장소가 연결되어 있습니다. 인사·경영 같은 덧붙일 저장소면 `--extra <이름>`을 주십시오."
            )
            .into());
        }
        Some(n) if ex.repos.iter().any(|r| &r.name == n) => {
            return Err(t!("'{n}'은(는) 이미 연결된 저장소 이름입니다.", n = n));
        }
        _ => {}
    }
    if dest.exists()
        && std::fs::read_dir(&dest)
            .map(|mut d| d.next().is_some())
            .unwrap_or(true)
    {
        return Err(words::dest_exists(&dest.display().to_string()));
    }
    let exe = c.ready(host, notices)?;
    let parent = dest
        .parent()
        .ok_or_else(|| t!("받을 폴더가 맞지 않습니다: {dest}", dest = dest.display()))?;
    std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    let d = dest.to_str().ok_or_else(|| {
        t!(
            "받을 폴더 이름이 UTF-8이 아닙니다: {dest}",
            dest = dest.display()
        )
    })?;
    ensure_private(c, &exe, host, &path, parent)?;
    let o = c
        .cli
        .run(&exe, &h::clone_args(host, &path, d), parent, None)?;
    if !o.ok() || !dest.join(".git").exists() {
        return Err(format!(
            "{} ({})",
            words::clone_refused(host, &path),
            o.detail()
        ));
    }
    g(&dest, &["config", "--local", h::CONFIG_HOST, host.id()])?;
    g(&dest, &["config", "--local", h::CONFIG_PATH, &path])?;
    match extra {
        None => {
            let _g = crate::cards::board_lock();
            crate::cards::connect(c.sessions, d, None)?;
            done.push(words::cloned_main(&path, d));
            let m = me::load(&c.data);
            if m.source == me::Source::Default {
                me::save(
                    &c.data,
                    &me::Me {
                        role: me::PersonRole::Staff,
                        source: me::Source::Clone,
                        at: dendra_core::clock::utc_now(),
                    },
                )?;
            }
            notices.push(words::me_line(&me::load(&c.data)));
        }
        Some(n) => {
            ex.repos.push(Extra {
                name: n.clone(),
                folder: d.to_string(),
            });
            c.save("repos.json", &ex)?;
            done.push(words::cloned_extra(&n, &path, d));
        }
    }
    Ok(())
}

// ------------------------------------------------------------------------------------------------

fn hosted(r: &Repo) -> Result<Host, String> {
    match (h::hosted(&r.folder), origin(&r.folder)) {
        (Some(host), Some(_)) => Ok(host),
        _ => Err(words::not_hosted(&r.name)),
    }
}

fn guard_lock(r: &Repo) -> Option<std::sync::MutexGuard<'static, ()>> {
    r.main.then(crate::cards::board_lock)
}

fn refresh_share(c: &Ctx, r: &Repo, host: Host) -> Option<Share> {
    let mut s = c.last_share(&r.folder).ok()??;
    if s.state == RequestState::Open || s.state == RequestState::Unknown {
        let exe = c.cli.find(host)?;
        if let Ok(o) = c.cli.run(
            &exe,
            &h::request_view_args(host, &s.branch),
            &r.folder,
            None,
        ) && o.ok()
        {
            let (state, url) = h::parse_request_view(&o.stdout);
            if state != RequestState::Unknown {
                s.state = state;
            }
            if s.url.is_none() {
                s.url = url;
            }
            let _ = c.put_share(&r.folder, s.clone());
        }
    }
    Some(s)
}

fn sync(
    c: &Ctx,
    r: &Repo,
    keep_theirs: bool,
    done: &mut Vec<String>,
    notices: &mut Vec<String>,
) -> Result<Option<Conflict>, String> {
    let host = hosted(r)?;
    let dir = &r.folder;
    if in_progress(dir) {
        return Err(words::in_progress());
    }
    let b = branch(dir)?;
    g_net(dir, &["fetch", "--quiet", "--prune", h::REMOTE]).map_err(|e| words::fetch_failed(&e))?;
    let t = tracking(&b);
    if !has_ref(dir, &t) {
        return Err(t!(
            "회사 저장소에 '{b}' 갈래가 없습니다. 처음 올리기가 끝나지 않았을 수 있습니다.",
            b = b
        ));
    }
    let share = refresh_share(c, r, host);
    if share
        .as_ref()
        .is_some_and(|s| s.state == RequestState::Closed)
    {
        notices.push(words::share_closed(host));
    }
    let conflict = {
        let _g = guard_lock(r);
        if dirty(dir) {
            return Err(words::dirty());
        }
        let (ahead, behind) = counts(dir, &b);
        let mine = ahead_commits(dir, &b);
        let merged_share = share
            .as_ref()
            .filter(|s| s.state == RequestState::Merged)
            .is_some_and(|s| !mine.is_empty() && mine.iter().all(|m| s.commits.contains(&m.hash)));
        if keep_theirs {
            if ahead > 0 {
                let way = untracked_in_way(dir, &t)?;
                if !way.is_empty() {
                    return Err(words::untracked_in_way(&way));
                }
                let backup = format!("dendra/kept/{}", stamp());
                g(dir, &["branch", &backup, "HEAD"])?;
                g(dir, &["reset", "--quiet", "--hard", &t])?;
                done.push(words::kept_theirs(&backup, ahead));
            } else if behind > 0 {
                g(dir, &["merge", "--quiet", "--ff-only", &t])?;
                done.push(words::fast_forward(behind));
            } else {
                done.push(words::up_to_date());
            }
            None
        } else if ahead == 0 && behind == 0 {
            done.push(words::up_to_date());
            None
        } else if ahead == 0 {
            g(dir, &["merge", "--quiet", "--ff-only", &t])?;
            done.push(words::fast_forward(behind));
            None
        } else if merged_share {
            let way = untracked_in_way(dir, &t)?;
            if !way.is_empty() {
                return Err(words::untracked_in_way(&way));
            }
            g(dir, &["reset", "--quiet", "--hard", &t])?;
            done.push(words::merged_back(behind));
            None
        } else if behind == 0 {
            done.push(words::ahead_behind(ahead, 0));
            None
        } else {
            match git::run(dir, &["rebase", "--quiet", &t], &Opts::new(GIT_TIMEOUT)) {
                Ok(o) if o.success => {
                    done.push(words::rebased(behind, ahead));
                    None
                }
                _ => {
                    let files: Vec<String> =
                        g_read(dir, &["diff", "--name-only", "-z", "--diff-filter=U"])
                            .unwrap_or_default()
                            .split('\0')
                            .filter(|s| !s.is_empty())
                            .map(String::from)
                            .collect();
                    let _ = g(dir, &["rebase", "--abort"]);
                    if in_progress(dir) {
                        notices.push(words::in_progress());
                    }
                    let message = words::conflict(&files);
                    done.push(message.clone());
                    Some(Conflict {
                        repo: r.name.clone(),
                        files,
                        message,
                    })
                }
            }
        }
    };
    if r.main && conflict.is_none() {
        let dir = dir.clone();
        let merged = move |rel: &str| {
            g_read(
                &dir,
                &["rev-parse", "--verify", "--quiet", &format!("{t}:{rel}")],
            )
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
        };
        match dendra_core::personal::promote_hosted(&c.data, &merged) {
            Ok(0) => {}
            Ok(n) => {
                done.push(words::personal_promoted(n));
                c.sessions.reseal_personal();
            }
            Err(e) => notices.push(e),
        }
    }
    Ok(conflict)
}

// ------------------------------------------------------------------------------------------------

fn share(
    c: &Ctx,
    r: &Repo,
    title: Option<&str>,
    done: &mut Vec<String>,
    notices: &mut Vec<String>,
) -> Result<(), String> {
    let host = hosted(r)?;
    let dir = &r.folder;
    if in_progress(dir) {
        return Err(words::in_progress());
    }
    let b = branch(dir)?;
    let exe = c.ready(host, notices)?;
    g_net(dir, &["fetch", "--quiet", "--prune", h::REMOTE]).map_err(|e| words::fetch_failed(&e))?;
    if dirty(dir) {
        notices
            .push(t!("기록(커밋)하지 않은 고침은 올리지 않았습니다. 기록한 것만 올립니다.").into());
    }
    let (_, behind) = counts(dir, &b);
    if behind > 0 {
        notices.push(t!(
            "회사 저장소에 받아 오지 않은 변경 {behind}개가 있습니다. 받아 오기를 먼저 하면 같은 파일을 고쳤는지 미리 봅니다.",
            behind = behind
        ));
    }
    let commits = ahead_commits(dir, &b);
    if commits.is_empty() {
        done.push(words::nothing_to_share());
        return Ok(());
    }
    let path = config_get(dir, h::CONFIG_PATH)
        .ok_or_else(|| words::not_hosted(&r.name))
        .and_then(|p| h::check_path(host, &p))?;
    ensure_private(c, &exe, host, &path, dir)?;
    let head = match git::peek_head(dir, &git::Opts::new(GIT_TIMEOUT).read_only()) {
        Some(Some(h)) => h,
        _ => g_read(dir, &["rev-parse", "HEAD"])?.trim().to_string(),
    };
    let files = ahead_files(dir, &b);
    let guarded = files.iter().any(|f| h::area(f).guarded());
    let hashes: Vec<String> = commits.iter().map(|c| c.hash.clone()).collect();
    if let Some(mut s) = refresh_share(c, r, host).filter(|s| {
        s.state == RequestState::Open
            && s.branch.starts_with(h::SHARE_PREFIX)
            && h::check_branch(&s.branch).is_ok()
    }) {
        g_net(
            dir,
            &[
                "push",
                "--quiet",
                &format!("--force-with-lease=refs/heads/{}", s.branch),
                h::REMOTE,
                &format!("{head}:refs/heads/{}", s.branch),
            ],
        )
        .map_err(|e| words::push_failed(&e))?;
        s.commits = hashes;
        s.guarded = s.guarded || guarded;
        s.at = dendra_core::clock::utc_now();
        let url = s.url.clone().unwrap_or_else(|| s.branch.clone());
        c.put_share(dir, s)?;
        done.push(words::share_updated(host, &url));
        return Ok(());
    }
    let st = stamp();
    let mut n = 0;
    let mut name = h::share_branch(&st, n);
    while has_ref(dir, &format!("refs/remotes/{}/{name}", h::REMOTE)) {
        n += 1;
        name = h::share_branch(&st, n);
    }
    g_net(
        dir,
        &[
            "push",
            "--quiet",
            h::REMOTE,
            &format!("{head}:refs/heads/{name}"),
        ],
    )
    .map_err(|e| words::push_failed(&e))?;
    let rl = repo_lang(c, r);
    let title = title
        .map(|t| t.replace(['\r', '\n'], " ").trim().to_string())
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| h::request_title(rl, &files));
    let mut body = h::request_body(rl, host, &commits, &files);
    if config_get(dir, h::CONFIG_GUARD).as_deref() != Some("on") {
        body.push_str("\n\n");
        body.push_str(words::unguarded_body(rl));
        body.push('\n');
    }
    let mut s = Share {
        branch: name.clone(),
        url: None,
        title: title.clone(),
        at: dendra_core::clock::utc_now(),
        state: RequestState::Unknown,
        commits: hashes,
        guarded,
    };
    match c.cli.run(
        &exe,
        &h::request_create_args(host, &b, &name, &title),
        dir,
        Some(&body),
    ) {
        Ok(o) if o.ok() => {
            s.url = h::request_url(&o.stdout);
            s.state = RequestState::Open;
            done.push(words::shared(
                host,
                s.url.as_deref().unwrap_or(&name),
                guarded,
            ));
        }
        Ok(o) => notices.push(words::request_failed(host, &o.detail())),
        Err(e) => notices.push(words::request_failed(host, &e)),
    }
    c.put_share(dir, s)?;
    Ok(())
}

// ------------------------------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn protect(
    c: &Ctx,
    r: &Repo,
    owners: &[String],
    reviews: u8,
    yes: bool,
    done: &mut Vec<String>,
    notices: &mut Vec<String>,
) -> Result<Option<String>, String> {
    let host = hosted(r)?;
    let path = config_get(&r.folder, h::CONFIG_PATH)
        .ok_or_else(|| words::not_hosted(&r.name))
        .and_then(|p| h::check_path(host, &p))?;
    let owners: Vec<String> = owners
        .iter()
        .map(|o| h::check_owner(o))
        .collect::<Result<_, _>>()?;
    let b = branch(&r.folder)?;
    let calls = h::protect_calls(host, &path, &b, reviews);
    let rl = repo_lang(c, r);
    let text = h::codeowners(rl, &owners);
    if !yes {
        notices.push(words::protect_preview(host, &owners));
        notices.push(words::protect_plan_note(host).into());
        for call in &calls {
            notices.push(call.what.clone());
        }
        return Ok(Some(text));
    }
    if owners.is_empty() {
        return Err(words::need_owner());
    }
    let exe = c.ready(host, notices)?;
    let mut guarded = true;
    let mut removed = false;
    for call in &calls {
        let o = c
            .cli
            .run(&exe, &call.args, &r.folder, call.body.as_deref())?;
        if o.ok() {
            if call.args.iter().any(|a| a == "DELETE") {
                removed = true;
            }
            done.push(call.what.clone());
        } else if !call.optional && removed {
            g(&r.folder, &["config", "--local", h::CONFIG_GUARD, "lost"])?;
            return Err(format!(
                "{} {}",
                words::protection_lost(host, &b),
                words::protect_failed(&call.what, &o.detail())
            ));
        } else if !call.optional && h::plan_refused(host, &format!("{} {}", o.stderr, o.stdout)) {
            g(&r.folder, &["config", "--local", h::CONFIG_GUARD, "none"])?;
            notices.push(words::plan_refused(host));
            guarded = false;
            break;
        } else if call.optional {
            notices.push(words::protect_optional_failed(&call.what));
        } else {
            return Err(format!(
                "{} {}",
                words::protect_failed(&call.what, &o.detail()),
                words::protect_plan_note(host)
            ));
        }
    }
    let file = r.folder.join("CODEOWNERS");
    let same = std::fs::read_to_string(&file)
        .map(|t| t.replace("\r\n", "\n") == text)
        .unwrap_or(false);
    if !same {
        let _g = guard_lock(r);
        dendra_core::personal::store::write_atomic(&file, text.as_bytes())?;
        dendra_core::board::git::commit_paths(
            &r.folder,
            &["CODEOWNERS".to_string()],
            &words::owners_commit(rl, &owners),
        )?;
    }
    if guarded {
        g(&r.folder, &["config", "--local", h::CONFIG_GUARD, "on"])?;
        done.push(words::protected(host));
    }
    share(c, r, Some(words::owners_title(rl)), done, notices)?;
    Ok(Some(text))
}

// ------------------------------------------------------------------------------------------------

fn view_of(c: &Ctx, r: &Repo, check: bool) -> Result<RepoView, String> {
    let dir = &r.folder;
    let mut v = RepoView {
        name: r.name.clone(),
        main: r.main,
        folder: dir.display().to_string(),
        ..RepoView::default()
    };
    if !dir.is_dir() {
        v.lines
            .push(t!("폴더가 없습니다: {dir}", dir = dir.display()));
        return Ok(v);
    }
    v.remote = origin(dir).map(|o| shown(&o));
    v.host = h::hosted(dir).or_else(|| v.remote.as_deref().and_then(h::infer));
    v.path = config_get(dir, h::CONFIG_PATH);
    v.branch = branch(dir).ok();
    v.dirty = dirty(dir);
    v.in_progress = in_progress(dir);
    v.owners = owners(dir);
    v.guard = match config_get(dir, h::CONFIG_GUARD).as_deref() {
        Some("on") => Some(true),
        Some("none") | Some("lost") => Some(false),
        _ => None,
    };
    if let Some(b) = &v.branch {
        (v.ahead, v.behind) = counts(dir, b);
        if v.remote.is_some() {
            v.guarded = ahead_files(dir, b)
                .into_iter()
                .filter(|f| h::area(f).guarded())
                .collect();
        }
    }
    v.share = c.last_share(dir)?;
    if check && let Some(host) = v.host {
        let exe = c.cli.find(host);
        v.cli = Some(exe.is_some());
        v.login = exe
            .and_then(|e| c.cli.status(&e, host))
            .map(|code| code == 0);
    }
    match (v.remote.is_some(), h::hosted(dir)) {
        (false, _) => v.lines.push(words::not_hosted(&r.name)),
        (true, None) => v.lines.push(
            t!("원격 저장소는 있지만 Dendra 호스팅 연결이 아닙니다. `dndr hosting link --host <github|gitlab> --repo <주인/이름>`.")
                .into(),
        ),
        (true, Some(host)) => {
            v.lines.push(format!(
                "{} {}",
                host.label(),
                v.path.clone().unwrap_or_default()
            ));
            v.lines.push(words::ahead_behind(v.ahead, v.behind));
            if !v.guarded.is_empty() {
                v.lines.push(words::guarded_pending(v.guarded.len()));
            }
            match v.guard {
                Some(true) => {}
                Some(false) if config_get(dir, h::CONFIG_GUARD).as_deref() == Some("lost") => v
                    .lines
                    .push(words::protection_lost(host, v.branch.as_deref().unwrap_or("main"))),
                Some(false) => v.lines.push(words::unguarded(host)),
                None => v.lines.push(words::no_server_guard()),
            }
            if let Some(s) = &v.share {
                let state = match s.state {
                    RequestState::Open => t!("승인 기다림"),
                    RequestState::Merged => t!("합쳐짐"),
                    RequestState::Closed => t!("닫힘(합치지 않음)"),
                    RequestState::Unknown => t!("모름"),
                };
                v.lines.push(t!(
                    "마지막 {req}: {title} · {state}{url}",
                    req = host.request_word(),
                    title = s.title,
                    state = state,
                    url = s
                        .url
                        .as_deref()
                        .map(|u| format!(" · {u}"))
                        .unwrap_or_default()
                ));
            }
            match (v.cli, v.login) {
                (Some(false), _) => v.lines.push(words::no_cli(host)),
                (Some(true), Some(false)) if host == Host::Github => {
                    v.lines.push(words::need_login(host))
                }
                _ => {}
            }
        }
    }
    if v.dirty {
        v.lines.push(words::dirty());
    }
    if v.in_progress {
        v.lines.push(words::in_progress());
    }
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::{
        check_name, has_secret_userinfo, hide_userinfo, in_way, is_main, main_name, same_remote,
        shown,
    };
    use dendra_core::lang::{self, Lang};

    #[test]
    fn 지식_저장소의_이름은_두_말을_모두_받는다() {
        for l in lang::ALL {
            lang::with(l, || {
                for n in ["회사", "Company", "company", " COMPANY "] {
                    assert!(is_main(n), "{l} {n}");
                    assert!(check_name(n).is_err(), "{l} {n}");
                }
                assert!(!is_main("인사") && !is_main("hr"), "{l}");
                assert!(
                    check_name("인사").is_ok() && check_name("hr").is_ok(),
                    "{l}"
                );
                assert!(is_main(&main_name()), "{l}");
            });
        }
        assert_eq!(lang::with(Lang::Ko, main_name), "회사");
        assert_eq!(lang::with(Lang::En, main_name), "Company");
    }

    #[test]
    fn 받으면_지워질_새_파일을_모두_찾는다() {
        let theirs = "자료\0문서/안내/첫째.md\0Notes.md\0";
        let got = in_way(
            "자료/초안.txt\0문서/안내\0문서/메모.md\0자료집.md\0문서/\0notes.md\0",
            theirs,
        );
        let mut want = vec!["자료/초안.txt", "문서/안내", "문서/"];
        if cfg!(any(windows, target_os = "macos")) {
            want.push("notes.md");
        }
        assert_eq!(got, want);
    }

    #[test]
    fn git_오류_글_속_주소의_사용자_정보를_가린다() {
        let e = "fatal: unable to access 'https://kim:ghp_SECRET1@github.com/acme/k.git/': 403\n\
                 remote: denied https://oauth2:glpat-SECRET2@gitlab.example.com/a/b.git and http://u@h.example/x";
        let m = hide_userinfo(e);
        assert!(
            !m.contains("SECRET1") && !m.contains("SECRET2") && !m.contains("u@h"),
            "{m}"
        );
        assert!(m.contains("'https://github.com/acme/k.git/'"), "{m}");
        assert!(
            m.contains("https://gitlab.example.com/a/b.git and http://h.example/x"),
            "{m}"
        );
        assert_eq!(hide_userinfo("주소 없음 a@b"), "주소 없음 a@b");
        assert_eq!(hide_userinfo("끝 https://"), "끝 https://");
    }

    #[test]
    fn 보이는_원격_주소에는_사용자_정보가_없다() {
        assert_eq!(
            shown("https://x-access-token:ghp_abc@github.com/acme/k.git"),
            "https://github.com/acme/k.git"
        );
        assert_eq!(
            shown("https://oauth2:glpat@gitlab.example.com/a/b.git"),
            "https://gitlab.example.com/a/b.git"
        );
        assert_eq!(
            shown("https://github.com/acme/k.git"),
            "https://github.com/acme/k.git"
        );
        assert_eq!(shown("https://host/a/@b.git"), "https://host/a/@b.git");
        assert_eq!(
            shown("git@github.com:acme/k.git"),
            "git@github.com:acme/k.git"
        );
        assert_eq!(shown(r"C:\repos\회사 지식"), r"C:\repos\회사 지식");
    }

    #[test]
    fn 주소의_로그인_정보를_가린다() {
        for url in [
            "https://x-access-token:ghp_abc@github.com/acme/k.git",
            "https://ghp_abc@github.com/acme/k.git",
            "https://oauth2:glpat@gitlab.example.com/a/b.git",
            "HTTP://kim@127.0.0.1:9/a.git",
            "ssh://git:비밀@github.com/acme/k.git",
        ] {
            assert!(has_secret_userinfo(url), "{url}");
        }
        for url in [
            "https://github.com/acme/k.git",
            "git@github.com:acme/k.git",
            "ssh://git@github.com/acme/k.git",
            "https://host/a/@b.git",
            r"C:\repos\회사 지식.git",
            "C:/가짜 호스팅/서버/gh/acme/board.git",
        ] {
            assert!(!has_secret_userinfo(url), "{url}");
        }
    }

    #[test]
    fn 같은_원격인지_본다() {
        assert!(same_remote(
            "git@github.com:Acme/K.git",
            "https://github.com/acme/k.git"
        ));
        assert!(same_remote(
            "ssh://git@github.com:22/acme/k",
            "https://github.com/acme/k.git"
        ));
        assert!(same_remote(
            r"C:\가짜 호스팅\서버\gh\acme\board.git",
            "C:/가짜 호스팅/서버/gh/acme/board"
        ));
        assert!(!same_remote(
            "https://github.com/acme/k.git",
            "https://github.com/acme/other.git"
        ));
        assert!(!same_remote(
            "https://evil.example/acme/k.git",
            "https://github.com/acme/k.git"
        ));
        assert!(!same_remote(
            r"C:\가짜 호스팅\거울.git",
            "C:/가짜 호스팅/서버/gh/acme/board"
        ));
    }
}

use std::ffi::OsStr;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime};

use crate::proc;
use crate::t;

mod memo;
pub mod objects;
mod peek;
pub use memo::run_kept;
pub use peek::Peek;

pub const TIMEOUT: Duration = Duration::from_secs(60);

const LEFTOVER_WAIT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone)]
pub struct Out {
    pub success: bool,
    pub code: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub cut: bool,
}

impl Out {
    pub fn stdout_text(&self) -> String {
        String::from_utf8_lossy(&self.stdout).into_owned()
    }

    pub fn detail(&self) -> String {
        let err = String::from_utf8_lossy(&self.stderr);
        if err.trim().is_empty() {
            String::from_utf8_lossy(&self.stdout).trim().to_string()
        } else {
            err.trim().to_string()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fail {
    Spawn(String),
    TimedOut { lock: Option<String> },
}

pub struct Opts<'a> {
    pub program: &'a OsStr,
    pub deadline: Instant,
    pub read_only: bool,
    pub index_lock: Option<&'a Path>,
    pub others_running: Option<&'a dyn Fn() -> bool>,
    pub max_stdout: Option<usize>,
    pub stop_when: Option<&'a dyn Fn() -> bool>,
    /// [`crate::isolate::repo_env`]).
    pub env: Vec<(String, std::ffi::OsString)>,
    pub stdin: Option<Vec<u8>>,
}

impl<'a> Opts<'a> {
    pub fn new(timeout: Duration) -> Opts<'a> {
        Opts {
            program: OsStr::new("git"),
            deadline: Instant::now() + timeout,
            read_only: false,
            index_lock: None,
            others_running: None,
            max_stdout: None,
            stop_when: None,
            env: Vec::new(),
            stdin: None,
        }
    }

    pub fn until(deadline: Instant) -> Opts<'a> {
        Opts {
            deadline,
            ..Opts::new(Duration::ZERO)
        }
    }

    pub fn read_only(mut self) -> Self {
        self.read_only = true;
        self
    }

    pub fn max_stdout(mut self, bytes: usize) -> Self {
        self.max_stdout = Some(bytes);
        self
    }

    pub fn env(mut self, env: Vec<(String, std::ffi::OsString)>) -> Self {
        self.env = env;
        self
    }

    pub fn stdin(mut self, bytes: Vec<u8>) -> Self {
        self.stdin = Some(bytes);
        self
    }

    pub fn index_lock(mut self, lock: &'a Path) -> Self {
        self.index_lock = Some(lock);
        self
    }
}

pub fn run(dir: &Path, args: &[&str], opts: &Opts<'_>) -> Result<Out, Fail> {
    #[cfg(test)]
    STARTED.with(|n| n.set(n.get() + 1));
    let straight = straight(args, opts);
    let mut c = match &straight {
        Some(inner) => Command::new(inner),
        None => Command::new(opts.program),
    };
    c.args([
        "-c",
        "core.fsmonitor=false",
        "-c",
        "core.quotepath=false",
        "-c",
        "core.longpaths=true",
    ]);
    if opts.read_only {
        c.arg("--no-optional-locks");
    }
    c.args(args)
        .current_dir(dir)
        .stdin(if opts.stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_EDITOR", "true");
    for v in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_CEILING_DIRECTORIES",
        "GIT_COMMON_DIR",
        "GIT_OBJECT_DIRECTORY",
    ] {
        c.env_remove(v);
    }
    for (k, v) in crate::isolate::git_env(dir).map_err(Fail::Spawn)? {
        c.env(k, v);
    }
    for (k, v) in &opts.env {
        c.env(k, v);
    }
    if Instant::now() >= opts.deadline {
        return Err(Fail::TimedOut { lock: None });
    }
    let lock_before = opts.index_lock.map(|p| p.exists());
    let started = SystemTime::now();
    let started_in_job = if straight.is_some() {
        proc::spawn_alone_in_job(&mut c)
    } else {
        proc::spawn_in_job(&mut c)
    };
    let (mut child, job) = started_in_job.map_err(|e| Fail::Spawn(e.to_string()))?;
    if let (Some(bytes), Some(mut w)) = (opts.stdin.clone(), child.stdin.take()) {
        std::thread::spawn(move || {
            use std::io::Write;
            let _ = w.write_all(&bytes);
        });
    }
    let over = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let (read_done, reads) = std::sync::mpsc::channel::<()>();
    let reader = |r: Option<Box<dyn Read + Send>>, max: Option<usize>| {
        let over = std::sync::Arc::clone(&over);
        let read_done = read_done.clone();
        r.map(|mut r| {
            std::thread::spawn(move || {
                let mut v = Vec::new();
                let mut buf = [0u8; 8192];
                loop {
                    match r.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            v.extend_from_slice(&buf[..n]);
                            if let Some(m) = max
                                && v.len() > m
                            {
                                v.truncate(m);
                                over.store(true, std::sync::atomic::Ordering::SeqCst);
                                break;
                            }
                        }
                    }
                }
                let _ = read_done.send(());
                v
            })
        })
    };
    let out_reader = reader(
        child
            .stdout
            .take()
            .map(|r| Box::new(r) as Box<dyn Read + Send>),
        opts.max_stdout,
    );
    let err_reader = reader(
        child
            .stderr
            .take()
            .map(|r| Box::new(r) as Box<dyn Read + Send>),
        None,
    );
    loop {
        if over.load(std::sync::atomic::Ordering::SeqCst) {
            let all_gone = matches!(job.kill_all(Duration::from_secs(2)), Ok(true));
            if !all_gone {
                let _ = child.kill();
            }
            let _ = child.wait();
            let stdout = out_reader.and_then(|h| h.join().ok()).unwrap_or_default();
            let stderr = if all_gone {
                err_reader.and_then(|h| h.join().ok()).unwrap_or_default()
            } else {
                Vec::new()
            };
            return Ok(Out {
                success: false,
                code: None,
                stdout,
                stderr,
                cut: true,
            });
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                let by = Instant::now() + LEFTOVER_WAIT;
                let readers = [&out_reader, &err_reader].into_iter().flatten().count();
                let all_read = (0..readers).all(|_| {
                    reads
                        .recv_timeout(by.saturating_duration_since(Instant::now()))
                        .is_ok()
                });
                if !all_read {
                    let _ = job.kill_all(Duration::from_secs(2));
                }
                let join = |h: Option<std::thread::JoinHandle<Vec<u8>>>| {
                    h.and_then(|h| h.join().ok()).unwrap_or_default()
                };
                return Ok(Out {
                    success: status.success(),
                    code: status.code(),
                    stdout: join(out_reader),
                    stderr: join(err_reader),
                    cut: over.load(std::sync::atomic::Ordering::SeqCst),
                });
            }
            Ok(None) if Instant::now() < opts.deadline && !opts.stop_when.is_some_and(|f| f()) => {
                proc::wait_most(&child, Duration::from_millis(5));
            }
            _ => {
                let all_gone = matches!(job.kill_all(Duration::from_secs(2)), Ok(true));
                if !all_gone {
                    let _ = child.kill();
                }
                let _ = child.wait();
                if all_gone {
                    for h in [out_reader, err_reader].into_iter().flatten() {
                        let _ = h.join();
                    }
                }
                let lock = match (opts.index_lock, lock_before) {
                    (Some(p), Some(before)) => {
                        let others = || match opts.others_running {
                            Some(f) => f(),
                            None => other_git_running(),
                        };
                        stale_lock(p, before, started, all_gone, &others)
                    }
                    _ => None,
                };
                return Err(Fail::TimedOut { lock });
            }
        }
    }
}

fn stale_lock(
    lock: &Path,
    existed_before: bool,
    started: SystemTime,
    all_gone: bool,
    others_running: &dyn Fn() -> bool,
) -> Option<String> {
    let meta = std::fs::metadata(lock).ok()?;
    let new = meta
        .modified()
        .map(|m| m >= started - Duration::from_secs(1))
        .unwrap_or(false);
    let ours = !existed_before && new && all_gone;
    if ours && !others_running() {
        match std::fs::remove_file(lock) {
            Ok(()) => {
                return Some(t!(
                    "Dendra가 끊은 git이 남긴 잠금 파일을 지웠습니다: {lock}",
                    lock = lock.display()
                ));
            }
            Err(e) => {
                return Some(t!(
                    "Dendra가 끊은 git이 남긴 잠금 파일을 지우지 못했습니다: {lock}: {e}. \
                     다른 git이 돌고 있지 않으면 이 파일을 지우십시오.",
                    lock = lock.display(),
                    e = e
                ));
            }
        }
    }
    let why = if existed_before {
        t!("git을 띄우기 전부터 있던 잠금입니다")
    } else if ours {
        t!("다른 git 프로세스가 돌고 있어 그쪽 잠금일 수 있습니다")
    } else {
        t!("누가 남긴 잠금인지 확실하지 않습니다")
    };
    Some(t!(
        "잠금 파일이 남아 있습니다: {lock}. {why}. 이 저장소에서 돌고 있는 git(편집기, 다른 창 포함)이 없으면 \
         이 파일을 지운 뒤 다시 하십시오.",
        lock = lock.display(),
        why = why
    ))
}

fn other_git_running() -> bool {
    match proc::process_table() {
        Ok(t) => t.iter().any(|p| {
            let e = p.exe.to_lowercase();
            e == "git.exe" || e == "git"
        }),
        Err(_) => true,
    }
}

pub fn text(dir: &Path, args: &[&str], opts: &Opts<'_>) -> Result<String, String> {
    words(args, run(dir, args, opts))
}

pub fn text_kept(dir: &Path, args: &[&str], opts: &Opts<'_>) -> Result<String, String> {
    words(args, run_kept(dir, args, opts))
}

fn words(args: &[&str], done: Result<Out, Fail>) -> Result<String, String> {
    let what = format!("git {}", args.first().copied().unwrap_or_default());
    match done {
        Ok(o) if o.success => Ok(o.stdout_text()),
        Ok(o) => Err(t!(
            "{what} 실패({code}): {detail}",
            what = what,
            code = o
                .code
                .map_or_else(|| t!("코드 없음").to_string(), |c| t!("코드 {c}", c = c)),
            detail = o.detail()
        )),
        Err(Fail::Spawn(e)) => Err(t!("{what}을 실행할 수 없습니다: {e}", what = what, e = e)),
        Err(Fail::TimedOut { lock }) => {
            let mut m = t!("{what}이 시간 안에 끝나지 않아 멈췄습니다.", what = what);
            if let Some(l) = lock {
                m.push(' ');
                m.push_str(&l);
            }
            Err(m)
        }
    }
}

fn straight(args: &[&str], opts: &Opts<'_>) -> Option<PathBuf> {
    let reads = matches!(args.first(), Some(&("rev-parse" | "ls-tree" | "cat-file")))
        && !args
            .iter()
            .any(|a| a.starts_with("--textconv") || a.starts_with("--filters"));
    if !cfg!(windows)
        || !reads
        || opts.program != "git"
        || opts.env.iter().any(|(k, _)| k.eq_ignore_ascii_case("PATH"))
    {
        return None;
    }
    type Known = Option<(std::ffi::OsString, Option<PathBuf>)>;
    static KNOWN: std::sync::Mutex<Known> = std::sync::Mutex::new(None);
    let path = std::env::var_os("PATH")?;
    let mut known = KNOWN.lock().unwrap_or_else(|p| p.into_inner());
    if let Some((p, inner)) = known.as_ref()
        && *p == path
    {
        return inner.clone();
    }
    let inner = inner_git(&path);
    *known = Some((path, inner.clone()));
    inner
}

fn inner_git(path: &OsStr) -> Option<PathBuf> {
    const INNER: [&str; 3] = ["ucrt64", "mingw64", "clangarm64"];
    let named = |d: &Path, name: &str| d.file_name().is_some_and(|n| n.eq_ignore_ascii_case(name));
    let dir =
        std::env::split_paths(path).find(|d| d.is_absolute() && d.join("git.exe").is_file())?;
    if named(&dir, "bin")
        && INNER
            .iter()
            .any(|n| dir.parent().is_some_and(|p| named(p, n)))
    {
        return Some(dir.join("git.exe"));
    }
    if !named(&dir, "cmd") {
        return None;
    }
    let mut found = INNER
        .iter()
        .map(|n| dir.with_file_name(n).join("bin").join("git.exe"))
        .filter(|p| p.is_file());
    let one = found.next()?;
    found.next().is_none().then_some(one)
}

pub fn text_in(dir: &Path, args: &[&str]) -> Result<String, String> {
    text(dir, args, &Opts::new(TIMEOUT))
}

pub fn succeeds(dir: &Path, args: &[&str], timeout: Duration) -> bool {
    matches!(run(dir, args, &Opts::new(timeout).read_only()), Ok(o) if o.success)
}

pub fn head(dir: &Path, timeout: Duration) -> Result<Option<String>, Fail> {
    let opts = Opts::new(timeout).read_only();
    if let Some(h) = peek_head(dir, &opts) {
        return Ok(h);
    }
    let out = run(dir, &["rev-parse", "--verify", "--quiet", "HEAD"], &opts)?;
    let h = out.stdout_text().trim().to_string();
    Ok((out.success && !h.is_empty()).then_some(h))
}

pub fn quick_head(dir: &Path) -> Option<String> {
    peek_head(dir, &Opts::new(Duration::from_secs(1)).read_only()).flatten()
}

fn peeking(dir: &Path, opts: &Opts<'_>) -> Option<peek::Repo> {
    if opts.program != "git"
        || opts.stdin.is_some()
        || Instant::now() >= opts.deadline
        || !crate::isolate::git_env(dir).ok()?.is_empty()
    {
        return None;
    }
    let repo = peek::Repo::open(dir)?;
    for (k, v) in &opts.env {
        match k.as_str() {
            "GIT_DIR"
            | "GIT_WORK_TREE"
            | "GIT_NAMESPACE"
            | "GIT_OBJECT_DIRECTORY"
            | "GIT_CONFIG_PARAMETERS" => return None,
            "GIT_COMMON_DIR"
                if crate::paths::final_path(Path::new(v)).ok()?
                    != crate::paths::final_path(repo.common()).ok()? =>
            {
                return None;
            }
            _ => {}
        }
    }
    Some(repo)
}

pub fn peek_head(dir: &Path, opts: &Opts<'_>) -> Option<Option<String>> {
    match peeking(dir, opts)?.head() {
        Peek::Found(id) => Some(Some(id)),
        Peek::Missing => Some(None),
        Peek::Unknown => None,
    }
}

pub fn head_ref(dir: &Path, opts: &Opts<'_>) -> Result<Option<String>, Fail> {
    match peeking(dir, opts).map(|r| r.head_ref()) {
        Some(Peek::Found(name)) => return Ok(Some(name)),
        Some(Peek::Missing) => return Ok(None),
        _ => {}
    }
    let out = run(dir, &["symbolic-ref", "-q", "HEAD"], opts)?;
    Ok(out.success.then(|| out.stdout_text().trim().to_string()))
}

pub fn peek_ref(dir: &Path, name: &str, opts: &Opts<'_>) -> Option<String> {
    match peeking(dir, opts)?.ref_id(name) {
        Peek::Found(id) => Some(id),
        _ => None,
    }
}

pub fn objects(dir: &Path, opts: &Opts<'_>) -> Option<objects::Objects> {
    let repo = peeking(dir, opts)?;
    (repo.oid(&"0".repeat(40)) && memo::settled(repo.common(), opts, false))
        .then(|| objects::Objects::new(repo.common()))
}

pub(crate) fn is_oid(s: &str) -> bool {
    matches!(s.len(), 40 | 64) && s.bytes().all(|b| b.is_ascii_hexdigit())
}

pub fn index_lock_path(dir: &Path) -> Option<PathBuf> {
    let out = text(
        dir,
        &[
            "rev-parse",
            "--path-format=absolute",
            "--git-path",
            "index.lock",
        ],
        &Opts::new(Duration::from_secs(10)).read_only(),
    )
    .ok()?;
    let p = out.trim();
    (!p.is_empty()).then(|| PathBuf::from(p))
}

pub fn check_identity(name: Option<&str>, email: Option<&str>) -> Result<(String, String), String> {
    let one = |v: Option<&str>, what: &str| -> Result<String, String> {
        let t = v.unwrap_or_default().trim();
        if t.is_empty() {
            return Err(t!(
                "{what}을(를) 적으십시오. 기록(커밋)에 남는 이름입니다.",
                what = what
            ));
        }
        if t.contains(['<', '>']) || t.chars().any(char::is_control) || t.chars().count() > 200 {
            return Err(t!("{what}에 쓸 수 없는 글자가 있습니다.", what = what));
        }
        Ok(t.to_string())
    };
    let name = one(name, t!("이름"))?;
    let email = one(email, t!("메일"))?;
    if !email.contains('@') {
        return Err(t!("메일 주소에 @가 없습니다.").into());
    }
    Ok((name, email))
}

#[cfg(test)]
fn opts_with_program(program: &std::ffi::OsString, deadline: Instant) -> Opts<'_> {
    Opts {
        program: program.as_os_str(),
        ..Opts::until(deadline)
    }
}

#[cfg(test)]
thread_local! {
    pub(crate) static STARTED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ok(dir: &Path, args: &[&str]) -> String {
        let who = ["-c", "user.name=t", "-c", "user.email=t@example.invalid"];
        text_in(dir, &[&who, args].concat())
            .unwrap()
            .trim()
            .to_string()
    }

    fn asked(dir: &Path) -> (Option<String>, usize) {
        let before = STARTED.get();
        let h = head(dir, TIMEOUT).unwrap();
        (h, STARTED.get() - before)
    }

    #[test]
    fn 지금_커밋을_git을_켜지_않고_읽고_모르면_묻는다() {
        let top = temp("지금 커밋");
        let dir = top.join("회사 지식");
        std::fs::create_dir_all(&dir).unwrap();
        ok(&dir, &["init", "-q", "-b", "main"]);
        assert_eq!(asked(&dir), (None, 0));
        let commit = |m: &str| {
            ok(&dir, &["commit", "-q", "--allow-empty", "-m", m]);
            ok(&dir, &["rev-parse", "HEAD"])
        };
        let one = commit("하나");
        assert_eq!(asked(&dir), (Some(one.clone()), 0));
        let two = commit("둘");
        assert_ne!(one, two);
        assert_eq!(asked(&dir), (Some(two.clone()), 0));
        ok(&dir, &["pack-refs", "--all"]);
        assert!(!dir.join(".git/refs/heads/main").exists());
        assert_eq!(asked(&dir), (Some(two.clone()), 0));
        let three = commit("셋");
        assert_eq!(asked(&dir), (Some(three.clone()), 0));
        ok(&dir, &["checkout", "-q", "-b", "작업/가", &one]);
        assert_eq!(asked(&dir), (Some(one.clone()), 0));
        ok(&dir, &["checkout", "-q", "--detach", &two]);
        assert_eq!(asked(&dir), (Some(two), 0));
        let wt = top.join("작업 폴더");
        ok(
            &dir,
            &["worktree", "add", "-q", wt.to_str().unwrap(), "main"],
        );
        assert_eq!(asked(&wt), (Some(three.clone()), 0));
        let with = |k: &str, v: &Path| {
            let env = vec![(k.to_string(), v.as_os_str().to_owned())];
            peek_head(&dir, &Opts::new(TIMEOUT).env(env))
        };
        assert_eq!(with("GIT_DIR", &dir.join(".git")), None);
        assert_eq!(with("GIT_COMMON_DIR", &wt), None);
        assert!(with("GIT_COMMON_DIR", &dir.join(".git")).is_some());
        std::fs::write(top.join("밖"), &one).unwrap();
        std::fs::write(dir.join(".git/HEAD"), "ref: refs/heads/../../../../밖\n").unwrap();
        let peeked = |d: &Path| peek_head(d, &Opts::new(TIMEOUT));
        assert_eq!(peeked(&dir), None);
        std::fs::write(dir.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
        std::fs::write(dir.join(".git/refs/heads/main"), "깨짐\n").unwrap();
        assert_eq!(peeked(&dir), None);
    }

    fn temp(name: &str) -> crate::scratch::Scratch {
        crate::scratch::Scratch::new(&format!("git {name}"))
    }

    #[test]
    fn 안쪽_git은_기본_설치의_모양일_때만_바로_켠다() {
        let top = temp("안쪽 고르기");
        let file = |p: &str| {
            let p = top.join(crate::paths::native(p));
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, "").unwrap();
            p
        };
        let path = |dirs: &[&str]| {
            std::env::join_paths(dirs.iter().map(|d| top.join(crate::paths::native(d)))).unwrap()
        };
        file(r"깃 하나\cmd\git.exe");
        assert_eq!(inner_git(&path(&[r"깃 하나\cmd"])), None);
        let inner = file(r"깃 하나\ucrt64\bin\git.exe");
        assert_eq!(
            inner_git(&path(&["없음", r"깃 하나\cmd"])),
            Some(inner.clone())
        );
        assert_eq!(inner_git(&path(&[r"깃 하나\ucrt64\bin"])), Some(inner));
        file(r"다른 것\git.exe");
        assert_eq!(inner_git(&path(&["다른 것", r"깃 하나\cmd"])), None);
        file(r"깃 하나\mingw64\bin\git.exe");
        assert_eq!(inner_git(&path(&[r"깃 하나\cmd"])), None);
        assert_eq!(inner_git(&path(&["없음"])), None);
    }

    #[test]
    fn 바로_켠_git의_답이_같다() {
        let dir = temp("바로 켜기");
        for a in [
            &["init", "-q", "-b", "main"][..],
            &[
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@example.com",
                "commit",
                "-q",
                "--allow-empty",
                "-m",
                "가",
            ],
        ] {
            text_in(&dir, a).unwrap();
        }
        let plain = std::ffi::OsString::from("git.exe");
        let program = if cfg!(windows) { plain } else { "git".into() };
        for a in [
            &["rev-parse", "HEAD"][..],
            &["cat-file", "-p", "HEAD"],
            &["ls-tree", "없음"],
        ] {
            let far = Instant::now() + TIMEOUT;
            let x = run(&dir, a, &Opts::until(far)).unwrap();
            let y = run(&dir, a, &opts_with_program(&program, far)).unwrap();
            assert_eq!(
                (x.code, x.stdout, x.stderr),
                (y.code, y.stdout, y.stderr),
                "{a:?}"
            );
        }
        let out = run(
            &dir,
            &["cat-file", "--batch"],
            &Opts::until(Instant::now()).stdin(Vec::new()),
        );
        assert_eq!(out.unwrap_err(), Fail::TimedOut { lock: None });
    }

    #[cfg(windows)]
    #[test]
    fn 시간을_넘긴_git은_안쪽_프로세스까지_끝난다() {
        let top = temp("느린 안쪽");
        let dir = top.join(crate::paths::native(r"안쪽 폴더\프로세스"));
        std::fs::create_dir_all(&dir).unwrap();
        let fake = dir.join("느린 git.cmd").into_os_string();
        let marker = dir.join("inner survived.txt");
        std::fs::write(
            &fake,
            "@cmd /d /c \"ping -n 3 127.0.0.1 >nul & echo inner> \"%~dp0inner survived.txt\"\"\r\n",
        )
        .unwrap();

        let out = run(
            &dir,
            &["status"],
            &opts_with_program(&fake, Instant::now() + Duration::from_secs(20)),
        );
        assert!(matches!(out, Ok(ref o) if o.success), "{out:?}");
        assert!(marker.exists(), "가짜 git이 표시 파일을 쓰지 않았다");
        std::fs::remove_file(&marker).unwrap();

        let started = Instant::now();
        let out = run(
            &dir,
            &["status"],
            &opts_with_program(&fake, started + Duration::from_millis(500)),
        );
        let took = started.elapsed();
        assert_eq!(out.unwrap_err(), Fail::TimedOut { lock: None });
        assert!(took >= Duration::from_millis(500), "{took:?}");
        assert!(
            !marker.exists(),
            "안쪽이 끝나기를 기다린 뒤 돌아왔다: {took:?}"
        );
        std::thread::sleep(Duration::from_millis(3500));
        assert!(!marker.exists(), "시간 제한 뒤에도 안쪽 프로세스가 남았다");
    }

    #[cfg(windows)]
    #[test]
    fn 끊은_git이_남긴_색인_잠금은_확실할_때만_지운다() {
        let top = temp("색인 잠금");
        let dir = top.join(crate::paths::native(r"회사 자료\저장소"));
        let git_dir = dir.join(".git");
        std::fs::create_dir_all(&git_dir).unwrap();
        let lock = git_dir.join("index.lock");
        let ready = dir.join("ready-signal.txt");
        let fake = dir.join("잠그는 git.cmd").into_os_string();
        std::fs::write(
            &fake,
            "@echo lock> \"%~dp0.git\\index.lock\"\r\n@echo ready> \"%~dp0ready-signal.txt\"\r\n@ping -n 60 127.0.0.1 >nul\r\n",
        )
        .unwrap();
        let go = |others: bool| {
            let _ = std::fs::remove_file(&ready);
            let f = move || others;
            let stop = || ready.exists();
            let o = Opts {
                index_lock: Some(&lock),
                others_running: Some(&f),
                stop_when: Some(&stop),
                ..opts_with_program(&fake, Instant::now() + Duration::from_secs(60))
            };
            run(&dir, &["commit"], &o)
        };

        let Err(Fail::TimedOut { lock: Some(m) }) = go(false) else {
            panic!("시간 제한이 아니다");
        };
        assert!(m.contains("지웠습니다"), "{m}");
        assert!(!lock.exists());

        let Err(Fail::TimedOut { lock: Some(m) }) = go(true) else {
            panic!("시간 제한이 아니다");
        };
        assert!(m.contains("다른 git 프로세스"), "{m}");
        assert!(m.contains("지운 뒤 다시"), "{m}");
        assert!(lock.exists());

        let Err(Fail::TimedOut { lock: Some(m) }) = go(false) else {
            panic!("시간 제한이 아니다");
        };
        assert!(m.contains("띄우기 전부터"), "{m}");
        assert!(lock.exists());

        std::fs::remove_file(&lock).unwrap();
        let _ = std::fs::remove_file(&ready);
        let f = || true;
        let stop = || ready.exists();
        let o = Opts {
            index_lock: Some(&lock),
            others_running: Some(&f),
            stop_when: Some(&stop),
            ..opts_with_program(&fake, Instant::now() + Duration::from_secs(60))
        };
        let e = text(&dir, &["commit"], &o).unwrap_err();
        assert!(e.contains("시간 안에 끝나지 않아"), "{e}");
        assert!(e.contains("index.lock"), "{e}");
    }

    #[test]
    fn 끝난_git이_남긴_프로그램을_끝없이_기다리지_않는다() {
        let dir = temp("남은 프로그램");
        std::fs::create_dir_all(&dir).unwrap();
        let started = Instant::now();
        let out = run(
            &dir,
            &["-c", "alias.leave=!sleep 40 & echo hi", "leave"],
            &Opts::new(TIMEOUT),
        )
        .unwrap();
        assert!(out.success);
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "hi");
        assert!(
            started.elapsed() < Duration::from_secs(25),
            "{:?}",
            started.elapsed()
        );
    }

    #[test]
    fn 성공과_실패의_출력을_나눠_준다() {
        let dir = temp("출력");
        let o = run(&dir, &["--version"], &Opts::new(TIMEOUT)).expect("git이 있어야 한다");
        assert!(o.success);
        assert!(o.stdout_text().starts_with("git version"));
        assert!(!o.cut);
        let o = run(&dir, &["help", "-a"], &Opts::new(TIMEOUT).max_stdout(100)).unwrap();
        assert!(o.cut && !o.success, "{o:?}");
        assert_eq!(o.stdout.len(), 100);
        let e = text(&dir, &["status"], &Opts::new(TIMEOUT)).unwrap_err();
        assert!(e.starts_with("git status 실패(코드 128)"), "{e}");
        assert!(e.contains("not a git repository"), "{e}");
        let none = std::ffi::OsString::from("dendra-없는-git-프로그램");
        assert!(matches!(
            run(
                &dir,
                &["status"],
                &opts_with_program(&none, Instant::now() + TIMEOUT)
            ),
            Err(Fail::Spawn(_))
        ));
    }
}

//!   - Codex: PowerShell `irm https://chatgpt.com/codex/install.ps1 | iex`(github.com/openai/codex README.
//!     `enterprise/windows-deployment`).

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use dendra_core::t;
use serde::{Deserialize, Serialize};

pub const INSTALL_TIMEOUT: Duration = Duration::from_secs(30 * 60);
pub const LOGIN_TIMEOUT: Duration = Duration::from_secs(15 * 60);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    Install,
    Login,
    LoginWindow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Window {
    Hidden,
    Quiet,
    Console,
}

#[derive(Debug)]
pub struct Control {
    pub stop: std::sync::atomic::AtomicBool,
    pub to_console: std::sync::atomic::AtomicBool,
    #[cfg(windows)]
    pub deadline: Instant,
}

impl Control {
    pub fn new(timeout: Duration) -> Control {
        #[cfg(not(windows))]
        let _ = timeout;
        Control {
            stop: std::sync::atomic::AtomicBool::new(false),
            to_console: std::sync::atomic::AtomicBool::new(false),
            #[cfg(windows)]
            deadline: Instant::now() + timeout,
        }
    }

    #[cfg(windows)]
    fn stopped(&self) -> bool {
        self.stop.load(std::sync::atomic::Ordering::SeqCst)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Plan {
    pub action: Action,
    pub label: &'static str,
    pub lines: Vec<String>,
    pub more: Vec<String>,
    pub agree: Option<Agree>,
    pub admin: bool,
    pub shown: String,
    pub source: &'static str,
    pub blocked: Option<String>,
    pub wait: &'static str,
    #[serde(skip)]
    pub program: Option<PathBuf>,
    #[serde(skip)]
    pub status: Vec<&'static str>,
    #[serde(skip)]
    pub args: Vec<&'static str>,
    #[serde(skip)]
    pub window: Window,
    #[serde(skip)]
    pub timeout: Duration,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Agree {
    pub text: &'static str,
    pub label: String,
    pub url: &'static str,
}

pub trait Find {
    fn installer(&self, name: &str) -> Option<PathBuf>;
}

/// - `powershell`: `%SystemRoot%\System32\WindowsPowerShell\v1.0\powershell.exe`
pub fn system_installer(
    name: &str,
    system_root: Option<&Path>,
    localappdata: Option<&Path>,
) -> Option<PathBuf> {
    let p = match name {
        "powershell" => system_root?.join(r"System32\WindowsPowerShell\v1.0\powershell.exe"),
        "winget" => localappdata?.join(r"Microsoft\WindowsApps\winget.exe"),
        _ => return None,
    };
    (p.is_absolute() && std::fs::symlink_metadata(&p).is_ok_and(|m| !m.is_dir())).then_some(p)
}

pub const ENV_TEST_INSTALLERS: &str = "DENDRA_TEST_INSTALLERS";

const CLAUDE_SRC: &str = "https://code.claude.com/docs/en/setup";
const CODEX_SRC: &str = "https://github.com/openai/codex";
const GIT_SRC: &str = "https://git-scm.com/install/windows";
const GH_SRC: &str = "https://github.com/cli/cli/blob/trunk/docs/install_windows.md";
const GLAB_SRC: &str = "https://gitlab.com/gitlab-org/cli/-/blob/main/docs/installation_options.md";
const CLAUDE_LOGIN_SRC: &str = "https://code.claude.com/docs/en/authentication";
const CODEX_LOGIN_SRC: &str = "https://learn.chatgpt.com/docs/auth";
const GH_LOGIN_SRC: &str = "https://cli.github.com/manual/gh_auth_login";
const GLAB_LOGIN_SRC: &str = "https://docs.gitlab.com/cli/auth/login/";

const WINGET_TAIL: [&str; 6] = [
    "--source",
    "winget",
    "--accept-package-agreements",
    "--accept-source-agreements",
    "--disable-interactivity",
    "--silent",
];

pub fn agree_text() -> &'static str {
    t!("설치 시작을 누르면 이 패키지의 약관에 동의합니다.")
}

struct Pkg {
    id: &'static str,
    what: &'static str,
    place: &'static str,
    license: &'static str,
    license_url: &'static str,
    note: &'static str,
    source: &'static str,
}

fn git_pkg() -> Pkg {
    Pkg {
        id: "Git.Git",
        what: "Git for Windows",
        place: t!("Git 설치 프로그램이 정하는 곳(이 PC의 모든 사용자)"),
        license: "GPL-2.0",
        license_url: "https://github.com/git-for-windows/build-extra/blob/HEAD/LICENSE.txt",
        note: t!(
            "이 winget 꾸러미는 Git for Windows 팀이 직접 관리하지 않는다고 git-scm.com이 적어 두었습니다."
        ),
        source: GIT_SRC,
    }
}
fn gh_pkg() -> Pkg {
    Pkg {
        id: "GitHub.cli",
        what: "GitHub CLI",
        place: t!("GitHub CLI 설치 프로그램이 정하는 곳"),
        license: "MIT",
        license_url: "https://github.com/cli/cli/blob/HEAD/LICENSE",
        note: t!("설치 프로그램이 PATH를 고칩니다(공식 안내)."),
        source: GH_SRC,
    }
}
fn glab_pkg() -> Pkg {
    Pkg {
        id: "GLab.GLab",
        what: "GitLab CLI",
        place: t!("GitLab CLI 설치 프로그램이 정하는 곳"),
        license: "MIT",
        license_url: "https://gitlab.com/gitlab-org/cli/-/blob/HEAD/LICENSE",
        note: t!(
            "winget으로 깐 뒤 PATH에서 보이지 않는 일이 알려져 있습니다. 보이지 않으면 공식 안내를 따르십시오."
        ),
        source: GLAB_SRC,
    }
}

fn shown(program: &str, args: &[&str]) -> String {
    let mut s = program.to_string();
    for a in args {
        s.push(' ');
        if a.contains(' ') {
            s.push('"');
            s.push_str(a);
            s.push('"');
        } else {
            s.push_str(a);
        }
    }
    s
}

fn winget(f: &dyn Find, p: &Pkg) -> Plan {
    let mut args = vec!["install", "--id", p.id, "--exact"];
    args.extend(WINGET_TAIL);
    let program = f.installer("winget");
    Plan {
        action: Action::Install,
        label: t!("설치"),
        lines: vec![
            t!("받는 곳: winget 공식 목록의 {what}", what = p.what),
            t!("까는 곳: {place}", place = p.place),
            t!("관리자 권한: 필요할 수 있음(Windows가 물으면 '예')").into(),
        ],
        more: vec![
            t!("꾸러미: {id}(winget 목록의 이름)", id = p.id),
            t!("winget 목록(원본)의 약관에도 동의합니다.").into(),
            t!("창 없이 설치합니다. 몇 분 걸릴 수 있습니다.").into(),
            p.note.into(),
        ],
        agree: Some(Agree {
            text: agree_text(),
            label: t!(
                "{what} 약관({license})",
                what = p.what,
                license = p.license
            ),
            url: p.license_url,
        }),
        admin: true,
        shown: shown("winget", &args),
        source: p.source,
        blocked: program.is_none().then(|| {
            t!("이 PC에서 앱 설치 관리자(winget)를 찾지 못해 여기서 깔 수 없습니다. 공식 안내를 따라 까십시오.").into()
        }),
        wait: t!("설치하는 중입니다. 몇 분 걸릴 수 있습니다."),
        status: Vec::new(),
        program,
        args,
        window: Window::Hidden,
        timeout: INSTALL_TIMEOUT,
    }
}

fn powershell(
    f: &dyn Find,
    script: &'static str,
    lines: [&str; 3],
    more: [&str; 2],
    source: &'static str,
) -> Plan {
    let args = vec![
        "-NoProfile",
        "-NonInteractive",
        "-ExecutionPolicy",
        "Bypass",
        "-Command",
        script,
    ];
    let program = f.installer("powershell");
    Plan {
        action: Action::Install,
        label: t!("설치"),
        lines: lines.iter().map(|l| l.to_string()).collect(),
        more: more.iter().map(|l| l.to_string()).collect(),
        agree: None,
        admin: false,
        shown: shown("powershell", &args),
        source,
        blocked: program.is_none().then(|| {
            t!("이 PC에서 PowerShell을 찾지 못해 여기서 깔 수 없습니다. 공식 안내를 따라 까십시오.")
                .into()
        }),
        wait: t!("설치하는 중입니다. 1~2분 걸릴 수 있습니다."),
        status: Vec::new(),
        program,
        args,
        window: Window::Hidden,
        timeout: INSTALL_TIMEOUT,
    }
}

pub fn install_plan(tool: &str, f: &dyn Find) -> Option<Plan> {
    Some(match tool {
        "git" => winget(f, &git_pkg()),
        "claude" => powershell(
            f,
            "irm https://claude.ai/install.ps1 | iex",
            [
                t!("받는 곳: Anthropic 공식 설치 스크립트(claude.ai)"),
                t!("까는 곳: 이 사용자 폴더(%USERPROFILE%\\.local\\bin)"),
                t!("관리자 권한: 필요 없음"),
            ],
            [
                t!(
                    "PowerShell로 https://claude.ai/install.ps1 을 받아 실행합니다. 창 없이 1~2분 걸릴 수 있습니다."
                ),
                t!(
                    "다른 사용자에게는 깔리지 않습니다. 쓰려면 Claude 구독이나 API 키로 로그인해야 합니다."
                ),
            ],
            CLAUDE_SRC,
        ),
        "codex" => powershell(
            f,
            "irm https://chatgpt.com/codex/install.ps1 | iex",
            [
                t!("받는 곳: OpenAI 공식 설치 스크립트(chatgpt.com)"),
                t!("까는 곳: 이 사용자 폴더(%LOCALAPPDATA%\\Programs\\OpenAI\\Codex\\bin)"),
                t!("관리자 권한: 필요 없을 것으로 봄(공식 안내에 적혀 있지 않음)"),
            ],
            [
                t!(
                    "PowerShell로 https://chatgpt.com/codex/install.ps1 을 받아 실행합니다. 창 없이 설치하고 이 사용자의 \
                 PATH에 더합니다(공식 안내)."
                ),
                t!("쓰려면 ChatGPT 계정이나 API 키로 로그인해야 합니다."),
            ],
            CODEX_SRC,
        ),
        "gh" => winget(f, &gh_pkg()),
        "glab" => winget(f, &glab_pkg()),
        _ => return None,
    })
}

pub fn status_args(tool: &str) -> Option<&'static [&'static str]> {
    Some(match tool {
        "claude" => &["auth", "status"],
        "codex" => &["login", "status"],
        "gh" => &["auth", "status"],
        "glab" => &["auth", "status"],
        _ => return None,
    })
}

pub fn wait_browser() -> &'static str {
    t!("브라우저에서 로그인을 마치십시오")
}
pub fn wait_gh() -> &'static str {
    t!("코드를 복사했습니다. 열린 GitHub 화면에 붙여 넣으십시오")
}
pub fn wait_console() -> &'static str {
    t!("작은 명령 창과 브라우저에서 로그인을 마치십시오")
}

/// - gh: `gh auth login --web --clipboard`(cli.github.com `gh_auth_login`: "Copy one-time OAuth device code to
pub fn login_plan(tool: &str, exe: &Path) -> Option<Plan> {
    let (name, args, source, wait): (&str, Vec<&'static str>, &'static str, &'static str) =
        match tool {
            "claude" => (
                "claude",
                vec!["auth", "login"],
                CLAUDE_LOGIN_SRC,
                wait_browser(),
            ),
            "codex" => ("codex", vec!["login"], CODEX_LOGIN_SRC, wait_browser()),
            "gh" => (
                "gh",
                vec![
                    "auth",
                    "login",
                    "--hostname",
                    "github.com",
                    "--web",
                    "--clipboard",
                    "--git-protocol",
                    "https",
                    "--skip-ssh-key",
                ],
                GH_LOGIN_SRC,
                wait_gh(),
            ),
            "glab" => (
                "glab",
                vec![
                    "auth",
                    "login",
                    "--hostname",
                    "gitlab.com",
                    "--web",
                    "--git-protocol",
                    "https",
                ],
                GLAB_LOGIN_SRC,
                wait_browser(),
            ),
            _ => return None,
        };
    Some(Plan {
        action: Action::Login,
        label: t!("로그인"),
        lines: vec![t!("Dendra는 로그인 정보를 읽거나 보관하지 않습니다.").into()],
        more: Vec::new(),
        agree: None,
        admin: false,
        shown: shown(name, &args),
        source,
        blocked: None,
        wait,
        status: status_args(tool)?.to_vec(),
        program: Some(exe.to_path_buf()),
        args,
        window: Window::Quiet,
        timeout: LOGIN_TIMEOUT,
    })
}

impl Plan {
    pub fn in_console(&self) -> Plan {
        Plan {
            window: Window::Console,
            wait: wait_console(),
            ..self.clone()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Exit(i32),
    #[cfg_attr(not(windows), allow(dead_code))]
    LoggedIn,
    #[cfg_attr(not(windows), allow(dead_code))]
    Stopped,
    Failed(String),
}

pub trait Launch: Send + Sync {
    fn launch(&self, plan: &Plan, ctl: &Control) -> Outcome;
}

pub struct System;

impl Launch for System {
    fn launch(&self, plan: &Plan, ctl: &Control) -> Outcome {
        let Some(program) = &plan.program else {
            return Outcome::Failed(t!("띄울 프로그램이 없습니다").into());
        };
        match plan.window {
            Window::Hidden => {
                let mut cmd = Command::new(program);
                cmd.args(&plan.args)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null());
                strip_parent_vars(&mut cmd);
                hidden(cmd, plan.timeout)
            }
            Window::Quiet | Window::Console => login(program, plan, ctl),
        }
    }
}

fn wait(child: &mut std::process::Child, timeout: Duration) -> Option<i32> {
    let end = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(st)) => return Some(st.code().unwrap_or(-1)),
            Ok(None) if Instant::now() < end => std::thread::sleep(Duration::from_millis(200)),
            _ => return None,
        }
    }
}

fn hidden(mut cmd: Command, timeout: Duration) -> Outcome {
    let (mut child, job) = match dendra_core::proc::spawn_in_job(&mut cmd) {
        Ok(x) => x,
        Err(e) => return Outcome::Failed(t!("띄우지 못했습니다: {e}", e = e)),
    };
    match wait(&mut child, timeout) {
        Some(code) => {
            drop(job);
            Outcome::Exit(code)
        }
        None => {
            let _ = job.kill_all(Duration::from_secs(5));
            let _ = child.kill();
            let _ = child.wait();
            Outcome::Failed(t!(
                "{minutes}분 안에 끝나지 않아 멈췄습니다",
                minutes = timeout.as_secs() / 60
            ))
        }
    }
}

#[cfg(windows)]
pub const POLL: Duration = Duration::from_secs(2);
#[cfg(windows)]
pub const AFTER_LOGIN: Duration = Duration::from_secs(5);

fn login(program: &Path, plan: &Plan, ctl: &Control) -> Outcome {
    #[cfg(not(windows))]
    {
        let _ = (program, plan, ctl);
        Outcome::Failed(t!("로그인 띄우기는 아직 Windows에서만 합니다").into())
    }
    #[cfg(windows)]
    {
        let mut cmd = match plan.window {
            Window::Console => match console_command(program, &plan.args) {
                Ok(c) => c,
                Err(why) => return Outcome::Failed(why),
            },
            _ => {
                let mut c = Command::new(program);
                c.args(&plan.args);
                c
            }
        };
        cmd.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        strip_parent_vars(&mut cmd);
        let (mut child, job) = match dendra_core::proc::spawn_in_job(&mut cmd) {
            Ok(x) => x,
            Err(e) => return Outcome::Failed(t!("띄우지 못했습니다: {e}", e = e)),
        };
        let _ = job.keep_on_close();
        let end = |child: &mut std::process::Child| -> bool {
            let all = end_console(&job);
            let _ = child.kill();
            wait(child, Duration::from_secs(2)).is_some() && all
        };
        let logged_in = || status_ok(program, &plan.status);
        let mut next_poll = Instant::now() + POLL;
        loop {
            if ctl.stopped() {
                if !end(&mut child) {
                    return Outcome::Failed(not_ended().into());
                }
                return Outcome::Stopped;
            }
            if let Ok(Some(st)) = child.try_wait() {
                if logged_in() {
                    let _ = end_console(&job);
                    return Outcome::LoggedIn;
                }
                return Outcome::Exit(st.code().unwrap_or(-1));
            }
            if Instant::now() >= ctl.deadline {
                let minutes = plan.timeout.as_secs() / 60;
                if !end(&mut child) {
                    return Outcome::Failed(t!(
                        "{minutes}분 안에 끝나지 않았습니다. {why}",
                        minutes = minutes,
                        why = not_ended()
                    ));
                }
                return Outcome::Failed(t!(
                    "{minutes}분 안에 끝나지 않아 로그인 명령을 끝냈습니다",
                    minutes = minutes
                ));
            }
            if Instant::now() >= next_poll {
                if logged_in() {
                    let _ = wait(&mut child, AFTER_LOGIN);
                    let _ = end(&mut child);
                    return Outcome::LoggedIn;
                }
                next_poll = Instant::now() + POLL;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

#[cfg(windows)]
fn status_ok(program: &Path, args: &[&str]) -> bool {
    if args.is_empty() {
        return false;
    }
    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    strip_parent_vars(&mut cmd);
    let Ok((mut child, job)) = dendra_core::proc::spawn_in_job(&mut cmd) else {
        return false;
    };
    let code = wait(&mut child, Duration::from_secs(10));
    if code.is_none() {
        let _ = job.kill_all(Duration::from_secs(2));
        let _ = child.wait();
    }
    code == Some(0)
}

#[cfg(windows)]
fn console_command(program: &Path, args: &[&str]) -> Result<Command, String> {
    use std::os::windows::process::CommandExt;
    let comspec = std::env::var_os("SystemRoot")
        .map(|r| PathBuf::from(r).join("System32").join("cmd.exe"))
        .filter(|p| p.is_file())
        .unwrap_or_else(|| PathBuf::from("cmd.exe"));
    let batch = program
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("cmd") || e.eq_ignore_ascii_case("bat"));
    if program.to_string_lossy().contains(['!', '%', '"']) {
        return Err(t!(
            "명령 창이 다르게 읽는 글자(!, %)가 든 경로라 띄우지 않았습니다: {path}",
            path = program.display()
        ));
    }
    let mut line = if batch {
        format!(
            "/d /v:on /c start \"Dendra\" /wait \"{}\" /d /c call \"{}\"",
            comspec.display(),
            program.display()
        )
    } else {
        format!(
            "/d /v:on /c start \"Dendra\" /wait \"{}\"",
            program.display()
        )
    };
    for a in args {
        line.push(' ');
        line.push_str(a);
    }
    line.push_str(" & exit !errorlevel!");
    let mut cmd = Command::new(&comspec);
    cmd.raw_arg(line);
    Ok(cmd)
}

#[cfg(any(windows, test))]
pub const END_LIMIT: Duration = Duration::from_secs(10);

#[cfg(windows)]
pub fn not_ended() -> &'static str {
    t!("로그인 명령을 끝내지 못했습니다. 작업 관리자에서 그 명령을 끝낸 뒤 다시 누르십시오")
}

#[cfg(windows)]
fn end_console(job: &dendra_core::proc::Job) -> bool {
    end_until(|| job.kill_console_programs(), END_LIMIT)
}

#[cfg(any(windows, test))]
fn end_until(mut kill: impl FnMut() -> std::io::Result<usize>, limit: Duration) -> bool {
    let until = Instant::now() + limit;
    loop {
        match kill() {
            Ok(0) => return true,
            Err(_) => return false,
            Ok(_) if Instant::now() >= until => return false,
            Ok(_) => std::thread::sleep(Duration::from_millis(200)),
        }
    }
}

fn strip_parent_vars(cmd: &mut Command) {
    for (k, _) in std::env::vars_os() {
        if k.to_str()
            .is_some_and(dendra_core::adapter::claude::is_parent_session_var)
        {
            cmd.env_remove(&k);
        }
    }
}

static START_PATH: std::sync::OnceLock<Vec<PathBuf>> = std::sync::OnceLock::new();

pub fn remember_path() {
    START_PATH.get_or_init(registry_path);
}

pub fn refresh_path() -> Vec<PathBuf> {
    let Some(start) = START_PATH.get() else {
        return Vec::new();
    };
    let now = registry_path();
    let cur: Vec<PathBuf> =
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).collect();
    let new = added(start, &now, &cur);
    if new.is_empty() {
        return new;
    }
    let Ok(joined) = std::env::join_paths(cur.iter().chain(new.iter())) else {
        return Vec::new();
    };
    #[cfg(windows)]
    unsafe {
        std::env::set_var("PATH", joined)
    };
    #[cfg(not(windows))]
    let _ = joined;
    new
}

fn added(start: &[PathBuf], now: &[PathBuf], cur: &[PathBuf]) -> Vec<PathBuf> {
    let key = |p: &PathBuf| {
        p.to_string_lossy()
            .trim_end_matches(['\\', '/'])
            .to_lowercase()
    };
    let mut out: Vec<PathBuf> = Vec::new();
    for p in now {
        let k = key(p);
        if k.is_empty() || !p.is_absolute() {
            continue;
        }
        if start
            .iter()
            .chain(cur)
            .chain(out.iter())
            .any(|q| key(q) == k)
        {
            continue;
        }
        out.push(p.clone());
    }
    out
}

#[cfg(windows)]
fn registry_path() -> Vec<PathBuf> {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    let mut v = Vec::new();
    for (root, key) in [
        (HKEY_CURRENT_USER, "Environment"),
        (
            HKEY_LOCAL_MACHINE,
            r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment",
        ),
    ] {
        if let Some(s) = reg_string(root, key, "Path") {
            v.extend(std::env::split_paths(&s));
        }
    }
    v
}

#[cfg(not(windows))]
fn registry_path() -> Vec<PathBuf> {
    Vec::new()
}

#[cfg(windows)]
fn reg_string(
    root: windows_sys::Win32::System::Registry::HKEY,
    key: &str,
    name: &str,
) -> Option<std::ffi::OsString> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::Registry::{RRF_RT_REG_SZ, RegGetValueW};
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (k, n) = (wide(key), wide(name));
    let flags = RRF_RT_REG_SZ;
    for _ in 0..3 {
        let mut bytes: u32 = 0;
        let st = unsafe {
            RegGetValueW(
                root,
                k.as_ptr(),
                n.as_ptr(),
                flags,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut bytes,
            )
        };
        if st != 0 || bytes == 0 {
            return None;
        }
        let mut buf = vec![0u16; (bytes as usize).div_ceil(2) + 1];
        let mut got = (buf.len() * 2) as u32;
        let st = unsafe {
            RegGetValueW(
                root,
                k.as_ptr(),
                n.as_ptr(),
                flags,
                std::ptr::null_mut(),
                buf.as_mut_ptr().cast(),
                &mut got,
            )
        };
        if st == 0 {
            let len = (got as usize / 2).min(buf.len());
            let end = buf[..len].iter().position(|&c| c == 0).unwrap_or(len);
            return Some(std::ffi::OsString::from_wide(&buf[..end]));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Has(&'static [&'static str]);
    impl Find for Has {
        fn installer(&self, name: &str) -> Option<PathBuf> {
            self.0.contains(&name).then(|| {
                let dir = if cfg!(windows) {
                    r"C:\도구 폴더"
                } else {
                    "/도구 폴더"
                };
                Path::new(dir).join(format!("{name}.exe"))
            })
        }
    }

    #[test]
    fn 설치는_고정된_공식_방법이고_누르기_전_안내가_있다() {
        let f = Has(&["winget", "powershell"]);
        for tool in ["git", "claude", "codex", "gh", "glab"] {
            let p = install_plan(tool, &f).unwrap();
            assert_eq!(p.action, Action::Install);
            assert!(p.blocked.is_none(), "{tool}");
            assert_eq!(p.lines.len(), 3, "{tool}: 받는 곳, 까는 곳, 관리자 권한");
            assert!(p.lines[0].starts_with("받는 곳: "), "{tool}");
            assert!(p.lines[1].starts_with("까는 곳: "), "{tool}");
            assert!(p.lines[2].starts_with("관리자 권한: "), "{tool}");
            assert!(
                p.lines.iter().all(|l| l.chars().count() <= 60),
                "{tool}: 짧게 {:?}",
                p.lines
            );
            assert!(!p.more.is_empty(), "{tool}");
            assert!(p.source.starts_with("https://"), "{tool}");
            assert_eq!(p.window, Window::Hidden);
            let prog = p
                .program
                .as_ref()
                .unwrap()
                .file_stem()
                .unwrap()
                .to_string_lossy()
                .to_string();
            assert_eq!(p.shown, shown(&prog, &p.args), "{tool}");
        }
        let claude = install_plan("claude", &f).unwrap();
        assert!(
            claude
                .args
                .contains(&"irm https://claude.ai/install.ps1 | iex")
        );
        assert!(!claude.admin);
        let codex = install_plan("codex", &f).unwrap();
        assert!(
            codex
                .args
                .contains(&"irm https://chatgpt.com/codex/install.ps1 | iex")
        );
        for (tool, id) in [
            ("git", "Git.Git"),
            ("gh", "GitHub.cli"),
            ("glab", "GLab.GLab"),
        ] {
            let p = install_plan(tool, &f).unwrap();
            assert!(p.admin, "{tool}: 관리자 권한을 먼저 알린다");
            assert_eq!(&p.args[..4], ["install", "--id", id, "--exact"]);
            assert!(p.args.contains(&"--accept-package-agreements"));
            assert!(p.args.contains(&"--accept-source-agreements"));
            let a = p.agree.as_ref().unwrap();
            assert_eq!(a.text, "설치 시작을 누르면 이 패키지의 약관에 동의합니다.");
            assert!(a.url.starts_with("https://"), "{tool}");
        }
        assert_eq!(
            install_plan("glab", &f).unwrap().agree.unwrap().url,
            "https://gitlab.com/gitlab-org/cli/-/blob/HEAD/LICENSE"
        );
        assert!(install_plan("claude", &f).unwrap().agree.is_none());
        assert!(install_plan("git_identity", &f).is_none());
        assert!(install_plan("cmd", &f).is_none());
        let none = Has(&[]);
        for tool in ["git", "claude"] {
            let p = install_plan(tool, &none).unwrap();
            assert!(p.blocked.is_some() && p.program.is_none(), "{tool}");
        }
    }

    #[test]
    fn 로그인은_공식_브라우저_로그인_명령뿐이고_먼저_창_없이_띄운다() {
        let exe = Path::new(r"C:\Users\박 대표\.local\bin\claude.exe");
        let want: [(&str, &[&str], &[&str]); 4] = [
            ("claude", &["auth", "login"], &["auth", "status"]),
            ("codex", &["login"], &["login", "status"]),
            (
                "gh",
                &[
                    "auth",
                    "login",
                    "--hostname",
                    "github.com",
                    "--web",
                    "--clipboard",
                    "--git-protocol",
                    "https",
                    "--skip-ssh-key",
                ],
                &["auth", "status"],
            ),
            (
                "glab",
                &[
                    "auth",
                    "login",
                    "--hostname",
                    "gitlab.com",
                    "--web",
                    "--git-protocol",
                    "https",
                ],
                &["auth", "status"],
            ),
        ];
        for (tool, args, status) in want {
            let p = login_plan(tool, exe).unwrap();
            assert_eq!(p.action, Action::Login);
            assert_eq!(p.args, args, "{tool}");
            assert_eq!(p.status, status, "{tool}");
            assert_eq!(p.window, Window::Quiet, "{tool}");
            let c = p.in_console();
            assert_eq!(
                (c.window, &c.args, &c.program),
                (Window::Console, &p.args, &p.program)
            );
            assert_eq!(p.program.as_deref(), Some(exe));
            for bad in [
                "--with-token",
                "--with-api-key",
                "--with-access-token",
                "--token",
                "--stdin",
                "--show-token",
                "--setup-git-credential-helper",
            ] {
                assert!(!p.args.contains(&bad), "{tool}: {bad}");
            }
            assert!(
                p.lines
                    .iter()
                    .any(|l| l.contains("읽거나 보관하지 않습니다"))
            );
        }
        assert_eq!(login_plan("gh", exe).unwrap().wait, wait_gh());
        assert_eq!(login_plan("claude", exe).unwrap().wait, wait_browser());
        assert!(login_plan("git", exe).is_none());
    }

    #[cfg(windows)]
    #[test]
    fn 설치_프로그램은_정해진_자리의_것만_쓴다() {
        let tmp = crate::scratch::Scratch::new("설치 자리");
        let top = tmp.to_path_buf();
        let t = top.join("앱 데이터");
        let apps = t.join(r"Microsoft\WindowsApps");
        std::fs::create_dir_all(&apps).unwrap();
        std::fs::write(apps.join("winget.cmd"), "@echo off\r\n").unwrap();
        assert_eq!(system_installer("winget", None, Some(&t)), None);
        std::fs::write(apps.join("winget.exe"), b"").unwrap();
        assert_eq!(
            system_installer("winget", None, Some(&t)),
            Some(apps.join("winget.exe"))
        );
        assert_eq!(
            system_installer("winget", None, Some(Path::new("상대"))),
            None
        );
        assert_eq!(system_installer("cmd", None, Some(&t)), None);
        if cfg!(windows) {
            let root = PathBuf::from(std::env::var_os("SystemRoot").unwrap());
            assert_eq!(
                system_installer("powershell", Some(&root), None),
                Some(root.join(r"System32\WindowsPowerShell\v1.0\powershell.exe"))
            );
        }
    }

    #[cfg(windows)]
    #[test]
    fn 설치_뒤에는_새로_생긴_폴더만_붙인다() {
        let p = |s: &str| PathBuf::from(s);
        let start = vec![
            p(r"C:\Windows\System32"),
            p(r"C:\Users\박 대표\AppData\Local\Microsoft\WindowsApps"),
        ];
        let now = vec![
            p(r"C:\Windows\system32\"),
            p(r"C:\Users\박 대표\AppData\Local\Microsoft\WindowsApps"),
            p(r"C:\Program Files\GitHub CLI\"),
            p(r"C:\Users\박 대표\AppData\Local\Programs\OpenAI\Codex\bin"),
            p(r"상대\폴더"),
            p(r"C:\이미 있는 폴더"),
        ];
        let cur = vec![p(r"C:\이미 있는 폴더"), p(r"C:\Windows\System32")];
        assert_eq!(
            added(&start, &now, &cur),
            vec![
                p(r"C:\Program Files\GitHub CLI\"),
                p(r"C:\Users\박 대표\AppData\Local\Programs\OpenAI\Codex\bin")
            ]
        );
    }

    #[test]
    fn 로그인_정보_파일을_코드에서_부르지_않는다() {
        let code = |src: &str| -> String {
            let src = src.replace("\r\n", "\n");
            let body = src.split("#[cfg(test)]\nmod tests").next().unwrap();
            body.lines()
                .filter(|l| !l.trim_start().starts_with("//"))
                .collect::<Vec<_>>()
                .join("\n")
        };
        for (name, src) in [
            ("ready.rs", include_str!("ready.rs")),
            ("install.rs", include_str!("install.rs")),
            ("web/setup.rs", include_str!("web/setup.rs")),
        ] {
            let c = code(src);
            assert!(c.len() > 1000, "{name}");
            for bad in [
                ".credentials",
                "auth.json",
                "hosts.yml",
                "config.yml",
                "keyring",
                "--show-token",
            ] {
                assert!(!c.contains(bad), "{name}: {bad}");
            }
        }
        for tool in ["claude", "codex", "gh", "glab"] {
            let p = login_plan(tool, Path::new(r"C:\x\t.exe")).unwrap();
            assert_eq!(p.window, Window::Quiet, "{tool}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn 레지스트리의_path를_읽는다() {
        let v = registry_path();
        assert!(
            v.iter()
                .any(|d| d.to_string_lossy().to_lowercase().contains("system32")),
            "{v:?}"
        );
        assert!(
            v.iter().all(|d| !d.to_string_lossy().contains('%')),
            "풀린 값: {v:?}"
        );
    }

    #[test]
    fn 끝내지_못하는_것이_있어도_끝내기에는_끝이_있다() {
        let t = Instant::now();
        let mut tries = 0;
        let stuck = || {
            tries += 1;
            Ok(1)
        };
        assert!(!end_until(stuck, Duration::from_millis(600)));
        assert!(t.elapsed() < Duration::from_secs(3), "{:?}", t.elapsed());
        assert!(tries >= 2, "{tries}");
        assert!(!end_until(
            || Err(std::io::Error::other("목록을 읽지 못함")),
            Duration::from_secs(5)
        ));
        let mut left = 3;
        assert!(end_until(
            || {
                left -= 1;
                Ok(left)
            },
            Duration::from_secs(5)
        ));
        assert_eq!(END_LIMIT, Duration::from_secs(10));
    }

    #[cfg(windows)]
    #[test]
    fn 가짜_설치_프로그램과_로그인을_실제로_띄워_끝_코드와_상태를_본다() {
        let tmp = crate::scratch::Scratch::new("설치");
        let root = tmp.to_path_buf();
        let dir = root.join("가짜 설치 프로그램");
        std::fs::create_dir_all(&dir).unwrap();
        let mark = dir.join("mark.txt");
        std::fs::write(
            dir.join("winget.cmd"),
            "@echo off\r\nif not \"%1\"==\"install\" exit /b 9\r\necho %* > \"%~dp0mark.txt\"\r\nexit /b 0\r\n",
        )
        .unwrap();
        std::fs::write(dir.join("실패.cmd"), "@echo off\r\nexit /b 3\r\n").unwrap();
        std::fs::write(
            dir.join("느림.cmd"),
            "@echo off\r\nping -n 30 127.0.0.1 >nul\r\n",
        )
        .unwrap();
        let waiter = format!("dendra-login-wait-{}.exe", std::process::id());
        let sys = PathBuf::from(std::env::var_os("SystemRoot").unwrap());
        std::fs::copy(sys.join(r"System32\PING.EXE"), dir.join(&waiter)).unwrap();
        for (name, flag, flip) in [
            ("됨.cmd", "done.txt", true),
            ("안됨.cmd", "never.txt", false),
        ] {
            let body = format!(
                "@echo off\r\nif \"%2\"==\"status\" goto status\r\n\
                 \"%~dp0{waiter}\" -n 3 127.0.0.1 >nul\r\n{}\
                 \"%~dp0{waiter}\" -n 60 127.0.0.1 >nul\r\nexit /b 0\r\n\
                 :status\r\nif exist \"%~dp0{flag}\" exit /b 0\r\nexit /b 1\r\n",
                if flip {
                    format!("echo x> \"%~dp0{flag}\"\r\n")
                } else {
                    String::new()
                }
            );
            std::fs::write(dir.join(name), body).unwrap();
        }
        let alive = || {
            dendra_core::proc::process_table()
                .unwrap()
                .iter()
                .filter(|p| p.exe.eq_ignore_ascii_case(&waiter))
                .count()
        };
        struct In(PathBuf);
        impl Find for In {
            fn installer(&self, name: &str) -> Option<PathBuf> {
                Some(self.0.join(format!("{name}.cmd")))
            }
        }
        let ctl = || Control::new(LOGIN_TIMEOUT);
        let plan = install_plan("gh", &In(dir.clone())).unwrap();
        assert_eq!(System.launch(&plan, &ctl()), Outcome::Exit(0));
        let got = std::fs::read_to_string(&mark).unwrap();
        assert!(got.contains("install --id GitHub.cli --exact"), "{got}");
        let mut fail = plan.clone();
        fail.program = Some(dir.join("실패.cmd"));
        assert_eq!(System.launch(&fail, &ctl()), Outcome::Exit(3));
        let mut slow = plan.clone();
        slow.program = Some(dir.join("느림.cmd"));
        slow.timeout = Duration::from_millis(800);
        let t = Instant::now();
        assert!(matches!(System.launch(&slow, &ctl()), Outcome::Failed(_)));
        assert!(t.elapsed() < Duration::from_secs(10));
        let mut none = plan.clone();
        none.program = Some(dir.join("없는 것.exe"));
        assert!(matches!(System.launch(&none, &ctl()), Outcome::Failed(_)));

        let t = Instant::now();
        let ok = login_plan("claude", &dir.join("됨.cmd")).unwrap();
        assert_eq!(ok.window, Window::Quiet);
        assert_eq!(System.launch(&ok, &ctl()), Outcome::LoggedIn);
        assert!(t.elapsed() < Duration::from_secs(20), "{:?}", t.elapsed());
        assert_eq!(alive(), 0, "로그인됨 뒤 남은 로그인 명령은 끝냈다");
        let never = login_plan("claude", &dir.join("안됨.cmd")).unwrap();
        let c = std::sync::Arc::new(ctl());
        let c2 = std::sync::Arc::clone(&c);
        let stopper = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(1500));
            c2.stop.store(true, std::sync::atomic::Ordering::SeqCst);
        });
        assert_eq!(System.launch(&never, &c), Outcome::Stopped);
        stopper.join().unwrap();
        assert_eq!(alive(), 0, "그만두면 로그인 명령이 남지 않는다");
        assert!(matches!(
            System.launch(&never, &Control::new(Duration::from_millis(1500))),
            Outcome::Failed(_)
        ));
        assert_eq!(alive(), 0, "기한이 넘으면 로그인 명령이 남지 않는다");
        let login = login_plan("gh", &dir.join("실패.cmd"))
            .unwrap()
            .in_console();
        assert_eq!(System.launch(&login, &ctl()), Outcome::Exit(3));
        let odd = login_plan("gh", &dir.join("100%!.cmd"))
            .unwrap()
            .in_console();
        assert!(matches!(System.launch(&odd, &ctl()), Outcome::Failed(_)));
    }

    fn hangul(s: &str) -> bool {
        s.chars().any(|c| ('\u{AC00}'..='\u{D7A3}').contains(&c))
    }

    #[test]
    fn 영어_화면_말에서_설치와_로그인_안내는_영어다() {
        let ko = install_plan("gh", &Has(&["winget"])).unwrap();
        dendra_core::lang::with(dendra_core::lang::Lang::En, || {
            let p = install_plan("gh", &Has(&["winget"])).unwrap();
            assert_eq!(p.label, "Install");
            assert_eq!(p.lines[0], "From: GitHub CLI in the official winget list");
            assert_eq!(
                p.agree.as_ref().unwrap().text,
                "Clicking Start install means you agree to this package's license."
            );
            assert_eq!(p.agree.as_ref().unwrap().label, "GitHub CLI license (MIT)");
            assert_eq!((p.shown.as_str(), &p.args), (ko.shown.as_str(), &ko.args));
            for tool in ["git", "claude", "codex", "gh", "glab"] {
                for f in [&Has(&["winget", "powershell"]), &Has(&[])] {
                    let p = install_plan(tool, f).unwrap();
                    assert!(
                        p.lines.iter().all(|l| l.chars().count() <= 60),
                        "{tool}: {:?}",
                        p.lines
                    );
                    let all = [
                        p.lines.join(" "),
                        p.more.join(" "),
                        p.label.to_string(),
                        p.wait.to_string(),
                        p.blocked.clone().unwrap_or_default(),
                    ]
                    .join(" ");
                    assert!(!hangul(&all), "{tool}: {all}");
                }
            }
            let none = install_plan("claude", &Has(&[])).unwrap();
            assert!(
                none.blocked
                    .unwrap()
                    .starts_with("PowerShell was not found"),
            );
            let l = login_plan("gh", Path::new("gh.exe")).unwrap();
            assert_eq!(l.label, "Sign in");
            assert_eq!(
                l.wait,
                "The code is copied. Paste it in the GitHub page that opened"
            );
            assert_eq!(
                l.in_console().wait,
                "Finish signing in in the small command window and the browser"
            );
            assert_eq!(
                login_plan("claude", Path::new("claude.cmd")).unwrap().wait,
                "Finish signing in in the browser"
            );
        });
    }
}

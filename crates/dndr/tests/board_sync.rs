#[path = "../../dendra-core/src/scratch.rs"]
mod scratch;

use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

use serde_json::Value;

struct TempRoot(PathBuf);

impl Drop for TempRoot {
    fn drop(&mut self) {
        crate::scratch::clean(&self.0);
    }
}

struct Person {
    data: PathBuf,
    home: PathBuf,
    repo: PathBuf,
    gh: PathBuf,
    glab: PathBuf,
    name: &'static str,
    email: &'static str,
}

struct World {
    root: PathBuf,
    bin: PathBuf,
    server: PathBuf,
    log: PathBuf,
    claude_log: PathBuf,
    fake_claude: PathBuf,
    a: Person,
    b: Person,
    _tmp: TempRoot,
}

struct Daemon<'a>(Child, &'a World, &'a Person);

impl Drop for Daemon<'_> {
    fn drop(&mut self) {
        let _ = dndr(self.1, self.2, &["--no-start", "daemon", "stop"]);
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            if let Ok(Some(_)) = self.0.try_wait() {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn example(name: &str) -> PathBuf {
    let bin = PathBuf::from(env!("CARGO_BIN_EXE_dndr"));
    let exe = bin
        .parent()
        .unwrap()
        .join("examples")
        .join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    if !exe.is_file() {
        let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let st = Command::new(cargo)
            .args(["build", "-p", "dndr", "--example", name])
            .status()
            .expect("cargo build --example");
        assert!(st.success());
    }
    assert!(exe.is_file(), "{name}이(가) 없습니다: {}", exe.display());
    exe
}

fn text(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

fn git(dir: &Path, args: &[&str]) -> String {
    let o = Command::new("git")
        .args([
            "-c",
            "user.name=시험 관리자",
            "-c",
            "user.email=admin@example.invalid",
            "-c",
            "core.quotepath=false",
        ])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(o.status.success(), "git {args:?}: {}", text(&o));
    String::from_utf8_lossy(&o.stdout).trim().to_string()
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &to.join(e.file_name()));
        } else {
            std::fs::copy(e.path(), to.join(e.file_name())).unwrap();
        }
    }
}

fn person(root: &Path, who: &str, user: &str, name: &'static str, email: &'static str) -> Person {
    let base = root.join(who);
    let cfg = base.join(dendra_core::paths::native(r"도구 설정\gh glab"));
    let p = Person {
        data: base.join(dendra_core::paths::native(r"데이터 폴더\Dendra 자료")),
        repo: base.join(dendra_core::paths::native(r"회사 자료\지식 저장소")),
        home: base.join(dendra_core::paths::native(r"홈 폴더\사용자")),
        gh: cfg.join("gh"),
        glab: cfg.join("glab"),
        name,
        email,
    };
    for d in [&p.gh, &p.glab] {
        std::fs::create_dir_all(d).unwrap();
        std::fs::write(d.join("fake-user"), user).unwrap();
    }
    std::fs::create_dir_all(p.home.join(".claude")).unwrap();
    p
}

fn low_writable(file: &Path) {
    std::fs::write(file, "").unwrap();
    if cfg!(windows) {
        let o = Command::new("icacls")
            .arg(file)
            .args(["/setintegritylevel", "L"])
            .output()
            .unwrap();
        assert!(o.status.success(), "icacls: {}", text(&o));
    }
}

fn world(tag: &str) -> World {
    let tmp = TempRoot(scratch::unique(
        Path::new(env!("CARGO_TARGET_TMPDIR")),
        &format!("작업판 맞추기 {tag}"),
    ));
    let root = tmp.0.clone();
    let bin = root.join(dendra_core::paths::native(r"가짜 도구\bin"));
    std::fs::create_dir_all(&bin).unwrap();
    let fake = example("fake_hosting");
    for name in ["gh", "glab"] {
        std::fs::copy(
            &fake,
            bin.join(format!("{name}{}", std::env::consts::EXE_SUFFIX)),
        )
        .unwrap();
    }
    let server = root.join(dendra_core::paths::native(r"가짜 호스팅\서버"));
    std::fs::create_dir_all(&server).unwrap();
    let a = person(&root, "가 직원", "kim", "가 직원", "ga@example.invalid");
    let b = person(&root, "나 직원", "lee", "나 직원", "na@example.invalid");
    copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("template")
            .join("ko"),
        &a.repo,
    );
    let dev = a.repo.join("roles").join("dev");
    std::fs::create_dir_all(&dev).unwrap();
    std::fs::write(
        dev.join("role.md"),
        "# 개발\n\n- 권한: 작업 폴더 안의 코드 수정과 시험 실행\n",
    )
    .unwrap();
    git(&a.repo, &["init", "-q", "-b", "main"]);
    git(&a.repo, &["config", "user.name", a.name]);
    git(&a.repo, &["config", "user.email", a.email]);
    git(&a.repo, &["config", "core.autocrlf", "false"]);
    git(&a.repo, &["add", "-A"]);
    git(&a.repo, &["commit", "-q", "-m", "뼈대"]);
    let claude_log = root.join("가짜 claude 기록.jsonl");
    low_writable(&claude_log);
    World {
        log: root.join("가짜 도구 기록.jsonl"),
        claude_log,
        fake_claude: example("fake_claude"),
        root,
        bin,
        server,
        a,
        b,
        _tmp: tmp,
    }
}

fn env(c: &mut Command, w: &World, p: &Person) {
    let path = std::env::join_paths(std::iter::once(w.bin.clone()).chain(std::env::split_paths(
        &std::env::var_os("PATH").unwrap_or_default(),
    )))
    .unwrap();
    c.env("PATH", path)
        .env("USERPROFILE", &p.home)
        .env("HOME", &p.home)
        .env("DENDRA_USER_HOME", &p.home)
        .env("GH_CONFIG_DIR", &p.gh)
        .env("GLAB_CONFIG_DIR", &p.glab)
        .env("DENDRA_BROWSER", "none")
        .env("FAKE_HOSTING_ROOT", &w.server)
        .env("FAKE_HOSTING_LOG", &w.log)
        .env(dendra_core::adapter::claude::ENV_EXE, &w.fake_claude)
        .env("FAKE_CLAUDE_LOG", &w.claude_log)
        .env("GIT_AUTHOR_NAME", p.name)
        .env("GIT_AUTHOR_EMAIL", p.email)
        .env("GIT_COMMITTER_NAME", p.name)
        .env("GIT_COMMITTER_EMAIL", p.email)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", p.home.join("빈 gitconfig"));
    for k in [
        "XDG_CONFIG_HOME",
        "GH_TOKEN",
        "GITHUB_TOKEN",
        "GITLAB_TOKEN",
        "GH_HOST",
        "GITLAB_HOST",
        "ANTHROPIC_API_KEY",
        "ANTHROPIC_AUTH_TOKEN",
        "CLAUDE_CODE_OAUTH_TOKEN",
        "CLAUDE_CONFIG_DIR",
        "GCM_INTERACTIVE",
        "GIT_TERMINAL_PROMPT",
        dendra_core::paths::ENV_HOME,
    ] {
        c.env_remove(k);
    }
}

fn dndr(w: &World, p: &Person, args: &[&str]) -> Output {
    let mut c = Command::new(env!("CARGO_BIN_EXE_dndr"));
    c.arg("--data-dir").arg(&p.data).args(args);
    env(&mut c, w, p);
    c.output().expect("dndr 실행")
}

fn ok(w: &World, p: &Person, args: &[&str]) -> String {
    let o = dndr(w, p, args);
    assert!(o.status.success(), "dndr {args:?}: {}", text(&o));
    text(&o)
}

fn fails(w: &World, p: &Person, args: &[&str]) -> String {
    let o = dndr(w, p, args);
    assert_eq!(o.status.code(), Some(1), "dndr {args:?}: {}", text(&o));
    text(&o)
}

fn json(w: &World, p: &Person, args: &[&str]) -> Value {
    let o = dndr(w, p, args);
    assert!(o.status.success(), "dndr {args:?}: {}", text(&o));
    serde_json::from_slice(&o.stdout).expect("JSON")
}

fn start<'a>(w: &'a World, p: &'a Person) -> Daemon<'a> {
    std::fs::create_dir_all(&p.data).unwrap();
    let mut c = Command::new(env!("CARGO_BIN_EXE_dndr"));
    c.arg("--data-dir")
        .arg(&p.data)
        .args(["daemon", "run"])
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    env(&mut c, w, p);
    let d = Daemon(c.spawn().expect("데몬"), w, p);
    let deadline = Instant::now() + Duration::from_secs(60);
    while !dndr(w, p, &["--no-start", "status"]).status.success() {
        assert!(Instant::now() < deadline, "데몬이 준비되지 않았습니다");
        std::thread::sleep(Duration::from_millis(50));
    }
    d
}

fn bare(w: &World, tool: &str, path: &str) -> PathBuf {
    let mut p = w.server.join(tool);
    for s in path.split('/') {
        p = p.join(s);
    }
    p.with_extension("git")
}

fn tip(bare: &Path) -> String {
    let o = Command::new("git")
        .args([
            "rev-parse",
            "--verify",
            "--quiet",
            "refs/heads/dendra/board",
        ])
        .current_dir(bare)
        .output()
        .unwrap();
    String::from_utf8_lossy(&o.stdout).trim().to_string()
}

fn board_file(bare: &Path, path: &str) -> Option<String> {
    let o = Command::new("git")
        .args(["show", &format!("refs/heads/dendra/board:{path}")])
        .current_dir(bare)
        .output()
        .unwrap();
    o.status
        .success()
        .then(|| String::from_utf8_lossy(&o.stdout).replace("\r\n", "\n"))
}

fn board_files(bare: &Path) -> Vec<String> {
    git(
        bare,
        &["ls-tree", "-r", "--name-only", "refs/heads/dendra/board"],
    )
    .lines()
    .map(str::to_string)
    .collect()
}

fn place(p: &Person) -> PathBuf {
    let dir = p.data.join("board-sync");
    std::fs::read_dir(&dir)
        .unwrap()
        .flatten()
        .find(|e| e.file_type().unwrap().is_dir())
        .unwrap_or_else(|| panic!("작업판 자리가 없다: {}", dir.display()))
        .path()
}

fn cut(p: &Person, url: Option<&Path>) {
    let place = place(p);
    let gone = place.join("없는 원격.git");
    let to = url.unwrap_or(&gone);
    git(
        &place,
        &["remote", "set-url", "origin", to.to_str().unwrap()],
    );
}

fn status(w: &World, p: &Person) -> Value {
    json(w, p, &["board", "sync", "status", "--json"])
}

fn card(w: &World, p: &Person, n: u32) -> Value {
    json(w, p, &["card", "show", &n.to_string(), "--json"])
}

fn numbers(w: &World, p: &Person) -> Vec<(u64, String)> {
    json(w, p, &["card", "list", "--json"])
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            (
                c["number"].as_u64().unwrap(),
                c["title"].as_str().unwrap().to_string(),
            )
        })
        .collect()
}

fn new_card(w: &World, p: &Person, title: &str, extra: &[&str]) -> (u64, String) {
    let mut args = vec!["card", "new", "--title", title, "--condition", "첫 조건"];
    args.extend_from_slice(extra);
    args.push("--json");
    let o = dndr(w, p, &args);
    assert!(o.status.success(), "{}", text(&o));
    let v: Value = serde_json::from_slice(&o.stdout).unwrap();
    (
        v["cards"][0]["number"].as_u64().unwrap(),
        v["notices"].to_string(),
    )
}

fn open_window(w: &World, p: &Person) -> TcpStream {
    let o = dndr(w, p, &[]);
    assert!(o.status.success(), "{}", text(&o));
    let url = String::from_utf8(o.stdout).unwrap();
    let rest = url.trim().strip_prefix("http://127.0.0.1:").expect(&url);
    let (port, token) = rest.split_once("/?t=").expect(&url);
    let port: u16 = port.parse().unwrap();
    let host = format!("127.0.0.1:{port}");
    let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
    s.write_all(
        format!("GET /?t={token} HTTP/1.1\r\nHost: {host}\r\nSec-Fetch-Site: none\r\n\r\n")
            .as_bytes(),
    )
    .unwrap();
    let mut buf = Vec::new();
    let _ = s.read_to_end(&mut buf);
    let all = String::from_utf8_lossy(&buf).into_owned();
    let cookie = all
        .lines()
        .find_map(|l| l.strip_prefix("Set-Cookie: "))
        .and_then(|c| c.split(';').next())
        .unwrap_or_else(|| panic!("쿠키가 없다: {all}"))
        .to_string();
    let key = all
        .split(r#"<meta name="dndr-key" content=""#)
        .nth(1)
        .and_then(|r| r.split('"').next())
        .unwrap()
        .to_string();
    let mut e = TcpStream::connect(("127.0.0.1", port)).unwrap();
    e.set_read_timeout(Some(Duration::from_secs(30))).unwrap();
    e.write_all(
        format!(
            "GET /api/events HTTP/1.1\r\nHost: {host}\r\nCookie: {cookie}\r\nX-Dendra-Key: {key}\r\n\r\n"
        )
        .as_bytes(),
    )
    .unwrap();
    let mut got = Vec::new();
    let mut one = [0u8; 512];
    while !String::from_utf8_lossy(&got).contains("event: change") {
        let n = e.read(&mut one).expect("알림 줄기");
        assert!(
            n > 0,
            "알림 줄기가 닫혔다: {}",
            String::from_utf8_lossy(&got)
        );
        got.extend_from_slice(&one[..n]);
    }
    e
}

fn wait_for(secs: u64, what: &str, mut f: impl FnMut() -> bool) -> Duration {
    let t0 = Instant::now();
    while !f() {
        assert!(
            t0.elapsed() < Duration::from_secs(secs),
            "{secs}초 안에 되지 않았다: {what}"
        );
        std::thread::sleep(Duration::from_millis(300));
    }
    t0.elapsed()
}

fn linear(bare: &Path, tips: &[String]) {
    for pair in tips.windows(2) {
        if pair[0] == pair[1] {
            continue;
        }
        let o = Command::new("git")
            .args(["merge-base", "--is-ancestor", &pair[0], &pair[1]])
            .current_dir(bare)
            .output()
            .unwrap();
        assert!(o.status.success(), "강제 올리기: {} → {}", pair[0], pair[1]);
    }
    assert_eq!(
        git(bare, &["rev-list", "--merges", "refs/heads/dendra/board"]),
        "",
        "merge 커밋이 있다"
    );
}

fn fake_runs(argvs: &[&[&str]]) -> String {
    argvs
        .iter()
        .map(|a| format!("FAKE_RUN {}", serde_json::to_string(a).unwrap()))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn 두_pc가_회사_작업판을_맞춘다() {
    let w = world("두 PC");
    let path = "acme/board";
    let a_repo = w.a.repo.to_str().unwrap().to_string();
    let b_repo = w.b.repo.to_str().unwrap().to_string();

    let _da = start(&w, &w.a);
    ok(&w, &w.a, &["connect", &a_repo]);
    let (n, _) = new_card(&w, &w.a, "옛 카드", &["--role", "개발"]);
    assert_eq!(n, 1);
    let t = fails(&w, &w.a, &["board", "sync", "on"]);
    assert!(t.contains("회사 저장소"), "{t}");
    ok(
        &w,
        &w.a,
        &["hosting", "create", "--host", "github", "--repo", path],
    );
    let gh = bare(&w, "gh", path);
    assert_eq!(tip(&gh), "");
    assert_eq!(
        dndr(&w, &w.a, &["board", "sync", "on", "--every", "5"])
            .status
            .code(),
        Some(2)
    );
    let t = ok(&w, &w.a, &["board", "sync", "on"]);
    assert!(t.contains("카드 1개를 옮겨 담았습니다"), "{t}");
    assert!(t.contains("안내 파일로 바꾸는 커밋을 준비했습니다"), "{t}");
    let mut tips = vec![tip(&gh)];
    assert!(!tips[0].is_empty());
    let files = board_files(&gh);
    assert!(
        files.contains(&"board/cards/001-옛-카드.md".to_string()),
        "{files:?}"
    );
    assert!(files.contains(&"README.md".to_string()), "{files:?}");
    assert!(
        w.a.repo
            .join("board")
            .join("cards")
            .join("README.md")
            .is_file()
    );
    assert!(
        !w.a.repo
            .join("board")
            .join("cards")
            .join("001-옛-카드.md")
            .exists()
    );
    assert!(git(&gh, &["ls-tree", "-r", "--name-only", "main"]).contains("board/flow.md"));
    assert_eq!(numbers(&w, &w.a), [(1, "옛 카드".into())]);
    let v = status(&w, &w.a);
    assert_eq!(v["on"], true, "{v}");
    assert_eq!(v["available"], true, "{v}");
    let pc_a = v["pc"].as_str().unwrap().to_string();
    assert_eq!(pc_a.len(), 8, "{v}");

    let _db = start(&w, &w.b);
    let t = ok(
        &w,
        &w.b,
        &[
            "hosting", "clone", "--host", "github", "--repo", path, "--to", &b_repo,
        ],
    );
    assert!(t.contains("자동 맞추기를 켰습니다"), "{t}");
    assert_eq!(numbers(&w, &w.b), [(1, "옛 카드".into())]);
    let v = status(&w, &w.b);
    assert_eq!(v["on"], true, "{v}");
    assert_ne!(v["pc"], pc_a.as_str(), "{v}");
    assert_eq!(v["interval_secs"], 300, "{v}");
    assert_eq!(v["window_open"], false, "{v}");

    let (n, _) = new_card(&w, &w.a, "가의 카드", &[]);
    assert_eq!(n, 2);
    assert!(board_file(&gh, "board/cards/002-가의-카드.md").is_some());
    tips.push(tip(&gh));
    ok(&w, &w.b, &["board", "sync", "now"]);
    let (n, _) = new_card(&w, &w.b, "나의 카드", &[]);
    assert_eq!(n, 3, "가의 002를 받은 뒤라 003이다");
    assert!(board_file(&gh, "board/cards/003-나의-카드.md").is_some());
    tips.push(tip(&gh));

    ok(&w, &w.a, &["board", "sync", "now"]);
    let before = status(&w, &w.a)["counters"].clone();
    ok(&w, &w.a, &["board", "sync", "now"]);
    ok(&w, &w.a, &["board", "sync", "now"]);
    let after = status(&w, &w.a)["counters"].clone();
    assert_eq!(after["fetch"], before["fetch"], "{before} → {after}");
    assert!(
        after["ls_remote"].as_u64().unwrap() >= before["ls_remote"].as_u64().unwrap() + 2,
        "{before} → {after}"
    );
    assert_eq!(after["push"], before["push"], "{before} → {after}");

    cut(&w.b, None);
    let (n, notices) = new_card(&w, &w.b, "끊긴 채 만든 카드", &[]);
    assert_eq!(n, 4);
    assert!(notices.contains("임시 번호"), "{notices}");
    let c = card(&w, &w.b, 4);
    assert_eq!(c["sync"]["provisional"], true, "{c}");
    assert_eq!(c["sync"]["pending"], true, "{c}");
    let t = fails(&w, &w.b, &["card", "open", "4"]);
    assert!(t.contains("임시 번호"), "{t}");
    let (n, _) = new_card(&w, &w.a, "가의 둘째", &[]);
    assert_eq!(n, 4);
    tips.push(tip(&gh));
    cut(&w.b, Some(&gh));
    ok(&w, &w.b, &["board", "sync", "now"]);
    assert_eq!(
        numbers(&w, &w.b),
        [
            (1, "옛 카드".into()),
            (2, "가의 카드".into()),
            (3, "나의 카드".into()),
            (4, "가의 둘째".into()),
            (5, "끊긴 채 만든 카드".into()),
        ]
    );
    let c = card(&w, &w.b, 5);
    assert!(
        c["log"].to_string().contains("번호가 겹쳐 004 → 005"),
        "{c}"
    );
    assert!(c["sync"]["provisional"] == false, "{c}");
    assert!(board_file(&gh, "board/cards/005-끊긴-채-만든-카드.md").is_some());
    tips.push(tip(&gh));
    let v = status(&w, &w.b);
    assert!(v["notices"].to_string().contains("004를 005"), "{v}");
    ok(&w, &w.b, &["card", "open", "5"]);

    ok(&w, &w.a, &["board", "sync", "now"]);
    cut(&w.b, None);
    ok(&w, &w.a, &["card", "move", "2", "진행", "--by", "가 직원"]);
    ok(&w, &w.a, &["card", "check", "2", "1"]);
    ok(&w, &w.a, &["card", "assign", "2", "--to", "김 담당"]);
    ok(&w, &w.a, &["card", "comment", "2", "가의 댓글"]);
    ok(&w, &w.a, &["card", "note", "2", "가의 기록"]);
    tips.push(tip(&gh));
    let t = ok(&w, &w.b, &["card", "check", "2", "1"]);
    assert!(t.contains("아직 올리지 못했습니다"), "{t}");
    ok(
        &w,
        &w.b,
        &[
            "card",
            "assign",
            "2",
            "--to",
            "이 담당",
            "--note",
            "넘기며 남긴 말",
        ],
    );
    ok(&w, &w.b, &["card", "comment", "2", "나의 댓글"]);
    ok(&w, &w.b, &["card", "note", "2", "나의 기록"]);
    ok(
        &w,
        &w.b,
        &[
            "card",
            "move",
            "2",
            "취소",
            "--by",
            "나 직원",
            "--reason",
            "필요 없음",
        ],
    );
    let v = status(&w, &w.b);
    assert!(v["pending"].as_u64().unwrap() >= 5, "{v}");
    cut(&w.b, Some(&gh));
    ok(&w, &w.b, &["board", "sync", "now"]);
    tips.push(tip(&gh));
    let c = card(&w, &w.b, 2);
    assert_eq!(c["state"], "진행", "{c}");
    assert_eq!(c["assignee"], "김 담당", "{c}");
    assert_eq!(c["conditions"][0]["checked"], true, "{c}");
    let log = c["log"].to_string();
    assert!(
        log.contains("가의 기록") && log.contains("나의 기록"),
        "{c}"
    );
    let comments: Vec<String> = c["sync"]["comments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x["body"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(comments.len(), 3, "{c}");
    for want in ["가의 댓글", "나의 댓글", "넘기며 남긴 말"] {
        assert!(comments.iter().any(|x| x == want), "{want}: {comments:?}");
    }
    let dropped = c["sync"]["dropped"].to_string();
    assert!(
        dropped.contains("가 직원님이 먼저 카드 002를 '진행'으로 옮겼습니다"),
        "{dropped}"
    );
    assert!(
        dropped.contains("가 직원님이 먼저 카드 002를 김 담당님에게 넘겼습니다"),
        "{dropped}"
    );
    assert!(!dropped.contains("체크"), "{dropped}");
    let v = status(&w, &w.b);
    assert_eq!(v["dropped"].as_array().unwrap().len(), 2, "{v}");
    assert_eq!(v["pending"], 0, "{v}");
    ok(&w, &w.a, &["board", "sync", "now"]);
    assert_eq!(card(&w, &w.a, 2)["log"], c["log"]);
    let on_board = board_file(&gh, "board/cards/002-가의-카드.md").unwrap();
    assert!(on_board.contains("나의 기록"), "{on_board}");
    assert_eq!(
        board_files(&gh)
            .iter()
            .filter(|f| f.starts_with("board/comments/002/"))
            .count(),
        3
    );

    let forge = w.root.join(dendra_core::paths::native(r"위조 작업\작업판"));
    let o = Command::new("git")
        .args(["clone", "-q", "-b", "dendra/board"])
        .arg(&gh)
        .arg(&forge)
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", text(&o));
    let f = forge.join("board").join("cards").join("003-나의-카드.md");
    let t = std::fs::read_to_string(&f).unwrap();
    std::fs::write(&f, t.replace("- 상태: 대기", "- 상태: 완료")).unwrap();
    let o = Command::new("git")
        .args([
            "-c",
            "user.name=위조자",
            "-c",
            "user.email=forger@example.invalid",
            "commit",
            "-qam",
            "몰래 완료",
        ])
        .current_dir(&forge)
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", text(&o));
    git(&forge, &["push", "-q", "origin", "dendra/board"]);
    tips.push(tip(&gh));
    ok(&w, &w.a, &["board", "sync", "now"]);
    let c = card(&w, &w.a, 3);
    assert_eq!(c["state"], "완료", "되돌리지 않는다: {c}");
    let flags = c["sync"]["flags"].as_array().unwrap();
    assert_eq!(flags.len(), 1, "{c}");
    assert_eq!(flags[0]["author"], "위조자", "{c}");
    assert!(
        flags[0]["reasons"]
            .to_string()
            .contains("흐름 규칙에 없는 길"),
        "{c}"
    );
    std::fs::create_dir_all(forge.join("roles").join("x")).unwrap();
    std::fs::write(
        forge.join("roles").join("x").join("role.md"),
        "# 몰래 역할\n",
    )
    .unwrap();
    std::fs::write(
        forge.join("board").join("flow.md"),
        "# 흐름\n\n대기 → 완료\n",
    )
    .unwrap();
    git(&forge, &["add", "-A"]);
    git(&forge, &["commit", "-qm", "규칙 자리 파일"]);
    git(&forge, &["push", "-q", "origin", "dendra/board"]);
    tips.push(tip(&gh));
    let t = fails(&w, &w.a, &["board", "sync", "now"]);
    assert!(t.contains("새 판을 받지 않았습니다"), "{t}");
    let v = status(&w, &w.a);
    let notes = v["notices"].to_string();
    assert!(notes.contains("board/flow.md"), "{v}");
    assert!(notes.contains("roles/x/role.md"), "{v}");
    assert!(!place(&w.a).join("roles").exists());
    assert!(!place(&w.a).join("board").join("flow.md").exists());
    let t = fails(&w, &w.a, &["card", "move", "4", "완료", "--by", "가 직원"]);
    assert!(t.contains("대기") || t.contains("흐름"), "{t}");
    git(&forge, &["rm", "-rq", "roles", "board/flow.md"]);
    git(&forge, &["commit", "-qm", "규칙 자리 파일 지움"]);
    git(&forge, &["push", "-q", "origin", "dendra/board"]);
    tips.push(tip(&gh));
    ok(&w, &w.a, &["board", "sync", "now"]);
    assert_eq!(card(&w, &w.a, 3)["state"], "완료");

    cut(&w.b, None);
    ok(&w, &w.b, &["card", "note", "1", "끊긴 동안의 기록"]);
    fails(&w, &w.b, &["board", "sync", "now"]);
    let v = status(&w, &w.b);
    assert!(v["failing_since"].is_string(), "{v}");
    assert!(
        v["banner"].as_str().unwrap().contains("맞추지 못했습니다"),
        "{v}"
    );
    assert_eq!(v["limited"], false, "{v}");
    assert_eq!(v["auth_needed"], false, "{v}");
    let first = v["interval_secs"].as_u64().unwrap();
    let _ = dndr(&w, &w.b, &["board", "sync", "now"]);
    let second = status(&w, &w.b)["interval_secs"].as_u64().unwrap();
    assert!(first >= 30 && second > first, "{first} → {second}");
    assert!(
        !board_file(&gh, "board/cards/001-옛-카드.md")
            .unwrap()
            .contains("끊긴 동안의 기록")
    );
    cut(&w.b, Some(&gh));
    ok(&w, &w.b, &["board", "sync", "now"]);
    assert!(
        board_file(&gh, "board/cards/001-옛-카드.md")
            .unwrap()
            .contains("끊긴 동안의 기록")
    );
    let v = status(&w, &w.b);
    assert!(v["failing_since"].is_null() && v["banner"].is_null(), "{v}");
    tips.push(tip(&gh));

    ok(&w, &w.b, &["board", "sync", "off"]);
    let before = status(&w, &w.b)["counters"]["ls_remote"].clone();
    ok(&w, &w.b, &["card", "note", "1", "끈 동안의 기록"]);
    assert!(fails(&w, &w.b, &["board", "sync", "now"]).contains("꺼져"));
    let v = status(&w, &w.b);
    assert_eq!(v["on"], false, "{v}");
    assert_eq!(v["counters"]["ls_remote"], before, "{v}");
    assert_eq!(v["pending"], 1, "{v}");
    assert!(
        card(&w, &w.b, 1)["log"]
            .to_string()
            .contains("끈 동안의 기록")
    );
    assert!(
        !board_file(&gh, "board/cards/001-옛-카드.md")
            .unwrap()
            .contains("끈 동안의 기록")
    );
    ok(&w, &w.b, &["board", "sync", "on"]);
    wait_for(30, "다시 켠 뒤 올리기", || {
        board_file(&gh, "board/cards/001-옛-카드.md")
            .unwrap()
            .contains("끈 동안의 기록")
    });
    tips.push(tip(&gh));

    std::fs::write(w.server.join("public-gh"), "").unwrap();
    ok(&w, &w.a, &["board", "sync", "now"]);
    let t = ok(&w, &w.a, &["card", "note", "1", "공개일 때의 기록"]);
    assert!(t.contains("아직 올리지 못했습니다"), "{t}");
    let t = fails(&w, &w.a, &["board", "sync", "now"]);
    assert!(t.contains("비공개인지 확인하지 못해"), "{t}");
    assert!(status(&w, &w.a)["push_stopped"].is_string());
    assert!(
        !board_file(&gh, "board/cards/001-옛-카드.md")
            .unwrap()
            .contains("공개일 때의 기록")
    );
    std::fs::remove_file(w.server.join("public-gh")).unwrap();
    ok(&w, &w.a, &["board", "sync", "now"]);
    assert!(
        board_file(&gh, "board/cards/001-옛-카드.md")
            .unwrap()
            .contains("공개일 때의 기록")
    );
    tips.push(tip(&gh));

    ok(&w, &w.a, &["board", "sync", "now"]);
    ok(&w, &w.a, &["card", "move", "1", "진행", "--by", "가 직원"]);
    let node = ok(&w, &w.a, &["card", "open", "1"])
        .lines()
        .next()
        .unwrap()
        .trim()
        .to_string();
    ok(&w, &w.a, &["board", "sync", "now"]);
    tips.push(tip(&gh));
    let before = tip(&gh);
    let gh_dir = gh.to_str().unwrap().to_string();
    let msg = fake_runs(&[
        &["dndr", "board", "sync", "now"],
        &["dndr", "board", "sync", "off"],
        &["dndr", "board", "sync", "on"],
        &["dndr", "card", "comment", "1", "턴 안 댓글"],
        &["dndr", "card", "assign", "1", "--to", "누구"],
        &["dndr", "board", "sync", "status"],
        &["dndr", "card", "check", "1", "1"],
        &[
            "git",
            "-c",
            "core.fsmonitor=false",
            "--git-dir",
            &gh_dir,
            "rev-parse",
            "refs/heads/dendra/board",
        ],
        &["ping", "-n", "4", "127.0.0.1"],
        &[
            "git",
            "-c",
            "core.fsmonitor=false",
            "--git-dir",
            &gh_dir,
            "rev-parse",
            "refs/heads/dendra/board",
        ],
    ]);
    let o = ok(&w, &w.a, &["session", "send", &node, "--", &msg]);
    let codes: Vec<&str> = o
        .lines()
        .filter_map(|l| l.strip_prefix("FAKE_RUN 종료 "))
        .collect();
    assert_eq!(
        codes,
        ["1", "1", "1", "1", "1", "0", "0", "0", "0", "0"],
        "{o}"
    );
    for want in [
        "회사 작업판을 맞추거나 올리지",
        "카드에 댓글을 달지",
        "카드를 맡기거나 넘기지",
    ] {
        assert!(o.contains(want), "{want}: {o}");
    }
    assert_eq!(
        o.matches(before.as_str()).count(),
        2,
        "턴 안에서 올렸다: {o}"
    );
    wait_for(30, "턴이 끝난 뒤 체크 올리기", || {
        board_file(&gh, "board/cards/001-옛-카드.md")
            .unwrap()
            .contains("- [x] 첫 조건")
    });
    tips.push(tip(&gh));
    let f = board_file(&gh, "board/cards/001-옛-카드.md").unwrap();
    assert!(f.contains(&format!("{node}@{pc_a}")), "{f}");
    let presence = format!("refs/heads/dendra/presence/{pc_a}");
    assert_eq!(git(&gh, &["rev-list", "--count", &presence]), "1");
    let p: Value =
        serde_json::from_str(&git(&gh, &["show", &format!("{presence}:presence.json")])).unwrap();
    assert_eq!(p["pc"], pc_a.as_str(), "{p}");
    assert_eq!(p["name"], "가 직원", "{p}");
    ok(&w, &w.b, &["board", "sync", "now"]);
    let c = card(&w, &w.b, 1);
    assert!(c["node_id"].is_null(), "{c}");
    assert_eq!(c["node_label"], format!("노드 {node}@{pc_a}"), "{c}");

    ok(&w, &w.a, &["card", "move", "1", "검토", "--by", "가 직원"]);
    let t = ok(&w, &w.a, &["card", "move", "1", "완료", "--by", "나 대리"]);
    assert!(t.contains("완료의 뒤 일"), "{t}");
    assert!(
        board_file(&gh, "board/cards/001-옛-카드.md")
            .unwrap()
            .contains("- 상태: 완료")
    );
    tips.push(tip(&gh));

    linear(&gh, &tips);
}

#[test]
fn gitlab_꼴에서도_맞춘다() {
    let w = world("GitLab");
    let path = "acme/board";
    let a_repo = w.a.repo.to_str().unwrap().to_string();
    let b_repo = w.b.repo.to_str().unwrap().to_string();
    let _da = start(&w, &w.a);
    ok(&w, &w.a, &["connect", &a_repo]);
    ok(
        &w,
        &w.a,
        &["hosting", "create", "--host", "gitlab", "--repo", path],
    );
    let t = ok(&w, &w.a, &["board", "sync", "on", "--every", "15"]);
    assert!(t.contains("카드 0개를 옮겨 담았습니다"), "{t}");
    let gl = bare(&w, "glab", path);
    assert!(!tip(&gl).is_empty());
    assert_eq!(status(&w, &w.a)["every_secs"], 15);
    let _db = start(&w, &w.b);
    let t = ok(
        &w,
        &w.b,
        &[
            "hosting", "clone", "--host", "gitlab", "--repo", path, "--to", &b_repo,
        ],
    );
    assert!(t.contains("자동 맞추기를 켰습니다"), "{t}");
    let (n, _) = new_card(&w, &w.b, "랩 카드", &[]);
    assert_eq!(n, 1);
    assert!(board_file(&gl, "board/cards/001-랩-카드.md").is_some());
    assert!(!bare(&w, "gh", path).exists());
    ok(&w, &w.a, &["board", "sync", "now"]);
    assert_eq!(numbers(&w, &w.a), [(1, "랩 카드".into())]);
    let pl = place(&w.a);
    git(
        &pl,
        &[
            "remote",
            "set-url",
            "origin",
            "https://127.0.0.1:9/없는/저장소.git",
        ],
    );
    let t = fails(&w, &w.a, &["board", "sync", "now"]);
    assert!(!t.is_empty());
    git(&pl, &["remote", "set-url", "origin", gl.to_str().unwrap()]);
    ok(&w, &w.a, &["board", "sync", "now"]);

    std::fs::rename(w.a.repo.join(".git"), w.root.join("앞 회사 git")).unwrap();
    git(&w.a.repo, &["init", "-q"]);
    git(&w.a.repo, &["config", "user.name", w.a.name]);
    git(&w.a.repo, &["config", "user.email", w.a.email]);
    git(&w.a.repo, &["add", "-A"]);
    git(&w.a.repo, &["commit", "-q", "-m", "다른 회사"]);
    let two = "other/two";
    ok(
        &w,
        &w.a,
        &["hosting", "create", "--host", "github", "--repo", two],
    );
    let t = ok(&w, &w.a, &["board", "sync", "on"]);
    assert!(t.contains("앞 회사의 작업판을 따로 옮겨 두고"), "{t}");
    let gh = bare(&w, "gh", two);
    let files = board_files(&gh).join("\n");
    assert!(!files.contains("랩-카드"), "{files}");
    let log = git(&gh, &["log", "--all", "--format=%s"]);
    assert!(!log.contains("랩 카드"), "{log}");
    assert!(board_file(&gl, "board/cards/001-랩-카드.md").is_some());
}

fn git_stdin(dir: &Path, args: &[&str], input: &str) -> String {
    let mut c = Command::new("git")
        .args([
            "-c",
            "user.name=위조자",
            "-c",
            "user.email=forger@example.invalid",
        ])
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    c.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
    let o = c.wait_with_output().unwrap();
    assert!(o.status.success(), "git {args:?}: {}", text(&o));
    String::from_utf8_lossy(&o.stdout).trim().to_string()
}

fn forger(dir: &Path, args: &[&str]) {
    let o = Command::new("git")
        .args([
            "-c",
            "user.name=위조자",
            "-c",
            "user.email=forger@example.invalid",
        ])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(o.status.success(), "git {args:?}: {}", text(&o));
}

fn forge_clone(w: &World, gh: &Path, name: &str) -> PathBuf {
    let forge = w.root.join("위조 작업").join(name);
    let o = Command::new("git")
        .args(["clone", "-q", "-b", "dendra/board"])
        .arg(gh)
        .arg(&forge)
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", text(&o));
    forge
}

fn own_repo(p: &Person) {
    copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("template")
            .join("ko"),
        &p.repo,
    );
    git(&p.repo, &["init", "-q", "-b", "main"]);
    git(&p.repo, &["config", "user.name", p.name]);
    git(&p.repo, &["config", "user.email", p.email]);
    git(&p.repo, &["config", "core.autocrlf", "false"]);
    git(&p.repo, &["add", "-A"]);
    git(&p.repo, &["commit", "-q", "-m", "뼈대"]);
}

#[test]
fn 옮겨_오는_카드의_번호를_한꺼번에_정한다() {
    use dendra_core::store::{Handoff, SETTING_KNOWLEDGE_REPO, Store};
    let w = world("번호 옮겨 오기");
    let path = "acme/board";
    let a_repo = w.a.repo.to_str().unwrap().to_string();
    let b_repo = w.b.repo.to_str().unwrap().to_string();
    let _da = start(&w, &w.a);
    ok(&w, &w.a, &["connect", &a_repo]);
    for i in 1..=7 {
        assert_eq!(new_card(&w, &w.a, &format!("가 카드 {i}"), &[]).0, i);
    }
    ok(
        &w,
        &w.a,
        &["hosting", "create", "--host", "github", "--repo", path],
    );
    let t = ok(&w, &w.a, &["board", "sync", "on"]);
    assert!(t.contains("카드 7개를 옮겨 담았습니다"), "{t}");
    let gh = bare(&w, "gh", path);

    own_repo(&w.b);
    let _db = start(&w, &w.b);
    ok(&w, &w.b, &["connect", &b_repo]);
    assert_eq!(
        new_card(&w, &w.b, "가 카드 1", &["--condition", "나의 조건"]).0,
        1
    );
    let same = board_file(&gh, "board/cards/002-가-카드-2.md").unwrap();
    let cards_dir = w.b.repo.join("board").join("cards");
    std::fs::write(cards_dir.join("002-가-카드-2.md"), &same).unwrap();
    git(&w.b.repo, &["add", "-A"]);
    git(&w.b.repo, &["commit", "-q", "-m", "같은 카드"]);
    for i in 3..=8 {
        assert_eq!(new_card(&w, &w.b, &format!("나 카드 {i}"), &[]).0, i);
    }
    let eight = cards_dir.join("008-나-카드-8.md");
    let mut t8 = std::fs::read_to_string(&eight).unwrap();
    t8.push_str("\n커밋하지 않은 메모\n");
    std::fs::write(&eight, &t8).unwrap();
    let st = Store::open(&dendra_core::paths::db_path(&w.b.data)).unwrap();
    let key = st.setting(SETTING_KNOWLEDGE_REPO).unwrap().unwrap();
    let pre = format!("card_proposal\u{1f}{key}\u{1f}");
    let h = |card: u32, from: u32| Handoff {
        card,
        from_card: from,
        root_card: 1,
        depth: 1,
        node_id: None,
        state: "stopped".into(),
        note: "시험".into(),
        created_at: "2026-12-20T00:00:00Z".into(),
    };
    st.add_handoff(&h(3, 1)).unwrap();
    st.add_handoff(&h(8, 7)).unwrap();
    for n in [1, 2, 7, 8] {
        st.set_setting(&format!("{pre}{n}"), &format!("[\"제안 {n}\"]"))
            .unwrap();
    }

    let t = ok(
        &w,
        &w.b,
        &["hosting", "link", "--host", "github", "--repo", path],
    );
    assert!(t.contains("자동 맞추기를 켰습니다"), "{t}");
    assert!(
        t.contains("커밋하지 않은 고침이 있어 정리하지 않았습니다"),
        "{t}"
    );
    assert!(t.contains("008-나-카드-8.md"), "{t}");
    assert_eq!(std::fs::read_to_string(&eight).unwrap(), t8);
    ok(&w, &w.b, &["board", "sync", "now"]);
    let mut want: Vec<(u64, String)> = (1..=7).map(|i| (i, format!("가 카드 {i}"))).collect();
    want.push((8, "나 카드 8".into()));
    want.push((9, "가 카드 1".into()));
    for i in 3..=7 {
        want.push((7 + i, format!("나 카드 {i}")));
    }
    assert_eq!(numbers(&w, &w.b), want);
    assert!(
        card(&w, &w.b, 9)["log"]
            .to_string()
            .contains("번호가 겹쳐 001 → 009"),
        "{}",
        card(&w, &w.b, 9)
    );
    assert!(
        card(&w, &w.b, 9)["conditions"]
            .to_string()
            .contains("나의 조건")
    );
    let files = board_files(&gh);
    assert_eq!(
        files
            .iter()
            .filter(|f| f.starts_with("board/cards/"))
            .count(),
        14,
        "{files:?}"
    );
    let st = Store::open(&dendra_core::paths::db_path(&w.b.data)).unwrap();
    let h10 = st.handoff(10).unwrap().expect("넘기기 3 → 10");
    assert_eq!((h10.from_card, h10.root_card), (9, 9));
    let h8 = st.handoff(8).unwrap().expect("넘기기 8");
    assert_eq!((h8.from_card, h8.root_card), (14, 9));
    assert!(st.handoff(3).unwrap().is_none());
    let prop = |n: u32| st.setting(&format!("{pre}{n}")).unwrap();
    assert_eq!(prop(9).as_deref(), Some("[\"제안 1\"]"));
    assert_eq!(prop(14).as_deref(), Some("[\"제안 7\"]"));
    assert_eq!(prop(8).as_deref(), Some("[\"제안 8\"]"));
    assert_eq!(prop(2).as_deref(), Some("[\"제안 2\"]"));
    assert_eq!(prop(1), None);
    assert_eq!(prop(7), None);
    ok(&w, &w.a, &["board", "sync", "now"]);
    assert_eq!(numbers(&w, &w.a), want);
}

#[test]
fn 받은_트리를_거르고_합친_커밋을_표시한다() {
    let w = world("받은 트리");
    let path = "acme/board";
    let a_repo = w.a.repo.to_str().unwrap().to_string();
    let _da = start(&w, &w.a);
    ok(&w, &w.a, &["connect", &a_repo]);
    ok(
        &w,
        &w.a,
        &["hosting", "create", "--host", "github", "--repo", path],
    );
    ok(&w, &w.a, &["board", "sync", "on"]);
    assert_eq!(new_card(&w, &w.a, "첫 카드", &[]).0, 1);
    let gh = bare(&w, "gh", path);
    let pl = place(&w.a);
    assert_eq!(git(&pl, &["config", "core.symlinks"]), "false");
    let attrs = std::fs::read_to_string(pl.join(".git").join("info").join("attributes")).unwrap();
    assert!(attrs.contains("* -filter -text"), "{attrs}");

    let forge = forge_clone(&w, &gh, "링크");
    let blob = git_stdin(&forge, &["hash-object", "-w", "--stdin"], "../../../../밖");
    git(
        &forge,
        &[
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("120000,{blob},board/cards/002-링크.md"),
        ],
    );
    forger(&forge, &["commit", "-qm", "링크"]);
    git(&forge, &["push", "-q", "origin", "dendra/board"]);
    let t = fails(&w, &w.a, &["board", "sync", "now"]);
    assert!(t.contains("새 판을 받지 않았습니다"), "{t}");
    assert!(
        status(&w, &w.a)["notices"].to_string().contains("120000"),
        "{}",
        status(&w, &w.a)
    );
    assert!(!pl.join("board").join("cards").join("002-링크.md").exists());
    let t = ok(&w, &w.a, &["card", "note", "1", "받지 않은 동안의 기록"]);
    assert!(t.contains("아직 올리지 못했습니다"), "{t}");
    assert_eq!(numbers(&w, &w.a), [(1, "첫 카드".into())]);
    git(&forge, &["rm", "--cached", "-q", "board/cards/002-링크.md"]);
    git(&forge, &["commit", "-qm", "링크 지움"]);
    git(&forge, &["push", "-q", "origin", "dendra/board"]);
    ok(&w, &w.a, &["board", "sync", "now"]);
    assert!(
        board_file(&gh, "board/cards/001-첫-카드.md")
            .unwrap()
            .contains("받지 않은 동안의 기록")
    );

    let forge = forge_clone(&w, &gh, "합침");
    git(&forge, &["checkout", "-q", "-b", "옆"]);
    let f = forge.join("board").join("cards").join("001-첫-카드.md");
    let t = std::fs::read_to_string(&f).unwrap();
    assert!(t.contains("- 상태: 대기"), "{t}");
    std::fs::write(&f, t.replace("- 상태: 대기", "- 상태: 완료")).unwrap();
    forger(&forge, &["commit", "-qam", "옆에서 완료"]);
    git(&forge, &["checkout", "-q", "dendra/board"]);
    let readme = forge.join("README.md");
    let mut r = std::fs::read_to_string(&readme).unwrap();
    r.push_str("\n한 줄 더\n");
    std::fs::write(&readme, r).unwrap();
    forger(&forge, &["commit", "-qam", "안내 고침"]);
    forger(&forge, &["merge", "--no-ff", "-q", "-m", "합침", "옆"]);
    git(&forge, &["push", "-q", "origin", "dendra/board"]);
    ok(&w, &w.a, &["board", "sync", "now"]);
    let c = card(&w, &w.a, 1);
    assert_eq!(c["state"], "완료", "{c}");
    let flags = c["sync"]["flags"].as_array().unwrap();
    assert!(
        flags
            .iter()
            .any(|f| f["reasons"].to_string().contains("합친 커밋") && f["author"] == "위조자"),
        "{c}"
    );

    git(
        &forge,
        &["pull", "-q", "--ff-only", "origin", "dendra/board"],
    );
    let mut stream = String::new();
    for i in 0..205 {
        stream.push_str(&format!(
            "commit refs/heads/dendra/board\ncommitter 위조자 <forger@example.invalid> {} +0000\ndata <<EOT\n빈 커밋 {i}\nEOT\n",
            1_766_200_000 + i
        ));
        if i == 0 {
            stream.push_str("from refs/heads/dendra/board^0\n");
        }
        stream.push('\n');
    }
    git_stdin(&forge, &["fast-import", "--quiet"], &stream);
    git(&forge, &["push", "-q", "origin", "dendra/board"]);
    ok(&w, &w.a, &["board", "sync", "now"]);
    let notes = status(&w, &w.a)["notices"].to_string();
    assert!(
        notes.contains("커밋 205개") && notes.contains("마지막 200개만"),
        "{notes}"
    );

    let presence = |name: &str| {
        let body = format!(
            "{{\"name\":\"{name}\",\"pc\":\"deadbeef\",\"cards\":[],\"at\":\"2026-12-20T00:00:00Z\"}}"
        );
        let blob = git_stdin(&forge, &["hash-object", "-w", "--stdin"], &body);
        let tree = git_stdin(
            &forge,
            &["mktree"],
            &format!("100644 blob {blob}\tpresence.json\n"),
        );
        let commit = git(&forge, &["commit-tree", &tree, "-m", "표시"]);
        git(
            &forge,
            &[
                "push",
                "-q",
                "origin",
                &format!("+{commit}:refs/heads/dendra/presence/deadbeef"),
            ],
        );
    };
    presence(&"큰".repeat(30_000));
    ok(&w, &w.a, &["board", "sync", "now"]);
    let v = status(&w, &w.a);
    assert!(
        !v["presence"].to_string().contains("deadbeef"),
        "{}",
        v["presence"]
    );
    presence("작은 이름");
    ok(&w, &w.a, &["board", "sync", "now"]);
    let v = status(&w, &w.a);
    assert!(
        v["presence"].to_string().contains("작은 이름"),
        "{}",
        v["presence"]
    );
}

#[test]
fn 비공개와_주소를_확인해야_올린다() {
    let w = world("올리기 확인");
    let path = "acme/board";
    let a_repo = w.a.repo.to_str().unwrap().to_string();
    let da = start(&w, &w.a);
    ok(&w, &w.a, &["connect", &a_repo]);
    ok(
        &w,
        &w.a,
        &["hosting", "create", "--host", "github", "--repo", path],
    );
    let gh = bare(&w, "gh", path);
    let url = git(&w.a.repo, &["remote", "get-url", "origin"]);
    git(
        &w.a.repo,
        &[
            "remote",
            "set-url",
            "origin",
            "https://kim:ghp_sekrit123@127.0.0.1:9/acme/board.git",
        ],
    );
    let t = fails(&w, &w.a, &["board", "sync", "on"]);
    assert!(t.contains("로그인 정보"), "{t}");
    assert!(!t.contains("ghp_sekrit123"), "{t}");
    assert_eq!(tip(&gh), "");
    git(&w.a.repo, &["remote", "set-url", "origin", &url]);
    ok(&w, &w.a, &["board", "sync", "on", "--every", "10"]);
    let pc = status(&w, &w.a)["pc"].as_str().unwrap().to_string();
    let presence_ref = format!("refs/heads/dendra/presence/{pc}");
    let has_ref = |bare: &Path, r: &str| {
        Command::new("git")
            .args(["rev-parse", "--verify", "--quiet", r])
            .current_dir(bare)
            .output()
            .unwrap()
            .status
            .success()
    };
    wait_for(30, "켠 뒤 작업 중 표시", || {
        has_ref(&gh, &presence_ref)
    });

    std::fs::write(w.server.join("public-gh"), "").unwrap();
    git(&gh, &["update-ref", "-d", &presence_ref]);
    drop(da);
    let da = start(&w, &w.a);
    wait_for(30, "올리기 멈춤", || {
        status(&w, &w.a)["push_stopped"].is_string()
    });
    let views = || {
        std::fs::read_to_string(&w.log)
            .unwrap_or_default()
            .lines()
            .filter(|l| {
                serde_json::from_str::<Value>(l)
                    .is_ok_and(|v| v["args"][0] == "repo" && v["args"][1] == "view")
            })
            .count()
    };
    let window = open_window(&w, &w.a);
    let rounds = |v: &Value| v["counters"]["rounds"].as_u64().unwrap();
    let before = (views(), rounds(&status(&w, &w.a)));
    wait_for(60, "두 번 더 맞춤", || {
        rounds(&status(&w, &w.a)) >= before.1 + 2
    });
    assert_eq!(views(), before.0, "실패한 비공개 확인을 주기마다 다시 했다");
    assert!(status(&w, &w.a)["push_stopped"].is_string());
    drop(window);
    ok(&w, &w.a, &["board", "sync", "now"]);
    assert!(views() > before.0);
    assert!(
        !has_ref(&gh, &presence_ref),
        "공개인데 작업 중 표시를 올렸다"
    );
    std::fs::remove_file(w.server.join("public-gh")).unwrap();

    let mirror = w.root.join("다른 곳").join("거울.git");
    std::fs::create_dir_all(mirror.parent().unwrap()).unwrap();
    let o = Command::new("git")
        .args(["clone", "-q", "--bare"])
        .arg(&gh)
        .arg(&mirror)
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", text(&o));
    let mirror_tip = tip(&mirror);
    let gh_tip = tip(&gh);
    cut(&w.a, Some(&mirror));
    ok(
        &w,
        &w.a,
        &["card", "new", "--title", "거울에 가면 안 될 카드"],
    );
    let t = fails(&w, &w.a, &["board", "sync", "now"]);
    assert!(t.contains("주소") && t.contains("다릅니다"), "{t}");
    assert_eq!(tip(&mirror), mirror_tip);
    assert!(!has_ref(&mirror, &presence_ref));
    assert_eq!(tip(&gh), gh_tip);
    assert!(status(&w, &w.a)["push_stopped"].is_string());

    cut(&w.a, Some(&gh));
    ok(&w, &w.a, &["board", "sync", "now"]);
    assert!(board_file(&gh, "board/cards/001-거울에-가면-안-될-카드.md").is_some());
    wait_for(30, "작업 중 표시", || has_ref(&gh, &presence_ref));
    assert!(status(&w, &w.a)["push_stopped"].is_null());
    drop(da);
}

#[test]
#[ignore]
fn 창이_열려_있으면_30초_안에_보인다() {
    let owned = world("30초");
    let w = &owned;
    let path = "acme/board";
    let a_repo = w.a.repo.to_str().unwrap().to_string();
    let b_repo = w.b.repo.to_str().unwrap().to_string();
    let _da = start(w, &w.a);
    ok(w, &w.a, &["connect", &a_repo]);
    ok(
        w,
        &w.a,
        &["hosting", "create", "--host", "github", "--repo", path],
    );
    ok(w, &w.a, &["board", "sync", "on"]);
    let (n, _) = new_card(w, &w.a, "잴 카드", &[]);
    assert_eq!(n, 1);
    let _db = start(w, &w.b);
    ok(
        w,
        &w.b,
        &[
            "hosting", "clone", "--host", "github", "--repo", path, "--to", &b_repo,
        ],
    );
    let _window = open_window(w, &w.b);
    let v = status(w, &w.b);
    assert_eq!(v["window_open"], true, "{v}");
    assert_eq!(v["interval_secs"], 30, "{v}");
    let mut took = Vec::new();
    let kinds = ["만들기", "옮기기", "댓글", "넘기기"];
    let offsets = [3u64, 17, 9, 25, 12, 6, 21, 14, 27, 1];
    for i in 0..10 {
        std::thread::sleep(Duration::from_secs(offsets[i]));
        let kind = kinds[i % kinds.len()];
        let seen: Box<dyn Fn() -> bool> = match kind {
            "만들기" => {
                let title = format!("잰 카드 {i}");
                ok(w, &w.a, &["card", "new", "--title", &title]);
                let t = title.clone();
                Box::new(move || numbers(w, &w.b).iter().any(|(_, x)| *x == t))
            }
            "옮기기" => {
                let to = if i % 8 == 1 { "진행" } else { "대기" };
                ok(w, &w.a, &["card", "move", "1", to, "--by", "가 직원"]);
                let to = to.to_string();
                Box::new(move || card(w, &w.b, 1)["state"] == to.as_str())
            }
            "댓글" => {
                let body = format!("잰 댓글 {i}");
                ok(w, &w.a, &["card", "comment", "1", &body]);
                Box::new(move || {
                    card(w, &w.b, 1)["sync"]["comments"]
                        .to_string()
                        .contains(&body)
                })
            }
            _ => {
                let to = format!("담당 {i}");
                ok(w, &w.a, &["card", "assign", "1", "--to", &to]);
                Box::new(move || card(w, &w.b, 1)["assignee"] == to.as_str())
            }
        };
        let d = wait_for(60, kind, seen);
        eprintln!("{i} {kind}: {:.1}초", d.as_secs_f64());
        took.push(d.as_secs_f64());
    }
    let mut sorted = took.clone();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let median = (sorted[4] + sorted[5]) / 2.0;
    let max = sorted[9];
    eprintln!("중앙값 {median:.1}초, 가장 늦은 것 {max:.1}초, 잰 값 {took:?}");
    assert!(median < 30.0, "{took:?}");
    assert!(max <= 35.0, "{took:?}");
    let before = status(w, &w.b)["counters"].clone();
    std::thread::sleep(Duration::from_secs(35));
    let after = status(w, &w.b)["counters"].clone();
    assert_eq!(before["fetch"], after["fetch"], "{before} → {after}");
    assert!(
        after["ls_remote"].as_u64() > before["ls_remote"].as_u64(),
        "{before} → {after}"
    );
}

fn web_finish(w: &World, p: &Person, number: u64, node: i64, ledger: i64) -> Value {
    let o = dndr(w, p, &[]);
    assert!(o.status.success(), "{}", text(&o));
    let url = String::from_utf8(o.stdout).unwrap();
    let rest = url.trim().strip_prefix("http://127.0.0.1:").expect(&url);
    let (port, token) = rest.split_once("/?t=").expect(&url);
    let port: u16 = port.parse().unwrap();
    let send = |req: String| {
        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(60))).unwrap();
        s.write_all(req.as_bytes()).unwrap();
        let mut buf = Vec::new();
        let _ = s.read_to_end(&mut buf);
        String::from_utf8_lossy(&buf).into_owned()
    };
    let host = format!("127.0.0.1:{port}");
    let page = send(format!(
        "GET /?t={token} HTTP/1.1\r\nHost: {host}\r\nSec-Fetch-Site: none\r\n\r\n"
    ));
    let cookie = page
        .lines()
        .find_map(|l| l.strip_prefix("Set-Cookie: "))
        .and_then(|c| c.split(';').next())
        .unwrap_or_else(|| panic!("쿠키가 없다: {page}"));
    let key = page
        .split(r#"<meta name="dndr-key" content=""#)
        .nth(1)
        .and_then(|r| r.split('"').next())
        .unwrap();
    let body =
        serde_json::json!({ "number": number, "node_id": node, "ledger_id": ledger }).to_string();
    let got = send(format!(
        "POST /api/card/finish HTTP/1.1\r\nHost: {host}\r\nCookie: {cookie}\r\nX-Dendra-Key: {key}\r\n\
         Origin: http://{host}\r\nSec-Fetch-Site: same-origin\r\nContent-Type: application/json\r\n\
         Content-Length: {}\r\n\r\n{body}",
        body.len()
    ));
    let (_, json) = got.split_once("\r\n\r\n").expect(&got);
    serde_json::from_str(json).unwrap_or_else(|e| panic!("{e}: {got}"))
}

fn answered_card(w: &World, p: &Person, title: &str) -> (u64, i64, i64) {
    let v = json(w, p, &["card", "new", "--title", title, "--json"]);
    let n = v["cards"][0]["number"].as_u64().unwrap();
    let node: i64 = ok(w, p, &["card", "open", &n.to_string()])
        .lines()
        .next()
        .unwrap()
        .trim()
        .parse()
        .unwrap();
    ok(w, p, &["session", "send", &node.to_string(), "--", "안녕"]);
    let log = json(w, p, &["log", "--node", &node.to_string(), "--json"]);
    let ledger = log
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["id"].as_i64().unwrap())
        .max()
        .unwrap();
    (n, node, ledger)
}

fn kept_branches(p: &Person) -> String {
    git(&place(p), &["branch", "--list", "dendra/kept/*"])
}

#[test]
fn 끝내기가_부딪혀도_내_커밋을_남의_고침이라_하지_않는다() {
    let w = world("끝내기 부딪힘");
    let path = "acme/finish";
    let a_repo = w.a.repo.to_str().unwrap().to_string();
    let b_repo = w.b.repo.to_str().unwrap().to_string();
    let _da = start(&w, &w.a);
    ok(&w, &w.a, &["connect", &a_repo]);
    ok(
        &w,
        &w.a,
        &["hosting", "create", "--host", "github", "--repo", path],
    );
    ok(&w, &w.a, &["board", "sync", "on"]);
    let gh = bare(&w, "gh", path);
    let _db = start(&w, &w.b);
    ok(
        &w,
        &w.b,
        &[
            "hosting", "clone", "--host", "github", "--repo", path, "--to", &b_repo,
        ],
    );
    let (one, node1, ledger1) = answered_card(&w, &w.a, "그냥 끝낼 일");
    let (two, node2, ledger2) = answered_card(&w, &w.a, "부딪힐 일");
    ok(&w, &w.a, &["board", "sync", "now"]);
    ok(&w, &w.b, &["board", "sync", "now"]);

    new_card(&w, &w.b, "나의 새 카드", &[]);
    let v = web_finish(&w, &w.a, one, node1, ledger1);
    let shown = v.to_string();
    assert!(!shown.contains("Dendra가 하지 않은"), "{shown}");
    assert_eq!(kept_branches(&w.a), "", "{shown}");
    let file = board_files(&gh)
        .into_iter()
        .find(|f| f.starts_with(&format!("board/cards/{one:03}-")))
        .unwrap();
    assert!(
        board_file(&gh, &file).unwrap().contains("- 상태: 완료"),
        "{shown}"
    );

    ok(&w, &w.b, &["board", "sync", "now"]);
    ok(
        &w,
        &w.b,
        &[
            "card",
            "move",
            &two.to_string(),
            "막힘",
            "--waiting",
            "손님 답",
        ],
    );
    let v = web_finish(&w, &w.a, two, node2, ledger2);
    let shown = v.to_string();
    assert!(shown.contains("넣지 않았습니다"), "{shown}");
    assert!(!shown.contains("Dendra가 하지 않은"), "{shown}");
    assert_eq!(kept_branches(&w.a), "", "{shown}");
    let action = v["change"]["action"].as_str().unwrap();
    assert!(!action.contains("끝냄"), "{action}");
    ok(&w, &w.a, &["board", "sync", "now"]);
    let s = status(&w, &w.a).to_string();
    assert!(!s.contains("Dendra가 하지 않은"), "{s}");

    let readme = place(&w.a).join("README.md");
    std::fs::write(&readme, "손으로 고침").unwrap();
    new_card(&w, &w.b, "또 다른 카드", &[]);
    ok(&w, &w.b, &["board", "sync", "now"]);
    ok(&w, &w.a, &["board", "sync", "now"]);
    let s = status(&w, &w.a).to_string();
    assert!(
        kept_branches(&w.a).contains("dendra/kept/board-"),
        "{s}\n{:?}",
        std::fs::read_to_string(&readme)
    );
    assert!(s.contains("Dendra가 하지 않은"), "{s}");

    ok(&w, &w.a, &["board", "sync", "off"]);
    std::fs::write(&readme, "끈 사이에 손으로 고침").unwrap();
    ok(&w, &w.a, &["board", "sync", "on"]);
    let kept = git(
        &place(&w.a),
        &[
            "log",
            "--branches=dendra/kept/*",
            "-p",
            "--text",
            "--format=%h",
        ],
    );
    assert!(kept.contains("끈 사이에 손으로 고침"), "{kept}");
}

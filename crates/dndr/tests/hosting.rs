#[path = "../../dendra-core/src/scratch.rs"]
mod scratch;

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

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
    appdata: PathBuf,
    local: PathBuf,
    repo: PathBuf,
    gh: PathBuf,
    glab: PathBuf,
}

struct World {
    root: PathBuf,
    bin: PathBuf,
    server: PathBuf,
    log: PathBuf,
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

fn fake_hosting() -> PathBuf {
    let bin = PathBuf::from(env!("CARGO_BIN_EXE_dndr"));
    let exe = bin
        .parent()
        .unwrap()
        .join("examples")
        .join(format!("fake_hosting{}", std::env::consts::EXE_SUFFIX));
    if !exe.is_file() {
        let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let st = Command::new(cargo)
            .args(["build", "-p", "dndr", "--example", "fake_hosting"])
            .status()
            .expect("cargo build --example fake_hosting");
        assert!(st.success());
    }
    assert!(exe.is_file(), "가짜 gh가 없습니다: {}", exe.display());
    exe
}

fn git_out(dir: &Path, args: &[&str]) -> Output {
    Command::new("git")
        .args([
            "-c",
            "user.name=시험 관리자",
            "-c",
            "user.email=admin@example.invalid",
        ])
        .args(args)
        .current_dir(dir)
        .env("FAKE_ADMIN", "1")
        .output()
        .unwrap()
}

fn git(dir: &Path, args: &[&str]) -> String {
    let o = git_out(dir, args);
    assert!(o.status.success(), "git {args:?}: {}", text(&o));
    String::from_utf8_lossy(&o.stdout).trim().to_string()
}

fn git_as(dir: &Path, args: &[&str]) {
    let o = Command::new("git")
        .args(args)
        .current_dir(dir)
        .env_remove("FAKE_ADMIN")
        .output()
        .unwrap();
    assert!(o.status.success(), "git {args:?}: {}", text(&o));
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

const DECOY: &str = "oauth_token: DECOY-토큰-c035-9a1f";

fn person(root: &Path, who: &str, user: &str, x: &str) -> Person {
    let base = root.join(who);
    let cfg = base.join(dendra_core::paths::native(r"dendra hosting test"));
    let p = Person {
        data: base.join(dendra_core::paths::native(r"데이터 폴더\Dendra 자료")),
        repo: base.join(dendra_core::paths::native(r"회사 자료\지식 저장소")),
        home: base.join(dendra_core::paths::native(r"홈 폴더\사용자")),
        appdata: base.join(dendra_core::paths::native(r"앱 자료\Roaming")),
        local: base.join(dendra_core::paths::native(r"앱 자료\Local")),
        gh: cfg.join(format!("gh-{x}")),
        glab: cfg.join(format!("glab-{x}")),
    };
    for f in decoys_of(&p) {
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(&f, DECOY).unwrap();
    }
    for d in [&p.gh, &p.glab] {
        std::fs::write(d.join("fake-user"), user).unwrap();
    }
    p
}

fn decoys_of(p: &Person) -> Vec<PathBuf> {
    let (home, appdata, local) = (&p.home, &p.appdata, &p.local);
    vec![
        p.gh.join("hosts.yml"),
        p.gh.join("config.yml"),
        p.glab.join("config.yml"),
        appdata.join("GitHub CLI").join("hosts.yml"),
        appdata.join("GitHub CLI").join("config.yml"),
        home.join(".config").join("gh").join("hosts.yml"),
        home.join(".config").join("glab-cli").join("config.yml"),
        appdata.join("glab-cli").join("config.yml"),
        local.join("glab-cli").join("config.yml"),
        home.join(".git-credentials"),
    ]
}

fn world(tag: &str) -> World {
    let n = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let tmp = TempRoot(PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!(
        "dendra 시험 호스팅 {tag} {}-{n}",
        std::process::id()
    )));
    let root = tmp.0.clone();
    let bin = root.join(dendra_core::paths::native(r"가짜 도구\bin"));
    std::fs::create_dir_all(&bin).unwrap();
    let fake = fake_hosting();
    for name in ["gh", "glab"] {
        std::fs::copy(
            &fake,
            bin.join(format!("{name}{}", std::env::consts::EXE_SUFFIX)),
        )
        .unwrap();
    }
    let server = root.join(dendra_core::paths::native(r"가짜 호스팅\서버"));
    std::fs::create_dir_all(&server).unwrap();
    let a = person(&root, "가 직원", "kim", "a");
    let b = person(&root, "나 직원", "lee", "b");
    copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("template")
            .join("ko"),
        &a.repo,
    );
    git(&a.repo, &["init", "-q", "-b", "main"]);
    git(&a.repo, &["config", "user.name", "가 직원"]);
    git(&a.repo, &["config", "user.email", "ga@example.invalid"]);
    git(&a.repo, &["add", "-A"]);
    git(&a.repo, &["commit", "-q", "-m", "뼈대"]);
    World {
        log: root.join("가짜 도구 기록.jsonl"),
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
        .env("APPDATA", &p.appdata)
        .env("LOCALAPPDATA", &p.local)
        .env("DENDRA_USER_HOME", &p.home)
        .env("GH_CONFIG_DIR", &p.gh)
        .env("GLAB_CONFIG_DIR", &p.glab)
        .env("DENDRA_BROWSER", "none")
        .env("FAKE_HOSTING_ROOT", &w.server)
        .env("FAKE_HOSTING_LOG", &w.log);
    for k in [
        "XDG_CONFIG_HOME",
        "GH_TOKEN",
        "GITHUB_TOKEN",
        "GITLAB_TOKEN",
        "GH_HOST",
        "GITLAB_HOST",
        "FAKE_ADMIN",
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

fn text(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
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

fn mine(w: &World, tool: &str) -> PathBuf {
    w.server.join(tool)
}

fn bare(w: &World, tool: &str, path: &str) -> PathBuf {
    let mut p = mine(w, tool);
    for s in path.split('/') {
        p = p.join(s);
    }
    p.with_extension("git")
}

fn requests(w: &World, tool: &str) -> Vec<Value> {
    std::fs::read_to_string(mine(w, tool).join("requests.json"))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn api_calls(w: &World, tool: &str) -> Vec<Value> {
    std::fs::read_to_string(mine(w, tool).join("api.jsonl"))
        .unwrap_or_default()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn protect_bare(bare: &Path) {
    std::fs::write(
        bare.join("hooks").join("pre-receive"),
        "#!/bin/sh\nif [ \"$FAKE_ADMIN\" = \"1\" ]; then exit 0; fi\nwhile read old new ref; do\n  \
         if [ \"$ref\" = \"refs/heads/main\" ]; then echo 'fake: main is protected' >&2; exit 1; fi\ndone\nexit 0\n",
    )
    .unwrap();
}

fn approve(w: &World, tool: &str, path: &str, n: usize) {
    let mut reqs = requests(w, tool);
    let r = &mut reqs[n - 1];
    assert_eq!(r["state"], "open", "{r}");
    let head = r["head"].as_str().unwrap().to_string();
    let work = w.root.join(format!("승인 작업 {tool} {n}"));
    let o = Command::new("git")
        .args(["clone", "-q"])
        .arg(bare(w, tool, path))
        .arg(&work)
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", text(&o));
    git(
        &work,
        &[
            "merge",
            "-q",
            "--no-ff",
            "-m",
            "승인해 합침",
            &format!("origin/{head}"),
        ],
    );
    git(&work, &["push", "-q", "origin", "HEAD:main"]);
    r["state"] = "merged".into();
    std::fs::write(
        mine(w, tool).join("requests.json"),
        serde_json::to_string_pretty(&reqs).unwrap(),
    )
    .unwrap();
}

fn read(p: &Path) -> String {
    std::fs::read_to_string(p).unwrap().replace("\r\n", "\n")
}

fn flow(host: &str) {
    let tool = if host == "github" { "gh" } else { "glab" };
    let w = world(tool);
    #[cfg(windows)]
    let watches = {
        let probe = w.a.appdata.join("GitHub CLI").join("시험 장치.yml");
        std::fs::write(&probe, "x").unwrap();
        let watch = oplock::Watch::new(&probe);
        assert!(!watch.opened(), "아무도 열지 않았는데 깨졌다");
        let _ = std::fs::read(&probe).unwrap();
        assert!(watch.opened(), "연 것을 잡지 못했다(장치가 쓸모없다)");
        [&w.a, &w.b]
            .iter()
            .flat_map(|p| decoys_of(p))
            .map(|f| oplock::Watch::new(&f))
            .collect::<Vec<_>>()
    };
    let path = "acme/knowledge";
    let a_repo = w.a.repo.to_str().unwrap().to_string();

    let da = start(&w, &w.a);
    ok(&w, &w.a, &["connect", &a_repo]);
    let v = json(&w, &w.a, &["hosting", "--json"]);
    assert_eq!(v["repos"][0]["name"], "회사");
    assert!(
        v["repos"][0]["lines"][0]
            .as_str()
            .unwrap()
            .contains("아직 호스팅"),
        "{v}"
    );

    let cfg_a = if tool == "gh" { &w.a.gh } else { &w.a.glab };
    let out_marker = cfg_a.join("fake-user");
    std::fs::remove_file(&out_marker).unwrap();
    if tool == "gh" {
        let t = fails(
            &w,
            &w.a,
            &["hosting", "create", "--host", host, "--repo", path],
        );
        assert!(t.contains("gh auth login --web"), "{t}");
        assert!(!bare(&w, tool, path).exists());
        std::fs::write(&out_marker, "kim").unwrap();
        let t = ok(
            &w,
            &w.a,
            &["hosting", "create", "--host", host, "--repo", path],
        );
        assert!(t.contains("비공개 저장소"), "{t}");
    } else {
        let t = fails(
            &w,
            &w.a,
            &["hosting", "create", "--host", host, "--repo", path],
        );
        assert!(t.contains("glab auth login --web"), "{t}");
        assert!(!bare(&w, tool, path).exists());
        assert!(git(&w.a.repo, &["remote"]).is_empty());
        std::fs::write(&out_marker, "kim").unwrap();
        let t = ok(
            &w,
            &w.a,
            &["hosting", "create", "--host", host, "--repo", path],
        );
        assert!(t.contains("비공개 저장소"), "{t}");
    }
    let b_main = bare(&w, tool, path);
    assert_eq!(
        git(&b_main, &["rev-parse", "main"]),
        git(&w.a.repo, &["rev-parse", "HEAD"])
    );
    let log = std::fs::read_to_string(&w.log).unwrap();
    let calls: Vec<Value> = log
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let create = calls
        .iter()
        .find(|c| c["args"][0] == "repo" && c["args"][1] == "create")
        .unwrap();
    assert!(
        create["args"]
            .as_array()
            .unwrap()
            .contains(&"--private".into())
    );
    if tool == "glab" {
        assert!(
            create["args"]
                .as_array()
                .unwrap()
                .contains(&"--skipGitInit".into())
        );
    }

    let v = json(&w, &w.a, &["hosting", "--json"]);
    assert!(v["repos"][0]["guard"].is_null(), "{v}");
    assert!(
        v["repos"][0]["lines"]
            .to_string()
            .contains("서버 쪽 막기 없음"),
        "{v}"
    );

    let t = ok(
        &w,
        &w.a,
        &["hosting", "protect", "--owner", "@kim", "--owner", "lee"],
    );
    assert!(t.contains("/roles/ @kim @lee"), "{t}");
    assert!(api_calls(&w, tool).is_empty());
    if tool == "gh" {
        let fail = w.server.join("api-fail-gh");
        std::fs::write(&fail, "").unwrap();
        let t = ok(
            &w,
            &w.a,
            &[
                "hosting", "protect", "--owner", "@kim", "--owner", "lee", "--yes",
            ],
        );
        assert!(
            t.contains("요금제 때문에 승인 강제를 걸 수 없습니다")
                && t.contains("공개로 바꾸지 마십시오"),
            "{t}"
        );
        assert!(!t.contains("보호를 걸었습니다"), "{t}");
        assert_eq!(
            git(&w.a.repo, &["config", "--local", "dendra.hostingGuard"]),
            "none"
        );
        let v = json(&w, &w.a, &["hosting", "--json"]);
        assert_eq!(v["repos"][0]["guard"], false, "{v}");
        assert!(
            v["repos"][0]["lines"]
                .to_string()
                .contains("서버 쪽 막기 없음"),
            "{v}"
        );
        let reqs = requests(&w, tool);
        assert_eq!(reqs.len(), 1, "{reqs:?}");
        assert!(
            reqs[0]["body"]
                .as_str()
                .unwrap()
                .contains("서버 쪽 막기가 없습니다")
        );
        assert!(!git(&bare(&w, tool, path), &["show", "main:CODEOWNERS"]).contains("@kim"));
        std::fs::remove_file(&fail).unwrap();
    }
    if tool == "glab" {
        let fail = w.server.join("api-fail-method-glab-POST");
        std::fs::write(&fail, "").unwrap();
        let t = fails(
            &w,
            &w.a,
            &["hosting", "protect", "--owner", "@kim", "--yes"],
        );
        assert!(t.contains("보호가 풀려 있습니다"), "{t}");
        assert_eq!(
            git(&w.a.repo, &["config", "--local", "dendra.hostingGuard"]),
            "lost"
        );
        let v = json(&w, &w.a, &["hosting", "--json"]);
        assert_eq!(v["repos"][0]["guard"], false, "{v}");
        assert!(
            v["repos"][0]["lines"]
                .to_string()
                .contains("서버 쪽 막기 없음: GitLab 저장소의 'main' 보호를 다시 걸다가 실패해"),
            "{v}"
        );
        std::fs::remove_file(&fail).unwrap();
        std::fs::remove_file(mine(&w, tool).join("api.jsonl")).unwrap();
    }
    let t = ok(
        &w,
        &w.a,
        &[
            "hosting", "protect", "--owner", "@kim", "--owner", "lee", "--yes",
        ],
    );
    assert!(t.contains("보호를 걸었습니다"), "{t}");
    assert_eq!(
        git(&w.a.repo, &["config", "--local", "dendra.hostingGuard"]),
        "on"
    );
    let api = api_calls(&w, tool);
    if tool == "gh" {
        assert_eq!(api.len(), 1, "{api:?}");
        assert_eq!(
            api[0]["args"][3],
            format!("repos/{path}/branches/main/protection")
        );
        let body: Value = serde_json::from_str(api[0]["body"].as_str().unwrap()).unwrap();
        assert_eq!(
            body["required_pull_request_reviews"]["require_code_owner_reviews"],
            true
        );
        assert_eq!(body["enforce_admins"], true);
    } else {
        assert_eq!(api.len(), 3, "{api:?}");
        assert_eq!(api[1]["args"][2], "POST");
        assert!(
            api[1]["args"]
                .as_array()
                .unwrap()
                .contains(&"push_access_level=0".into())
        );
    }
    let reqs = requests(&w, tool);
    assert_eq!(reqs.len(), 1, "{reqs:?}");
    assert!(
        reqs[0]["head"]
            .as_str()
            .unwrap()
            .starts_with("dendra/share/")
    );
    assert!(reqs[0]["body"].as_str().unwrap().contains("CODEOWNERS"));
    assert!(!git(&b_main, &["show", "main:CODEOWNERS"]).contains("@kim"));
    protect_bare(&b_main);
    approve(&w, tool, path, 1);
    let t = ok(&w, &w.a, &["hosting", "sync"]);
    assert!(
        t.contains("받아 왔습니다") || t.contains("합쳐졌습니다"),
        "{t}"
    );
    assert_eq!(
        git(&b_main, &["rev-parse", "main"]),
        git(&w.a.repo, &["rev-parse", "HEAD"])
    );

    let db = start(&w, &w.b);
    let b_repo = w.b.repo.to_str().unwrap().to_string();
    let t = ok(
        &w,
        &w.b,
        &[
            "hosting", "clone", "--host", host, "--repo", path, "--to", &b_repo,
        ],
    );
    assert!(t.contains("지식 저장소로 연결"), "{t}");
    assert!(read(&w.b.repo.join("CODEOWNERS")).contains("/roles/ @kim @lee"));
    git(&w.b.repo, &["config", "user.name", "나 직원"]);
    git(&w.b.repo, &["config", "user.email", "na@example.invalid"]);
    let hr = bare(&w, tool, "acme/hr");
    std::fs::create_dir_all(&hr).unwrap();
    git(&hr, &["init", "-q", "--bare"]);
    std::fs::create_dir_all(
        mine(&w, tool)
            .join("deny")
            .join("lee")
            .join("acme")
            .join("hr"),
    )
    .unwrap();
    let t = fails(
        &w,
        &w.b,
        &[
            "hosting", "clone", "--host", host, "--repo", "acme/hr", "--extra", "인사",
        ],
    );
    assert!(t.contains("권한"), "{t}");
    let hr_dest = w.b.data.join("repos").join("인사");
    assert!(
        !hr_dest.exists() || std::fs::read_dir(&hr_dest).unwrap().next().is_none(),
        "권한 없는 저장소가 남았다"
    );
    let open = bare(&w, tool, "acme/open");
    std::fs::create_dir_all(&open).unwrap();
    git(&open, &["init", "-q", "--bare"]);
    let public = w.server.join(format!("public-{tool}"));
    std::fs::write(&public, "").unwrap();
    let t = fails(
        &w,
        &w.b,
        &[
            "hosting",
            "clone",
            "--host",
            host,
            "--repo",
            "acme/open",
            "--extra",
            "공개",
        ],
    );
    assert!(t.contains("비공개가 아닙니다"), "{t}");
    assert!(
        !w.b.data.join("repos").join("공개").exists(),
        "공개 저장소를 받았다"
    );
    std::fs::remove_file(&public).unwrap();
    let mgmt_work = w.root.join("경영 원본");
    std::fs::create_dir_all(&mgmt_work).unwrap();
    git(&mgmt_work, &["init", "-q", "-b", "main"]);
    std::fs::write(mgmt_work.join("재무.md"), "# 재무\n").unwrap();
    git(&mgmt_work, &["add", "-A"]);
    git(&mgmt_work, &["commit", "-q", "-m", "경영"]);
    let mgmt = bare(&w, tool, "acme/mgmt");
    std::fs::create_dir_all(mgmt.parent().unwrap()).unwrap();
    git(
        &w.root,
        &[
            "clone",
            "-q",
            "--bare",
            mgmt_work.to_str().unwrap(),
            mgmt.to_str().unwrap(),
        ],
    );
    ok(
        &w,
        &w.b,
        &[
            "hosting",
            "clone",
            "--host",
            host,
            "--repo",
            "acme/mgmt",
            "--extra",
            "경영",
        ],
    );
    let v = json(&w, &w.b, &["hosting", "--check", "--json"]);
    let names: Vec<&str> = v["repos"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["회사", "경영"], "{v}");
    assert_eq!(v["repos"][0]["login"], true, "{v}");
    std::fs::create_dir_all(mine(&w, tool).join("no-admin")).unwrap();
    std::fs::write(mine(&w, tool).join("no-admin").join("lee"), "").unwrap();
    let t = fails(
        &w,
        &w.b,
        &["hosting", "protect", "--owner", "@lee", "--yes"],
    );
    assert!(
        t.contains("보호를 걸지 못했습니다") && t.contains("Resource not accessible"),
        "{t}"
    );
    assert!(
        git_out(&w.b.repo, &["config", "--local", "dendra.hostingGuard"])
            .stdout
            .is_empty()
    );
    assert!(read(&w.b.repo.join("CODEOWNERS")).contains("/roles/ @kim @lee"));

    let role = "roles/secretary/role.md";
    let before_main = git(&b_main, &["rev-parse", "main"]);
    let mut t = read(&w.b.repo.join(role));
    t.push_str("- 나 직원이 더한 줄\n");
    std::fs::write(w.b.repo.join(role), &t).unwrap();
    let memo = "board/나 직원 메모.md";
    std::fs::write(w.b.repo.join(memo), "# 나 직원 메모\n").unwrap();
    git_as(&w.b.repo, &["add", "-A"]);
    git_as(&w.b.repo, &["commit", "-q", "-m", "비서 역할 고침"]);
    let v = json(&w, &w.b, &["hosting", "--json"]);
    assert_eq!(v["repos"][0]["guarded"][0], role, "{v}");
    for (marker, said) in [
        (format!("public-{tool}"), "비공개가 아닙니다"),
        (format!("view-fail-{tool}"), "비공개인지 확인하지 못해"),
    ] {
        let m = w.server.join(marker);
        std::fs::write(&m, "").unwrap();
        let t = fails(&w, &w.b, &["hosting", "share"]);
        assert!(t.contains(said), "{t}");
        std::fs::remove_file(&m).unwrap();
        assert_eq!(requests(&w, tool).len(), 1);
        assert!(
            git(&b_main, &["branch", "--list", "dendra/share/*"])
                .lines()
                .count()
                <= 1
        );
    }
    let t = ok(&w, &w.b, &["hosting", "share"]);
    assert!(t.contains("승인권자가 보고 합쳐야"), "{t}");
    let reqs = requests(&w, tool);
    assert_eq!(reqs.len(), 2);
    assert!(
        reqs[1]["title"].as_str().unwrap().contains("역할 1"),
        "{}",
        reqs[1]
    );
    assert!(reqs[1]["body"].as_str().unwrap().contains(role));
    assert!(reqs[1]["body"].as_str().unwrap().contains("나 직원"));
    assert_eq!(reqs[1]["by"], "lee");
    assert_eq!(reqs[0]["by"], "kim");
    assert_eq!(git(&b_main, &["rev-parse", "main"]), before_main);
    let o = Command::new("git")
        .args(["push", "-q", "origin", "HEAD:main"])
        .current_dir(&w.b.repo)
        .env_remove("FAKE_ADMIN")
        .output()
        .unwrap();
    assert!(!o.status.success(), "보호된 main에 올라갔다");
    let t = ok(&w, &w.a, &["hosting", "sync"]);
    assert!(t.contains("같습니다"), "{t}");
    assert!(!read(&w.a.repo.join(role)).contains("나 직원"));

    let mut t = read(&w.a.repo.join(role));
    t.push_str("- 가 직원이 더한 줄\n");
    std::fs::write(w.a.repo.join(role), &t).unwrap();
    git_as(&w.a.repo, &["commit", "-q", "-am", "비서 역할 다르게 고침"]);
    let a_head = git(&w.a.repo, &["rev-parse", "HEAD"]);
    approve(&w, tool, path, 2);
    let o = dndr(&w, &w.a, &["hosting", "sync", "--json"]);
    assert!(o.status.success(), "{}", text(&o));
    let v: Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["conflict"]["files"][0], role, "{v}");
    assert!(
        v["conflict"]["message"]
            .as_str()
            .unwrap()
            .starts_with("같은 파일을 다른 사람도 고쳤습니다"),
        "{v}"
    );
    assert!(
        v["done"][0]
            .as_str()
            .unwrap()
            .contains("같은 파일을 다른 사람도 고쳤습니다"),
        "{v}"
    );
    assert_eq!(git(&w.a.repo, &["rev-parse", "HEAD"]), a_head);
    assert!(read(&w.a.repo.join(role)).contains("가 직원이 더한 줄"));
    assert!(git(&w.a.repo, &["status", "--porcelain"]).is_empty());
    assert!(!w.a.repo.join(".git").join("rebase-merge").exists());
    std::fs::write(w.a.repo.join(memo), "가 직원이 따로 쓰던 글\n").unwrap();
    let t = fails(&w, &w.a, &["hosting", "sync", "--keep-theirs"]);
    assert!(t.contains("덮어써집니다") && t.contains(memo), "{t}");
    assert_eq!(git(&w.a.repo, &["rev-parse", "HEAD"]), a_head);
    assert_eq!(read(&w.a.repo.join(memo)), "가 직원이 따로 쓰던 글\n");
    std::fs::remove_file(w.a.repo.join(memo)).unwrap();
    let mine = w.a.repo.join(memo).join("초안.txt");
    std::fs::create_dir_all(mine.parent().unwrap()).unwrap();
    std::fs::write(&mine, "가 직원의 초안\n").unwrap();
    let t = fails(&w, &w.a, &["hosting", "sync", "--keep-theirs"]);
    assert!(t.contains("초안.txt"), "{t}");
    assert_eq!(read(&mine), "가 직원의 초안\n");
    std::fs::remove_dir_all(w.a.repo.join(memo)).unwrap();
    let t = ok(&w, &w.a, &["hosting", "sync", "--keep-theirs"]);
    assert!(t.contains("보관"), "{t}");
    let now = read(&w.a.repo.join(role));
    assert!(
        now.contains("나 직원이 더한 줄") && !now.contains("가 직원이 더한 줄"),
        "{now}"
    );
    let kept = git(
        &w.a.repo,
        &[
            "branch",
            "--list",
            "dendra/kept/*",
            "--format=%(refname:short)",
        ],
    );
    assert_eq!(
        git(&w.a.repo, &["rev-parse", kept.lines().next().unwrap()]),
        a_head
    );

    if tool == "gh" {
        let v = json(&w, &w.b, &["hosting", "me", "--json"]);
        assert_eq!(v["me"]["role"], "staff", "{v}");
        assert_eq!(v["me"]["source"], "clone", "{v}");
        let v = json(&w, &w.a, &["hosting", "me", "--json"]);
        assert_eq!(v["me"]["role"], "approver", "{v}");
        for args in [
            &["hr", "approve", "1", "--by", "나 직원"][..],
            &["curator", "approve", "1", "--by", "나 직원"][..],
        ] {
            let t = fails(&w, &w.b, args);
            assert!(
                t.contains("\"직원\"으로 정해져 있어 승인할 수 없습니다"),
                "{args:?}: {t}"
            );
        }
        let t = ok(&w, &w.b, &["hosting", "sync"]);
        assert!(
            t.contains("합쳐졌습니다") || t.contains("받아 왔습니다") || t.contains("같습니다"),
            "{t}"
        );
        let mcp_key = |w: &World, p: &Person| {
            std::fs::write(
                p.home.join(".claude.json"),
                r#"{"mcpServers": {"메모": {"command": "memo.exe"}}}"#,
            )
            .unwrap();
            let v = json(w, p, &["personal", "--json"]);
            v["rows"]
                .as_array()
                .unwrap()
                .iter()
                .find(|r| r["where"] == "global" && r["id"] == "claude:mcp:메모")
                .unwrap()["key"]
                .as_str()
                .unwrap()
                .to_string()
        };
        let status = |w: &World, p: &Person| {
            let v = json(w, p, &["personal", "--json"]);
            v["rows"]
                .as_array()
                .unwrap()
                .iter()
                .find(|r| r["where"] == "dendra" && r["id"] == "claude:mcp:메모")
                .unwrap()["status"]
                .as_str()
                .unwrap()
                .to_string()
        };
        let key = mcp_key(&w, &w.a);
        ok(&w, &w.a, &["personal", "copy", &key]);
        ok(&w, &w.a, &["personal", "approve", "1", "--by", "가 직원"]);
        assert_eq!(status(&w, &w.a), "active");
        let key = mcp_key(&w, &w.b);
        ok(&w, &w.b, &["personal", "copy", &key]);
        let t = ok(&w, &w.b, &["personal", "approve", "1", "--by", "나 직원"]);
        assert!(t.contains("호스팅 승인 요청 1번"), "{t}");
        assert_eq!(status(&w, &w.b), "pending");
        let rec = git(
            &w.b.repo,
            &["ls-files", "company/session/personal-approvals"],
        );
        assert!(rec.contains("mcp-"), "{rec}");
        let t = ok(&w, &w.b, &["hosting", "share"]);
        assert!(t.contains("승인권자가 보고 합쳐야"), "{t}");
        ok(&w, &w.b, &["hosting", "sync"]);
        assert_eq!(status(&w, &w.b), "pending");
        let n = requests(&w, tool).len();
        approve(&w, tool, path, n);
        let t = ok(&w, &w.b, &["hosting", "sync"]);
        assert!(t.contains("개인 설정 1개를 켰습니다"), "{t}");
        assert_eq!(status(&w, &w.b), "active");
        let t = ok(&w, &w.b, &["hosting", "me", "--role", "승인권자"]);
        assert!(t.contains("\"승인권자\"입니다"), "{t}");
        let t = fails(&w, &w.b, &["hr", "approve", "1", "--by", "나 직원"]);
        assert!(!t.contains("\"직원\"으로 정해져"), "{t}");
    }

    drop(db);
    drop(da);
    let log = std::fs::read_to_string(&w.log)
        .unwrap()
        .to_ascii_lowercase();
    assert!(!log.contains("token"), "토큰 명령을 불렀다");
    #[cfg(windows)]
    for (i, watch) in watches.iter().enumerate() {
        assert!(!watch.opened(), "로그인 정보 미끼 {i}를 누가 열었다");
    }
    #[cfg(not(windows))]
    for p in [&w.a, &w.b] {
        let mut all = String::new();
        for f in walk(&p.data) {
            all.push_str(&String::from_utf8_lossy(
                &std::fs::read(f).unwrap_or_default(),
            ));
        }
        assert!(!all.contains("DECOY"), "미끼 내용이 Dendra 데이터에 있다");
    }
}

#[cfg(not(windows))]
fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if p.is_dir() {
            out.extend(walk(&p));
        } else {
            out.push(p);
        }
    }
    out
}

#[test]
fn 깃허브_두_사람이_승인을_거쳐_같은_저장소를_쓰고_토큰_파일은_열지_않는다() {
    flow("github");
}

#[test]
fn 깃랩_두_사람이_승인을_거쳐_같은_저장소를_쓰고_토큰_파일은_열지_않는다() {
    flow("gitlab");
}

#[test]
fn 영어_저장소에는_승인자_목록과_올리기를_영어로_쓰고_화면은_화면_말이다() {
    let w = world("영어");
    std::fs::create_dir_all(w.a.repo.join(".dendra")).unwrap();
    std::fs::write(
        w.a.repo.join(".dendra").join("onboarding.json"),
        r#"{"lang":"en"}"#,
    )
    .unwrap();
    git_as(&w.a.repo, &["add", "-A"]);
    git_as(&w.a.repo, &["commit", "-q", "-m", "lang en"]);
    let _d = start(&w, &w.a);
    ok(&w, &w.a, &["connect", w.a.repo.to_str().unwrap()]);
    let path = "acme/english";
    let t = ok(
        &w,
        &w.a,
        &["hosting", "create", "--host", "github", "--repo", path],
    );
    assert!(t.contains("비공개 저장소"), "{t}");
    let t = ok(
        &w,
        &w.a,
        &["hosting", "protect", "--owner", "@kim", "--yes"],
    );
    assert!(t.contains("보호를 걸었습니다"), "{t}");
    let owners = read(&w.a.repo.join("CODEOWNERS"));
    assert!(owners.starts_with("# Approvers by path"), "{owners}");
    assert!(owners.contains("/roles/ @kim\n"), "{owners}");
    let hangul = |s: &str| s.chars().any(|c| ('가'..='힣').contains(&c));
    assert!(!hangul(&owners), "{owners}");
    let subject = git(&w.a.repo, &["log", "-1", "--format=%s"]);
    assert_eq!(subject, "Approver list (CODEOWNERS): @kim");
    let reqs = requests(&w, "gh");
    assert_eq!(reqs.len(), 1, "{reqs:?}");
    assert_eq!(reqs[0]["title"], "Dendra: approver list (CODEOWNERS)");
    let body = reqs[0]["body"].as_str().unwrap();
    assert!(
        body.starts_with("Changes shared by Dendra.")
            && body.contains("## Files an approver must check")
            && body.contains("- `CODEOWNERS` (approver list)")
            && body.contains("## Commits"),
        "{body}"
    );
    assert!(!hangul(&body.replace("가 직원", "")), "{body}");
    let v = json(&w, &w.a, &["hosting", "--json"]);
    assert_eq!(v["repos"][0]["name"], "회사", "{v}");
    for name in ["회사", "Company", "company"] {
        ok(&w, &w.a, &["hosting", "sync", "--name", name]);
    }
    for name in ["회사", "Company"] {
        let t = fails(
            &w,
            &w.a,
            &[
                "hosting", "clone", "--host", "github", "--repo", path, "--extra", name,
            ],
        );
        assert!(t.contains("저장소 이름은"), "{t}");
    }
}

#[test]
fn 연결하지_않은_저장소는_안내하고_미리_만든_빈_저장소에는_잇는다() {
    let w = world("안내");
    let _d = start(&w, &w.a);
    ok(&w, &w.a, &["connect", w.a.repo.to_str().unwrap()]);
    for args in [&["hosting", "share"][..], &["hosting", "sync"][..]] {
        let t = fails(&w, &w.a, args);
        assert!(t.contains("아직 호스팅"), "{t}");
    }
    let t = ok(&w, &w.a, &["hosting", "guide"]);
    assert!(t.contains("인사"), "{t}");
    let t = fails(&w, &w.a, &["hosting", "sync", "--name", "인사"]);
    assert!(t.contains("연결된 저장소에"), "{t}");

    let pre = bare(&w, "gh", "acme/dendra-test-hosting");
    std::fs::create_dir_all(&pre).unwrap();
    git(&pre, &["init", "-q", "--bare", "--initial-branch=main"]);
    let t = ok(
        &w,
        &w.a,
        &[
            "hosting",
            "link",
            "--host",
            "github",
            "--repo",
            "acme/dendra-test-hosting",
        ],
    );
    assert!(t.contains("처음 한 번 올렸습니다"), "{t}");
    assert_eq!(
        git(&pre, &["rev-parse", "main"]),
        git(&w.a.repo, &["rev-parse", "HEAD"])
    );
    git(&w.a.repo, &["remote", "remove", "origin"]);
    git(
        &w.a.repo,
        &["commit", "-q", "--allow-empty", "-m", "다른 내용"],
    );
    let t = ok(
        &w,
        &w.a,
        &[
            "hosting",
            "link",
            "--host",
            "github",
            "--repo",
            "acme/dendra-test-hosting",
        ],
    );
    assert!(t.contains("이미 내용이 있어"), "{t}");
    assert_ne!(
        git(&pre, &["rev-parse", "main"]),
        git(&w.a.repo, &["rev-parse", "HEAD"])
    );

    git(
        &w.a.repo,
        &["config", "--local", "--unset", "dendra.hosting"],
    );
    std::fs::write(
        w.a.home.join(".claude.json"),
        r#"{"mcpServers": {"메모": {"command": "memo.exe"}}}"#,
    )
    .unwrap();
    let v = json(&w, &w.a, &["personal", "--json"]);
    let key = v["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["where"] == "global" && r["id"] == "claude:mcp:메모")
        .unwrap()["key"]
        .as_str()
        .unwrap()
        .to_string();
    ok(&w, &w.a, &["personal", "copy", &key]);
    ok(&w, &w.a, &["hosting", "me", "--role", "직원"]);
    let t = fails(&w, &w.a, &["personal", "approve", "1", "--by", "가 직원"]);
    assert!(t.contains("\"직원\"으로 정해져 있어"), "{t}");
    ok(&w, &w.a, &["hosting", "me", "--role", "승인권자"]);
    let t = ok(&w, &w.a, &["personal", "approve", "1", "--by", "가 직원"]);
    assert!(t.contains("수락 1번"), "{t}");
}

#[cfg(windows)]
mod oplock {
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};

    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_IO_PENDING, GENERIC_READ, GetLastError, INVALID_HANDLE_VALUE,
        WAIT_OBJECT_0,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_FLAG_OVERLAPPED, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
        OPEN_EXISTING,
    };
    use windows_sys::Win32::System::IO::{DeviceIoControl, OVERLAPPED};
    use windows_sys::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

    /// `CTL_CODE(FILE_DEVICE_FILE_SYSTEM, 0, METHOD_BUFFERED, FILE_ANY_ACCESS)`.
    const FSCTL_REQUEST_OPLOCK_LEVEL_1: u32 = 0x0009_0000;

    pub struct Watch {
        opened: Arc<AtomicBool>,
        stop: Arc<AtomicBool>,
        thread: Option<std::thread::JoinHandle<()>>,
    }

    impl Watch {
        pub fn new(path: &Path) -> Watch {
            let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
            let (h, ev) = unsafe {
                let h = CreateFileW(
                    wide.as_ptr(),
                    GENERIC_READ,
                    FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                    std::ptr::null(),
                    OPEN_EXISTING,
                    FILE_FLAG_OVERLAPPED,
                    std::ptr::null_mut(),
                );
                assert!(h != INVALID_HANDLE_VALUE, "{}", path.display());
                let ev = CreateEventW(std::ptr::null(), 1, 0, std::ptr::null());
                assert!(!ev.is_null());
                (h as usize, ev as usize)
            };
            let mut ov: Box<OVERLAPPED> = Box::new(unsafe { std::mem::zeroed() });
            ov.hEvent = ev as _;
            let r = unsafe {
                DeviceIoControl(
                    h as _,
                    FSCTL_REQUEST_OPLOCK_LEVEL_1,
                    std::ptr::null(),
                    0,
                    std::ptr::null_mut(),
                    0,
                    std::ptr::null_mut(),
                    &mut *ov,
                )
            };
            let e = unsafe { GetLastError() };
            assert!(
                r == 0 && e == ERROR_IO_PENDING,
                "oplock을 걸지 못했다({r}, {e}): {}",
                path.display()
            );
            let opened = Arc::new(AtomicBool::new(false));
            let stop = Arc::new(AtomicBool::new(false));
            let (o, s) = (Arc::clone(&opened), Arc::clone(&stop));
            let ov = Box::into_raw(ov) as usize;
            let thread = std::thread::spawn(move || {
                loop {
                    let w = unsafe { WaitForSingleObject(ev as _, 50) };
                    if w == WAIT_OBJECT_0 {
                        if !s.load(Ordering::SeqCst) {
                            o.store(true, Ordering::SeqCst);
                        }
                        break;
                    }
                    if s.load(Ordering::SeqCst) {
                        break;
                    }
                }
                unsafe {
                    CloseHandle(h as _);
                    WaitForSingleObject(ev as _, 1000);
                    CloseHandle(ev as _);
                }
                drop(unsafe { Box::from_raw(ov as *mut OVERLAPPED) });
            });
            Watch {
                opened,
                stop,
                thread: Some(thread),
            }
        }

        pub fn opened(&self) -> bool {
            std::thread::sleep(std::time::Duration::from_millis(120));
            self.opened.load(Ordering::SeqCst)
        }
    }

    impl Drop for Watch {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::SeqCst);
            if let Some(t) = self.thread.take() {
                let _ = t.join();
            }
        }
    }
}

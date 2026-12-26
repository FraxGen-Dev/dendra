use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    let tool = std::env::current_exe()
        .ok()
        .and_then(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned()))
        .unwrap_or_default();
    let tool = if tool.contains("glab") { "glab" } else { "gh" };
    let args: Vec<String> = std::env::args().skip(1).collect();
    let root = PathBuf::from(std::env::var_os("FAKE_HOSTING_ROOT").expect("FAKE_HOSTING_ROOT"));
    let mine = root.join(tool);
    std::fs::create_dir_all(&mine).unwrap();
    let wants_stdin = args.iter().any(|a| a == "-")
        || (args.first().map(String::as_str) == Some("api") && args.iter().any(|a| a == "--input"));
    let mut input = String::new();
    if wants_stdin {
        let _ = std::io::stdin().read_to_string(&mut input);
    }
    let cwd = std::env::current_dir().unwrap_or_default();
    if let Some(log) = std::env::var_os("FAKE_HOSTING_LOG") {
        let line = serde_json::json!({"tool": tool, "args": args, "cwd": cwd, "stdin": input});
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(log)
            .unwrap();
        writeln!(f, "{line}").unwrap();
    }
    let a: Vec<&str> = args.iter().map(String::as_str).collect();
    let var = if tool == "gh" {
        "GH_CONFIG_DIR"
    } else {
        "GLAB_CONFIG_DIR"
    };
    let user = std::env::var_os(var)
        .and_then(|d| std::fs::read_to_string(PathBuf::from(d).join("fake-user")).ok())
        .map(|u| u.trim().to_string())
        .filter(|u| !u.is_empty());
    let needs_login = !matches!(a.as_slice(), ["--version"] | ["auth", "status", ..]);
    if needs_login && user.is_none() {
        eprintln!("To get started with {tool}, please run: {tool} auth login");
        std::process::exit(4);
    }
    let user = user.unwrap_or_default();
    let code = match a.as_slice() {
        ["--version"] => {
            println!("{tool} version 0.0.0 (가짜)");
            0
        }
        ["auth", "status", ..] => {
            if user.is_empty() {
                eprintln!("You are not logged into any hosts");
                1
            } else {
                eprintln!("Logged in as {user}");
                0
            }
        }
        ["repo", "create", path, rest @ ..] => {
            if !rest.contains(&"--private") {
                eprintln!("가짜: --private 없이 만들려 했다");
                3
            } else {
                let bare = bare(&mine, path);
                if bare.exists() {
                    eprintln!("Name already exists on this account");
                    1
                } else {
                    let b = rest
                        .iter()
                        .position(|x| *x == "--defaultBranch")
                        .and_then(|i| rest.get(i + 1))
                        .copied()
                        .unwrap_or("main");
                    std::fs::create_dir_all(&bare).unwrap();
                    git(
                        &bare,
                        &["init", "-q", "--bare", &format!("--initial-branch={b}")],
                    );
                    println!("https://fake.example/{path}");
                    0
                }
            }
        }
        ["repo", "view", path, ..] => {
            let bare = bare(&mine, path);
            if root.join(format!("view-fail-{tool}")).exists() {
                eprintln!("HTTP 502: Bad Gateway");
                1
            } else if !bare.exists() || denied(&mine, &user, path) {
                eprintln!("Could not resolve to a Repository");
                1
            } else {
                let private = !root.join(format!("public-{tool}")).exists();
                let url = bare.to_string_lossy().replace('\\', "/");
                if tool == "gh" {
                    let u = url.trim_end_matches(".git");
                    let empty = Command::new("git")
                        .args(["for-each-ref", "--count=1"])
                        .current_dir(&bare)
                        .output()
                        .map(|o| o.stdout.is_empty())
                        .unwrap_or(true);
                    println!(
                        "{}",
                        serde_json::json!({"url": u, "isPrivate": private, "isEmpty": empty})
                    );
                } else {
                    let vis = if private { "private" } else { "public" };
                    println!(
                        "{}",
                        serde_json::json!({"http_url_to_repo": url, "visibility": vis})
                    );
                }
                0
            }
        }
        ["repo", "clone", path, dest, ..] => {
            let bare = bare(&mine, path);
            if !bare.exists() || denied(&mine, &user, path) {
                eprintln!("repository not found");
                1
            } else {
                let st = Command::new("git")
                    .args(["clone", "-q"])
                    .arg(&bare)
                    .arg(dest)
                    .status()
                    .unwrap();
                if st.success() { 0 } else { 1 }
            }
        }
        ["pr", "create", rest @ ..] | ["mr", "create", rest @ ..] => {
            let get = |k: &str| {
                rest.iter()
                    .position(|x| *x == k)
                    .and_then(|i| rest.get(i + 1))
                    .map(|s| s.to_string())
                    .unwrap_or_default()
            };
            let (base, head) = if tool == "gh" {
                (get("--base"), get("--head"))
            } else {
                (get("--target-branch"), get("--source-branch"))
            };
            let mut reqs = load(&mine);
            let n = reqs.len() + 1;
            let url = format!("https://fake.example/{tool}/requests/{n}");
            reqs.push(serde_json::json!({
                "n": n, "repo": origin(&cwd), "base": base, "head": head,
                "title": get("--title"), "body": input, "state": "open", "url": url, "by": user,
            }));
            save(&mine, &reqs);
            println!("{url}");
            0
        }
        ["pr", "view", head, ..] | ["mr", "view", head, ..] => {
            let reqs = load(&mine);
            let o = origin(&cwd);
            match reqs
                .iter()
                .rev()
                .find(|r| r["head"] == *head && r["repo"] == o.as_str())
            {
                Some(r) => {
                    let st = r["state"].as_str().unwrap_or("open");
                    if tool == "gh" {
                        println!(
                            "{}",
                            serde_json::json!({"state": st.to_uppercase(), "url": r["url"]})
                        );
                    } else {
                        let st = if st == "open" { "opened" } else { st };
                        println!("{}", serde_json::json!({"state": st, "web_url": r["url"]}));
                    }
                    0
                }
                None => {
                    eprintln!("no pull requests found for branch");
                    1
                }
            }
        }
        ["pr", "merge", key, ..] | ["mr", "merge", key, ..] => {
            let mut reqs = load(&mine);
            match reqs
                .iter()
                .position(|r| (r["url"] == *key || r["head"] == *key) && r["state"] == "open")
            {
                None => {
                    eprintln!("no open request {key}");
                    1
                }
                Some(i) => {
                    let r = reqs[i].clone();
                    let work = root.join(format!("merge-{}", r["n"]));
                    let _ = std::fs::remove_dir_all(&work);
                    let repo = r["repo"].as_str().unwrap_or_default().to_string();
                    let head = r["head"].as_str().unwrap_or_default().to_string();
                    let base = r["base"].as_str().unwrap_or("main").to_string();
                    let ok = Command::new("git")
                        .args(["clone", "-q", &repo])
                        .arg(&work)
                        .status()
                        .is_ok_and(|s| s.success())
                        && Command::new("git")
                            .args([
                                "-c",
                                "user.name=fake",
                                "-c",
                                "user.email=fake@example.invalid",
                                "merge",
                                "-q",
                                "--no-ff",
                                "-m",
                                "merge",
                                &format!("origin/{head}"),
                            ])
                            .current_dir(&work)
                            .status()
                            .is_ok_and(|s| s.success())
                        && Command::new("git")
                            .args(["push", "-q", "origin", &format!("HEAD:{base}")])
                            .env("FAKE_ADMIN", "1")
                            .current_dir(&work)
                            .status()
                            .is_ok_and(|s| s.success());
                    let _ = std::fs::remove_dir_all(&work);
                    if ok {
                        reqs[i]["state"] = "merged".into();
                        save(&mine, &reqs);
                        0
                    } else {
                        eprintln!("merge failed");
                        1
                    }
                }
            }
        }
        ["pr", "list", ..] | ["mr", "list", ..] => {
            let reqs = load(&mine);
            let open: Vec<_> = reqs
                .iter()
                .filter(|r| r["state"] == "open")
                .map(|r| serde_json::json!({"number": r["n"], "headRefName": r["head"]}))
                .collect();
            println!("{}", serde_json::Value::Array(open));
            0
        }
        ["pr", "close", n, ..] => {
            let mut reqs = load(&mine);
            for r in reqs.iter_mut() {
                if r["n"].as_u64().is_some_and(|v| n.parse() == Ok(v)) {
                    r["state"] = "closed".into();
                }
            }
            save(&mine, &reqs);
            0
        }
        ["api", ..] => {
            if root.join(format!("api-fail-{tool}")).exists() {
                println!(
                    "{{\"message\":\"Upgrade to GitHub Pro or make this repository public to enable this feature.\",\"status\":\"403\"}}"
                );
                eprintln!(
                    "gh: Upgrade to GitHub Pro or make this repository public to enable this feature. (HTTP 403)"
                );
                1
            } else if a
                .iter()
                .position(|x| *x == "--method")
                .and_then(|i| a.get(i + 1))
                .is_some_and(|m| root.join(format!("api-fail-method-{tool}-{m}")).exists())
            {
                eprintln!("{tool}: 500 Internal Server Error");
                1
            } else if mine.join("no-admin").join(&user).exists() {
                println!(
                    "{{\"message\":\"Resource not accessible by personal access token\",\"status\":\"403\"}}"
                );
                eprintln!("{tool}: Resource not accessible by personal access token (HTTP 403)");
                1
            } else {
                use std::io::Write;
                let mut f = std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(mine.join("api.jsonl"))
                    .unwrap();
                writeln!(f, "{}", serde_json::json!({"args": args, "body": input})).unwrap();
                println!("{{}}");
                0
            }
        }
        _ => {
            eprintln!("가짜 {tool}: 모르는 명령 {args:?}");
            2
        }
    };
    std::process::exit(code);
}

fn bare(mine: &Path, path: &str) -> PathBuf {
    let mut p = mine.to_path_buf();
    for s in path.split('/') {
        p = p.join(s);
    }
    p.with_extension("git")
}

fn denied(mine: &Path, user: &str, path: &str) -> bool {
    path.split('/')
        .fold(mine.join("deny").join(user), |p, s| p.join(s))
        .exists()
}

fn origin(cwd: &Path) -> String {
    Command::new("git")
        .args(["remote", "get-url", "origin"])
        .current_dir(cwd)
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().replace('\\', "/"))
        .unwrap_or_default()
}

fn git(dir: &Path, args: &[&str]) {
    let st = Command::new("git")
        .args(args)
        .current_dir(dir)
        .status()
        .unwrap();
    assert!(st.success(), "git {args:?}");
}

fn load(mine: &Path) -> Vec<serde_json::Value> {
    std::fs::read_to_string(mine.join("requests.json"))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn save(mine: &Path, v: &[serde_json::Value]) {
    std::fs::write(
        mine.join("requests.json"),
        serde_json::to_string_pretty(v).unwrap(),
    )
    .unwrap();
}

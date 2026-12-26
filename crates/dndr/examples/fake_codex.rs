use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::{Value, json};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let log = std::env::var_os("FAKE_CODEX_LOG").map(PathBuf::from);
    match args.first().map(String::as_str) {
        Some("debug") => models(log.as_deref()),
        Some("exec") => exec(&args, log.as_deref()),
        _ => std::process::exit(2),
    }
}

fn beside(log: &Path, ext: &str) -> PathBuf {
    let mut s = log.as_os_str().to_owned();
    s.push(ext);
    s.into()
}

fn note(log: Option<&Path>, v: &Value) {
    if let Some(log) = log
        && let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(log)
    {
        let _ = f.write_all(format!("{v}\n").as_bytes());
    }
}

fn config<'a>(args: &'a [String], key: &str) -> Option<&'a str> {
    args.windows(2)
        .filter(|w| w[0] == "-c")
        .find_map(|w| w[1].strip_prefix(key)?.strip_prefix('='))
}

fn models(log: Option<&Path>) {
    let dead = log.is_some_and(|l| beside(l, ".models").is_file());
    if dead {
        eprintln!("가짜 목록 실패");
        std::process::exit(1);
    }
    println!(
        "{}",
        json!({"models": [{"slug": "fake", "apply_patch_tool_type": "freeform", "multi_agent_version": "v2"}]})
    );
}

fn out(v: &Value) {
    println!("{v}");
    let _ = std::io::stdout().flush();
}

fn exec(args: &[String], log: Option<&Path>) {
    let mut message = String::new();
    let _ = std::io::stdin().read_to_string(&mut message);
    let has = |k: &str| std::env::var_os(k).is_some();
    note(
        log,
        &json!({"args": args, "message": message, "cwd": std::env::current_dir().unwrap_or_default(),
            "temp": std::env::var_os("TEMP").map(|t| t.to_string_lossy().into_owned()),
            "catalog": config(args, "model_catalog_json").and_then(|p| serde_json::from_str::<PathBuf>(p).ok())
                .and_then(|p| std::fs::read_to_string(p).ok()),
            "codex_api_key": has("CODEX_API_KEY"), "openai_api_key": has("OPENAI_API_KEY"),
            "git_dir": has("GIT_DIR")}),
    );
    let verb = args.get(1).map(String::as_str).unwrap_or_default();
    let old = args.len().checked_sub(2).map(|i| args[i].clone());
    let id = if verb == "resume" {
        old.clone().unwrap_or_default()
    } else {
        dendra_core::adapter::new_session_id()
    };
    let sum = |id: &str| log.map(|l| beside(l, &format!(".{id}")));
    let before = match verb {
        "resume" | "fork" => old
            .as_deref()
            .and_then(sum)
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|t| t.trim().parse::<i64>().ok())
            .unwrap_or(0),
        _ => 0,
    };
    let n = before + 1;
    if let Some(p) = sum(&id) {
        let _ = std::fs::write(p, n.to_string());
    }
    out(&json!({"type": "thread.started", "thread_id": id}));
    out(&json!({"type": "turn.started"}));
    let mut text = String::from("가짜 응답");
    let mut k = 0;
    let mut item = |mut v: Value| {
        v["id"] = json!(format!("item_{k}"));
        k += 1;
        out(&json!({"type": "item.completed", "item": v}));
    };
    for l in message.lines().map(str::trim) {
        if let Some(rest) = l.strip_prefix("FAKE_MCP ") {
            let call: Value = serde_json::from_str(rest).unwrap_or_default();
            let r = mcp(args, &call);
            let ok = matches!(&r, Ok((false, _)));
            item(
                json!({"type": "mcp_tool_call", "server": "dendra", "tool": call["name"],
                "arguments": call["arguments"], "status": if ok { "completed" } else { "failed" }}),
            );
            text.push_str(&match r {
                Ok((bad, said)) => format!("\nFAKE_MCP 오류 {bad}\n{said}"),
                Err(e) => format!("\nFAKE_MCP 실패 {e}"),
            });
        } else if let Some(p) = l.strip_prefix("FAKE_HOLD ") {
            let _ = std::fs::write(p, "");
            std::thread::sleep(std::time::Duration::from_secs(60));
        } else if let Some(m) = l.strip_prefix("FAKE_FAIL ") {
            out(&json!({"type": "error", "message": m}));
            out(&json!({"type": "turn.failed", "error": {"message": m}}));
            std::process::exit(1);
        }
    }
    item(json!({"type": "agent_message", "text": text}));
    out(&json!({"type": "turn.completed", "usage": {
        "input_tokens": 100 * n, "cached_input_tokens": 40 * n, "output_tokens": 10 * n}}));
}

fn after(toml: &str, key: &str) -> Option<Value> {
    let i = toml.find(&format!("{key} = "))? + key.len() + 3;
    serde_json::Deserializer::from_str(&toml[i..])
        .into_iter::<Value>()
        .next()?
        .ok()
}

fn mcp(args: &[String], call: &Value) -> Result<(bool, String), String> {
    let toml = config(args, "mcp_servers.dendra").ok_or("dendra 서버가 없다")?;
    if after(toml, "default_tools_approval_mode") != Some(json!("approve")) {
        return Err("MCP tool call requires approval".into());
    }
    let command = after(toml, "command").ok_or("command가 없다")?;
    let list = |v: Option<Value>| -> Vec<String> {
        v.and_then(|v| serde_json::from_value(v).ok())
            .unwrap_or_default()
    };
    let mut sargs = list(after(toml, "args"));
    sargs.extend(list(call.get("extra").cloned()));
    let named = list(after(toml, "env_vars"));
    let core = [
        "APPDATA",
        "COMSPEC",
        "HOME",
        "HOMEDRIVE",
        "HOMEPATH",
        "LOCALAPPDATA",
        "PATH",
        "PATHEXT",
        "PROGRAMDATA",
        "PROGRAMFILES",
        "SYSTEMDRIVE",
        "SYSTEMROOT",
        "TEMP",
        "TMP",
        "TMPDIR",
        "USERNAME",
        "USERPROFILE",
        "WINDIR",
        dendra_core::lang::ENV,
    ];
    let mut child = Command::new(command.as_str().unwrap_or_default())
        .args(&sargs)
        .env_clear()
        .envs(std::env::vars_os().filter(|(k, _)| {
            let k = k.to_string_lossy();
            let same = |x: &str| x.eq_ignore_ascii_case(&k);
            core.iter().any(|x| same(x)) || named.iter().any(|x| same(x))
        }))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("{command}: {e}"))?;
    let mut stdin = child.stdin.take().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    for m in [
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {"protocolVersion": "2025-06-18", "capabilities": {},
                       "clientInfo": {"name": "fake_codex", "version": "0"}}}),
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
        json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": call}),
    ] {
        writeln!(stdin, "{m}").map_err(|e| e.to_string())?;
    }
    let _ = stdin.flush();
    let mut answer = Err("도구 답이 없다".to_string());
    for line in lines.by_ref().map_while(Result::ok) {
        let r: Value = serde_json::from_str(&line).unwrap_or_default();
        if r["id"] == 2 {
            let text = r["result"]["content"][0]["text"].as_str();
            answer = Ok((
                r["result"]["isError"].as_bool().unwrap_or(true),
                text.unwrap_or_default().to_string(),
            ));
            break;
        }
    }
    drop(stdin);
    let _ = child.wait();
    answer
}

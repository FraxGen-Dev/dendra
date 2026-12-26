use std::io::{BufRead, Write};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--write-and-exit") {
        let dir = std::path::PathBuf::from(&args[1]);
        let dir = dendra_core::paths::canonical_data_dir(&dir).unwrap_or(dir);
        let pipe = dendra_core::paths::pipe_name(&dir);
        let mut conn = dendra_core::ipc::connect(&pipe, std::time::Duration::from_secs(5)).unwrap();
        conn.write_all(args[2].as_bytes()).unwrap();
        conn.write_all(b"\n").unwrap();
        let _ = conn.flush();
        std::process::exit(0);
    }
    let value = |flag: &str| {
        args.iter()
            .position(|a| a == flag)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    let sid = value("--session-id")
        .or_else(|| value("--resume"))
        .unwrap_or_else(|| "00000000-0000-4000-8000-000000000000".into());
    if let Some(log) = std::env::var_os("FAKE_CLAUDE_LOG") {
        let line = serde_json::json!({
            "args": args,
            "anthropic_api_key": std::env::var_os("ANTHROPIC_API_KEY").is_some(),
            "oauth_token": std::env::var_os("CLAUDE_CODE_OAUTH_TOKEN").is_some(),
        });
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(log)
        {
            let _ = f.write_all(format!("{line}\n").as_bytes());
        }
    }
    let cwd = std::env::current_dir().unwrap_or_default();
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .map(std::path::PathBuf::from)
        .unwrap_or_default();
    let transcript = home
        .join(".claude")
        .join("projects")
        .join(dendra_core::adapter::claude::project_folder_name(&cwd))
        .join(format!("{sid}.jsonl"));

    let projects = home.join(".claude").join("projects");
    let restored = value("--resume")
        .and_then(|from| {
            let place =
                dendra_core::adapter::claude::find_transcript(&projects, &from, &cwd).ok()?;
            let file = projects.join(place.found?);
            dendra_core::adapter::claude::saved_cost(&file, &from).ok()
        })
        .unwrap_or(0.0);
    let mut total = restored;
    let mut costed = restored > 0.0;
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    let mut n = 0;
    let (tx, rx) = std::sync::mpsc::channel::<String>();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    while let Ok(line) = rx.recv() {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(&line) else {
            continue;
        };
        if v.get("type").and_then(|t| t.as_str()) == Some("control_request") {
            let _ = writeln!(out, "{}", control_ok(&v));
            let _ = out.flush();
            continue;
        }
        if v.get("type").and_then(|t| t.as_str()) != Some("user") {
            continue;
        }
        n += 1;
        let uuid = format!("aaaaaaaa-0000-4000-8000-{n:012}");
        let content = match &v["message"]["content"] {
            serde_json::Value::String(s) => s.clone(),
            serde_json::Value::Array(parts) => parts
                .iter()
                .filter_map(|p| p["text"].as_str())
                .collect::<Vec<_>>()
                .join("\n"),
            _ => String::new(),
        };
        let mut text = String::from("가짜 응답");
        let mut denied: Vec<String> = Vec::new();
        let mut aborted = false;
        for l in content.lines() {
            let l = l.trim();
            if let Some(path) = l.strip_prefix("FAKE_TOUCH ") {
                let _ = std::fs::write(path.trim(), "");
                continue;
            }
            if let Some(rest) = l.strip_prefix("FAKE_SPAWN_PID ") {
                if let Some(i) = rest.find(" [") {
                    let argv: Vec<String> =
                        serde_json::from_str(&rest[i + 1..]).unwrap_or_default();
                    if let Some((prog, args)) = argv.split_first()
                        && let Ok(c) = std::process::Command::new(prog)
                            .args(args)
                            .stdin(std::process::Stdio::null())
                            .stdout(std::process::Stdio::null())
                            .stderr(std::process::Stdio::null())
                            .spawn()
                    {
                        let _ = std::fs::write(rest[..i].trim(), c.id().to_string());
                    }
                }
                continue;
            }
            if let Some(rest) = l.strip_prefix("FAKE_SPAWN ") {
                let argv: Vec<String> = serde_json::from_str(rest).unwrap_or_default();
                if let Some((prog, rest)) = argv.split_first() {
                    let r = std::process::Command::new(prog)
                        .args(rest)
                        .stdin(std::process::Stdio::null())
                        .stdout(std::process::Stdio::null())
                        .stderr(std::process::Stdio::null())
                        .spawn();
                    text.push_str(&format!(
                        "\nFAKE_SPAWN {}",
                        if r.is_ok() { "띄움" } else { "실패" }
                    ));
                }
                continue;
            }
            if let Some(path) = l.strip_prefix("FAKE_WAIT_FILE ") {
                let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
                while !std::path::Path::new(path.trim()).exists()
                    && std::time::Instant::now() < until
                {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
                continue;
            }
            if let Some(rest) = l
                .strip_prefix("FAKE_HOLD")
                .filter(|r| r.is_empty() || r.starts_with(' '))
            {
                if !rest.trim().is_empty() {
                    let _ = std::fs::write(rest.trim(), "");
                }
                let until = std::time::Instant::now() + std::time::Duration::from_secs(60);
                while let Some(left) = until.checked_duration_since(std::time::Instant::now()) {
                    let Ok(line) = rx.recv_timeout(left) else {
                        break;
                    };
                    let Ok(c) = serde_json::from_str::<serde_json::Value>(&line) else {
                        continue;
                    };
                    if c["type"] == "control_request" {
                        let _ = writeln!(out, "{}", control_ok(&c));
                        let _ = out.flush();
                        if c["request"]["subtype"] == "interrupt" {
                            aborted = true;
                            break;
                        }
                    }
                }
                continue;
            }
            if let Some(rest) = l.strip_prefix("FAKE_COST ") {
                total += rest.trim().parse::<f64>().unwrap_or(0.0);
                costed = true;
                continue;
            }
            if let Some(rest) = l.strip_prefix("FAKE_DENY ") {
                denied = serde_json::from_str(rest).unwrap_or_default();
                continue;
            }
            let Some(rest) = l.strip_prefix("FAKE_RUN ") else {
                continue;
            };
            let argv: Vec<String> = serde_json::from_str(rest).unwrap_or_default();
            let Some((prog, rest)) = argv.split_first() else {
                continue;
            };
            match std::process::Command::new(prog).args(rest).output() {
                Ok(o) => text.push_str(&format!(
                    "\nFAKE_RUN 종료 {}\n{}{}",
                    o.status.code().unwrap_or(-1),
                    String::from_utf8_lossy(&o.stdout),
                    String::from_utf8_lossy(&o.stderr)
                )),
                Err(e) => text.push_str(&format!("\nFAKE_RUN 실패 {e}")),
            }
        }
        for l in content.lines() {
            let Some(rest) = l.trim().strip_prefix("FAKE_MCP ") else {
                continue;
            };
            let argv: serde_json::Value = serde_json::from_str(rest).unwrap_or_default();
            match mcp_call(value("--mcp-config").as_deref(), &argv) {
                Ok((is_error, out)) => text.push_str(&format!("\nFAKE_MCP 오류 {is_error}\n{out}")),
                Err(e) => text.push_str(&format!("\nFAKE_MCP 실패 {e}")),
            }
        }
        if let Some(log) = std::env::var_os("FAKE_CLAUDE_LOG")
            && let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(log)
        {
            let _ =
                f.write_all(format!("{}\n", serde_json::json!({ "message": content })).as_bytes());
        }
        let text = text.as_str();
        let mut lines = vec![
            serde_json::json!({"type": "system", "subtype": "init", "session_id": sid}),
            serde_json::json!({"type": "assistant", "uuid": uuid, "session_id": sid,
                "message": {"role": "assistant", "content": [{"type": "text", "text": text}]}}),
            serde_json::json!({"type": "result",
                "subtype": if aborted { "error_during_execution" } else { "success" },
                "is_error": aborted,
                "result": if aborted { "" } else { text }, "session_id": sid, "total_cost_usd": total,
                "duration_ms": 1,
                "terminal_reason": if aborted { "aborted_streaming" } else { "completed" },
                "permission_denials": denied.iter().enumerate().map(|(i, t)| serde_json::json!({
                    "tool_name": t, "tool_use_id": format!("toolu_{i}"), "tool_input": {}})).collect::<Vec<_>>(),
                "usage": {"input_tokens": 1, "output_tokens": 1,
                          "cache_creation_input_tokens": 0, "cache_read_input_tokens": 0}}),
        ];
        if let Some(info) = std::env::var("FAKE_CLAUDE_LIMIT")
            .ok()
            .and_then(|v| serde_json::from_str::<serde_json::Value>(&v).ok())
        {
            lines.insert(
                2,
                serde_json::json!({"type": "rate_limit_event", "rate_limit_info": info,
                    "uuid": "bbbbbbbb-0000-4000-8000-000000000000", "session_id": sid}),
            );
        }
        for l in lines {
            let _ = writeln!(out, "{l}");
        }
        let _ = out.flush();
        if let Some(dir) = transcript.parent() {
            let _ = std::fs::create_dir_all(dir);
            if let Ok(mut f) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&transcript)
            {
                let _ = f.write_all(format!("{line}\n").as_bytes());
            }
        }
    }
    if costed && let Some(dir) = transcript.parent() {
        let _ = std::fs::create_dir_all(dir);
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&transcript)
        {
            let line =
                serde_json::json!({"type": "cost-state", "sessionId": sid, "totalCostUSD": total});
            let _ = f.write_all(format!("{line}\n").as_bytes());
        }
    }
}

fn mcp_call(config: Option<&str>, args: &serde_json::Value) -> Result<(bool, String), String> {
    use std::io::{BufReader, Write};
    let config = config.ok_or("--mcp-config가 없다")?;
    let v: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(config).map_err(|e| format!("{config}: {e}"))?,
    )
    .map_err(|e| e.to_string())?;
    let server = &v["mcpServers"]["dendra"];
    let command = server["command"].as_str().ok_or("dendra 서버가 없다")?;
    let sargs: Vec<String> = server["args"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default();
    let mut child = std::process::Command::new(command)
        .args(&sargs)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| format!("{command}: {e}"))?;
    let mut stdin = child.stdin.take().unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let msgs = [
        serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {"protocolVersion": "2025-06-18", "capabilities": {},
                       "clientInfo": {"name": "fake_claude", "version": "0"}}}),
        serde_json::json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
        serde_json::json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
        serde_json::json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call",
            "params": {"name": "dndr", "arguments": {"args": args}}}),
    ];
    for m in &msgs {
        writeln!(stdin, "{m}").map_err(|e| e.to_string())?;
    }
    let _ = stdin.flush();
    let mut answer = None;
    for line in lines.by_ref() {
        let Ok(line) = line else { break };
        let Ok(r) = serde_json::from_str::<serde_json::Value>(&line) else {
            continue;
        };
        if r["id"] == 3 {
            answer = Some(r);
            break;
        }
    }
    drop(stdin);
    let _ = child.wait();
    let r = answer.ok_or("도구 답이 없다")?;
    let res = &r["result"];
    Ok((
        res["isError"].as_bool().unwrap_or(true),
        res["content"][0]["text"]
            .as_str()
            .unwrap_or_default()
            .to_string(),
    ))
}

fn control_ok(v: &serde_json::Value) -> serde_json::Value {
    serde_json::json!({"type": "control_response",
        "response": {"subtype": "success", "request_id": v["request_id"]}})
}

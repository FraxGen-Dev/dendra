use dendra_core::t;
use std::io::{BufRead, Write};

use serde_json::{Value, json};

use super::browser::{Browser, Opened};
use super::client::{Daemon, Place};
use super::mcp_files::Files;
use super::mcp_work::Work;
use super::output::Captured;
use super::registry::{Autostart, Bare, Command, Group, Section};
use super::{Ctx, Fail, Screen};

pub const TOOL: &str = "dndr";

pub const GROUPS: [&str; 13] = [
    "find", "card", "session", "ask", "curator", "log", "role", "agent", "report", "node", "table",
    "shot", "help",
];

pub static GROUP: Group = Group {
    name: "mcp",
    section: Section::Advanced,
    about: || t!("에이전트 세션의 Dendra 도구(셸 없는 통로)"),
    commands: &[
        Command {
            verb: "serve",
            usage: || t!("mcp serve [--files <폴더>]... [--write] [--run]"),
            about: || {
                t!(
                    "표준 입출력으로 MCP 서버를 연다(도구 dndr 하나). 데몬이 띄우는 세션에 넣는 것이라\n\
                사람이 부를 일은 없다. 데몬을 띄우지 않는다. 턴 안의 요청은 셸의 dndr과 똑같이 데몬이 가린다.\n\
                --files: 그 폴더 안을 읽기만 하는 도구(read_file, list_files, search_files)를 더한다.\n\
                --write, --run: 파일 고치기와 명령 실행 도구를 더한다. 부를 때마다 데몬에 그 턴의 권한을 묻고, 낮은 무결성\n\
                수준(Low)으로 띄운 프로세스에서 한다(Windows)."
                )
            },
            model: false,
        },
        Command {
            verb: "edit",
            usage: || t!("mcp edit"),
            about: || {
                t!(
                    "표준 입력으로 받은 파일 고치기 하나를 이 프로세스에서 한다. mcp serve --write가 낮은 무결성 수준으로\n\
                    띄우는 것이라 사람이 부를 일은 없다."
                )
            },
            model: false,
        },
    ],
    bare: Bare::Help,
    autostart: Autostart::No,
    run,
};

fn run(a: &[String], ctx: &mut Ctx) -> Result<(), Fail> {
    let usage = || {
        Fail::usage(t!(
            "사용법: dndr mcp serve [--files <폴더>]... [--write] [--run]"
        ))
    };
    let rest = match a.split_first().map(|(f, r)| (f.as_str(), r)) {
        Some(("serve", rest)) => rest,
        Some(("edit", [])) => return super::mcp_work::edit(ctx),
        _ => return Err(usage()),
    };
    let mut dirs = Vec::new();
    let mut work = Work::default();
    let mut it = rest.iter();
    while let Some(flag) = it.next() {
        match flag.as_str() {
            "--files" => dirs.push(it.next().ok_or_else(usage)?.into()),
            "--write" => work.write = true,
            "--run" => work.run = true,
            _ => return Err(usage()),
        }
    }
    let stdin = std::io::stdin();
    let stdout = std::io::stdout();
    serve(
        stdin.lock(),
        &mut stdout.lock(),
        ctx.daemon,
        ctx.place,
        &Files::new(&dirs),
        work,
    );
    Ok(())
}

pub fn serve(
    input: impl BufRead,
    output: &mut impl Write,
    daemon: &dyn Daemon,
    place: &Place,
    files: &Files,
    work: Work,
) {
    for line in input.lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let Some(reply) = handle(&line, daemon, place, files, work) else {
            continue;
        };
        if writeln!(output, "{reply}")
            .and_then(|_| output.flush())
            .is_err()
        {
            break;
        }
    }
}

pub fn handle(
    line: &str,
    daemon: &dyn Daemon,
    place: &Place,
    files: &Files,
    work: Work,
) -> Option<Value> {
    let msg: Value = match serde_json::from_str(line) {
        Ok(v) => v,
        Err(e) => {
            return Some(error(
                Value::Null,
                -32700,
                &t!("JSON이 아닙니다: {e}", e = e),
            ));
        }
    };
    let id = msg.get("id").filter(|v| !v.is_null())?.clone();
    let Some(method) = msg.get("method").and_then(Value::as_str) else {
        // A response from the client. This server sends no requests, so drop it.
        return None;
    };
    let params = msg.get("params").cloned().unwrap_or(Value::Null);
    Some(match method {
        "initialize" => {
            let version = params
                .get("protocolVersion")
                .and_then(Value::as_str)
                .unwrap_or("2025-06-18");
            result(
                id,
                json!({
                    "protocolVersion": version,
                    "capabilities": {"tools": {}},
                    "serverInfo": {"name": "dendra", "version": dendra_daemon::VERSION},
                    "instructions": instructions(),
                }),
            )
        }
        "ping" => result(id, json!({})),
        "tools/list" => {
            let mut tools = vec![tool()];
            tools.extend(files.tools());
            tools.extend(work.tools());
            result(id, json!({ "tools": tools }))
        }
        "tools/call" => {
            let name = params.get("name").and_then(Value::as_str).unwrap_or("");
            let none = Value::Null;
            let given = params.get("arguments").unwrap_or(&none);
            if let Some((text, is_error)) = files.call(name, given) {
                return Some(answer(id, &text, is_error));
            }
            if let Some((text, is_error)) = work.call(name, given, daemon, place) {
                return Some(answer(id, &text, is_error));
            }
            if name != TOOL {
                return Some(error(id, -32602, &t!("모르는 도구: {name}", name = name)));
            }
            let args = params.pointer("/arguments/args").and_then(Value::as_array);
            let args: Option<Vec<String>> = args.and_then(|a| {
                a.iter()
                    .map(|v| v.as_str().map(String::from))
                    .collect::<Option<Vec<_>>>()
            });
            if let Some(a) = args.as_deref()
                && a.first().is_some_and(|x| x == "shot")
                && a.len() > 1
            {
                return Some(match super::shot::images(&a[1..], daemon) {
                    Ok((text, images)) => {
                        let mut content = vec![json!({"type": "text", "text": text})];
                        content.extend(images.into_iter().map(
                            |data| json!({"type": "image", "data": data, "mimeType": "image/png"}),
                        ));
                        result(id, json!({"content": content, "isError": false}))
                    }
                    Err(f) => answer(id, f.message(), true),
                });
            }
            let (text, is_error) = match args {
                Some(args) => call(&args, daemon, place),
                None => (
                    t!("args에 dndr 뒤의 인자를 글 배열로 주십시오. 예: {\"args\": [\"card\", \"show\", \"3\"]}")
                        .into(),
                    true,
                ),
            };
            answer(id, &text, is_error)
        }
        other => error(id, -32601, &t!("모르는 메서드: {other}", other = other)),
    })
}

fn instructions() -> &'static str {
    t!("Dendra 카드 기록과 질문함을 셸 없이 쓰는 도구다.")
}

pub fn tool() -> Value {
    json!({
        "name": TOOL,
        "description": t!("Dendra 명령(dndr)을 셸 없이 부른다. args에 dndr 뒤의 인자를 하나씩 넣는다(빈칸이 든 글도 하나로). \
                        예: [\"card\",\"show\",\"3\"], [\"card\",\"check\",\"3\",\"1\"], [\"card\",\"move\",\"3\",\"검토\"], \
                        [\"card\",\"note\",\"3\",\"검토 결과: …\"], [\"session\",\"send\",\"12\",\"--\",\"메시지\"], \
                        [\"ask\",\"list\"]. 받는 묶음: find, card, session, ask, curator, log, role, report, node, table, shot, help. \
                        무엇을 받을지는 Dendra 데몬이 셸의 dndr과 똑같이 가린다(거절되면 까닭이 돌아온다)."),
        "inputSchema": {
            "type": "object",
            "properties": {
                "args": {
                    "type": "array",
                    "items": {"type": "string"},
                    "description": t!("dndr 뒤의 인자. 예: [\"card\", \"check\", \"3\", \"1\"]")
                }
            },
            "required": ["args"],
            "additionalProperties": false
        }
    })
}

pub fn call(args: &[String], daemon: &dyn Daemon, place: &Place) -> (String, bool) {
    let Some(first) = args.first() else {
        return (
            t!("args가 비었습니다. 예: [\"card\", \"show\", \"3\"]").into(),
            true,
        );
    };
    if !GROUPS.contains(&first.as_str()) {
        return (
            t!(
                "Dendra 도구는 데몬에 요청만 보내는 묶음({groups})만 받습니다. `{first}`은(는) 받지 않습니다(이 PC에서 무엇을 \
                 하는 명령은 셸이 있는 사람이 합니다).",
                groups = GROUPS.join(", "),
                first = first
            ),
            true,
        );
    }
    let mut out = Captured::default();
    let r = {
        let mut ctx = Ctx {
            out: &mut out,
            daemon,
            screen: &NoScreen,
            browser: &NoBrowser,
            tui: false,
            place,
        };
        super::dispatch(args, &mut ctx, daemon)
    };
    let is_error = match &r {
        Ok(()) => false,
        Err(f) => {
            super::report_fail(f, &mut out);
            true
        }
    };
    let mut text = out.out;
    if !out.err.is_empty() {
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(&out.err);
    }
    if text.trim().is_empty() {
        text = t!("됐습니다.").into();
    }
    (text, is_error)
}

struct NoScreen;

impl Screen for NoScreen {
    fn interactive(&self) -> bool {
        false
    }

    fn open(&self, _: crate::ui::Start) -> Result<(), Fail> {
        Err(Fail::Other(
            t!("Dendra 도구는 화면을 열지 않습니다.").into(),
        ))
    }
}

struct NoBrowser;

impl Browser for NoBrowser {
    fn open(&self, _: &str) -> Result<Opened, Fail> {
        Err(Fail::Other(
            t!("Dendra 도구는 브라우저를 열지 않습니다.").into(),
        ))
    }
}

fn answer(id: Value, text: &str, is_error: bool) -> Value {
    result(
        id,
        json!({"content": [{"type": "text", "text": text}], "isError": is_error}),
    )
}

fn result(id: Value, result: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

fn error(id: Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::tests::{Fake, card};
    use dendra_core::board::Change;
    use dendra_core::proto::{Request, Response};

    fn place() -> Place {
        Place {
            data_dir: std::path::PathBuf::from(r"C:\Users\김 직원\Dendra 자료"),
            warning: None,
        }
    }

    fn talk(lines: &[Value], daemon: &dyn Daemon) -> Vec<Value> {
        let input: String = lines.iter().map(|l| format!("{l}\n")).collect();
        let mut out = Vec::new();
        serve(
            input.as_bytes(),
            &mut out,
            daemon,
            &place(),
            &Files::default(),
            Work::default(),
        );
        String::from_utf8(out)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    fn call_msg(id: i64, args: Value) -> Value {
        json!({"jsonrpc": "2.0", "id": id, "method": "tools/call",
               "params": {"name": "dndr", "arguments": {"args": args}}})
    }

    #[test]
    fn 셸_없는_통로는_mcp로_명령줄과_같은_요청을_보낸다() {
        let fake = Fake::new(|req| match req {
            Request::CardCheck { .. } | Request::CardNote { .. } => Ok(Response::CardChange {
                change: Box::new(Change {
                    cards: vec![card(3, "한글 카드")],
                    ..Change::none()
                }),
            }),
            Request::CardMove { .. } => Err(Fail::Other(
                "에이전트 턴(노드 7) 안에서는 … 않았습니다".into(),
            )),
            other => panic!("모르는 요청 {other:?}"),
        });
        let replies = talk(
            &[
                json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
                       "params": {"protocolVersion": "2025-06-18", "capabilities": {},
                                  "clientInfo": {"name": "시험", "version": "0"}}}),
                json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
                json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
                call_msg(3, json!(["card", "check", "3", "1"])),
                call_msg(
                    4,
                    json!([
                        "card",
                        "note",
                        "3",
                        "검토 결과: 통과. 경로 C:\\작업 폴더\\가 맞다"
                    ]),
                ),
                call_msg(5, json!(["card", "move", "4", "검토"])),
                call_msg(6, json!(["init", r"C:\밖"])),
                call_msg(7, json!(["daemon", "stop"])),
                call_msg(8, json!("card show 3")),
                json!({"jsonrpc": "2.0", "id": 9, "method": "resources/list"}),
                json!({"jsonrpc": "2.0", "id": 10, "method": "tools/call",
                       "params": {"name": "Bash", "arguments": {}}}),
                json!({"jsonrpc": "2.0", "id": 11, "method": "ping"}),
            ],
            &fake,
        );
        assert_eq!(replies.len(), 11, "{replies:?}");
        assert_eq!(replies[0]["result"]["protocolVersion"], "2025-06-18");
        assert!(replies[0]["result"]["capabilities"]["tools"].is_object());
        let tools = replies[1]["result"]["tools"].as_array().unwrap();
        assert_eq!(tools.len(), 1);
        assert_eq!(tools[0]["name"], "dndr");
        let ok = |i: usize| {
            (
                replies[i]["result"]["isError"].clone(),
                replies[i]["result"]["content"][0]["text"]
                    .as_str()
                    .unwrap_or_default()
                    .to_string(),
            )
        };
        assert_eq!(ok(2).0, false, "{:?}", replies[2]);
        assert_eq!(ok(3).0, false, "{:?}", replies[3]);
        let (e, t) = ok(4);
        assert_eq!(e, true);
        assert!(t.contains("않았습니다"), "{t}");
        for i in [5, 6] {
            let (e, t) = ok(i);
            assert_eq!(e, true);
            assert!(t.contains("받지 않습니다"), "{t}");
        }
        assert_eq!(ok(7).0, true, "args가 배열이 아니면 오류");
        assert_eq!(replies[8]["error"]["code"], -32601);
        assert_eq!(replies[9]["error"]["code"], -32602);
        assert_eq!(replies[10]["result"], json!({}));
        let calls = fake.calls.lock().unwrap().clone();
        assert_eq!(calls.len(), 3, "{calls:?}");
        assert!(
            matches!(&calls[1], Request::CardNote { number: 3, text, by: None } if text.contains(r"C:\작업 폴더\"))
        );
    }
}

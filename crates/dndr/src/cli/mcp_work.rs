use std::ffi::OsString;
use std::io::Read;

use dendra_core::adapter::codex::LowPlace;
use dendra_core::low_run::{self, DELETE, EDIT, Edit, EditJob, RUN, WRITE};
use dendra_core::proto::{Request, Response, TurnTools};
use dendra_core::{paths, t};
use serde_json::{Value, json};

use super::client::{Daemon, Place};
use super::{Ctx, Fail};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Work {
    pub write: bool,
    pub run: bool,
}

impl Work {
    pub fn tools(self) -> Vec<Value> {
        let def = |name: &str, about: &str, props: Value, required: Value| {
            json!({
                "name": name,
                "description": about,
                "inputSchema": {
                    "type": "object",
                    "properties": props,
                    "required": required,
                    "additionalProperties": false
                }
            })
        };
        let s = |about: &str| json!({"type": "string", "description": about});
        let path = s(t!("절대 경로, 또는 작업 폴더 기준 상대 경로"));
        let mut out = Vec::new();
        if self.write {
            out.push(def(
                EDIT,
                t!("파일의 글을 바꾼다. old_text는 파일에 있는 그대로(줄 번호 없이) 주고, 한 곳에만 맞아야 한다."),
                json!({
                    "path": path.clone(),
                    "old_text": s(t!("지금 파일에 있는 글")),
                    "new_text": s(t!("바꿀 글")),
                    "replace_all": {"type": "boolean", "description": t!("맞는 곳을 모두 바꾼다")}
                }),
                json!(["path", "old_text", "new_text"]),
            ));
            out.push(def(
                WRITE,
                t!("파일을 준 글로 통째로 쓴다(UTF-8). 없으면 윗폴더까지 만든다."),
                json!({"path": path.clone(), "content": s(t!("파일의 글 전부"))}),
                json!(["path", "content"]),
            ));
            out.push(def(
                DELETE,
                t!("파일 하나를 지운다(폴더는 지우지 않는다)."),
                json!({ "path": path }),
                json!(["path"]),
            ));
        }
        if self.run {
            out.push(def(
                RUN,
                &t!(
                    "작업 폴더에서 Windows PowerShell 명령을 돌리고 종료 코드와 출력을 준다. 표준 오류는 따로 주므로 2>&1을 붙이지 \
                     않는다. 작업 폴더와 임시 폴더(TEMP)에만 쓸 수 있다. 명령이 끝나면 하위 프로세스도 끝난다. 기본 {n}초, 가장 \
                     길게 {max}초.",
                    n = low_run::RUN_SECS,
                    max = low_run::RUN_SECS_MAX
                ),
                json!({
                    "command": s(t!("PowerShell 명령(여러 줄도 된다)")),
                    "timeout_seconds": {
                        "type": "integer",
                        "minimum": 1,
                        "maximum": low_run::RUN_SECS_MAX,
                        "description": t!("시간 제한(초)")
                    }
                }),
                json!(["command"]),
            ));
        }
        out
    }

    pub fn call(
        self,
        name: &str,
        args: &Value,
        daemon: &dyn Daemon,
        place: &Place,
    ) -> Option<(String, bool)> {
        let text = |k: &str| args.get(k).and_then(Value::as_str).map(String::from);
        let path = text("path");
        let edit = match name {
            RUN if self.run => None,
            WRITE if self.write => Some((|| {
                Some(Edit::Write {
                    path: path?,
                    content: text("content")?,
                })
            })()),
            EDIT if self.write => Some((|| {
                Some(Edit::Replace {
                    path: path?,
                    old_text: text("old_text")?,
                    new_text: text("new_text")?,
                    all: args.get("replace_all").and_then(Value::as_bool) == Some(true),
                })
            })()),
            DELETE if self.write => Some(path.map(|path| Edit::Delete { path })),
            _ => return None,
        };
        let tools = match daemon.request(&Request::TurnTools { node: None }) {
            Ok(Response::TurnTools { tools }) => tools,
            Ok(Response::Error { message }) => return Some((message, true)),
            Ok(_) => return Some((t!("데몬의 답을 알 수 없습니다.").into(), true)),
            Err(f) => return Some((f.message().into(), true)),
        };
        let TurnTools {
            write,
            run,
            cwd,
            tmp,
        } = tools;
        if !(if edit.is_some() { write } else { run }) {
            return Some((t!("이 턴에는 그 권한이 없어 하지 않았습니다.").into(), true));
        }
        let low = LowPlace { cwd, tmp };
        let home: [(&str, OsString); 1] = [(paths::ENV_HOME, place.data_dir.clone().into())];
        Some(match edit {
            None => low_run::run_command(
                &low,
                &text("command").unwrap_or_default(),
                args.get("timeout_seconds").and_then(Value::as_u64),
                &home,
            ),
            Some(None) => (t!("도구의 인자가 모자랍니다.").into(), true),
            Some(Some(e)) => match std::env::current_exe() {
                Ok(exe) => low_run::edit_file(&exe, &low, e, &home),
                Err(e) => (t!("파일을 고치지 못했습니다: {e}", e = e), true),
            },
        })
    }
}

pub fn edit(ctx: &mut Ctx) -> Result<(), Fail> {
    let mut b = Vec::new();
    std::io::stdin()
        .lock()
        .read_to_end(&mut b)
        .map_err(|e| Fail::Other(e.to_string()))?;
    let job: EditJob = serde_json::from_slice(&b).map_err(|e| Fail::Other(e.to_string()))?;
    let said = low_run::do_edit(&job).map_err(Fail::Other)?;
    ctx.out.out(&format!("{said}\n"));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::tests::Fake;

    #[test]
    fn 일하는_도구는_부를_때마다_데몬에_권한을_묻는다() {
        let all = Work {
            write: true,
            run: true,
        };
        let place = Place {
            data_dir: std::env::temp_dir(),
            warning: None,
        };
        let names = |w: Work| {
            w.tools()
                .iter()
                .map(|t| t["name"].as_str().unwrap().to_string())
                .collect::<Vec<_>>()
        };
        assert!(names(Work::default()).is_empty());
        assert_eq!(names(all), [EDIT, WRITE, DELETE, RUN]);
        let only = Work {
            write: true,
            run: false,
        };
        assert_eq!(names(only), [EDIT, WRITE, DELETE]);

        let at = std::env::temp_dir().join(format!("dendra 쓰지 않음 {}", std::process::id()));
        let args = json!({"path": at.display().to_string(), "content": "x", "command": "echo x"});
        for daemon in [
            Fake::new(|_| Err(Fail::Other("거절".into()))),
            Fake::new(|_| {
                Ok(Response::Error {
                    message: "턴 밖".into(),
                })
            }),
            Fake::new(|_| {
                Ok(Response::TurnTools {
                    tools: TurnTools::default(),
                })
            }),
        ] {
            for n in [WRITE, RUN] {
                let (text, bad) = all.call(n, &args, &daemon, &place).unwrap();
                assert!(bad && !text.is_empty());
            }
            assert_eq!(daemon.calls.lock().unwrap().len(), 2);
            assert!(only.call(RUN, &args, &daemon, &place).is_none());
            assert!(all.call("dndr", &args, &daemon, &place).is_none());
        }
        assert!(!at.exists());
    }
}

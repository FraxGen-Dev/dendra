use std::path::Path;

use dendra_core::t;
use serde::Serialize;
use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Step {
    pub id: String,
    pub doing: String,
    pub done: String,
    pub failed: String,
    pub target: Option<String>,
    pub detail: String,
    pub tool: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Asked {
    pub id: String,
    pub tool_use_id: Option<String>,
    pub title: String,
    pub target: Option<String>,
    pub preview: Vec<Line>,
    pub more: usize,
    pub detail: String,
    pub detail_cut: bool,
    pub wait_secs: u64,
    pub always: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub always_what: Option<String>,
    pub rest: bool,
    pub scripts: Vec<crate::script_peek::Script>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Line {
    /// `+`, `-`, ` `.
    pub k: &'static str,
    pub s: String,
}

#[cfg(test)]
pub const PREVIEW_LINES: usize = 12;
const PREVIEW_MAX: usize = 400;
const LINE_CHARS: usize = 200;
const TARGET_CHARS: usize = 120;
const DETAIL_CHARS: usize = 2000;

fn cut(s: &str, n: usize) -> String {
    let one: String = s
        .chars()
        .map(|c| if c.is_control() && c != '\t' { ' ' } else { c })
        .collect();
    if one.chars().count() > n {
        let mut t: String = one.chars().take(n).collect();
        t.push('…');
        t
    } else {
        one
    }
}

fn field<'a>(input: &'a Value, key: &str) -> Option<&'a str> {
    input
        .get(key)
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
}

pub fn shown_path(p: &str, cwd: &Path) -> String {
    let base = cwd.to_string_lossy().replace('\\', "/");
    let base = base.trim_end_matches('/');
    let norm = p.replace('\\', "/");
    let same = |a: &str, b: &str| {
        if cfg!(windows) {
            a.eq_ignore_ascii_case(b) || a.to_lowercase() == b.to_lowercase()
        } else {
            a == b
        }
    };
    if !base.is_empty()
        && let (Some(head), Some(rest)) = (norm.get(..base.len()), norm.get(base.len()..))
        && rest.len() > 1
        && rest.starts_with('/')
        && same(head, base)
        && let Some(tail) = p.get(base.len() + 1..)
    {
        return tail.to_string();
    }
    p.to_string()
}

pub(crate) fn draft_name(stem: &str) -> String {
    let at = stem
        .find(|c: char| !(c.is_ascii_digit() || "-_ ".contains(c)))
        .unwrap_or(0);
    let numbered =
        stem.starts_with(|c: char| c.is_ascii_digit()) && stem[..at].ends_with(['-', '_', ' ']);
    stem[if numbered { at } else { 0 }..].replace(['-', '_'], " ")
}

#[cfg(test)]
pub(crate) const DRAFTS: &[(&str, &str)] = &[
    ("29일_배포_순서", "29일 배포 순서"),
    ("1.8.1_팀_공유", "1.8.1 팀 공유"),
    ("2026-12-27-심의-메모", "심의 메모"),
    ("2026-12_27_심의", "심의"),
    ("012_안내", "안내"),
    ("3 표", "표"),
    ("2026-12-27", "2026 12 27"),
    ("안내-2", "안내 2"),
];

fn named_path(p: &str, cwd: &Path) -> String {
    let mut shown = shown_path(p, cwd);
    if shown == p
        && let Ok(real) = dendra_core::paths::final_path(cwd)
    {
        shown = shown_path(p, &real);
    }
    let norm = shown.replace('\\', "/");
    let name = norm.rsplit('/').next().unwrap_or(&norm);
    let outside = norm.starts_with('/') || norm.get(1..3) == Some(":/");
    let draft = norm
        .strip_prefix("drafts/")
        .filter(|_| !outside)
        .and_then(|_| name.strip_suffix(".md"));
    if let Some(d) = draft {
        return t!("초안 \"{name}\"", name = draft_name(d));
    }
    if outside {
        let mut up = norm.rsplit('/').skip(1);
        let name = match up.next().filter(|d| !d.is_empty() && !d.ends_with(':')) {
            Some(d) => format!("{d}/{name}"),
            None => name.to_string(),
        };
        return t!("{name} (작업 폴더 밖)", name = name);
    }
    shown
}

fn verbs(name: &str) -> (&'static str, &'static str, &'static str) {
    match name {
        "Read" => (
            t!("파일을 읽는 중"),
            t!("파일을 읽었습니다"),
            t!("파일을 읽지 못했습니다"),
        ),
        "Write" => (
            t!("파일을 쓰는 중"),
            t!("파일을 썼습니다"),
            t!("파일을 쓰지 못했습니다"),
        ),
        "Edit" | "MultiEdit" => (
            t!("파일을 고치는 중"),
            t!("파일을 고쳤습니다"),
            t!("파일을 고치지 못했습니다"),
        ),
        "NotebookEdit" => (
            t!("노트북을 고치는 중"),
            t!("노트북을 고쳤습니다"),
            t!("노트북을 고치지 못했습니다"),
        ),
        "Bash" | "PowerShell" => (
            t!("명령을 실행하는 중"),
            t!("명령을 실행했습니다"),
            t!("명령이 실패했습니다"),
        ),
        "Glob" => (
            t!("파일을 찾는 중"),
            t!("파일을 찾았습니다"),
            t!("파일을 찾지 못했습니다"),
        ),
        "Grep" => (
            t!("글을 찾는 중"),
            t!("글을 찾았습니다"),
            t!("글을 찾지 못했습니다"),
        ),
        "WebFetch" => (
            t!("웹 페이지를 읽는 중"),
            t!("웹 페이지를 읽었습니다"),
            t!("웹 페이지를 읽지 못했습니다"),
        ),
        "WebSearch" => (
            t!("웹에서 찾는 중"),
            t!("웹에서 찾았습니다"),
            t!("웹에서 찾지 못했습니다"),
        ),
        "Task" | "Agent" => (
            t!("도우미에게 맡기는 중"),
            t!("도우미가 마쳤습니다"),
            t!("도우미가 마치지 못했습니다"),
        ),
        "TodoWrite" => (
            t!("할 일 목록을 정리하는 중"),
            t!("할 일 목록을 정리했습니다"),
            t!("할 일 목록을 정리하지 못했습니다"),
        ),
        "Skill" => (
            t!("절차를 불러오는 중"),
            t!("절차를 불러왔습니다"),
            t!("절차를 불러오지 못했습니다"),
        ),
        "AskUserQuestion" => (
            t!("질문하는 중"),
            t!("질문했습니다"),
            t!("질문하지 못했습니다"),
        ),
        "ToolSearch" => (
            t!("쓸 도구를 준비하는 중"),
            t!("쓸 도구를 준비했습니다"),
            t!("쓸 도구를 준비하지 못했습니다"),
        ),
        n if n.starts_with("mcp__") => (
            t!("연결된 도구를 쓰는 중"),
            t!("연결된 도구를 썼습니다"),
            t!("연결된 도구가 실패했습니다"),
        ),
        _ => (
            t!("도구를 쓰는 중"),
            t!("도구를 썼습니다"),
            t!("도구가 실패했습니다"),
        ),
    }
}

fn target(name: &str, input: &Value, cwd: &Path) -> Option<String> {
    let t = match name {
        "Read" | "Write" | "Edit" | "MultiEdit" => {
            field(input, "file_path").map(|p| named_path(p, cwd))
        }
        "NotebookEdit" => field(input, "notebook_path").map(|p| named_path(p, cwd)),
        "Bash" | "PowerShell" => field(input, "description")
            .or_else(|| field(input, "command"))
            .map(str::to_string),
        "Glob" | "Grep" => field(input, "pattern").map(str::to_string),
        "WebFetch" => field(input, "url").map(str::to_string),
        "WebSearch" => field(input, "query").map(str::to_string),
        "Task" | "Agent" => field(input, "description").map(str::to_string),
        "Skill" => field(input, "skill")
            .or_else(|| field(input, "command"))
            .map(str::to_string),
        n if n.starts_with("mcp__") => Some(n.trim_start_matches("mcp__").replacen("__", " · ", 1)),
        "TodoWrite" | "AskUserQuestion" | "ToolSearch" => None,
        n => Some(n.to_string()),
    };
    t.map(|t| cut(&t, TARGET_CHARS))
}

fn detail(name: &str, input: &Value) -> String {
    detail_cut(name, input).0
}

fn detail_cut(name: &str, input: &Value) -> (String, bool) {
    let body = match name {
        "Bash" | "PowerShell" => field(input, "command").map(str::to_string),
        "Read" | "Write" | "Edit" | "MultiEdit" => field(input, "file_path").map(str::to_string),
        "NotebookEdit" => field(input, "notebook_path").map(str::to_string),
        _ => None,
    }
    .unwrap_or_else(|| {
        let mut v = input.clone();
        if let Some(o) = v.as_object_mut() {
            for k in ["content", "old_string", "new_string", "new_source", "edits"] {
                if let Some(x) = o.get(k) {
                    let n = x
                        .as_str()
                        .map_or_else(|| x.to_string().len(), |s| s.chars().count());
                    o.insert(k.into(), Value::String(t!("({n}자)", n = n)));
                }
            }
        }
        v.to_string()
    });
    let mut d = String::from(name);
    if !body.is_empty() && body != "null" && body != "{}" {
        d.push_str(" · ");
        d.push_str(&body);
    }
    if d.chars().count() > DETAIL_CHARS {
        d = d.chars().take(DETAIL_CHARS).collect::<String>()
            + t!("\n… (잘림: 너무 길어 앞부분만 보입니다)");
        return (d, true);
    }
    (d, false)
}

pub fn step(id: &str, name: &str, input: &Value, cwd: &Path) -> Step {
    let ((doing, done, failed), target) = if name == dendra_core::law::DENDRA_TOOL {
        dendra_words(input)
    } else {
        (verbs(name), target(name, input, cwd))
    };
    Step {
        id: id.to_string(),
        doing: doing.into(),
        done: done.into(),
        failed: failed.into(),
        target,
        detail: detail(name, input),
        tool: name.to_string(),
    }
}

fn dendra_words(input: &Value) -> ((&'static str, &'static str, &'static str), Option<String>) {
    let args: Vec<&str> = input
        .get("args")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let card = |i: usize| {
        args.get(i)
            .and_then(|n| n.trim().parse::<u32>().ok())
            .map(|n| t!("카드 {no}", no = format!("{n:03}")))
    };
    let small = |i: usize| {
        args.get(i)
            .map(|s| s.trim())
            .filter(|s| !s.is_empty() && s.chars().count() <= 12)
            .map(|s| cut(s, 12))
    };
    let both = |a: Option<String>, b: Option<String>, sep: &str| match (a, b) {
        (Some(a), Some(b)) => Some(format!("{a}{sep}{b}")),
        (a, None) => a,
        (None, b) => b,
    };
    match (args.first().copied(), args.get(1).copied()) {
        (Some("card"), Some("show")) => (
            (
                t!("카드를 보는 중"),
                t!("카드를 봤습니다"),
                t!("카드를 보지 못했습니다"),
            ),
            card(2),
        ),
        (Some("card"), Some("list")) => (
            (
                t!("카드 목록을 보는 중"),
                t!("카드 목록을 봤습니다"),
                t!("카드 목록을 보지 못했습니다"),
            ),
            None,
        ),
        (Some("card"), Some("check")) => (
            (
                t!("완료 조건을 체크하는 중"),
                t!("완료 조건을 체크했습니다"),
                t!("완료 조건을 체크하지 못했습니다"),
            ),
            both(card(2), small(3).map(|i| t!("조건 {n}", n = i)), " · "),
        ),
        (Some("card"), Some("move")) => (
            (
                t!("카드를 옮기는 중"),
                t!("카드를 옮겼습니다"),
                t!("카드를 옮기지 못했습니다"),
            ),
            both(card(2), small(3), " → "),
        ),
        (Some("card"), Some("note")) => (
            (
                t!("카드 기록에 적는 중"),
                t!("카드 기록에 적었습니다"),
                t!("카드 기록에 적지 못했습니다"),
            ),
            card(2),
        ),
        (Some("card"), Some("propose")) => (
            (
                t!("완료 조건을 제안하는 중"),
                t!("완료 조건을 제안했습니다"),
                t!("완료 조건을 제안하지 못했습니다"),
            ),
            card(2),
        ),
        (Some("curator"), Some("rule")) => (
            (
                t!("회사 규칙 제안을 올리는 중"),
                t!("회사 규칙 제안을 올렸습니다"),
                t!("회사 규칙 제안을 올리지 못했습니다"),
            ),
            None,
        ),
        (Some("ask"), None | Some("list")) => (
            (
                t!("질문함을 보는 중"),
                t!("질문함을 봤습니다"),
                t!("질문함을 보지 못했습니다"),
            ),
            None,
        ),
        (Some("ask"), Some("answer")) => (
            (
                t!("질문에 답을 적는 중"),
                t!("질문에 답을 적었습니다"),
                t!("질문에 답을 적지 못했습니다"),
            ),
            None,
        ),
        (Some("ask"), Some("propose")) => (
            (
                t!("질문의 답을 확인 기다림에 올리는 중"),
                t!("질문의 답을 확인 기다림에 올렸습니다"),
                t!("질문의 답을 올리지 못했습니다"),
            ),
            None,
        ),
        _ => (
            (
                t!("Dendra에 묻는 중"),
                t!("Dendra에 물었습니다"),
                t!("Dendra가 받지 않았습니다"),
            ),
            None,
        ),
    }
}

fn ask_title(name: &str, input: &Value, cwd: &Path) -> String {
    match name {
        "Write" => {
            let p = field(input, "file_path").unwrap_or_default();
            match dendra_core::paths::inside(&[cwd.to_path_buf()], p) {
                Ok(p) if p.exists() => t!("파일을 덮어쓰려 합니다"),
                Ok(_) => t!("파일을 만들려 합니다"),
                Err(_) => t!("작업 폴더 밖의 파일을 쓰려 합니다"),
            }
        }
        "Edit" | "MultiEdit" => t!("파일을 고치려 합니다"),
        "NotebookEdit" => t!("노트북을 고치려 합니다"),
        "Bash" | "PowerShell" => t!("명령을 실행하려 합니다"),
        "Read" => t!("파일을 읽으려 합니다"),
        "Glob" | "Grep" => t!("파일을 찾아보려 합니다"),
        "WebFetch" => t!("웹 페이지를 열려 합니다"),
        "WebSearch" => t!("웹에서 찾으려 합니다"),
        "Task" | "Agent" => t!("도우미에게 일을 맡기려 합니다"),
        "AskUserQuestion" => t!("질문하려 합니다"),
        n if n.starts_with("mcp__") => t!("연결된 도구를 쓰려 합니다"),
        _ => t!("도구를 쓰려 합니다"),
    }
    .into()
}

fn lines_of(k: &'static str, text: &str, out: &mut Vec<Line>, total: &mut usize) {
    for l in text.lines() {
        *total += 1;
        if out.len() < PREVIEW_MAX {
            out.push(Line {
                k,
                s: cut(l, LINE_CHARS),
            });
        }
    }
}

fn preview(name: &str, input: &Value) -> (Vec<Line>, usize) {
    let mut out = Vec::new();
    let mut total = 0;
    match name {
        "Write" => lines_of(
            "+",
            field(input, "content").unwrap_or(""),
            &mut out,
            &mut total,
        ),
        "Edit" => {
            lines_of(
                "-",
                field(input, "old_string").unwrap_or(""),
                &mut out,
                &mut total,
            );
            lines_of(
                "+",
                field(input, "new_string").unwrap_or(""),
                &mut out,
                &mut total,
            );
        }
        "MultiEdit" => {
            for e in input
                .get("edits")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                lines_of(
                    "-",
                    field(e, "old_string").unwrap_or(""),
                    &mut out,
                    &mut total,
                );
                lines_of(
                    "+",
                    field(e, "new_string").unwrap_or(""),
                    &mut out,
                    &mut total,
                );
            }
        }
        "NotebookEdit" => lines_of(
            "+",
            field(input, "new_source").unwrap_or(""),
            &mut out,
            &mut total,
        ),
        _ => {}
    }
    (out, total.saturating_sub(PREVIEW_MAX))
}

pub fn tool_word(name: &str) -> &'static str {
    match name {
        "Bash" | "PowerShell" => t!("명령 실행"),
        "Edit" | "MultiEdit" | "NotebookEdit" | "Write" => t!("파일 고치기"),
        "Read" | "Glob" | "Grep" => t!("파일 읽기"),
        "WebFetch" | "WebSearch" => t!("인터넷 찾아보기"),
        _ => t!("다른 도구 쓰기"),
    }
}

pub fn asked(
    request_id: &str,
    tool_use_id: Option<&str>,
    name: &str,
    input: &Value,
    cwd: &Path,
    wait_secs: u64,
) -> Asked {
    let (preview, more) = preview(name, input);
    let (detail, detail_cut) = detail_cut(name, input);
    let target = match name {
        "Bash" | "PowerShell" => field(input, "command").map(command_head),
        _ => target(name, input, cwd),
    };
    Asked {
        id: request_id.to_string(),
        tool_use_id: tool_use_id.map(str::to_string),
        title: ask_title(name, input, cwd),
        target,
        preview,
        more,
        detail,
        detail_cut,
        wait_secs,
        always: false,
        always_what: None,
        rest: false,
        scripts: Vec::new(),
    }
}

fn command_head(cmd: &str) -> String {
    let mut lines = cmd.lines().map(str::trim).filter(|l| !l.is_empty());
    let first = lines.next().unwrap_or("");
    let rest = lines.count();
    let mut t = cut(first, TARGET_CHARS);
    if rest > 0 {
        t.push_str(&t!(" (외 {rest}줄)", rest = rest));
    }
    t
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn 작업_폴더_안의_경로는_상대_경로로_보인다() {
        let cwd = Path::new(r"C:\Users\홍 길동\작업 폴더\서비스 가");
        assert_eq!(
            shown_path(r"C:\Users\홍 길동\작업 폴더\서비스 가\메모\보고서.md", cwd),
            r"메모\보고서.md"
        );
        assert_eq!(
            shown_path("C:/Users/홍 길동/작업 폴더/서비스 가/README.md", cwd),
            "README.md"
        );
        assert_eq!(
            shown_path(r"C:\Users\홍 길동\작업 폴더\서비스 가나\x.md", cwd),
            r"C:\Users\홍 길동\작업 폴더\서비스 가나\x.md"
        );
        assert_eq!(shown_path(r"D:\밖\파일.txt", cwd), r"D:\밖\파일.txt");
        #[cfg(windows)]
        assert_eq!(
            shown_path(r"c:\users\홍 길동\작업 폴더\서비스 가\A.md", cwd),
            "A.md"
        );
    }

    #[test]
    fn 대상에는_이_pc의_폴더가_없다() {
        let cwd = Path::new(r"C:\작업 폴더\서비스 가");
        let a = asked(
            "r1",
            None,
            "Read",
            &json!({"file_path": r"C:\회사\지식\drafts\3-심의-메모.md"}),
            cwd,
            300,
        );
        assert_eq!(
            a.target.as_deref(),
            Some("drafts/3-심의-메모.md (작업 폴더 밖)")
        );
        assert!(a.detail.contains(r"C:\회사\지식\drafts"), "{}", a.detail);
        let w = step(
            "t1",
            "Write",
            &json!({"file_path": r"C:\작업 폴더\서비스 가\drafts\3-심의-메모.md"}),
            cwd,
        );
        assert_eq!(w.target.as_deref(), Some("초안 \"심의 메모\""));
    }

    #[test]
    fn 카드_211_초안_이름의_수는_날짜와_차례_번호만_뺀다() {
        for (stem, name) in DRAFTS {
            assert_eq!(draft_name(stem), *name, "{stem}");
        }
    }

    #[test]
    fn 도구_줄은_개발자_말_없이_사람_말이다() {
        let cwd = Path::new(r"C:\작업 폴더");
        let s = step(
            "t1",
            "Read",
            &json!({"file_path": r"C:\작업 폴더\README.md"}),
            cwd,
        );
        assert_eq!(s.doing, "파일을 읽는 중");
        assert_eq!(s.done, "파일을 읽었습니다");
        assert_eq!(s.failed, "파일을 읽지 못했습니다");
        assert_eq!(s.target.as_deref(), Some("README.md"));
        assert!(s.detail.starts_with("Read · "));
        let b = step(
            "t2",
            "Bash",
            &json!({"command": "git status", "description": "바뀐 파일 보기"}),
            cwd,
        );
        assert_eq!(b.doing, "명령을 실행하는 중");
        assert_eq!(b.target.as_deref(), Some("바뀐 파일 보기"));
        assert_eq!(b.detail, "Bash · git status");
        let m = step("t3", "mcp__회사 문서__찾기", &json!({"q": "가"}), cwd);
        assert_eq!(m.target.as_deref(), Some("회사 문서 · 찾기"));
        let tool = dendra_core::law::DENDRA_TOOL;
        for (args, done, target) in [
            (
                json!(["card", "show", "1"]),
                "카드를 봤습니다",
                Some("카드 001"),
            ),
            (
                json!(["card", "check", "1", "2"]),
                "완료 조건을 체크했습니다",
                Some("카드 001 · 조건 2"),
            ),
            (
                json!(["card", "move", "12", "검토"]),
                "카드를 옮겼습니다",
                Some("카드 012 → 검토"),
            ),
            (
                json!(["card", "note", "3", "검토 결과: 맞음"]),
                "카드 기록에 적었습니다",
                Some("카드 003"),
            ),
            (
                json!(["card", "propose", "3", "가", "나"]),
                "완료 조건을 제안했습니다",
                Some("카드 003"),
            ),
            (
                json!(["curator", "rule", "끝에 '골목커피 드림'"]),
                "회사 규칙 제안을 올렸습니다",
                None,
            ),
            (json!(["ask"]), "질문함을 봤습니다", None),
            (
                json!(["ask", "answer", "tone", "존댓말"]),
                "질문에 답을 적었습니다",
                None,
            ),
            (json!(["log", "list"]), "Dendra에 물었습니다", None),
            (json!("이상한 값"), "Dendra에 물었습니다", None),
        ] {
            let d = step("t6", tool, &json!({ "args": args }), cwd);
            assert_eq!(d.done, done, "{args}");
            assert_eq!(d.target.as_deref(), target, "{args}");
            assert!(
                !d.done.contains("dndr") && !d.doing.contains("연결된"),
                "{args}"
            );
        }
        let ts = step(
            "t8",
            "ToolSearch",
            &json!({ "query": "select:mcp__dendra__dndr" }),
            cwd,
        );
        assert_eq!(
            (ts.done.as_str(), ts.target),
            ("쓸 도구를 준비했습니다", None)
        );
        let long = step(
            "t7",
            tool,
            &json!({ "args": ["card", "move", "1", "아주 긴 상태 낱말이 여기에 들어옴"] }),
            cwd,
        );
        assert_eq!(long.target.as_deref(), Some("카드 001"));
        let t = step("t4", "TodoWrite", &json!({"todos": []}), cwd);
        assert_eq!(t.target, None);
        let u = step("t5", "새도구", &json!({}), cwd);
        assert_eq!(u.doing, "도구를 쓰는 중");
        assert_eq!(u.target.as_deref(), Some("새도구"));
        for x in [&s, &b, &m, &t, &u] {
            for w in [&x.doing, &x.done, &x.failed] {
                assert!(!w.contains('[') && !w.contains("도구:"), "{w}");
            }
        }
    }

    #[test]
    fn 허락_요청은_요약과_바뀔_줄을_보이고_명령줄은_접는다() {
        let cwd = Path::new(r"C:\작업 폴더\서비스 가");
        let a = asked(
            "r1",
            Some("toolu_1"),
            "Edit",
            &json!({"file_path": r"C:\작업 폴더\서비스 가\보고서.md", "old_string": "가\n나", "new_string": "다"}),
            cwd,
            300,
        );
        assert_eq!(a.title, "파일을 고치려 합니다");
        assert_eq!(a.target.as_deref(), Some("보고서.md"));
        let ks: Vec<(&str, &str)> = a.preview.iter().map(|l| (l.k, l.s.as_str())).collect();
        assert_eq!(ks, [("-", "가"), ("-", "나"), ("+", "다")]);
        assert_eq!(a.more, 0);
        assert_eq!(a.wait_secs, 300);

        let long: String = (0..PREVIEW_MAX + 30).map(|i| format!("줄 {i}\n")).collect();
        let w = asked(
            "r2",
            None,
            "Write",
            &json!({"file_path": cwd.join("새 파일.txt"), "content": long}),
            cwd,
            300,
        );
        assert_eq!(w.title, "파일을 만들려 합니다");
        #[cfg(windows)]
        {
            let at = std::time::Instant::now();
            for p in [r"\\192.0.2.1\공유\실린 글.txt", r"D:\없는 폴더\새 파일.txt"] {
                let title = ask_title("Write", &json!({ "file_path": p }), cwd);
                assert_eq!(title, "작업 폴더 밖의 파일을 쓰려 합니다");
            }
            assert!(at.elapsed() < std::time::Duration::from_secs(2));
        }
        assert_eq!(w.preview.len(), PREVIEW_MAX);
        assert_eq!(w.more, 30);
        assert_eq!(
            w.preview[PREVIEW_MAX - 1].s,
            format!("줄 {}", PREVIEW_MAX - 1)
        );
        let path = cwd.join("새 파일.txt");
        assert_eq!(w.detail, format!("Write · {}", path.display()));

        let b = asked(
            "r3",
            None,
            "Bash",
            &json!({"command": "rm -rf 빌드", "description": "빌드 폴더 지우기"}),
            cwd,
            300,
        );
        assert_eq!(b.title, "명령을 실행하려 합니다");
        assert_eq!(b.target.as_deref(), Some("rm -rf 빌드"));
        assert!(!b.detail_cut);
        assert!(b.preview.is_empty());
        assert_eq!(b.detail, "Bash · rm -rf 빌드");
        let c = asked("r4", None, "Bash", &json!({"command": "dir"}), cwd, 300);
        assert_eq!(c.target.as_deref(), Some("dir"));
        let long = format!("\n  cd \"C:\\작업 폴더\"\n{}\nexit", "echo 가".repeat(600));
        let d = asked(
            "r5",
            None,
            "PowerShell",
            &json!({"command": long, "description": "안전한 일"}),
            cwd,
            300,
        );
        assert_eq!(d.target.as_deref(), Some(r#"cd "C:\작업 폴더" (외 2줄)"#));
        assert!(d.detail_cut);
        assert!(
            d.detail.ends_with("(잘림: 너무 길어 앞부분만 보입니다)"),
            "{}",
            d.detail
        );
    }

    #[test]
    fn 영어_화면_말에서_도구_줄과_허락_요청은_영어다() {
        dendra_core::lang::with(dendra_core::lang::Lang::En, || {
            let s = step("t1", "Read", &json!({"file_path": "a.txt"}), Path::new("."));
            assert_eq!(
                (s.doing.as_str(), s.done.as_str(), s.failed.as_str()),
                ("Reading file", "Read file", "Could not read file")
            );
            let s = step("t2", "Unknown", &json!({}), Path::new("."));
            assert_eq!(s.doing, "Using a tool");
            let a = asked(
                "r1",
                None,
                "Edit",
                &json!({"file_path": "a.txt", "old_string": "x", "new_string": "y"}),
                Path::new("."),
                60,
            );
            assert_eq!(a.title, "Wants to edit a file");
            assert_eq!(command_head("a\nb\nc"), "a (+2 more lines)");
            let (d, cut) = detail_cut("Bash", &json!({"command": "x".repeat(3000)}));
            assert!(cut);
            assert!(
                d.ends_with("(cut: too long, only the start is shown)"),
                "{d}"
            );
            let (d, _) = detail_cut("Unknown", &json!({"content": "abc"}));
            assert!(d.contains("(3 chars)"), "{d}");
        });
    }
}

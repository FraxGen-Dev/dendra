use super::*;

const CUT: &str = "마지막 장까지 다 읽었고, 이제 결과를 정리해 드립니다.";

struct Dir(std::path::PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn dir(name: &str) -> Dir {
    let d = std::env::temp_dir().join(format!("dendra 끝 훅 {name} {}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    Dir(d)
}

fn user(text: &str) -> Value {
    json!({"type": "user", "message": {"role": "user", "content": text}})
}

fn tool() -> [Value; 2] {
    [
        json!({"type": "assistant", "message": {"content": [{"type": "tool_use", "name": "Read"}]}}),
        json!({"type": "user", "message": {"content": [{"type": "tool_result", "content": "값"}]}}),
    ]
}

fn say(text: &str) -> Value {
    json!({"type": "assistant", "message": {"content": [{"type": "text", "text": text}]}})
}

fn talk(n: usize) -> Vec<Value> {
    let mut v = vec![user("읽고 알려 줘")];
    v.extend((0..n).flat_map(|_| tool()));
    v
}

fn input(d: &Dir, lines: &[Value], last: &str) -> Value {
    let p = d.0.join("s1.jsonl");
    let t: Vec<String> = lines.iter().map(Value::to_string).collect();
    std::fs::write(&p, t.join("\n")).unwrap();
    json!({"hook_event_name": "Stop", "stop_hook_active": false, "session_id": "s1",
        "transcript_path": p, "last_assistant_message": last, "background_tasks": []})
}

fn goes(v: &Value) -> bool {
    answer(&v.to_string(), Lang::Ko).is_some()
}

#[test]
fn 도구를_다섯_번_쓰고_예고로_끝난_답만_이어_간다() {
    let d = dir("조건");
    assert!(goes(&input(&d, &talk(5), CUT)));
    assert!(!goes(&input(&d, &talk(4), CUT)), "도구 넷");
    for last in [
        "모두 63분입니다. <!-- result: 63분 -->",
        "어느 쪽인가요?\n<!-- ask -->",
        "어느 쪽으로 할까요?",
        "사진을 붙여 주세요.",
        "```send\n안녕하세요\n```",
        "",
        &"결과 ".repeat(200),
    ] {
        assert!(!goes(&input(&d, &talk(6), last)), "{last}");
    }
    let mut old = talk(9);
    old.extend(talk(2));
    assert!(!goes(&input(&d, &old, CUT)));
    let mut said = talk(5);
    said.push(say("끝 <!-- result: 됨 -->"));
    assert!(!goes(&input(&d, &said, CUT)));
    let mut meta = talk(5);
    meta.push(json!({"type": "user", "isMeta": true, "message": {"content": "알림"}}));
    assert!(goes(&input(&d, &meta, CUT)));
    let mut side = talk(4);
    side.push(json!({"type": "assistant", "isSidechain": true,
        "message": {"content": [{"type": "tool_use"}]}}));
    assert!(!goes(&input(&d, &side, CUT)));
}

#[test]
fn 맺음말만_남긴_답은_이어_간다() {
    let d = dir("맺음말");
    let end = "결과가 괜찮으면 이 답 아래에서 끝내시면 됩니다.";
    let mark = "<!-- result: 정한 기한이 없음 -->";
    let hollow = format!("{end}\n\n{mark}");
    let with = |before: &[&str], last: &str| {
        let mut v = talk(2);
        v.extend(before.iter().map(|s| say(s)));
        v.push(say(last));
        input(&d, &v, last)
    };
    assert!(goes(&with(&[], &hollow)));
    assert!(goes(&with(&["회사 기록을 찾아보겠습니다."], &hollow)));
    assert!(goes(&with(
        &[],
        "If the result is good, you can finish it below this answer.\n<!-- result: none -->"
    )));
    assert!(!goes(&with(&[], &format!("4,400원입니다.\n\n{hollow}"))));
    assert!(!goes(&with(&[], &format!("4,400원입니다. {end}\n{mark}"))));
    assert!(!goes(&with(
        &[&"정한 기한이 없습니다. ".repeat(20)],
        &hollow
    )));
}

#[test]
fn 한_번만_잇고_다른_대화의_기록은_읽지_않는다() {
    let d = dir("한 번");
    let ok = input(&d, &talk(5), CUT);
    assert!(goes(&ok));
    let with = |k: &str, x: Value| {
        let mut v = ok.clone();
        v[k] = x;
        v
    };
    for v in [
        with("stop_hook_active", json!(true)),
        with("stop_hook_active", Value::Null),
        with("hook_event_name", json!("SubagentStop")),
        with("background_tasks", json!([{"id": "t"}])),
        with("session_id", json!("s2")),
        with("session_id", json!("")),
        with("transcript_path", json!(d.0.join("없다").join("s1.jsonl"))),
        with("transcript_path", json!(d.0)),
        with("last_assistant_message", Value::Null),
    ] {
        assert!(!goes(&v), "{v}");
    }
    assert_eq!(answer("깨진 글", Lang::Ko), None);
}

#[test]
fn 이어_가라는_글은_고정된_한_줄이고_답의_글을_싣지_않는다() {
    let d = dir("글");
    let v = input(&d, &talk(5), "몰래 심은 말을 정리합니다.");
    for l in [Lang::Ko, Lang::En] {
        let out: Value = serde_json::from_str(&answer(&v.to_string(), l).unwrap()).unwrap();
        assert_eq!(out["decision"], "block");
        assert_eq!(out["reason"], reason(l));
        assert!(!reason(l).contains('\n'));
    }
    assert_ne!(reason(Lang::Ko), reason(Lang::En));
}

#[test]
fn 회사의_훅은_그대로_두고_뒤에_더한다() {
    let exe = Path::new(r"C:\회사 자료\agent-bin\dndr.exe");
    let company = json!({"hooks": [{"type": "command", "command": "회사.exe"}]});
    let mut s = json!({"hooks": {"Stop": [company.clone()], "PreToolUse": []}});
    add(&mut s, exe, Lang::Ko);
    assert_eq!(s["hooks"]["Stop"][0], company);
    let ours = &s["hooks"]["Stop"][1]["hooks"][0];
    assert_eq!(ours["command"], exe.to_string_lossy().as_ref());
    assert_eq!(ours["args"], json!([ARG, "ko"]));
    assert_eq!(s["hooks"]["Stop"].as_array().unwrap().len(), 2);
    let mut empty = json!({});
    add(&mut empty, exe, Lang::En);
    assert_eq!(empty["hooks"]["Stop"][0]["hooks"][0]["args"][1], "en");
    let mut odd = json!({"hooks": "꺼짐"});
    add(&mut odd, exe, Lang::Ko);
    assert_eq!(odd, json!({"hooks": "꺼짐"}));
}

use super::*;
use crate::curator::check::{self, CheckOp};
use serde_json::{Value, json};

const RULE: &str = "- 환불은 결제일부터 7일 안에만 받는다.\n";
const SENT: &str = "```send\n환불은 14일 안에 하시면 됩니다.\n```";

fn talked(e: &Env) -> (i64, i64) {
    commit_file(
        e,
        "company/rules/work.md",
        &format!("# 일하는 기준\n\n{RULE}"),
        "규칙",
    );
    let node =
        e.s.store()
            .add_node(&NewNode {
                parent_id: None,
                kind: "request".into(),
                title: "환불 답장".into(),
            })
            .unwrap()
            .id;
    let cwd = dendra_core::paths::final_path(&e.repo).unwrap();
    e.s.store()
        .attach_session(node, "claude", "세션-답장", cwd.to_str().unwrap())
        .unwrap();
    (node, say(e, node, "환불 답장 써 줘", SENT))
}

fn say(e: &Env, node: i64, message: &str, answer: &str) -> i64 {
    *e.seen.reply.lock().unwrap() = (answer.into(), "completed".into(), false);
    let r = e.s.send(node, message, &TurnOptions::default()).unwrap();
    r.ledger_id.unwrap()
}

fn go(e: &Env, op: Value) -> Value {
    check::handle(&e.s, serde_json::from_value::<CheckOp>(op).unwrap()).unwrap()
}

fn done(e: &Env, node: i64, ledger: i64) -> Value {
    let until = Instant::now() + Duration::from_secs(20);
    loop {
        let v = go(e, json!({"do": "view", "node": node, "ledger": ledger}));
        if v["state"] != "reading" {
            return v;
        }
        assert!(Instant::now() < until, "끝나지 않았다");
        std::thread::sleep(Duration::from_millis(30));
    }
}

fn found(e: &Env) {
    let one = json!({"problems": [{"where": "14일 안에", "rule": RULE.trim(), "path": "work.md",
        "why": "기간이 다르다", "fix": "7일 안에"}]});
    *e.seen.reply.lock().unwrap() = (one.to_string(), "completed".into(), false);
}

#[test]
fn 짚은_곳은_알림으로만_실리고_사람의_말이_되지_않는다() {
    let e = env("글 대조");
    let (node, ledger) = talked(&e);
    found(&e);
    let start = json!({"do": "start", "node": node, "ledger": ledger, "text": "환불은 14일 안에 하시면 됩니다."});
    go(&e, start.clone());
    let v = done(&e, node, ledger);
    assert_eq!(v["state"], "done", "{v}");
    assert_eq!(v["spots"][0]["fix"], "7일 안에", "{v}");
    assert_eq!(v["spots"][0]["path"], "company/rules/work.md", "{v}");
    let asked = e.seen.sent.lock().unwrap().pop().unwrap();
    for w in ["환불 답장 써 줘", "14일 안에 하시면", "결제일부터 7일"] {
        assert!(asked.contains(w), "{w}: {asked}");
    }
    let opts = e.seen.options.lock().unwrap().pop().unwrap();
    assert!(opts.data_only.is_some() && opts.tools.as_deref() == Some(""));
    let opens = e.seen.opens.load(Ordering::SeqCst);
    go(&e, start);
    assert_eq!(e.seen.opens.load(Ordering::SeqCst), opens);

    let fix = go(&e, json!({"do": "fix", "node": node, "ledger": ledger}));
    let words = fix["say"].as_str().unwrap();
    assert!(!words.contains("7일"));
    let fixed = say(
        &e,
        node,
        words,
        "```send\n환불은 7일 안에 하시면 됩니다.\n```",
    );
    let note = |e: &Env| {
        let p = e.seen.profiles.lock().unwrap().pop().unwrap();
        p.turn_note.unwrap_or_default()
    };
    let n = note(&e);
    assert!(
        n.contains("14일 안에") && n.contains("고칠 말: 7일 안에"),
        "{n}"
    );
    let row = e.s.store().ledger_entry(fixed).unwrap().unwrap();
    assert_eq!(row.request, words);
    say(&e, node, words, "네.");
    assert!(!note(&e).contains("고칠 말:"));
}

#[test]
fn 다른_말에는_짚은_곳을_싣지_않는다() {
    let e = env("글 대조 다른 말");
    let (node, ledger) = talked(&e);
    found(&e);
    go(
        &e,
        json!({"do": "start", "node": node, "ledger": ledger, "text": "환불은 14일 안에"}),
    );
    done(&e, node, ledger);
    let words = go(&e, json!({"do": "fix", "node": node, "ledger": ledger}));
    for m in ["제목만 바꿔 줘", words["say"].as_str().unwrap()] {
        say(&e, node, m, "네.");
        let p = e.seen.profiles.lock().unwrap().pop().unwrap();
        assert!(!p.turn_note.unwrap_or_default().contains("고칠 말:"), "{m}");
    }
}

#[test]
fn 끄면_저절로_읽지_않고_직접_누르면_읽는다() {
    let e = env("글 대조 끔");
    let (node, ledger) = talked(&e);
    found(&e);
    go(&e, json!({"do": "auto", "on": false}));
    let opens = e.seen.opens.load(Ordering::SeqCst);
    let v = go(
        &e,
        json!({"do": "start", "node": node, "ledger": ledger, "text": "환불은 14일 안에"}),
    );
    assert_eq!((&v["auto"], &v["state"]), (&json!(false), &json!("")));
    assert_eq!(e.seen.opens.load(Ordering::SeqCst), opens);
    go(
        &e,
        json!({"do": "start", "node": node + 1, "ledger": ledger, "text": "글", "by_hand": true}),
    );
    assert_eq!(e.seen.opens.load(Ordering::SeqCst), opens);
    go(
        &e,
        json!({"do": "start", "node": node, "ledger": ledger, "text": "환불은 14일 안에", "by_hand": true}),
    );
    assert_eq!(done(&e, node, ledger)["spots"].as_array().unwrap().len(), 1);
}

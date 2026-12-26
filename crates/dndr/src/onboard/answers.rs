//! ```json
//! {
//!   "answers": {
//!     "business_kinds": ["frontend", "backend", "mobile"],
//!   }
//! }
//! ```

use std::collections::BTreeSet;

use dendra_core::t;
use serde_json::Value;

use super::flow::{Entry, Flow, Reply, Step};
use super::spec::Form;

pub struct AnswerFile {
    pub repo: Option<String>,
    pub answers: serde_json::Map<String, Value>,
}

pub fn parse(text: &str) -> Result<AnswerFile, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let v: Value =
        serde_json::from_str(text).map_err(|e| t!("답 파일이 JSON이 아닙니다: {e}", e = e))?;
    let Value::Object(mut o) = v else {
        return Err(t!("답 파일은 JSON 객체여야 합니다.").into());
    };
    o.remove("about");
    let repo = match o.remove("repo") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s),
        Some(_) => return Err(t!("답 파일의 repo는 글이어야 합니다.").into()),
    };
    let answers = match o.remove("answers") {
        Some(Value::Object(a)) => a,
        _ => return Err(t!("답 파일에 answers 객체가 없습니다.").into()),
    };
    if let Some(k) = o.keys().next() {
        return Err(t!("답 파일에 알 수 없는 열쇠가 있습니다: {k}", k = k));
    }
    Ok(AnswerFile { repo, answers })
}

pub fn run(flow: &mut Flow, file: &AnswerFile) -> Result<(), String> {
    let spec = flow.spec;
    if let Some(l) = &mut flow.limit {
        for (k, v) in &file.answers {
            let group = spec.question(k).is_some_and(|q| q.form == Form::Group);
            match v {
                Value::Array(items) if group => {
                    l.insert(format!("{k}.more"));
                    for (i, it) in items.iter().enumerate() {
                        if let Value::Object(o) = it {
                            l.extend(o.keys().map(|f| format!("{k}.{i}.{f}")));
                        }
                    }
                }
                _ => {
                    l.insert(k.clone());
                }
            }
        }
    }
    let mut used: BTreeSet<String> = BTreeSet::new();
    let mut guard = 0;
    while let Some(step) = flow.next_step() {
        guard += 1;
        if guard > 10_000 {
            return Err(t!("답 파일로 흐름을 끝내지 못했습니다(되풀이가 끝나지 않음).").into());
        }
        let reply = reply_for(flow, &step, file, &mut used)?;
        flow.answer(&step, reply)
            .map_err(|e| format!("{}: {e}", where_(flow, &step)))?;
    }
    let unused: Vec<&String> = file.answers.keys().filter(|k| !used.contains(*k)).collect();
    if !unused.is_empty() {
        return Err(t!(
            "답 파일에 묻지 않은 질문의 답이 있습니다: {ids}. 끌어내는 칸이거나 조건에 맞지 않아 묻지 않는 질문입니다.",
            ids = unused
                .iter()
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    Ok(())
}

fn where_(flow: &Flow, step: &Step) -> String {
    match step {
        Step::More(top) => t!("{id}(더 넣기)", id = flow.spec.questions[*top].id),
        Step::Ask(at) => {
            let top = &flow.spec.questions[at.top];
            match (at.item, at.field) {
                (Some(i), Some(f)) => format!("{}[{i}].{}", top.id, top.fields[f].id),
                _ => top.id.clone(),
            }
        }
    }
}

pub(crate) fn reply_for(
    flow: &Flow,
    step: &Step,
    file: &AnswerFile,
    used: &mut BTreeSet<String>,
) -> Result<Reply, String> {
    let (value, entries) = match step {
        Step::More(top) => {
            let q = &flow.spec.questions[*top];
            let n = match file.answers.get(&q.id) {
                Some(Value::Array(a)) => a.len(),
                _ => 0,
            };
            let have = match flow.answers.get(&q.id).map(|a| &a.val) {
                Some(super::flow::Val::Group(g)) => g.items.len(),
                _ => 0,
            };
            return Ok(Reply::More(have < n));
        }
        Step::Ask(at) => {
            let top = &flow.spec.questions[at.top];
            used.insert(top.id.clone());
            let v = match (at.item, at.field) {
                (Some(i), Some(f)) => {
                    let field = &top.fields[f].id;
                    match file.answers.get(&top.id) {
                        Some(Value::Array(items)) => items
                            .get(i)
                            .and_then(|x| x.get(field))
                            .cloned()
                            .ok_or_else(|| {
                                t!("답 파일에 {at}가 없습니다.", at = where_(flow, step))
                            })?,
                        _ => {
                            return Err(t!(
                                "답 파일의 {id}는 항목마다 객체 하나인 배열이어야 합니다.",
                                id = top.id
                            ));
                        }
                    }
                }
                _ => file.answers.get(&top.id).cloned().ok_or_else(|| {
                    t!(
                        "답 파일에 {id}의 답이 없습니다: {ask}",
                        id = top.id,
                        ask = top.ask
                    )
                })?,
            };
            (v, flow.entries(step))
        }
    };
    let undecided = |s: &str| {
        let allowed = entries.iter().any(|e| matches!(e, Entry::Undecided(_)));
        entries
            .iter()
            .any(|e| matches!(e, Entry::Undecided(u) if u == s))
            || (allowed
                && UNDECIDED_WORDS
                    .iter()
                    .any(|w| s.trim().eq_ignore_ascii_case(w)))
    };
    let q = match step {
        Step::Ask(at) => flow.question(*at),
        Step::More(_) => unreachable!(),
    };
    match (&value, q.form) {
        (Value::String(s), _) if undecided(s) => Ok(Reply::Undecided),
        (Value::String(s), Form::Text) => {
            if entries.iter().any(|e| matches!(e, Entry::Skip(_)))
                && (s == "건너뛰기" || s.trim().eq_ignore_ascii_case("skip"))
            {
                return Ok(Reply::Skip);
            }
            Ok(Reply::Text(s.clone()))
        }
        (Value::String(s), Form::Person) => Ok(Reply::Name(s.clone())),
        (Value::String(s), Form::Choice) => choose(flow, q, s).map(|(id, t)| Reply::Choice(id, t)),
        (Value::Array(a), Form::Multi) => {
            let mut ids = Vec::new();
            for x in a {
                let Value::String(s) = x else {
                    return Err(t!("{id}: 보기는 글이어야 합니다.", id = q.id));
                };
                let (id, t) = choose(flow, q, s)?;
                ids.push(t.unwrap_or(id));
            }
            Ok(Reply::Multi(ids))
        }
        (Value::String(s), Form::Multi) => {
            let (id, t) = choose(flow, q, s)?;
            Ok(Reply::Multi(vec![t.unwrap_or(id)]))
        }
        _ => Err(t!(
            "{id}: 답의 꼴이 맞지 않습니다: {value}",
            id = q.id,
            value = value
        )),
    }
}

pub const UNDECIDED_WORDS: [&str; 4] = ["미정", "나중에", "TBD", "later"];

fn choose(
    flow: &Flow,
    q: &super::spec::Question,
    s: &str,
) -> Result<(String, Option<String>), String> {
    for o in &q.options {
        if !o.custom
            && (o.id == s
                || o.label == s
                || flow.spec.option_text(o, &flow.answers, &flow.ctx) == s)
        {
            return Ok((o.id.clone(), None));
        }
    }
    match q.options.iter().find(|o| o.custom) {
        Some(o) => Ok((o.id.clone(), Some(s.to_string()))),
        None => Err(t!(
            "{id}: 없는 보기입니다: {s}. 보기: {ids}",
            id = q.id,
            s = s,
            ids = q
                .options
                .iter()
                .map(|o| o.id.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

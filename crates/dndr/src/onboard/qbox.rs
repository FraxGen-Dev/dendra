use std::collections::BTreeMap;
use std::path::Path;

use dendra_core::proto::ask::{AskItem, AskPending, AskView};
use dendra_core::{t, t_in};
use serde_json::Value;

use super::answers::{AnswerFile, UNDECIDED_WORDS, reply_for};
use super::flow::{Ans, Answers, Ctx, Flow, Reply, Scope, Step, Val, ans_text, eval, item_label};
use super::repo::{self, Proposal, Record, Stamp};
use super::spec::{Form, Question, Sensitive, Spec};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Key {
    Top(usize),
    Field(usize, usize, usize),
    More(usize),
}

fn parse_key(spec: &Spec, id: &str) -> Option<Key> {
    let mut parts = id.splitn(3, '.');
    let top = parts.next()?;
    let ti = spec.questions.iter().position(|q| q.id == top)?;
    let q = &spec.questions[ti];
    match (parts.next(), parts.next()) {
        (None, None) if q.form == Form::Group => Some(Key::More(ti)),
        (None, None) if q.form != Form::Derived => Some(Key::Top(ti)),
        (Some(i), Some(f)) if q.form == Form::Group => {
            if i.is_empty()
                || !i.bytes().all(|b| b.is_ascii_digit())
                || (i.len() > 1 && i.starts_with('0'))
            {
                return None;
            }
            let ii = i.parse::<usize>().ok()?;
            let fi = q.fields.iter().position(|x| x.id == f)?;
            Some(Key::Field(ti, ii, fi))
        }
        _ => None,
    }
}

pub fn sensitivity(spec: &Spec, id: &str) -> Option<Option<Sensitive>> {
    Some(match parse_key(spec, id)? {
        Key::Top(t) | Key::More(t) => spec.questions[t].sensitive,
        Key::Field(t, _, f) => spec.questions[t].fields[f]
            .sensitive
            .or(spec.questions[t].sensitive),
    })
}

pub fn sensitive(spec: &Spec, id: &str) -> bool {
    !matches!(sensitivity(spec, id), Some(None))
}

fn group(answers: &Answers, id: &str) -> Option<super::flow::Group> {
    match answers.get(id).map(|a| &a.val) {
        Some(Val::Group(g)) => Some(g.clone()),
        _ => None,
    }
}

fn open(a: Option<&Ans>) -> bool {
    a.is_none_or(|a| a.later || a.val == Val::Undecided || a.est)
}

fn form_name(f: Form) -> &'static str {
    match f {
        Form::Text => "text",
        Form::Choice => "choice",
        Form::Multi => "multi",
        Form::Person => "person",
        Form::Group => "group",
        Form::Derived => "derived",
    }
}

fn people(answers: &Answers) -> Vec<String> {
    match group(answers, "people") {
        Some(g) => g
            .items
            .iter()
            .filter_map(|i| match i.get("name").map(|a| &a.val) {
                Some(Val::Text(t)) => Some(t.clone()),
                _ => None,
            })
            .collect(),
        None => Vec::new(),
    }
}

fn sensitive_values(spec: &Spec, answers: &Answers) -> BTreeMap<String, String> {
    fn norm(a: Option<&Ans>) -> String {
        match a.map(|a| &a.val) {
            None | Some(Val::Undecided) => "미정".into(),
            Some(v) => format!("{v:?}"),
        }
    }
    let mut out = BTreeMap::new();
    for q in &spec.questions {
        let a = answers.get(&q.id);
        if q.form != Form::Group {
            if q.sensitive.is_some() {
                out.insert(q.id.clone(), norm(a));
            }
            continue;
        }
        let items = match a.map(|a| &a.val) {
            Some(Val::Group(g)) => g.items.clone(),
            _ => Vec::new(),
        };
        if q.sensitive.is_some() {
            out.insert(q.id.clone(), items.len().to_string());
        }
        for (i, it) in items.iter().enumerate() {
            for f in &q.fields {
                if f.sensitive.or(q.sensitive).is_some() {
                    out.insert(format!("{}.{i}.{}", q.id, f.id), norm(it.get(&f.id)));
                }
            }
        }
    }
    out
}

pub fn sensitive_changes(spec: &Spec, before: &Answers, after: &Answers) -> Vec<String> {
    let (b, a) = (
        sensitive_values(spec, before),
        sensitive_values(spec, after),
    );
    let mut keys: Vec<&String> = b.keys().chain(a.keys()).collect();
    keys.sort();
    keys.dedup();
    keys.into_iter()
        .filter(|k| b.get(*k) != a.get(*k))
        .cloned()
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn item(
    spec: &Spec,
    rec: &Record,
    ctx: &Ctx,
    id: String,
    title: String,
    q: &Question,
    a: Option<&Ans>,
    sc: &Scope,
) -> AskItem {
    let options = match q.form {
        Form::Choice | Form::Multi => q
            .options
            .iter()
            .filter(|o| !o.custom && o.when.as_ref().is_none_or(|w| eval(spec, w, sc)))
            .map(|o| (o.id.clone(), o.label.clone()))
            .collect(),
        Form::Person => people(sc.top).into_iter().map(|n| (n.clone(), n)).collect(),
        _ => Vec::new(),
    };
    let stamp = rec.who.get(&id);
    AskItem {
        ask: super::flow::tidy(
            spec,
            &q.ask.replace("{item}", sc.item_label.unwrap_or_default()),
        ),
        id,
        title,
        value: a.map(|a| ans_text(spec, a, sc, ctx, true)),
        estimated: a.is_some_and(|a| a.est),
        sensitive: q.sensitive.map(|s| s.id().to_string()),
        form: form_name(q.form).into(),
        options,
        custom: matches!(q.form, Form::Choice | Form::Multi)
            .then(|| q.options.iter().find(|o| o.custom).map(|o| o.label.clone()))
            .flatten(),
        undecided_ok: q.undecided.allowed,
        by: stamp.map(|s| s.by.clone()),
        at: stamp.map(|s| s.at.clone()),
    }
}

fn shown(q: &AskItem, value: &str) -> String {
    if q.options.is_empty() {
        return value.to_string();
    }
    value
        .split(',')
        .map(|v| {
            let v = v.trim();
            q.options
                .iter()
                .find(|(id, _)| id == v)
                .map_or(v, |(_, label)| label.as_str())
        })
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn view(spec: &Spec, rec: &Record) -> AskView {
    let ctx = Ctx {
        repo_path: rec.repo_path.clone(),
    };
    let answers = &rec.answers;
    let top = Scope::top(answers);
    let mut v = AskView::default();
    for q in &spec.questions {
        if q.form == Form::Derived || !q.when.as_ref().is_none_or(|w| eval(spec, w, &top)) {
            continue;
        }
        if q.form != Form::Group {
            let a = answers.get(&q.id);
            let it = item(spec, rec, &ctx, q.id.clone(), q.short(), q, a, &top);
            if open(a) {
                v.open.push(it);
            } else {
                v.answered.push(it);
            }
            continue;
        }
        let g = group(answers, &q.id).unwrap_or_default();
        for (ii, it) in g.items.iter().enumerate() {
            let label = item_label(it);
            let sc = Scope {
                top: answers,
                item: Some(it),
                item_label: label.as_deref(),
            };
            for f in &q.fields {
                if !f.when.as_ref().is_none_or(|w| eval(spec, w, &sc)) {
                    continue;
                }
                let a = it.get(&f.id);
                let name = label
                    .clone()
                    .unwrap_or_else(|| format!("{} {}", q.item, ii + 1));
                let mut x = item(
                    spec,
                    rec,
                    &ctx,
                    format!("{}.{ii}.{}", q.id, f.id),
                    format!("{name} · {}", f.short()),
                    f,
                    a,
                    &sc,
                );
                if x.sensitive.is_none() {
                    x.sensitive = q.sensitive.map(|s| s.id().to_string());
                }
                if open(a) {
                    v.open.push(x);
                } else {
                    v.answered.push(x);
                }
            }
        }
        let repeat = q.repeat.as_ref();
        let solo = repeat
            .and_then(|r| r.solo_when.as_ref())
            .is_some_and(|c| eval(spec, c, &top));
        if repeat.is_some_and(|r| r.each.is_none() && r.more.is_some()) && !solo {
            let stamp = rec.who.get(&q.id);
            let first = q.fields.first();
            let l = spec.lang();
            let x = AskItem {
                id: q.id.clone(),
                title: t_in!(l, "{item} 더 넣기", item = q.item),
                ask: t_in!(
                    l,
                    "{item}을(를) 더 넣습니까? 넣으려면 {field}을(를) 적고, 다 넣었으면 \"다 넣었다\"를 고르십시오.",
                    item = q.item,
                    field = first.map_or(t_in!(l, "이름").to_string(), |f| f.short())
                ),
                value: Some(t_in!(l, "{n}개", n = g.items.len())),
                estimated: false,
                sensitive: q.sensitive.map(|s| s.id().to_string()),
                form: "group".into(),
                options: vec![("done".into(), t_in!(l, "다 넣었다").into())],
                custom: None,
                undecided_ok: false,
                by: stamp.map(|s| s.by.clone()),
                at: stamp.map(|s| s.at.clone()),
            };
            if g.done {
                v.answered.push(x);
            } else {
                v.open.push(x);
            }
        }
    }
    for p in &rec.pending {
        let found = v.open.iter().chain(&v.answered).find(|x| x.id == p.id);
        v.pending.push(AskPending {
            no: p.no,
            id: p.id.clone(),
            title: found.map_or(p.id.clone(), |x| x.title.clone()),
            ask: found.map_or(String::new(), |x| x.ask.clone()),
            value: found.map_or(p.value.clone(), |x| shown(x, &p.value)),
            current: found.and_then(|x| x.value.clone()),
            sensitive: sensitivity(spec, &p.id)
                .flatten()
                .map(|s| s.id().to_string()),
            by: p.by.clone(),
            at: p.at.clone(),
        });
    }
    v
}

fn file_value(form: Form, value: &str) -> Value {
    let v = value.trim();
    if form == Form::Multi && !UNDECIDED_WORDS.iter().any(|w| v.eq_ignore_ascii_case(w)) {
        return Value::Array(
            v.split([',', '、'])
                .map(|x| Value::String(x.trim().to_string()))
                .filter(|x| x.as_str() != Some(""))
                .collect(),
        );
    }
    Value::String(v.to_string())
}

fn strip(answers: &mut Answers) {
    answers.retain(|_, a| !a.derived && !a.later);
    for a in answers.values_mut() {
        if let Val::Group(g) = &mut a.val {
            for it in &mut g.items {
                it.retain(|_, a| !a.derived && !a.later);
            }
        }
    }
}

pub fn apply(spec: &Spec, rec: &Record, id: &str, value: &str) -> Result<Answers, String> {
    let key = parse_key(spec, id).ok_or_else(|| t!("질문함에 없는 질문입니다: {id}", id = id))?;
    let value = value.trim();
    if value.is_empty() {
        return Err(t!("답이 비어 있습니다.").into());
    }
    if value.contains(['\n', '\r']) {
        return Err(t!("답은 한 줄로 적으십시오.").into());
    }
    let mut answers = rec.answers.clone();
    strip(&mut answers);
    let mut flow = Flow::with(spec, answers).limited(std::iter::empty());
    flow.ctx.repo_path = rec.repo_path.clone();
    while flow.next_step().is_some() {}
    let top = Scope::top(&flow.answers);
    match key {
        Key::Top(t) => {
            let q = &spec.questions[t];
            if !q.when.as_ref().is_none_or(|w| eval(spec, w, &top)) {
                return Err(t!("지금 답에서는 묻지 않는 질문입니다: {id}", id = id));
            }
            flow.answers.remove(&q.id);
            let file = AnswerFile {
                repo: None,
                answers: [(q.id.clone(), file_value(q.form, value))]
                    .into_iter()
                    .collect(),
            };
            let step = Step::Ask(super::flow::At {
                top: t,
                item: None,
                field: None,
            });
            answer_step(&mut flow, &step, &file)?;
        }
        Key::Field(t, ii, fi) => {
            let q = &spec.questions[t];
            let g = group(&flow.answers, &q.id).unwrap_or_default();
            if ii >= g.items.len() {
                return Err(t!(
                    "{item} {no}이(가) 없습니다: {id}",
                    item = q.item,
                    no = ii + 1,
                    id = id
                ));
            }
            let f = &q.fields[fi];
            if let Some(Val::Group(g)) = flow.answers.get_mut(&q.id).map(|a| &mut a.val) {
                g.items[ii].remove(&f.id);
            }
            let mut items = vec![Value::Object(Default::default()); ii + 1];
            items[ii] = Value::Object(
                [(f.id.clone(), file_value(f.form, value))]
                    .into_iter()
                    .collect(),
            );
            let file = AnswerFile {
                repo: None,
                answers: [(q.id.clone(), Value::Array(items))].into_iter().collect(),
            };
            let step = Step::Ask(super::flow::At {
                top: t,
                item: Some(ii),
                field: Some(fi),
            });
            answer_step(&mut flow, &step, &file)?;
        }
        Key::More(t) => {
            let q = &spec.questions[t];
            if !q.when.as_ref().is_none_or(|w| eval(spec, w, &top)) {
                return Err(t!("지금 답에서는 묻지 않는 질문입니다: {id}", id = id));
            }
            if MORE_DONE.iter().any(|w| value.eq_ignore_ascii_case(w)) {
                let mut g = group(&flow.answers, &q.id).unwrap_or_default();
                g.done = true;
                flow.answers.insert(q.id.clone(), Ans::new(Val::Group(g)));
            } else {
                let mut g = group(&flow.answers, &q.id).unwrap_or_default();
                let n = g.items.len();
                g.items.push(Answers::new());
                g.done = false;
                flow.answers.insert(q.id.clone(), Ans::new(Val::Group(g)));
                let first = q.fields.first().ok_or(t!("칸이 없는 묶음입니다."))?;
                let mut items = vec![Value::Object(Default::default()); n + 1];
                items[n] = Value::Object(
                    [(first.id.clone(), Value::String(value.to_string()))]
                        .into_iter()
                        .collect(),
                );
                let file = AnswerFile {
                    repo: None,
                    answers: [(q.id.clone(), Value::Array(items))].into_iter().collect(),
                };
                let step = Step::Ask(super::flow::At {
                    top: t,
                    item: Some(n),
                    field: Some(0),
                });
                answer_step(&mut flow, &step, &file)?;
            }
        }
    }
    let mut answers = std::mem::take(&mut flow.answers);
    strip(&mut answers);
    let mut flow = Flow::with(spec, answers).limited(std::iter::empty());
    flow.ctx.repo_path = rec.repo_path.clone();
    while flow.next_step().is_some() {}
    Ok(flow.answers)
}

const MORE_DONE: [&str; 5] = ["done", "다 넣었다", "그만", "that's all", "stop"];

fn answer_step(flow: &mut Flow, step: &Step, file: &AnswerFile) -> Result<(), String> {
    let mut used = Default::default();
    let reply = reply_for(flow, step, file, &mut used)?;
    if reply == Reply::Skip {
        return Err(
            t!("질문함에서는 건너뛰기를 받지 않습니다. 직접 적거나 미정으로 두십시오.").into(),
        );
    }
    flow.answer(step, reply)
}

pub struct Done {
    pub message: String,
    pub commit: Option<String>,
    pub notices: Vec<String>,
}

fn record_of(repo: &Path) -> Result<Record, String> {
    repo::read_record(repo)?.ok_or_else(|| {
        t!(
            "이 지식 저장소에는 온보딩 기록({record})이 없어 질문함이 없습니다. Dendra 온보딩으로 만든 저장소가 아닙니다.",
            record = repo::RECORD
        )
    })
}

pub fn list(spec: &Spec, repo: &Path) -> Result<AskView, String> {
    Ok(view(spec, &record_of(repo)?))
}

fn stamp(rec: &mut Record, id: &str, by: &str, at: &str) {
    rec.who.insert(
        id.to_string(),
        Stamp {
            by: by.to_string(),
            at: at.to_string(),
        },
    );
}

fn title_for(spec: &Spec, rec: &Record, id: &str) -> String {
    let v = view(spec, rec);
    v.open
        .iter()
        .chain(&v.answered)
        .find(|i| i.id == id)
        .map(|i| i.title.trim().to_string())
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| id.to_string())
}

fn saved(r: repo::Resumed, what: String) -> Done {
    Done {
        message: what,
        commit: r.commit,
        notices: r.kept,
    }
}

pub fn done_lines(v: &dendra_core::proto::ask::AskView) -> Vec<String> {
    let Some(what) = &v.done else {
        return Vec::new();
    };
    match &v.commit {
        Some(c) => vec![t!("{what} (커밋 {c})", what = what, c = c)],
        None => vec![
            what.clone(),
            t!("바뀐 것이 없어 커밋하지 않았습니다.").to_string(),
        ],
    }
}

pub fn answer(
    spec: &Spec,
    repo: &Path,
    id: &str,
    value: &str,
    by: &str,
    at: &str,
    agent: bool,
) -> Result<Done, String> {
    let old = record_of(repo)?;
    let answers = apply(spec, &old, id, value)?;
    if agent {
        let changed = sensitive_changes(spec, &old.answers, &answers);
        if !changed.is_empty() {
            return Err(t!(
                "질문함의 {id}에 답하지 않았습니다. 이 답을 적으면 사람이 확인해야 하는 칸({fields})이 함께 바뀝니다. \
                 `dndr ask propose {id} <답>`으로 확인 기다림에 올리면 사람이 Dendra 화면에서 확인합니다.",
                id = id,
                fields = changed.join(", ")
            ));
        }
    }
    let title = title_for(spec, &old, id);
    let mut new = old.clone();
    new.answers = answers;
    new.updated = Some(at.get(..10).unwrap_or(at).to_string());
    stamp(&mut new, id, by, at);
    new.pending.retain(|p| p.id != id);
    let r = repo::save(
        spec,
        repo,
        &old,
        &new,
        &t_in!(
            dendra_core::lang::repo(repo),
            "질문함: {id}에 답했다 ({by})",
            id = title,
            by = by
        ),
    )?;
    Ok(saved(r, t!("{id}에 답을 적었습니다", id = title)))
}

pub fn propose(
    spec: &Spec,
    repo: &Path,
    id: &str,
    value: &str,
    by: &str,
    at: &str,
) -> Result<Done, String> {
    let old = record_of(repo)?;
    apply(spec, &old, id, value)?;
    let title = title_for(spec, &old, id);
    let mut new = old.clone();
    new.pending_seq += 1;
    let no = new.pending_seq;
    new.pending.push(Proposal {
        no,
        id: id.to_string(),
        value: value.trim().to_string(),
        by: by.to_string(),
        at: at.to_string(),
    });
    let r = repo::save(
        spec,
        repo,
        &old,
        &new,
        &t_in!(
            dendra_core::lang::repo(repo),
            "질문함: {id}의 답을 확인 기다림 {no}로 올렸다 ({by})",
            id = title,
            no = no,
            by = by
        ),
    )?;
    Ok(saved(
        r,
        t!(
            "{id}의 답을 확인 기다림 {no}로 올렸습니다. 사람이 Dendra 화면에서 확인하면 적힙니다",
            id = title,
            no = no
        ),
    ))
}

pub fn confirm(spec: &Spec, repo: &Path, no: u32, by: &str, at: &str) -> Result<Done, String> {
    let old = record_of(repo)?;
    let p = old
        .pending
        .iter()
        .find(|p| p.no == no)
        .cloned()
        .ok_or_else(|| {
            t!(
                "확인 기다림 {no}이(가) 없습니다. 이미 정했을 수 있습니다.",
                no = no
            )
        })?;
    let answers = apply(spec, &old, &p.id, &p.value)?;
    let title = title_for(spec, &old, &p.id);
    let mut new = old.clone();
    new.answers = answers;
    new.updated = Some(at.get(..10).unwrap_or(at).to_string());
    let l = dendra_core::lang::repo(repo);
    stamp(
        &mut new,
        &p.id,
        &t_in!(l, "{by} (올린 쪽: {from})", by = by, from = p.by),
        at,
    );
    new.pending.retain(|x| x.no != no && x.id != p.id);
    let r = repo::save(
        spec,
        repo,
        &old,
        &new,
        &t_in!(
            l,
            "질문함: 확인 기다림 {no}({id})을 확인했다 ({by})",
            no = no,
            id = title,
            by = by
        ),
    )?;
    Ok(saved(r, t!("확인 기다림 {no}을(를) 적었습니다", no = no)))
}

pub fn reject(spec: &Spec, repo: &Path, no: u32, by: &str) -> Result<Done, String> {
    let old = record_of(repo)?;
    if !old.pending.iter().any(|p| p.no == no) {
        return Err(t!(
            "확인 기다림 {no}이(가) 없습니다. 이미 정했을 수 있습니다.",
            no = no
        ));
    }
    let mut new = old.clone();
    new.pending.retain(|x| x.no != no);
    let r = repo::save(
        spec,
        repo,
        &old,
        &new,
        &t_in!(
            dendra_core::lang::repo(repo),
            "질문함: 확인 기다림 {no}을(를) 버렸다 ({by})",
            no = no,
            by = by
        ),
    )?;
    Ok(saved(r, t!("확인 기다림 {no}을(를) 버렸습니다", no = no)))
}

#[cfg(test)]
mod tests;

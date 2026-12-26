use std::collections::BTreeMap;

use dendra_core::lang::Lang;
use dendra_core::{t, t_in};
use serde::{Deserialize, Serialize};

use super::spec::{Cond, Form, Opt, Question, Spec};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ans {
    pub val: Val,
    #[serde(default)]
    pub est: bool,
    #[serde(default)]
    pub derived: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub later: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Val {
    Text(String),
    Choice { id: String, text: String },
    Multi(Vec<(String, String)>),
    Undecided,
    Draft(String),
    Group(Group),
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Group {
    pub items: Vec<Answers>,
    pub done: bool,
}

pub type Answers = BTreeMap<String, Ans>;

#[derive(Debug, Clone, Default)]
pub struct Ctx {
    pub repo_path: String,
}

impl Ans {
    pub fn new(val: Val) -> Ans {
        Ans {
            val,
            est: false,
            derived: false,
            later: false,
        }
    }
}

// ---------------------------------------------------------------------------------------------

impl Spec {
    pub fn question(&self, id: &str) -> Option<&Question> {
        self.questions.iter().find(|q| q.id == id)
    }

    pub fn option_text(&self, o: &Opt, answers: &Answers, ctx: &Ctx) -> String {
        match &o.value {
            Some(v) => render(self, v, &Scope::top(answers), ctx, false),
            None => o.label.clone(),
        }
    }
}

// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy)]
pub struct Scope<'a> {
    pub top: &'a Answers,
    pub item: Option<&'a Answers>,
    pub item_label: Option<&'a str>,
}

impl<'a> Scope<'a> {
    pub fn top(top: &'a Answers) -> Scope<'a> {
        Scope {
            top,
            item: None,
            item_label: None,
        }
    }

    fn get(&self, id: &str) -> Option<&'a Ans> {
        self.item
            .and_then(|i| i.get(id))
            .or_else(|| self.top.get(id))
    }
}

pub fn eval(spec: &Spec, c: &Cond, s: &Scope) -> bool {
    match c {
        Cond::Is(v) => {
            let Some((id, ids)) = v.split_first() else {
                return false;
            };
            let Some(a) = s.get(id) else {
                return false;
            };
            match &a.val {
                Val::Undecided => ids.iter().any(|x| x == "undecided"),
                Val::Choice { id, .. } => ids.contains(id),
                Val::Multi(m) => m.iter().any(|(i, _)| ids.contains(i)),
                Val::Text(_) | Val::Draft(_) => ids.iter().any(|x| x == "text"),
                Val::Group(_) => false,
            }
        }
        Cond::Tag(v) => {
            let [id, tag] = v.as_slice() else {
                return false;
            };
            let (Some(a), Some(q)) = (s.get(id), spec.question(id)) else {
                return false;
            };
            let chosen: Vec<&str> = match &a.val {
                Val::Choice { id, .. } => vec![id.as_str()],
                Val::Multi(m) => m.iter().map(|(i, _)| i.as_str()).collect(),
                _ => Vec::new(),
            };
            q.options
                .iter()
                .any(|o| chosen.contains(&o.id.as_str()) && o.tags.contains(tag))
        }
        Cond::Has(v) => {
            let [group, field] = v.as_slice() else {
                return false;
            };
            match s.top.get(group).map(|a| &a.val) {
                Some(Val::Group(g)) => g
                    .items
                    .iter()
                    .any(|i| matches!(i.get(field).map(|a| &a.val), Some(Val::Text(t)) if !t.trim().is_empty())),
                _ => false,
            }
        }
        Cond::Not(c) => !eval(spec, c, s),
        Cond::All(cs) => cs.iter().all(|c| eval(spec, c, s)),
        Cond::Any(cs) => cs.iter().any(|c| eval(spec, c, s)),
    }
}

fn holds(spec: &Spec, c: &Option<Cond>, s: &Scope) -> bool {
    c.as_ref().is_none_or(|c| eval(spec, c, s))
}

// ---------------------------------------------------------------------------------------------

pub fn ans_text(spec: &Spec, a: &Ans, s: &Scope, ctx: &Ctx, marked: bool) -> String {
    let t = match &a.val {
        Val::Text(t) => t.clone(),
        Val::Choice { text, .. } => text.clone(),
        Val::Multi(m) => m
            .iter()
            .map(|(_, t)| t.as_str())
            .collect::<Vec<_>>()
            .join(", "),
        Val::Undecided => undecided_word(spec.lang()).into(),
        Val::Draft(tpl) => render(spec, tpl, s, ctx, false),
        Val::Group(g) => t_in!(spec.lang(), "{n}개", n = g.items.len()),
    };
    if marked && a.est { mark(spec, &t) } else { t }
}

pub fn undecided_word(l: Lang) -> &'static str {
    match l {
        Lang::Ko => "미정",
        Lang::En => "TBD",
    }
}

pub fn is_undecided_word(s: &str) -> bool {
    let t = s.trim();
    t == "미정" || t.eq_ignore_ascii_case("TBD")
}

pub fn tidy(spec: &Spec, s: &str) -> String {
    if spec.lang() == Lang::Ko {
        particles(s)
    } else {
        s.to_string()
    }
}

pub fn mark(spec: &Spec, t: &str) -> String {
    t.split('\n')
        .map(|l| {
            if l.trim().is_empty() {
                l.to_string()
            } else {
                format!("{l} {}", spec.estimate_mark)
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn render(spec: &Spec, tpl: &str, s: &Scope, ctx: &Ctx, marked: bool) -> String {
    tidy(spec, &fill(spec, tpl, s, ctx, marked, None, false))
}

pub fn render_self(spec: &Spec, tpl: &str, s: &Scope, ctx: &Ctx, marked: bool, me: &Ans) -> String {
    tidy(spec, &fill(spec, tpl, s, ctx, marked, Some(me), false))
}

pub fn render_cell(
    spec: &Spec,
    tpl: &str,
    s: &Scope,
    ctx: &Ctx,
    marked: bool,
    me: Option<&Ans>,
) -> String {
    tidy(spec, &fill(spec, tpl, s, ctx, marked, me, true))
}

pub fn escape_cell(t: &str) -> String {
    t.replace('|', "\\|")
}

fn fill(
    spec: &Spec,
    tpl: &str,
    s: &Scope,
    ctx: &Ctx,
    marked: bool,
    me: Option<&Ans>,
    esc: bool,
) -> String {
    let mut out = String::new();
    let chars: Vec<char> = tpl.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] != '{' {
            out.push(chars[i]);
            i += 1;
            continue;
        }
        let mut depth = 0;
        let mut j = i;
        while j < chars.len() {
            match chars[j] {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                _ => {}
            }
            j += 1;
        }
        if j >= chars.len() {
            out.extend(&chars[i..]);
            break;
        }
        let inner: String = chars[i + 1..j].iter().collect();
        out.push_str(&expand(spec, &inner, s, ctx, marked, me, esc));
        i = j + 1;
    }
    out
}

fn expand(
    spec: &Spec,
    e: &str,
    s: &Scope,
    ctx: &Ctx,
    marked: bool,
    me: Option<&Ans>,
    esc: bool,
) -> String {
    let leaf = |t: String| if esc { escape_cell(&t) } else { t };
    if let Some(rest) = e.strip_prefix("each ")
        && let Some((head, body)) = rest.split_once(':')
    {
        let mut head = head.split_whitespace();
        let group = head.next().unwrap_or_default();
        let need = head.next();
        let body = body.strip_prefix(' ').unwrap_or(body);
        let Some(Val::Group(g)) = s.top.get(group).map(|a| &a.val) else {
            return String::new();
        };
        let parts: Vec<String> = g
            .items
            .iter()
            .filter(|i| {
                need.is_none_or(|f| {
                    matches!(i.get(f).map(|a| &a.val), Some(Val::Text(t)) if !t.trim().is_empty())
                })
            })
            .map(|i| {
                let label = item_label(i);
                let sc = Scope {
                    top: s.top,
                    item: Some(i),
                    item_label: label.as_deref(),
                };
                fill(spec, body, &sc, ctx, marked, me, esc)
            })
            .collect();
        return parts.join(if body.starts_with("- ") { "\n" } else { ", " });
    }
    if let Some(rest) = e.strip_prefix("list ")
        && let Some((id, body)) = rest.split_once(':')
    {
        let body = body.strip_prefix(' ').unwrap_or(body);
        let Some(a) = s.get(id.trim()) else {
            return String::new();
        };
        let text = ans_text(spec, a, s, ctx, false);
        let parts: Vec<String> = text
            .split(';')
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .map(|p| {
                let sc = Scope {
                    item_label: Some(p),
                    ..*s
                };
                fill(spec, body, &sc, ctx, marked, me, esc)
            })
            .collect();
        return parts.join(if body.starts_with("- ") { "\n" } else { ", " });
    }
    match e {
        "self" => leaf(
            me.map(|a| ans_text(spec, a, s, ctx, marked))
                .unwrap_or_default(),
        ),
        "item" => leaf(s.item_label.unwrap_or_default().to_string()),
        "repo_path" => leaf(ctx.repo_path.clone()),
        path => {
            let mut it = path.split('.');
            let id = it.next().unwrap_or_default();
            let Some(mut a) = s.get(id) else {
                return String::new();
            };
            while let Val::Group(g) = &a.val {
                let (Some(n), Some(f)) = (it.next(), it.next()) else {
                    break;
                };
                let Some(x) = n.parse::<usize>().ok().and_then(|n| g.items.get(n)) else {
                    return String::new();
                };
                let Some(b) = x.get(f) else {
                    return String::new();
                };
                a = b;
            }
            leaf(ans_text(spec, a, s, ctx, marked))
        }
    }
}

pub fn item_label(i: &Answers) -> Option<String> {
    for k in ["item", "name"] {
        if let Some(Ans {
            val: Val::Text(t), ..
        }) = i.get(k)
        {
            return Some(t.clone());
        }
    }
    None
}

pub fn particles(s: &str) -> String {
    const PAIRS: [(&str, &str, &str); 5] = [
        ("(이)다", "이다", "다"),
        ("을(를)", "을", "를"),
        ("이(가)", "이", "가"),
        ("은(는)", "은", "는"),
        ("와(과)", "과", "와"),
    ];
    let mut out = s.to_string();
    for (pat, with, without) in PAIRS {
        let mut res = String::new();
        let mut rest = out.as_str();
        while let Some(i) = rest.find(pat) {
            let before = &rest[..i];
            res.push_str(before);
            match last_syllable(&res).and_then(batchim) {
                Some(true) => res.push_str(with),
                Some(false) => res.push_str(without),
                None => res.push_str(pat),
            }
            rest = &rest[i + pat.len()..];
        }
        res.push_str(rest);
        out = res;
    }
    out
}

fn last_syllable(s: &str) -> Option<char> {
    let mut it = s.chars().rev().peekable();
    loop {
        match it.next()? {
            ')' => {
                let mut depth = 1;
                while depth > 0 {
                    match it.next()? {
                        ')' => depth += 1,
                        '(' => depth -= 1,
                        _ => {}
                    }
                }
                while it.next_if(|c| c.is_whitespace()).is_some() {}
            }
            c => return Some(c),
        }
    }
}

fn batchim(c: char) -> Option<bool> {
    let n = c as u32;
    (0xAC00..=0xD7A3)
        .contains(&n)
        .then(|| !(n - 0xAC00).is_multiple_of(28))
}

// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct At {
    pub top: usize,
    pub item: Option<usize>,
    pub field: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    Ask(At),
    More(usize),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entry {
    Text,
    Opt {
        id: String,
        label: String,
        custom: bool,
    },
    Name(String),
    Undecided(String),
    Skip(String),
    More(bool),
}

impl Entry {
    pub fn label(&self) -> String {
        match self {
            Entry::Text => t!("직접 적기").into(),
            Entry::Opt { label, .. } => label.clone(),
            Entry::Name(n) => n.clone(),
            Entry::Undecided(l) | Entry::Skip(l) => l.clone(),
            Entry::More(true) => t!("더 넣는다").into(),
            Entry::More(false) => t!("다 넣었다").into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    Text(String),
    Choice(String, Option<String>),
    Multi(Vec<String>),
    Name(String),
    Undecided,
    Skip,
    More(bool),
}

pub struct Flow<'a> {
    pub spec: &'a Spec,
    pub answers: Answers,
    pub ctx: Ctx,
    history: Vec<Answers>,
    pub limit: Option<std::collections::BTreeSet<String>>,
}

impl<'a> Flow<'a> {
    pub fn new(spec: &'a Spec) -> Flow<'a> {
        Flow::with(spec, Answers::new())
    }

    pub fn with(spec: &'a Spec, answers: Answers) -> Flow<'a> {
        Flow {
            spec,
            answers,
            ctx: Ctx::default(),
            history: Vec::new(),
            limit: None,
        }
    }

    pub fn first(spec: &'a Spec) -> Flow<'a> {
        let mut f = Flow::new(spec);
        if !spec.first.is_empty() {
            f.limit = Some(spec.first.iter().cloned().collect());
        }
        f
    }

    pub fn limited<I: IntoIterator<Item = String>>(mut self, ask: I) -> Flow<'a> {
        self.limit = Some(ask.into_iter().collect());
        self
    }

    pub fn may_ask(&self, key: &str) -> bool {
        let Some(l) = &self.limit else { return true };
        if l.contains(key) {
            return true;
        }
        let mut parts = key.splitn(3, '.');
        let (Some(top), item, field) = (parts.next(), parts.next(), parts.next()) else {
            return false;
        };
        if item.is_none() {
            return false;
        }
        l.contains(top) || field.is_some_and(|f| l.contains(&format!("{top}.*.{f}")))
    }

    pub fn question(&self, at: At) -> &'a Question {
        let q = &self.spec.questions[at.top];
        match at.field {
            Some(f) => &q.fields[f],
            None => q,
        }
    }

    fn group(&self, top: usize) -> Option<&Group> {
        match self
            .answers
            .get(&self.spec.questions[top].id)
            .map(|a| &a.val)
        {
            Some(Val::Group(g)) => Some(g),
            _ => None,
        }
    }

    fn group_mut(&mut self, top: usize) -> &mut Group {
        let id = self.spec.questions[top].id.clone();
        let a = self
            .answers
            .entry(id)
            .or_insert_with(|| Ans::new(Val::Group(Group::default())));
        if !matches!(a.val, Val::Group(_)) {
            a.val = Val::Group(Group::default());
        }
        match &mut a.val {
            Val::Group(g) => g,
            _ => unreachable!(),
        }
    }

    pub fn next_step(&mut self) -> Option<Step> {
        let spec = self.spec;
        for (ti, q) in spec.questions.iter().enumerate() {
            if q.form == Form::Group {
                if !holds(spec, &q.when, &Scope::top(&self.answers)) {
                    continue;
                }
                if let Some(step) = self.next_in_group(ti) {
                    return Some(step);
                }
                continue;
            }
            if self.answers.contains_key(&q.id) {
                continue;
            }
            let scope = Scope::top(&self.answers);
            if !holds(spec, &q.when, &scope) {
                continue;
            }
            if let Some(a) = derive(spec, q, &scope, &self.ctx) {
                self.answers.insert(q.id.clone(), a);
                continue;
            }
            if q.form == Form::Derived {
                continue;
            }
            if !self.may_ask(&q.id) {
                let a = later(spec, q, &scope, &self.ctx);
                self.answers.insert(q.id.clone(), a);
                continue;
            }
            return Some(Step::Ask(At {
                top: ti,
                item: None,
                field: None,
            }));
        }
        None
    }

    fn next_in_group(&mut self, ti: usize) -> Option<Step> {
        let spec = self.spec;
        let q = &spec.questions[ti];
        let repeat = q.repeat.clone();
        if let Some(each) = repeat.as_ref().and_then(|r| r.each.clone()) {
            let labels: Vec<String> = match self.answers.get(&each).map(|a| &a.val) {
                Some(Val::Multi(m)) => m.iter().map(|(_, t)| t.clone()).collect(),
                Some(Val::Choice { text, .. }) => vec![text.clone()],
                _ => Vec::new(),
            };
            let g = self.group_mut(ti);
            if g.items.len() != labels.len()
                || g.items
                    .iter()
                    .zip(&labels)
                    .any(|(i, l)| item_label(i).as_deref() != Some(l))
            {
                g.items = labels
                    .iter()
                    .map(|l| {
                        let mut m = Answers::new();
                        m.insert("item".into(), Ans::new(Val::Text(l.clone())));
                        m
                    })
                    .collect();
            }
            g.done = true;
        }
        let solo = repeat
            .as_ref()
            .and_then(|r| r.solo_when.as_ref())
            .is_some_and(|c| eval(spec, c, &Scope::top(&self.answers)));
        if self.group(ti).is_none() {
            self.group_mut(ti);
        }
        let n = self.group(ti).map_or(0, |g| g.items.len());
        for ii in 0..n {
            for (fi, f) in q.fields.iter().enumerate() {
                let (has, derived) = {
                    let g = self.group(ti).unwrap();
                    let item = &g.items[ii];
                    if item.contains_key(&f.id) {
                        (true, None)
                    } else {
                        let label = item_label(item);
                        let sc = Scope {
                            top: &self.answers,
                            item: Some(item),
                            item_label: label.as_deref(),
                        };
                        if !holds(spec, &f.when, &sc) {
                            (true, None)
                        } else {
                            (false, derive(spec, f, &sc, &self.ctx))
                        }
                    }
                };
                if has {
                    continue;
                }
                if let Some(a) = derived {
                    self.group_mut(ti).items[ii].insert(f.id.clone(), a);
                    continue;
                }
                if !self.may_ask(&format!("{}.{ii}.{}", q.id, f.id)) {
                    let a = {
                        let g = self.group(ti).unwrap();
                        let item = &g.items[ii];
                        let label = item_label(item);
                        let sc = Scope {
                            top: &self.answers,
                            item: Some(item),
                            item_label: label.as_deref(),
                        };
                        later(spec, f, &sc, &self.ctx)
                    };
                    self.group_mut(ti).items[ii].insert(f.id.clone(), a);
                    continue;
                }
                return Some(Step::Ask(At {
                    top: ti,
                    item: Some(ii),
                    field: Some(fi),
                }));
            }
        }
        let g = self.group(ti).unwrap();
        if g.done {
            return None;
        }
        if g.items.is_empty() {
            let first = q.fields.first().map_or(String::new(), |f| f.id.clone());
            if !self.may_ask(&format!("{}.0.{first}", q.id)) {
                return None;
            }
            self.group_mut(ti).items.push(Answers::new());
            return self.next_in_group(ti);
        }
        if solo || repeat.as_ref().and_then(|r| r.more.as_ref()).is_none() {
            self.group_mut(ti).done = true;
            return None;
        }
        if !self.may_ask(&format!("{}.more", q.id)) {
            return None;
        }
        Some(Step::More(ti))
    }

    pub fn entries(&self, step: &Step) -> Vec<Entry> {
        let At { top, item, field } = match step {
            Step::More(_) => return vec![Entry::More(false), Entry::More(true)],
            Step::Ask(at) => *at,
        };
        let q = self.question(At { top, item, field });
        let item_answers = item.and_then(|i| self.group(top).and_then(|g| g.items.get(i)));
        let label = item_answers.and_then(item_label);
        let sc = Scope {
            top: &self.answers,
            item: item_answers,
            item_label: label.as_deref(),
        };
        let mut v = Vec::new();
        match q.form {
            Form::Text => {
                v.push(Entry::Text);
                for k in &q.quick {
                    if holds(self.spec, &k.when, &sc) {
                        v.push(Entry::Name(k.label.clone()));
                    }
                }
                if let Some(s) = &q.skip {
                    v.push(Entry::Skip(s.label.clone()));
                }
            }
            Form::Choice | Form::Multi => {
                for o in &q.options {
                    if holds(self.spec, &o.when, &sc) && !(q.form == Form::Multi && o.custom) {
                        v.push(Entry::Opt {
                            id: o.id.clone(),
                            label: o.label.clone(),
                            custom: o.custom,
                        });
                    }
                }
            }
            Form::Person => {
                for n in self.people(q.first.as_deref()) {
                    v.push(Entry::Name(n));
                }
            }
            Form::Group | Form::Derived => {}
        }
        if q.undecided.allowed {
            for u in &self.spec.undecided {
                v.push(Entry::Undecided(u.clone()));
            }
        }
        v
    }

    pub fn people(&self, first: Option<&str>) -> Vec<String> {
        let mut names: Vec<String> = match self.answers.get("people").map(|a| &a.val) {
            Some(Val::Group(g)) => g
                .items
                .iter()
                .filter_map(|i| match i.get("name").map(|a| &a.val) {
                    Some(Val::Text(t)) => Some(t.clone()),
                    _ => None,
                })
                .collect(),
            _ => Vec::new(),
        };
        if let Some(Ans {
            val: Val::Text(f), ..
        }) = first.and_then(|f| self.answers.get(f))
            && let Some(i) = names.iter().position(|n| n == f)
        {
            let n = names.remove(i);
            names.insert(0, n);
        }
        names
    }

    pub fn ask_text(&self, step: &Step) -> String {
        match step {
            Step::More(top) => {
                let q = &self.spec.questions[*top];
                q.repeat
                    .as_ref()
                    .and_then(|r| r.more.clone())
                    .unwrap_or_else(|| {
                        t_in!(self.spec.lang(), "{item}을(를) 더 넣습니까?", item = q.item)
                    })
            }
            Step::Ask(at) => {
                let q = self.question(*at);
                let label = at
                    .item
                    .and_then(|i| self.group(at.top).and_then(|g| g.items.get(i)))
                    .and_then(item_label);
                tidy(
                    self.spec,
                    &q.ask
                        .replace("{item}", label.as_deref().unwrap_or_default()),
                )
            }
        }
    }

    pub fn place(&self, step: &Step) -> Option<String> {
        match step {
            Step::Ask(At {
                top, item: Some(i), ..
            }) => {
                let q = &self.spec.questions[*top];
                Some(format!("{} {}", q.item, i + 1))
            }
            _ => None,
        }
    }

    pub fn answer(&mut self, step: &Step, reply: Reply) -> Result<(), String> {
        let snapshot = self.answers.clone();
        let a = match step {
            Step::More(top) => {
                let Reply::More(more) = reply else {
                    return Err(t!("더 넣을지 고르십시오.").into());
                };
                self.history.push(snapshot);
                let g = self.group_mut(*top);
                if more {
                    g.items.push(Answers::new());
                } else {
                    g.done = true;
                }
                return Ok(());
            }
            Step::Ask(at) => self.check(*at, reply)?,
        };
        let Step::Ask(at) = step else { unreachable!() };
        self.history.push(snapshot);
        let q = self.question(*at);
        match at.item {
            Some(i) => {
                let g = self.group_mut(at.top);
                if let Some(item) = g.items.get_mut(i) {
                    item.insert(q.id.clone(), a);
                }
            }
            None => {
                self.answers.insert(q.id.clone(), a);
            }
        }
        Ok(())
    }

    fn check(&self, at: At, reply: Reply) -> Result<Ans, String> {
        let spec = self.spec;
        let q = self.question(at);
        if reply == Reply::Undecided {
            if !q.undecided.allowed {
                return Err(t!(
                    "이 칸은 미정으로 둘 수 없습니다: {reason}",
                    reason = q.undecided.reason
                ));
            }
            return Ok(Ans::new(Val::Undecided));
        }
        let one = |t: &str| -> Result<String, String> {
            let t = t.trim();
            if t.is_empty() {
                return Err(t!("비어 있습니다. 적거나 다른 보기를 고르십시오.").into());
            }
            if t.contains(['\n', '\r']) {
                return Err(t!("한 줄로 적으십시오.").into());
            }
            Ok(t.to_string())
        };
        match (q.form, reply) {
            (Form::Text, Reply::Skip) => match &q.skip {
                Some(s) => Ok(Ans {
                    val: Val::Draft(s.value.clone()),
                    est: s.estimate,
                    derived: false,
                    later: false,
                }),
                None => Err(t!("이 칸은 건너뛸 수 없습니다.").into()),
            },
            (Form::Text, Reply::Text(t) | Reply::Name(t)) => {
                let mut t = one(&t)?;
                if q.check.as_deref() == Some("line") {
                    t = t.trim_end_matches(['.', '。']).trim_end().to_string();
                    if t.is_empty() {
                        return Err(t!("비어 있습니다. 한 줄로 적거나 나중에를 고르십시오.").into());
                    }
                }
                self.check_text(at, q.check.as_deref(), &t)?;
                Ok(Ans::new(Val::Text(t)))
            }
            (Form::Choice, Reply::Choice(id, text)) => {
                let o = q
                    .options
                    .iter()
                    .find(|o| o.id == id)
                    .ok_or_else(|| t!("없는 보기입니다: {id}", id = id))?;
                let text = if o.custom {
                    one(text.as_deref().unwrap_or_default())?
                } else {
                    spec.option_text(o, &self.answers, &self.ctx)
                };
                Ok(Ans::new(Val::Choice { id, text }))
            }
            (Form::Multi, Reply::Multi(ids)) => {
                if ids.is_empty() {
                    return Err(t!("하나 이상 고르십시오.").into());
                }
                let mut out = Vec::new();
                let custom = q.options.iter().find(|o| o.custom);
                for id in &ids {
                    let found = q.options.iter().find(|o| &o.id == id).or_else(|| {
                        custom.and(q.options.iter().find(|o| !o.custom && o.label == id.trim()))
                    });
                    let Some(o) = found else {
                        let c = custom.ok_or_else(|| t!("없는 보기입니다: {id}", id = id))?;
                        let t = one(id)?;
                        if !out.iter().any(|(_, x): &(String, String)| *x == t) {
                            out.push((c.id.clone(), t));
                        }
                        continue;
                    };
                    if out.iter().any(|(x, _): &(String, String)| *x == o.id) {
                        continue;
                    }
                    if o.custom {
                        return Err(t!("'{label}'에는 글을 적으십시오.", label = o.label));
                    }
                    if o.exclusive && ids.len() > 1 {
                        return Err(t!(
                            "'{label}'은(는) 다른 보기와 함께 고를 수 없습니다.",
                            label = o.label
                        ));
                    }
                    out.push((o.id.clone(), spec.option_text(o, &self.answers, &self.ctx)));
                }
                Ok(Ans::new(Val::Multi(out)))
            }
            (Form::Person, Reply::Name(n) | Reply::Text(n)) => {
                let n = one(&n)?;
                if !self.people(None).contains(&n) {
                    return Err(t!(
                        "'{n}'은(는) 사람 목록(company/people.md)에 없습니다. 목록에서 고르십시오.",
                        n = n
                    ));
                }
                Ok(Ans::new(Val::Text(n)))
            }
            (_, r) => Err(t!(
                "이 질문에 맞지 않는 답입니다: {r}",
                r = format!("{r:?}")
            )),
        }
    }

    fn check_text(&self, at: At, check: Option<&str>, t: &str) -> Result<(), String> {
        if check == Some("folder_name") {
            if t.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
                || t.starts_with('.')
                || t.starts_with('_')
                || t.ends_with('.')
                || t.ends_with(' ')
            {
                return Err(t!(
                    "폴더 이름으로 쓸 수 없는 글자가 있습니다: {t}. / \\ : * ? \" < > |, 앞의 . _ 는 쓰지 않습니다.",
                    t = t
                ));
            }
            if let Some(g) = self.group(at.top) {
                let dup = g.items.iter().enumerate().any(|(i, item)| {
                    Some(i) != at.item
                        && matches!(item.get("name").map(|a| &a.val), Some(Val::Text(n)) if n.eq_ignore_ascii_case(t))
                });
                if dup {
                    return Err(t!("같은 이름이 이미 있습니다: {t}", t = t));
                }
            }
        }
        if at.field.is_some()
            && self.spec.questions[at.top].id == "people"
            && self.question(at).id == "name"
            && let Some(g) = self.group(at.top)
            && g.items.iter().enumerate().any(|(i, item)| {
                Some(i) != at.item
                    && matches!(item.get("name").map(|a| &a.val), Some(Val::Text(n)) if n == t)
            })
        {
            return Err(t!("같은 이름이나 호칭이 이미 있습니다: {t}", t = t));
        }
        Ok(())
    }

    pub fn back(&mut self) -> bool {
        match self.history.pop() {
            Some(a) => {
                self.answers = a;
                true
            }
            None => false,
        }
    }

    pub fn can_back(&self) -> bool {
        !self.history.is_empty()
    }

    pub fn answered(&self) -> usize {
        self.history.len()
    }
}

pub fn summary(spec: &Spec, answers: &Answers) -> (Vec<String>, Vec<String>) {
    let (mut und, mut est) = (Vec::new(), Vec::new());
    for q in &spec.questions {
        let Some(a) = answers.get(&q.id) else {
            continue;
        };
        if let Val::Group(g) = &a.val {
            for (i, item) in g.items.iter().enumerate() {
                for f in &q.fields {
                    let Some(fa) = item.get(&f.id) else { continue };
                    let name = format!("{} ({} {})", f.field, q.item, i + 1);
                    if fa.val == Val::Undecided {
                        und.push(name.clone());
                    }
                    if fa.est {
                        est.push(name);
                    }
                }
            }
            continue;
        }
        if a.val == Val::Undecided && !a.derived {
            und.push(q.field.clone());
        }
        if a.est {
            est.push(q.field.clone());
        }
    }
    (und, est)
}

pub fn later(spec: &Spec, q: &Question, s: &Scope, ctx: &Ctx) -> Ans {
    if let Some(d) = q.later.iter().find(|d| holds(spec, &d.when, s))
        && let Some(mut a) = derive_one(spec, q, d, s, ctx)
    {
        a.later = !d.answered;
        return a;
    }
    Ans {
        val: Val::Undecided,
        est: false,
        derived: false,
        later: true,
    }
}

fn derive(spec: &Spec, q: &Question, s: &Scope, ctx: &Ctx) -> Option<Ans> {
    q.derive
        .iter()
        .find(|d| holds(spec, &d.when, s))
        .and_then(|d| derive_one(spec, q, d, s, ctx))
}

fn derive_one(
    spec: &Spec,
    q: &Question,
    d: &super::spec::Derive,
    s: &Scope,
    ctx: &Ctx,
) -> Option<Ans> {
    {
        let val = if d.undecided {
            Val::Undecided
        } else if !d.choose.is_empty() {
            let texts: Vec<(String, String)> = d
                .choose
                .iter()
                .filter_map(|id| q.options.iter().find(|o| &o.id == id))
                .map(|o| (o.id.clone(), spec.option_text(o, s.top, ctx)))
                .collect();
            match q.form {
                Form::Multi => Val::Multi(texts),
                _ => {
                    let (id, text) = texts.into_iter().next()?;
                    Val::Choice { id, text }
                }
            }
        } else if !d.lines.is_empty() {
            let lines: Vec<String> = d
                .lines
                .iter()
                .filter(|l| holds(spec, &l.when, s))
                .map(|l| format!("{}{}", d.bullet, render(spec, &l.text, s, ctx, false)))
                .collect();
            Val::Text(lines.join("\n"))
        } else {
            Val::Text(render(
                spec,
                d.value.as_deref().unwrap_or_default(),
                s,
                ctx,
                false,
            ))
        };
        Some(Ans {
            val,
            est: d.estimate,
            derived: true,
            later: false,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::particles;

    #[test]
    fn 조사는_괄호_앞_글자의_받침을_본다() {
        assert_eq!(
            particles("서비스는 예약 웹(개발)(이)다."),
            "서비스는 예약 웹(개발)이다."
        );
        assert_eq!(
            particles("고객은 고객사(대행)(이)다."),
            "고객은 고객사(대행)다."
        );
        assert_eq!(
            particles("서비스는 예약 웹(개발), 홈페이지(기획)(이)다."),
            "서비스는 예약 웹(개발), 홈페이지(기획)다."
        );
        assert_eq!(
            particles("서비스는 홈페이지(기획), 퍼즐 게임(운영)(이)다."),
            "서비스는 홈페이지(기획), 퍼즐 게임(운영)이다."
        );
        assert_eq!(
            particles("승인자는 대표 (추정)(이)다."),
            "승인자는 대표 (추정)다."
        );
        assert_eq!(
            particles("예약 앱(개발)(추정)을(를) 본다."),
            "예약 앱(개발)(추정)을 본다."
        );
        assert_eq!(
            particles("결제(운영(일부))이(가) 있다."),
            "결제(운영(일부))가 있다."
        );
        assert_eq!(particles("웹(개발)은(는)"), "웹(개발)은");
        assert_eq!(particles("게임 사(대행)와(과)"), "게임 사(대행)와");
        assert_eq!(particles("둘 다(이)다."), "둘 다다.");
        assert_eq!(particles("기업(이)다."), "기업이다.");
        assert_eq!(particles("ABC(dev)(이)다."), "ABC(dev)(이)다.");
        assert_eq!(particles("웹)(이)다."), "웹)(이)다.");
        assert_eq!(particles("(이)다"), "(이)다");
    }
}

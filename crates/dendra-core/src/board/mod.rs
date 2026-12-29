pub mod doc;
pub mod git;
pub mod handoff;
pub mod merge;
pub mod sync;
pub mod unattended;
mod unrecorded;

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use doc::{Doc, Layout, check_line, field_line, real_value, squash};

use crate::lang::{self, Lang};
use crate::{t, t_in};

pub const CARDS_DIR: &str = "board/cards";
pub const COMMENTS_DIR: &str = "board/comments";
pub const COMMENT_MAX: usize = 2000;
pub const MAX_NUMBER: u32 = 999_999;

pub const NUMBER_JUMP: u32 = 1000;

pub fn top_number(numbers: impl IntoIterator<Item = u32>) -> u32 {
    let mut v: Vec<u32> = numbers.into_iter().collect();
    v.sort_unstable();
    v.dedup();
    let mut top = 0u32;
    for n in v {
        if n > top.saturating_add(NUMBER_JUMP) {
            break;
        }
        top = n;
    }
    top
}

pub fn far_jump(numbers: impl IntoIterator<Item = u32>, n: u32) -> bool {
    n > top_number(numbers.into_iter().filter(|m| *m != n)).saturating_add(NUMBER_JUMP)
}

pub fn next_number(numbers: impl IntoIterator<Item = u32>) -> Result<u32, String> {
    free_above(top_number(numbers), |_| false)
}

pub fn free_above(top: u32, used: impl Fn(u32) -> bool) -> Result<u32, String> {
    (top.saturating_add(1)..=MAX_NUMBER)
        .find(|n| !used(*n))
        .ok_or_else(|| {
            t!(
                "카드 번호가 {max}에 닿아 더 만들 수 없습니다.",
                max = MAX_NUMBER
            )
        })
}
pub const TEMPLATE_PATH: &str = "board/card-template.md";

pub const WAITING_MARK: &str = "기다림:";
pub const WAITING_MARK_EN: &str = "Waiting for:";
pub const WAITING_MARKS: [&str; 2] = [WAITING_MARK, WAITING_MARK_EN];

pub fn waiting_mark(l: Lang) -> &'static str {
    match l {
        Lang::Ko => WAITING_MARK,
        Lang::En => WAITING_MARK_EN,
    }
}

pub fn after_waiting_mark(s: &str) -> Option<&str> {
    let lower = s.to_ascii_lowercase();
    WAITING_MARKS
        .iter()
        .filter_map(|m| lower.find(&m.to_ascii_lowercase()).map(|i| (i, m.len())))
        .min()
        .map(|(i, n)| &s[i + n..])
}

pub fn log_created(l: Lang) -> &'static str {
    match l {
        Lang::Ko => "만들었다.",
        Lang::En => "Created.",
    }
}

pub fn log_status(l: Lang) -> &'static str {
    match l {
        Lang::Ko => "상태",
        Lang::En => "Status",
    }
}

pub const BUILTIN_TEMPLATE: &str = "# <번호> <제목>

- 서비스 / 기능: <없으면 비워 둔다>
- 요청자: <>
- 상태: 대기 (상태와 옮기는 조건은 `board/flow.md`)
- 담당 역할: <>

## 할 일
<>

## 완료 조건
- [ ] <확인할 수 있는 문장으로 적는다>

## 기록
<진행하며 추가한다>
";

pub const BUILTIN_TEMPLATE_EN: &str = "# <number> <title>

- Service / feature: <leave empty if none>
- Requested by: <>
- Status: waiting (states and when to move them: `board/flow.md`)
- Role: <>

## To do
<>

## Done when
- [ ] <write a sentence that can be checked>

## Log
<add as you go>
";

pub fn builtin_template(l: Lang) -> &'static str {
    match l {
        Lang::Ko => BUILTIN_TEMPLATE,
        Lang::En => BUILTIN_TEMPLATE_EN,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Field {
    ko: &'static str,
    en: &'static str,
}

impl Field {
    fn name(self, l: Lang) -> &'static str {
        match l {
            Lang::Ko => self.ko,
            Lang::En => self.en,
        }
    }

    fn matches(self, key: &str) -> bool {
        let k = squash(key).to_lowercase();
        k == squash(self.ko).to_lowercase() || k == squash(self.en).to_lowercase()
    }
}

const F_SCOPE: Field = Field {
    ko: "서비스 / 기능",
    en: "Service / feature",
};
const F_REQUESTER: Field = Field {
    ko: "요청자",
    en: "Requested by",
};
const F_STATE: Field = Field {
    ko: "상태",
    en: "Status",
};
const F_ROLE: Field = Field {
    ko: "담당 역할",
    en: "Role",
};
const F_NODE: Field = Field {
    ko: "노드",
    en: "Node",
};
const F_WORKERS: Field = Field {
    ko: "작업한 쪽",
    en: "Worked by",
};
const F_REVIEW: Field = Field {
    ko: "검토 세션",
    en: "Review session",
};
const F_ASSIGNEE: Field = Field {
    ko: "맡은 사람",
    en: "Assignee",
};
const FIELDS: [Field; 8] = [
    F_SCOPE,
    F_REQUESTER,
    F_STATE,
    F_ROLE,
    F_ASSIGNEE,
    F_NODE,
    F_WORKERS,
    F_REVIEW,
];
const JUDGED: [Field; 3] = [F_NODE, F_WORKERS, F_REVIEW];

type Sect = Field;
const S_CONDITIONS: Sect = Field {
    ko: "완료 조건",
    en: "Done when",
};
const S_TODO: Sect = Field {
    ko: "할 일",
    en: "To do",
};
const S_LOG: Sect = Field {
    ko: "기록",
    en: "Log",
};
const S_STEPS: Sect = Field {
    ko: "차례",
    en: "Steps",
};

fn sections_of(lay: &Layout, s: Sect) -> Vec<&doc::Section> {
    lay.sections.iter().filter(|x| s.matches(&x.key)).collect()
}

fn section_of(lay: &Layout, s: Sect) -> Option<&doc::Section> {
    lay.sections.iter().find(|x| s.matches(&x.key))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum State {
    #[serde(rename = "대기")]
    Waiting,
    #[serde(rename = "진행")]
    Doing,
    #[serde(rename = "검토")]
    Review,
    #[serde(rename = "막힘")]
    Blocked,
    #[serde(rename = "완료")]
    Done,
    #[serde(rename = "취소")]
    Cancelled,
    #[serde(rename = "종료")]
    Ended,
}

pub const STATES: [State; 7] = [
    State::Waiting,
    State::Doing,
    State::Review,
    State::Blocked,
    State::Done,
    State::Cancelled,
    State::Ended,
];

impl State {
    pub fn as_str(self) -> &'static str {
        match self {
            State::Waiting => "대기",
            State::Doing => "진행",
            State::Review => "검토",
            State::Blocked => "막힘",
            State::Done => "완료",
            State::Cancelled => "취소",
            State::Ended => "종료",
        }
    }

    pub fn word(self, l: Lang) -> &'static str {
        match l {
            Lang::Ko => self.as_str(),
            Lang::En => match self {
                State::Waiting => "waiting",
                State::Doing => "doing",
                State::Review => "review",
                State::Blocked => "blocked",
                State::Done => "done",
                State::Cancelled => "canceled",
                State::Ended => "ended",
            },
        }
    }

    pub fn shown(self) -> &'static str {
        match self {
            State::Waiting => t!("대기"),
            State::Doing => t!("진행"),
            State::Review => t!("검토"),
            State::Blocked => t!("막힘"),
            State::Done => t!("완료"),
            State::Cancelled => t!("취소"),
            State::Ended => t!("종료"),
        }
    }

    pub fn parse(s: &str) -> Option<State> {
        let t = s.trim();
        STATES.into_iter().find(|st| {
            st.as_str() == t
                || st.word(Lang::En).eq_ignore_ascii_case(t)
                || (*st == State::Cancelled && t.eq_ignore_ascii_case("cancelled"))
        })
    }

    pub fn is_closed(self) -> bool {
        matches!(self, State::Done | State::Cancelled | State::Ended)
    }

    pub fn next(self) -> &'static [State] {
        use State::*;
        match self {
            Waiting => &[Doing, Blocked, Cancelled],
            Doing => &[Waiting, Review, Blocked, Cancelled],
            Review => &[Doing, Done, Blocked, Cancelled],
            Blocked => &[Waiting, Doing, Review, Cancelled],
            Done | Cancelled | Ended => &[],
        }
    }
}

impl std::fmt::Display for State {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Who {
    Node(i64),
    Person(String),
}

impl Who {
    pub fn parse(s: &str) -> Result<Who, String> {
        let t = s.trim();
        if t.is_empty() {
            return Err(t!("누구인지가 비어 있습니다.").into());
        }
        if t.contains(['\n', '\r', ',', '，']) {
            return Err(t!(
                "이름에 줄바꿈이나 쉼표는 쓸 수 없습니다: {name}",
                name = t.escape_debug()
            ));
        }
        let lower = t.to_lowercase();
        for prefix in ["노드", "node"] {
            if let Some(raw) = lower.strip_prefix(prefix) {
                let rest = raw.trim_start_matches([' ', ':', '#', '：']).trim();
                if !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()) {
                    let id = rest
                        .parse::<i64>()
                        .map_err(|_| t!("노드 번호가 너무 큽니다: {t}", t = t))?;
                    return Ok(Who::Node(id));
                }
                let explicit = raw.starts_with([':', '#', '：']);
                if rest.is_empty() || explicit || rest.starts_with(|c: char| c.is_ascii_digit()) {
                    return Err(t!(
                        "노드 번호가 없거나 숫자가 아닙니다: '{t}'. 노드는 `노드 7`처럼 번호까지 적습니다.",
                        t = t
                    ));
                }
            }
        }
        Ok(Who::Person(
            t.split_whitespace().collect::<Vec<_>>().join(" "),
        ))
    }

    pub fn label(&self) -> String {
        self.label_in(Lang::Ko)
    }

    pub fn label_in(&self, l: Lang) -> String {
        match (self, l) {
            (Who::Node(id), Lang::Ko) => format!("노드 {id}"),
            (Who::Node(id), Lang::En) => format!("node {id}"),
            (Who::Person(p), _) => p.clone(),
        }
    }

    pub fn shown(&self) -> String {
        match self {
            Who::Node(id) => t!("노드 {id}", id = id),
            Who::Person(p) => p.clone(),
        }
    }
}

pub fn shown_label(label: &str) -> String {
    match node_label(label) {
        Some((id, Some(tag))) => format!("{}@{tag}", Who::Node(id).shown()),
        Some((id, None)) => Who::Node(id).shown(),
        None => Who::parse(label).map_or_else(|_| label.to_string(), |w| w.shown()),
    }
}

pub const UNKNOWN_PC: &str = "?";

pub fn is_pc_tag(s: &str) -> bool {
    s.len() == 8
        && s.chars()
            .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
}

pub fn node_label(s: &str) -> Option<(i64, Option<String>)> {
    let t = s.trim();
    let (head, tag) = match t.rsplit_once('@') {
        Some((h, tag)) if is_pc_tag(tag.trim()) || tag.trim() == UNKNOWN_PC => {
            (h.trim(), Some(tag.trim().to_string()))
        }
        _ => (t, None),
    };
    match Who::parse(head) {
        Ok(Who::Node(id)) => Some((id, tag)),
        _ => None,
    }
}

pub fn own_node(label: &str) -> Option<i64> {
    match node_label(label) {
        Some((id, None)) => Some(id),
        _ => None,
    }
}

pub fn narrow_node(label: &str) -> Option<i64> {
    match node_label(label) {
        Some((id, None)) => Some(id),
        Some((id, Some(tag))) if tag == UNKNOWN_PC => Some(id),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Condition {
    pub text: String,
    pub checked: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Card {
    pub number: u32,
    pub file: String,
    pub title: String,
    pub service: Option<String>,
    pub feature: Option<String>,
    pub requester: Option<String>,
    pub state: Option<State>,
    pub state_text: String,
    pub role: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assignee: Option<String>,
    pub node_id: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node_label: Option<String>,
    pub workers: Vec<String>,
    #[serde(default)]
    pub reviewers: Vec<i64>,
    pub conditions: Vec<Condition>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub todo: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub notes: String,
    #[serde(default)]
    pub log: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub log_short: Vec<Option<String>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub worker_nodes: Vec<i64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub proposed: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub waiting: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sync: Option<sync::CardSync>,
    #[serde(default)]
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewCard {
    pub title: String,
    #[serde(default)]
    pub service: Option<String>,
    #[serde(default)]
    pub feature: Option<String>,
    #[serde(default)]
    pub role: Option<String>,
    #[serde(default)]
    pub conditions: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    pub requester: String,
}

pub const CARD_TITLE_CHARS: usize = 500;
pub const CARD_CONDITION_CHARS: usize = 500;
pub const CARD_CONDITIONS_MAX: usize = 30;
pub const CARD_BODY_CHARS: usize = 20_000;

pub fn check_new_limits(new: &NewCard) -> Result<(), String> {
    if new.title.trim().chars().count() > CARD_TITLE_CHARS {
        return Err(t!("제목이 너무 깁니다(500자까지).").into());
    }
    let conditions = new.conditions.iter().filter(|c| !c.trim().is_empty());
    if conditions.clone().count() > CARD_CONDITIONS_MAX {
        return Err(t!("완료 조건이 너무 많습니다(30개까지).").into());
    }
    if conditions
        .into_iter()
        .any(|c| c.trim().chars().count() > CARD_CONDITION_CHARS)
    {
        return Err(t!("완료 조건 하나가 너무 깁니다(500자까지).").into());
    }
    if new
        .body
        .as_ref()
        .is_some_and(|b| b.chars().count() > CARD_BODY_CHARS)
    {
        return Err(t!("할 일 글이 너무 깁니다(2만 자까지).").into());
    }
    Ok(())
}

fn body_lines(body: &str) -> Vec<String> {
    let mut lines: Vec<String> = body
        .replace("\r\n", "\n")
        .split(['\n', '\r', '\u{2028}', '\u{2029}'])
        .map(|l| {
            let l: String = l
                .chars()
                .filter(|c| !is_bidi_control(*c) && (*c == '\t' || !c.is_control()))
                .collect();
            let l = l.trim_end();
            let lead = l.len() - l.trim_start().len();
            let rest = &l[lead..];
            if rest.starts_with('#') || rest.starts_with("```") || rest.starts_with("~~~") {
                format!("{}\\{rest}", &l[..lead])
            } else {
                l.to_string()
            }
        })
        .collect();
    while lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    let blank = lines.iter().take_while(|l| l.is_empty()).count();
    lines.drain(..blank);
    lines
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Move {
    pub to: String,
    #[serde(default)]
    pub by: Option<String>,
    #[serde(default)]
    pub reason: Option<String>,
    #[serde(default)]
    pub waiting: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    pub cards: Vec<Card>,
    pub action: String,
    pub commit: Option<String>,
    pub commit_error: Option<String>,
    #[serde(default)]
    pub notices: Vec<String>,
}

impl Change {
    pub fn none() -> Change {
        Change {
            cards: Vec::new(),
            action: String::new(),
            commit: None,
            commit_error: None,
            notices: Vec::new(),
        }
    }
}

pub fn slug(title: &str) -> String {
    let mut out = String::new();
    for c in title.chars() {
        let sep = c.is_whitespace() || c.is_control() || "<>:\"/\\|?*".contains(c);
        if sep {
            if !out.ends_with('-') {
                out.push('-');
            }
        } else {
            out.push(c);
        }
    }
    let cut: String = out
        .trim_matches(['-', '.'])
        .chars()
        .take(50)
        .collect::<String>();
    cut.trim_matches(['-', '.']).to_string()
}

pub fn number_of(file_name: &str) -> Option<u32> {
    let lower = file_name.to_lowercase();
    let stem = lower.strip_suffix(".md")?;
    let digits: String = stem.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        return None;
    }
    let rest = &stem[digits.len()..];
    if !(rest.is_empty() || rest.starts_with('-')) {
        return None;
    }
    digits.parse().ok().filter(|n| *n <= MAX_NUMBER)
}

pub fn file_name(number: u32, title: &str) -> String {
    let s = slug(title);
    if s.is_empty() {
        format!("{number:03}.md")
    } else {
        format!("{number:03}-{s}.md")
    }
}

pub fn one_line(what: &str, v: &str) -> Result<String, String> {
    if v.trim().contains(['\n', '\r', '\u{2028}', '\u{2029}']) {
        return Err(t!("{what}에는 줄바꿈을 쓸 수 없습니다.", what = what));
    }
    let t = plain_line(v);
    let t = t.trim();
    if t.is_empty() {
        return Err(t!("{what}이(가) 비어 있습니다.", what = what));
    }
    Ok(t.to_string())
}

pub const NAME_MAX: usize = 100;

pub fn is_bidi_control(c: char) -> bool {
    matches!(
        c,
        '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}' | '\u{200E}' | '\u{200F}' | '\u{061C}'
    )
}

pub fn plain_line(s: &str) -> String {
    s.chars()
        .filter(|c| !is_bidi_control(*c))
        .map(|c| {
            if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}') {
                ' '
            } else {
                c
            }
        })
        .collect()
}

pub fn plain_name(s: &str) -> String {
    plain_line(s).trim().chars().take(NAME_MAX).collect()
}

pub fn fold_name(s: &str) -> String {
    let mut out: Vec<char> = Vec::with_capacity(s.len());
    for c in s.chars() {
        let c = match c {
            '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
            '\u{00AD}' | '\u{200B}'..='\u{200D}' | '\u{2060}' | '\u{FEFF}' => continue,
            c if is_bidi_control(c) => continue,
            c => c,
        };
        let joined = out.last().and_then(|&p| {
            let (p, n) = (p as u32, c as u32);
            if (0x1100..=0x1112).contains(&p) && (0x1161..=0x1175).contains(&n) {
                char::from_u32(0xAC00 + ((p - 0x1100) * 21 + (n - 0x1161)) * 28)
            } else if (0xAC00..=0xD7A3).contains(&p)
                && (p - 0xAC00) % 28 == 0
                && (0x11A8..=0x11C2).contains(&n)
            {
                char::from_u32(p + n - 0x11A7)
            } else {
                None
            }
        });
        match joined {
            Some(j) => {
                out.pop();
                out.push(j);
            }
            None => out.push(c),
        }
    }
    let lower = out.into_iter().collect::<String>().to_lowercase();
    lower.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn person_key(s: &str) -> String {
    fold_name(s)
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect()
}

pub fn is_agent_name(s: &str) -> bool {
    matches!(person_key(s).as_str(), "claude" | "claudecode" | "codex")
}

fn refuse_confirmer(who: &Who) -> Result<(), String> {
    let Who::Person(name) = who else {
        return Ok(());
    };
    if !fold_name(name).chars().any(char::is_alphabetic) {
        return Err(t!(
            "확인한 사람의 이름에는 글자가 있어야 합니다: {name}",
            name = name
        ));
    }
    if is_agent_name(name) {
        return Err(t!(
            "{who}은(는) 에이전트 이름이라 확인한 사람이 될 수 없습니다. 확인한 사람의 이름을 적으십시오.",
            who = name
        ));
    }
    Ok(())
}

pub fn is_worker(workers: &[String], label: &str) -> bool {
    let want = fold_name(label);
    let unknown = format!("{want}@{UNKNOWN_PC}");
    let key = person_key(label);
    workers.iter().any(|w| {
        let both_nodes = node_label(w).is_some() && node_label(label).is_some();
        let folded = fold_name(w);
        folded == want
            || folded == unknown
            || (!both_nodes && !key.is_empty() && person_key(w) == key)
    })
}

pub fn git_name(s: &str) -> String {
    plain_name(s)
        .replace(['<', '>'], "")
        .trim_matches(|c: char| c == ' ' || ".,:;\"'\\".contains(c))
        .to_string()
}

struct Loaded {
    path: PathBuf,
    doc: Doc,
    card: Card,
}

fn field_lines(doc: &Doc, lay: &Layout) -> Vec<doc::FieldLine> {
    (0..lay.header_end)
        .filter(|i| !lay.fenced[*i] && Some(*i) != lay.title)
        .filter_map(|i| field_line(i, &doc.lines[i].text))
        .collect()
}

fn find_field(doc: &Doc, lay: &Layout, field: Field) -> Option<doc::FieldLine> {
    field_lines(doc, lay)
        .into_iter()
        .find(|f| field.matches(&f.key))
}

fn overlap(doc: &Doc) -> Option<(Field, usize)> {
    let lay = doc.layout();
    let lines = field_lines(doc, &lay);
    JUDGED.into_iter().find_map(|field| {
        lines
            .iter()
            .filter(|f| field.matches(&f.key))
            .nth(1)
            .map(|f| (field, f.line + 1))
    })
}

fn refuse_overlap(num: &str, doc: &Doc) -> Result<(), String> {
    match overlap(doc) {
        Some((field, line)) => Err(t!(
            "카드 {num}에 '{name}' 줄이 둘 이상입니다({line}번째 줄, 두 말로 적은 것 포함). 누가 작업했고 누가 \
             검토하는지 가릴 수 없어 카드를 바꾸지 않습니다. 카드 파일에서 하나만 남기십시오.",
            num = num,
            name = field.name(lang::ui()),
            line = line
        )),
        None => Ok(()),
    }
}

fn field_value(doc: &Doc, f: &doc::FieldLine) -> String {
    doc.lines[f.line].text[f.value_at..].trim().to_string()
}

fn set_field(doc: &mut Doc, l: Lang, field: Field, value: &str) {
    let lay = doc.layout();
    if let Some(f) = find_field(doc, &lay, field) {
        let line = &mut doc.lines[f.line];
        let mut t = line.text[..f.value_at].to_string();
        if value.is_empty() {
            t = t.trim_end().to_string();
        } else {
            t.push_str(value);
        }
        line.text = t;
        return;
    }
    let last_field = (0..lay.header_end)
        .filter(|i| !lay.fenced[*i])
        .filter(|i| field_line(*i, &doc.lines[*i].text).is_some())
        .max();
    let at = match (last_field, lay.title) {
        (Some(i), _) => i + 1,
        (None, Some(t)) => t + 1,
        (None, None) => 0,
    };
    let name = field.name(l);
    let text = if value.is_empty() {
        format!("- {name}:")
    } else {
        format!("- {name}: {value}")
    };
    doc.insert(at, text);
}

fn set_state(doc: &mut Doc, l: Lang, to: State) -> Result<(), String> {
    let lay = doc.layout();
    let f = find_field(doc, &lay, F_STATE).ok_or(t!("상태 줄이 없습니다."))?;
    let line = &mut doc.lines[f.line];
    let value = &line.text[f.value_at..];
    let word_len = value
        .find(|c: char| c.is_whitespace() || c == '(')
        .unwrap_or(value.len());
    let mut t = line.text[..f.value_at].to_string();
    t.push_str(to.word(l));
    t.push_str(&value[word_len..]);
    line.text = t;
    Ok(())
}

fn append_log(doc: &mut Doc, l: Lang, today: &str, text: &str) {
    let entry = format!("- {today}: {text}");
    let lay = doc.layout();
    match section_of(&lay, S_LOG) {
        Some(s) => {
            let last = (s.heading + 1..s.end)
                .rev()
                .find(|i| !doc.lines[*i].text.trim().is_empty())
                .unwrap_or(s.heading);
            doc.insert(last + 1, entry);
        }
        None => {
            let n = doc.lines.len();
            let mut at = n;
            if n > 0 && !doc.lines[n - 1].text.trim().is_empty() {
                doc.insert(at, String::new());
                at += 1;
            }
            doc.insert(at, format!("## {}", S_LOG.name(l)));
            doc.insert(at + 1, entry);
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tags {
    pub synced: bool,
    pub pc: Option<String>,
    pub own: Option<std::cell::RefCell<OwnNodes>>,
    pub proofs: Option<Proofs>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NodeProof {
    pub number: u32,
    pub title: String,
    pub top: bool,
    pub here: bool,
    pub service: Option<String>,
    pub elsewhere: bool,
}

pub type Proofs = std::collections::BTreeMap<i64, NodeProof>;

pub type OwnNodes = std::collections::BTreeMap<i64, std::collections::BTreeSet<u32>>;

impl Tags {
    pub fn vouch(&self, number: u32, label: String) -> String {
        let Some(own) = &self.own else {
            return label;
        };
        match node_label(&label) {
            Some((id, None)) if !own.borrow().get(&id).is_some_and(|c| c.contains(&number)) => {
                format!("노드 {id}@{UNKNOWN_PC}")
            }
            _ => label,
        }
    }

    pub fn proved(&self, id: i64, number: u32, title: &str, service: Option<&str>) -> bool {
        let Some(p) = self.proofs.as_ref().and_then(|p| p.get(&id)) else {
            return false;
        };
        p.number == number
            && (p.here
                || (p.title.trim() == title.trim()
                    && (p.elsewhere || (p.service.is_some() && p.service.as_deref() == service))))
    }

    fn read(&self, number: u32, title: &str, service: Option<&str>, raw: &str) -> Option<String> {
        if !self.synced
            && self.proofs.is_some()
            && let Some((id, None)) = node_label(raw)
        {
            return Some(if self.proved(id, number, title, service) {
                Who::Node(id).label()
            } else {
                format!("노드 {id}@{UNKNOWN_PC}")
            });
        }
        self.data_label(raw).map(|l| self.vouch(number, l))
    }

    pub fn claim(&self, id: i64, number: u32) {
        if let Some(own) = &self.own {
            own.borrow_mut().entry(id).or_default().insert(number);
        }
    }

    pub fn data_label(&self, raw: &str) -> Option<String> {
        match node_label(raw) {
            Some((id, None)) if self.synced => Some(format!("노드 {id}@{UNKNOWN_PC}")),
            Some((id, None)) => Some(Who::Node(id).label()),
            Some((id, Some(t))) if self.pc.as_deref() == Some(t.as_str()) => {
                Some(Who::Node(id).label())
            }
            Some((id, Some(t))) => Some(format!("노드 {id}@{t}")),
            None => Who::parse(raw).ok().map(|w| w.label()),
        }
    }

    pub fn file_label(&self, l: Lang, label: &str) -> String {
        match node_label(label) {
            Some((id, None)) => match (&self.pc, self.synced) {
                (Some(pc), true) => format!("{}@{pc}", Who::Node(id).label_in(l)),
                _ => Who::Node(id).label_in(l),
            },
            Some((id, Some(t))) if t == UNKNOWN_PC => Who::Node(id).label_in(l),
            Some((id, Some(t))) => format!("{}@{t}", Who::Node(id).label_in(l)),
            None => Who::parse(label).map_or_else(|_| label.to_string(), |w| w.label_in(l)),
        }
    }

    fn node_value(&self, id: i64) -> String {
        match &self.pc {
            Some(pc) => format!("{id}@{pc}"),
            None => id.to_string(),
        }
    }

    fn field_label(&self, l: Lang, label: &str) -> String {
        match (node_label(label), &self.pc) {
            (Some((id, None)), Some(pc)) => format!("{}@{pc}", Who::Node(id).label_in(l)),
            _ => self.file_label(l, label),
        }
    }

    fn labels_in(&self, l: Lang, labels: &[String]) -> String {
        labels
            .iter()
            .map(|w| self.field_label(l, w))
            .collect::<Vec<_>>()
            .join(", ")
    }
}

fn read_card(number: u32, file: &str, doc: &Doc, tags: &Tags) -> Card {
    let lay = doc.layout();
    let mut warnings = Vec::new();

    let title = lay
        .title
        .and_then(|i| doc::heading(&doc.lines[i].text))
        .map(|(_, t)| t)
        .unwrap_or_default();
    let title = match title.split_once(char::is_whitespace) {
        Some((n, rest)) if n.chars().all(|c| c.is_ascii_digit()) => {
            if n.parse::<u32>().ok() != Some(number) {
                warnings.push(t!(
                    "제목 줄의 번호({n})가 파일 이름의 번호({number})와 다릅니다. 파일 이름을 따릅니다.",
                    n = n,
                    number = format!("{number:03}")
                ));
            }
            rest.trim().to_string()
        }
        _ if title.chars().all(|c| c.is_ascii_digit()) => String::new(),
        _ => title,
    };

    let mut seen: Vec<Field> = Vec::new();
    for f in field_lines(doc, &lay) {
        if let Some(k) = FIELDS.into_iter().find(|k| k.matches(&f.key)) {
            if seen.contains(&k) {
                warnings.push(t!(
                    "'{name}' 줄이 둘 이상입니다({line}번째 줄). 앞의 것을 씁니다.",
                    name = k.name(lang::ui()),
                    line = f.line + 1
                ));
            }
            seen.push(k);
        }
    }
    let get = |field: Field| -> Option<String> {
        find_field(doc, &lay, field).map(|f| field_value(doc, &f))
    };

    let (service, feature) = match get(F_SCOPE).as_deref().and_then(real_value) {
        Some(v) => match v.split_once('/') {
            Some((s, f)) => (real_value(s), real_value(f)),
            None => (Some(v), None),
        },
        None => (None, None),
    };
    let state_text = get(F_STATE).unwrap_or_default();
    let word = state_text
        .split(|c: char| c.is_whitespace() || c == '(')
        .next()
        .unwrap_or_default();
    let state = State::parse(word);
    if get(F_STATE).is_none() {
        warnings.push(t!("상태 줄(`- 상태: 대기`)이 없습니다.").into());
    } else if state.is_none() {
        warnings.push(t!(
            "상태를 알 수 없습니다: '{state}'. 대기, 진행, 검토, 막힘, 완료, 취소, 종료 중 하나여야 합니다.",
            state = state_text
        ));
    }
    let read = |raw: &str| tags.read(number, &title, service.as_deref(), raw);
    let node_label = match get(F_NODE).as_deref().and_then(real_value) {
        Some(v) => {
            let (head, tag) = match v.rsplit_once('@') {
                Some((h, t)) => (h.trim().to_string(), Some(t.trim().to_string())),
                None => (v.clone(), None),
            };
            let id = match Who::parse(&head) {
                Ok(Who::Node(id)) => Some(id),
                _ => head.parse::<i64>().ok(),
            };
            match (id, tag) {
                (Some(id), None) => read(&format!("노드 {id}")),
                (Some(id), Some(t)) if is_pc_tag(&t) || t == UNKNOWN_PC => {
                    read(&format!("노드 {id}@{t}"))
                }
                _ => {
                    warnings.push(t!("노드 칸을 읽을 수 없습니다: '{v}'", v = v));
                    None
                }
            }
        }
        None => None,
    };
    let workers: Vec<String> = get(F_WORKERS)
        .as_deref()
        .and_then(real_value)
        .map(|v| {
            v.split([',', '，'])
                .filter_map(&read)
                .fold(Vec::new(), |mut all, w| {
                    if !all.contains(&w) {
                        all.push(w);
                    }
                    all
                })
        })
        .unwrap_or_default();
    let reviewers: Vec<i64> = get(F_REVIEW)
        .as_deref()
        .and_then(real_value)
        .map(|v| {
            v.split([',', '，'])
                .filter_map(&read)
                .filter_map(|w| own_node(&w))
                .collect()
        })
        .unwrap_or_default();
    let node_id = node_label.as_deref().and_then(own_node).or_else(|| {
        node_label.as_ref()?;
        let proofs = tags.proofs.as_ref()?;
        workers.iter().rev().filter_map(|w| own_node(w)).find(|n| {
            !reviewers.contains(n) && proofs.get(n).is_some_and(|p| p.top && p.number == number)
        })
    });

    let mut conditions = Vec::new();
    let cond_sections = sections_of(&lay, S_CONDITIONS);
    if cond_sections.is_empty() {
        warnings.push(t!("'## 완료 조건' 절이 없습니다.").into());
    }
    for s in cond_sections {
        for i in s.heading + 1..s.end {
            if lay.fenced[i] {
                continue;
            }
            if let Some(c) = check_line(i, &doc.lines[i].text)
                && real_value(&c.text).is_some()
            {
                conditions.push(Condition {
                    text: c.text,
                    checked: c.checked,
                });
            }
        }
    }
    let todo = todo_text(doc, &lay);
    let notes = other_text(doc, &lay);
    let log: Vec<String> = sections_of(&lay, S_LOG)
        .into_iter()
        .flat_map(|s| {
            (s.heading + 1..s.end)
                .map(|i| doc.lines[i].text.trim_end().to_string())
                .filter(|t| real_value(t).is_some())
        })
        .collect();
    let waiting = (state == Some(State::Blocked))
        .then(|| crate::report::log_events(&log))
        .and_then(|e| e.into_iter().rev().find(|e| e.to == State::Blocked))
        .and_then(|e| e.waiting);

    Card {
        number,
        file: file.to_string(),
        title,
        service,
        feature,
        requester: get(F_REQUESTER).as_deref().and_then(real_value),
        state,
        state_text,
        role: get(F_ROLE).as_deref().and_then(real_value),
        assignee: get(F_ASSIGNEE).as_deref().and_then(real_value),
        node_id,
        node_label,
        workers,
        reviewers,
        conditions,
        todo,
        notes,
        log,
        log_short: Vec::new(),
        worker_nodes: Vec::new(),
        proposed: Vec::new(),
        waiting,
        sync: None,
        warnings,
    }
}

fn other_text(doc: &Doc, lay: &Layout) -> String {
    let mut used = vec![false; doc.lines.len()];
    if let Some(t) = lay.title {
        used[t] = true;
    }
    for f in field_lines(doc, lay) {
        used[f.line] |= FIELDS.into_iter().any(|k| k.matches(&f.key));
    }
    for s in [S_TODO, S_LOG, S_STEPS]
        .into_iter()
        .flat_map(|k| sections_of(lay, k))
    {
        used[s.heading..s.end].fill(true);
    }
    for s in sections_of(lay, S_CONDITIONS) {
        used[s.heading] = true;
        for i in s.heading + 1..s.end {
            used[i] = !lay.fenced[i] && check_line(i, &doc.lines[i].text).is_some();
        }
    }
    let lines: Vec<&str> = doc
        .lines
        .iter()
        .zip(used)
        .filter(|(_, u)| !u)
        .map(|(l, _)| l.text.trim_end())
        .filter(|l| real_value(l).is_some())
        .collect();
    lines.join("\n")
}

fn todo_text(doc: &Doc, lay: &Layout) -> String {
    let mut lines: Vec<&str> = Vec::new();
    for s in sections_of(lay, S_TODO) {
        for line in &doc.lines[s.heading + 1..s.end] {
            let line = line.text.trim_end();
            let t = line.trim();
            if t.starts_with('<') && t.ends_with('>') {
                continue;
            }
            lines.push(line);
        }
    }
    let lines: Vec<String> = lines
        .iter()
        .map(|l| {
            let rest = l.trim_start();
            match rest.strip_prefix('\\') {
                Some(r) if r.starts_with('#') || r.starts_with("```") || r.starts_with("~~~") => {
                    format!("{}{r}", &l[..l.len() - rest.len()])
                }
                _ => (*l).to_string(),
            }
        })
        .collect();
    lines.join("\n").trim_matches('\n').to_string()
}

fn condition_lines(doc: &Doc) -> Vec<doc::CheckLine> {
    let lay = doc.layout();
    sections_of(&lay, S_CONDITIONS)
        .into_iter()
        .flat_map(|s| s.heading + 1..s.end)
        .filter(|i| !lay.fenced[*i])
        .filter_map(|i| check_line(i, &doc.lines[i].text))
        .filter(|c| real_value(&c.text).is_some())
        .collect()
}

fn scope_text(l: Lang, service: &str, feature: Option<&str>) -> String {
    match feature {
        Some(f) => t_in!(
            l,
            "서비스 {service}의 기능 {feature}",
            service = service,
            feature = f
        ),
        None => t_in!(l, "서비스 {service}", service = service),
    }
}

fn cut_title(t: &str) -> String {
    const MAX: usize = 60;
    if t.chars().count() <= MAX {
        t.to_string()
    } else {
        format!("{}…", t.chars().take(MAX).collect::<String>())
    }
}

pub struct Board {
    root: PathBuf,
    place: PathBuf,
    tags: Tags,
    recorder: Option<Recorder>,
    muted: std::cell::Cell<bool>,
    staged: std::cell::RefCell<Option<(u32, sync::Op)>>,
    author: Option<AuthorName>,
}

pub type Recorder = std::sync::Arc<dyn Fn(u32, &sync::Op, &Change) + Send + Sync>;

pub type AuthorName = std::sync::Arc<dyn Fn() -> String + Send + Sync>;

impl Board {
    pub fn new(root: impl Into<PathBuf>) -> Board {
        let root = root.into();
        Board {
            place: root.clone(),
            root,
            tags: Tags::default(),
            recorder: None,
            muted: Default::default(),
            staged: std::cell::RefCell::new(None),
            author: None,
        }
    }

    pub fn synced(root: impl Into<PathBuf>, place: impl Into<PathBuf>, pc: &str) -> Board {
        Board {
            root: root.into(),
            place: place.into(),
            tags: Tags {
                synced: true,
                pc: Some(pc.to_string()),
                own: None,
                proofs: None,
            },
            recorder: None,
            muted: Default::default(),
            staged: std::cell::RefCell::new(None),
            author: None,
        }
    }

    pub fn with_pc(mut self, pc: Option<String>) -> Board {
        if self.tags.pc.is_none()
            && let Some(p) = pc.filter(|p| is_pc_tag(p))
        {
            self.tags.pc = Some(p);
        }
        self
    }

    pub fn with_own_nodes(mut self, own: OwnNodes) -> Board {
        self.tags.own = Some(std::cell::RefCell::new(own));
        self
    }

    pub fn with_proofs(mut self, proofs: Proofs) -> Board {
        self.tags.proofs = Some(proofs);
        self
    }

    pub fn with_recorder(mut self, r: Recorder) -> Board {
        self.recorder = Some(r);
        self
    }

    pub fn with_author(mut self, a: AuthorName) -> Board {
        self.author = Some(a);
        self
    }

    fn stage(&self, number: u32, op: impl FnOnce() -> sync::Op) {
        if self.recorder.is_some() {
            *self.staged.borrow_mut() = Some((number, op()));
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn place(&self) -> &Path {
        &self.place
    }

    pub fn is_synced(&self) -> bool {
        self.tags.synced
    }

    pub fn tags(&self) -> &Tags {
        &self.tags
    }

    pub fn card_path(&self, card: &Card) -> PathBuf {
        self.place.join(crate::paths::native(&card.file))
    }

    pub fn lang(&self) -> Lang {
        lang::repo(&self.root)
    }

    fn cards_dir(&self) -> PathBuf {
        self.place.join(CARDS_DIR)
    }

    pub fn parse_card(&self, number: u32, file: &str, text: &str) -> Card {
        read_card(number, file, &Doc::parse(text), &self.tags)
    }

    fn files(&self) -> Result<Vec<(u32, String)>, String> {
        let dir = self.cards_dir();
        let entries = match std::fs::read_dir(&dir) {
            Ok(e) => e,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => {
                return Err(t!(
                    "카드 폴더를 읽을 수 없습니다: {path}: {e}",
                    path = dir.display(),
                    e = e
                ));
            }
        };
        let mut out = Vec::new();
        for e in entries.flatten() {
            if !e.file_type().map(|t| t.is_file()).unwrap_or(false) {
                continue;
            }
            let Some(name) = e.file_name().to_str().map(str::to_string) else {
                continue;
            };
            if let Some(n) = number_of(&name) {
                out.push((n, name));
            }
        }
        out.sort();
        Ok(out)
    }

    fn load_file(&self, number: u32, name: &str) -> Result<Loaded, String> {
        let path = self.cards_dir().join(name);
        let bytes = std::fs::read(&path).map_err(|e| {
            t!(
                "카드 파일을 읽을 수 없습니다: {path}: {e}",
                path = path.display(),
                e = e
            )
        })?;
        let text = String::from_utf8(bytes).map_err(|_| {
            t!(
                "카드 파일이 UTF-8이 아닙니다: {path}. 편집기에서 UTF-8로 저장하십시오.",
                path = path.display()
            )
        })?;
        if text.contains('\0') {
            return Err(t!(
                "카드 파일이 깨져 있습니다(갑자기 꺼지며 다 쓰이지 못한 것으로 보입니다): {path}. Dendra를 껐다 켜면 마지막에 저장된 글로 되살립니다.",
                path = path.display()
            ));
        }
        let doc = Doc::parse(&text);
        let card = read_card(number, &format!("{CARDS_DIR}/{name}"), &doc, &self.tags);
        Ok(Loaded { path, doc, card })
    }

    fn load(&self, number: u32) -> Result<Loaded, String> {
        let found: Vec<String> = self
            .files()?
            .into_iter()
            .filter(|(n, _)| *n == number)
            .map(|(_, name)| name)
            .collect();
        let num = format!("{number:03}");
        match found.as_slice() {
            [] => Err(t!("카드 {num}이 없습니다.", num = num)),
            [name] => self.load_file(number, name),
            many => Err(t!(
                "번호가 {num}인 카드 파일이 여럿입니다: {files}. 하나만 남기십시오.",
                num = num,
                files = many.join(", ")
            )),
        }
    }

    pub fn list(&self) -> Result<(Vec<Card>, Vec<String>), String> {
        let (mut cards, problems) = self.list_with_log()?;
        for c in &mut cards {
            c.log.clear();
        }
        Ok((cards, problems))
    }

    pub fn list_with_log(&self) -> Result<(Vec<Card>, Vec<String>), String> {
        let files = self.files()?;
        let mut cards = Vec::new();
        let mut problems = Vec::new();
        for (i, (n, name)) in files.iter().enumerate() {
            let dup = files.iter().enumerate().any(|(j, (m, _))| j != i && m == n);
            if dup {
                problems.push(t!(
                    "번호가 {num}인 카드 파일이 여럿입니다: {files}. 하나만 남기십시오.",
                    num = format!("{n:03}"),
                    files = name
                ));
            }
            match self.load_file(*n, name) {
                Ok(l) => cards.push(l.card),
                Err(e) => problems.push(e),
            }
        }
        Ok((cards, problems))
    }

    pub fn unreadable(&self) -> Result<Vec<(String, Option<String>)>, String> {
        let mut out = Vec::new();
        for (n, name) in self.files()? {
            if self.load_file(n, &name).is_err() {
                let text = std::fs::read(self.cards_dir().join(&name))
                    .ok()
                    .map(|b| String::from_utf8_lossy(&b).into_owned());
                out.push((name, text));
            }
        }
        Ok(out)
    }

    pub fn get(&self, number: u32) -> Result<Card, String> {
        Ok(self.load(number)?.card)
    }

    pub fn create(&self, new: &NewCard, today: &str) -> Result<Change, String> {
        self.create_at(new, today, None)
    }

    pub fn numbers(&self) -> Result<Vec<u32>, String> {
        let mut v: Vec<u32> = self.files()?.into_iter().map(|(n, _)| n).collect();
        v.dedup();
        Ok(v)
    }

    pub fn comment_numbers(&self) -> std::collections::BTreeSet<u32> {
        let mut out = std::collections::BTreeSet::new();
        let Ok(rd) = std::fs::read_dir(self.place.join(crate::paths::native(COMMENTS_DIR))) else {
            return out;
        };
        for e in rd.flatten() {
            if let Some(name) = e.file_name().to_str()
                && name.len() >= 3
                && name.bytes().all(|b| b.is_ascii_digit())
                && let Ok(n) = name.parse::<u32>()
                && (1..=MAX_NUMBER).contains(&n)
                && std::fs::read_dir(e.path()).is_ok_and(|mut d| d.next().is_some())
            {
                out.insert(n);
            }
        }
        out
    }

    pub fn next_free(&self) -> Result<u32, String> {
        let cards = self.numbers()?;
        let mut used = self.comment_numbers();
        used.extend(&cards);
        free_above(top_number(cards), |n| used.contains(&n))
    }

    pub fn create_at(
        &self,
        new: &NewCard,
        today: &str,
        number: Option<u32>,
    ) -> Result<Change, String> {
        let lang = self.lang();
        let title = one_line(t!("제목"), &new.title)?;
        let requester = one_line(t!("요청자"), &new.requester)?;
        let opt = |what: &str, v: &Option<String>| -> Result<Option<String>, String> {
            match v {
                Some(v) => one_line(what, v).map(Some),
                None => Ok(None),
            }
        };
        let service = opt(t!("서비스"), &new.service)?;
        let feature = opt(t!("기능"), &new.feature)?;
        let role = opt(t!("담당 역할"), &new.role)?;
        if feature.is_some() && service.is_none() {
            return Err(t!("기능을 주려면 서비스도 주어야 합니다(--service).").into());
        }
        for s in [&service, &feature].into_iter().flatten() {
            if s.contains('/') {
                return Err(t!(
                    "서비스와 기능 이름에는 '/'를 쓸 수 없습니다(칸에서 둘을 나누는 글자입니다): {name}",
                    name = s
                ));
            }
        }
        let conditions = new
            .conditions
            .iter()
            .map(|c| one_line(t!("완료 조건"), c))
            .collect::<Result<Vec<_>, _>>()?;

        let number = match number {
            Some(n) if self.files()?.iter().any(|(m, _)| *m == n) => {
                return Err(t!(
                    "카드 {num}이(가) 이미 있습니다.",
                    num = format!("{n:03}")
                ));
            }
            Some(n) if n > MAX_NUMBER => {
                return Err(t!(
                    "카드 번호가 {max}에 닿아 더 만들 수 없습니다.",
                    max = MAX_NUMBER
                ));
            }
            Some(n) => n,
            None => self.next_free()?,
        };
        let builtin = builtin_template(lang);
        let template = match std::fs::read(self.root.join(TEMPLATE_PATH)) {
            Ok(b) => String::from_utf8(b).unwrap_or_else(|_| builtin.to_string()),
            Err(_) => builtin.to_string(),
        };
        let mut doc = Doc::parse(&template);

        let lay = doc.layout();
        let heading = format!("# {number:03} {title}");
        match lay.title {
            Some(i) => doc.lines[i].text = heading,
            None => {
                doc.insert(0, heading);
                doc.insert(1, String::new());
            }
        }
        let scope = match (&service, &feature) {
            (Some(s), Some(f)) => format!("{s} / {f}"),
            (Some(s), None) => s.clone(),
            _ => String::new(),
        };
        set_field(&mut doc, lang, F_SCOPE, &scope);
        set_field(&mut doc, lang, F_REQUESTER, &requester);
        if find_field(&doc, &doc.layout(), F_STATE).is_none() {
            set_field(&mut doc, lang, F_STATE, State::Waiting.word(lang));
        } else {
            set_state(&mut doc, lang, State::Waiting)?;
        }
        if let Some(r) = &role {
            set_field(&mut doc, lang, F_ROLE, r);
        }
        if !conditions.is_empty() {
            let lay = doc.layout();
            match section_of(&lay, S_CONDITIONS) {
                Some(s) => {
                    let placeholders: Vec<usize> = (s.heading + 1..s.end)
                        .filter(|i| !lay.fenced[*i])
                        .filter(|i| {
                            check_line(*i, &doc.lines[*i].text)
                                .is_some_and(|c| real_value(&c.text).is_none())
                        })
                        .collect();
                    let at = placeholders.first().copied().unwrap_or(s.heading + 1);
                    for i in placeholders.iter().rev() {
                        doc.lines.remove(*i);
                    }
                    for (k, c) in conditions.iter().enumerate() {
                        doc.insert(at + k, format!("- [ ] {c}"));
                    }
                }
                None => {
                    let at = section_of(&lay, S_LOG).map_or(doc.lines.len(), |s| s.heading);
                    doc.insert(at, format!("## {}", S_CONDITIONS.name(lang)));
                    for (k, c) in conditions.iter().enumerate() {
                        doc.insert(at + 1 + k, format!("- [ ] {c}"));
                    }
                    doc.insert(at + 1 + conditions.len(), String::new());
                }
            }
        }
        let body = new.body.as_deref().map(body_lines).unwrap_or_default();
        if !body.is_empty() {
            let lay = doc.layout();
            let at = match section_of(&lay, S_TODO) {
                Some(s) => {
                    let placeholders: Vec<usize> = (s.heading + 1..s.end)
                        .filter(|i| {
                            let t = doc.lines[*i].text.trim();
                            t.starts_with('<') && t.ends_with('>')
                        })
                        .collect();
                    let at = placeholders.first().copied().unwrap_or(s.heading + 1);
                    for i in placeholders.iter().rev() {
                        doc.lines.remove(*i);
                    }
                    at
                }
                None => {
                    let at = section_of(&lay, S_CONDITIONS)
                        .or_else(|| section_of(&lay, S_LOG))
                        .map_or(doc.lines.len(), |s| s.heading);
                    doc.insert(at, format!("## {}", S_TODO.name(lang)));
                    doc.insert(at + 1, String::new());
                    at + 1
                }
            };
            for (k, line) in body.into_iter().enumerate() {
                doc.insert(at + k, line);
            }
        }
        let lay = doc.layout();
        if let Some(s) = section_of(&lay, S_LOG) {
            let blanks: Vec<usize> = (s.heading + 1..s.end)
                .filter(|i| {
                    let t = doc.lines[*i].text.trim();
                    t.starts_with('<') && t.ends_with('>')
                })
                .collect();
            for i in blanks.iter().rev() {
                doc.lines.remove(*i);
            }
        }
        append_log(
            &mut doc,
            lang,
            today,
            &format!(
                "{} {}",
                log_created(lang),
                t_in!(lang, "요청자 {requester}.", requester = requester)
            ),
        );

        let name = file_name(number, &title);
        let dir = self.cards_dir();
        std::fs::create_dir_all(&dir).map_err(|e| {
            t!(
                "카드 폴더를 만들 수 없습니다: {path}: {e}",
                path = dir.display(),
                e = e
            )
        })?;
        let path = dir.join(&name);
        let text = doc.render();
        {
            use std::io::Write;
            let mut f = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
                .map_err(|e| {
                    t!(
                        "카드 파일을 만들 수 없습니다: {path}: {e}",
                        path = path.display(),
                        e = e
                    )
                })?;
            f.write_all(text.as_bytes()).map_err(|e| {
                t!(
                    "카드 파일을 쓸 수 없습니다: {path}: {e}",
                    path = path.display(),
                    e = e
                )
            })?;
        }
        let card = read_card(number, &format!("{CARDS_DIR}/{name}"), &doc, &self.tags);
        self.stage(number, || sync::Op::Create {
            new: new.clone(),
            number,
        });
        Ok(self.commit(
            vec![card],
            t_in!(lang, "카드 {num}: 만들기", num = format!("{number:03}")),
        ))
    }

    pub fn move_card(
        &self,
        number: u32,
        mv: &Move,
        today: &str,
        lineage: &dyn Fn(i64) -> Result<Vec<i64>, String>,
    ) -> Result<Change, String> {
        self.move_card_as(number, mv, today, lineage, None)
    }

    pub fn move_card_as(
        &self,
        number: u32,
        mv: &Move,
        today: &str,
        lineage: &dyn Fn(i64) -> Result<Vec<i64>, String>,
        agent: Option<i64>,
    ) -> Result<Change, String> {
        let lang = self.lang();
        let mut l = self.load(number)?;
        let card = l.card.clone();
        let num = format!("{number:03}");
        let to = State::parse(&mv.to).ok_or_else(|| {
            t!(
                "알 수 없는 상태입니다: '{state}'. 대기, 진행, 검토, 막힘, 완료, 취소 중 하나입니다.",
                state = mv.to
            )
        })?;
        if to == State::Ended {
            return Err(t!(
                "종료는 사람이 고르지 않습니다. 상위 서비스나 기능이 종료되면 그 아래 열린 카드가 \
                 따라서 종료됩니다(`dndr svc end`). 이 카드만 그만두려면 취소를 쓰십시오."
            )
            .into());
        }
        let from = card.state.ok_or_else(|| {
            t!(
                "카드 {num}의 상태를 읽을 수 없어 옮기지 않습니다('{state}'). 카드 파일의 `- 상태:` 줄을 고치십시오.",
                num = num,
                state = card.state_text
            )
        })?;
        if from.is_closed() {
            return Err(t!(
                "카드 {num}은(는) 닫힌 상태({state})입니다. 닫힌 카드는 다시 열지 않습니다. 새 카드를 만드십시오.",
                num = num,
                state = from.shown()
            ));
        }
        if from == to {
            return Err(t!(
                "카드 {num}은(는) 이미 {state}입니다.",
                num = num,
                state = to.shown()
            ));
        }
        if !from.next().contains(&to) {
            let next: Vec<&str> = from.next().iter().map(|s| s.shown()).collect();
            return Err(t!(
                "{from}에서 {to}(으)로는 옮길 수 없습니다. {from}에서 갈 수 있는 곳: {next}.",
                from = from.shown(),
                to = to.shown(),
                next = next.join(", ")
            ));
        }
        refuse_overlap(&num, &l.doc)?;
        if mv.waiting.is_some() && to != State::Blocked {
            return Err(t!("--waiting은 막힘으로 옮길 때만 씁니다.").into());
        }
        let by = match &mv.by {
            Some(b) => Some(Who::parse(b)?),
            None => None,
        };
        let by_lineage = match &by {
            Some(Who::Node(id)) => lineage(*id)?,
            _ => Vec::new(),
        };
        let reason = match &mv.reason {
            Some(r) => Some(one_line(t!("사유"), r)?),
            None => None,
        };
        let unchecked: Vec<String> = card
            .conditions
            .iter()
            .enumerate()
            .filter(|(_, c)| !c.checked)
            .map(|(i, c)| format!("{}. {}", i + 1, c.text))
            .collect();
        let mut workers = card.workers.clone();
        let mut note = String::new();
        let mut waiting_note: Option<String> = None;
        let shown_workers = || {
            workers
                .iter()
                .map(|w| shown_label(w))
                .collect::<Vec<_>>()
                .join(", ")
        };
        match to {
            State::Doing => {
                if card.conditions.is_empty() {
                    return Err(t!(
                        "카드 {num}에 완료 조건이 없어 진행으로 옮길 수 없습니다. \
                         카드 파일의 `## 완료 조건`에 `- [ ] <확인할 수 있는 문장>`을 적으십시오.",
                        num = num
                    ));
                }
            }
            State::Review => {
                if card.conditions.is_empty() {
                    return Err(t!(
                        "카드 {num}에 완료 조건이 없어 검토로 옮길 수 없습니다.",
                        num = num
                    ));
                }
                if !unchecked.is_empty() {
                    return Err(t!(
                        "카드 {num}의 완료 조건 {all}개 중 {left}개가 체크되지 않아 검토로 옮길 수 없습니다. \
                         작업한 쪽이 확인한 뒤 `dndr card check {number} <번호>`로 체크하십시오. 남은 것: {list}",
                        num = num,
                        all = card.conditions.len(),
                        left = unchecked.len(),
                        number = number,
                        list = unchecked.join(" / ")
                    ));
                }
                if workers.is_empty() && by.is_none() {
                    return Err(t!(
                        "카드 {num}을(를) 누가 작업했는지 기록이 없습니다. 완료를 확인할 쪽과 가리려면 \
                         --by <작업한 쪽>을 주십시오(카드 세션에서 일했다면 `dndr card open`이 노드를 적습니다).",
                        num = num
                    ));
                }
            }
            State::Done => {
                if !unchecked.is_empty() {
                    return Err(t!(
                        "카드 {num}의 완료 조건 중 체크되지 않은 것이 있어 완료로 옮길 수 없습니다: {list}",
                        num = num,
                        list = unchecked.join(" / ")
                    ));
                }
                let by = by.as_ref().ok_or_else(|| {
                    t!(
                        "완료로 옮기려면 확인한 쪽이 필요합니다: --by <사람 이름 또는 노드 N>. \
                         작업하지 않은 쪽(다른 세션이나 사람)이어야 합니다. 작업한 쪽: {workers}",
                        workers = if workers.is_empty() {
                            t!("(기록 없음)").to_string()
                        } else {
                            shown_workers()
                        }
                    )
                })?;
                if workers.is_empty() {
                    return Err(t!(
                        "카드 {num}을(를) 누가 작업했는지 기록이 없어 확인한 쪽이 다른지 가릴 수 없습니다. \
                         카드 파일의 `- 작업한 쪽:` 줄을 채우거나 검토로 다시 옮기며 --by를 주십시오.",
                        num = num
                    ));
                }
                refuse_confirmer(by)?;
                let label = by.label();
                if is_worker(&workers, &label) {
                    return Err(t!(
                        "{who}은(는) 이 카드를 작업한 쪽이라 완료를 확인할 수 없습니다. \
                         작업하지 않은 쪽(다른 세션이나 사람)이 확인해야 합니다. 작업한 쪽: {workers}",
                        who = by.shown(),
                        workers = shown_workers()
                    ));
                }
                let worker_nodes: Vec<i64> =
                    workers.iter().filter_map(|w| narrow_node(w)).collect();
                if let Some(w) = by_lineage.iter().skip(1).find(|n| worker_nodes.contains(n)) {
                    return Err(t!(
                        "{who}은(는) 작업한 노드 {node}을(를) fork한 세션이라 같은 맥락을 가졌습니다. \
                         검토 세션은 fork하지 않고 새로 시작한 세션이거나 사람이어야 합니다(`board/flow.md`).",
                        who = by.shown(),
                        node = w
                    ));
                }
                note = t_in!(
                    lang,
                    " 확인: {who}(작업한 쪽 {workers}).",
                    who = self.tags.file_label(lang, &by.label()),
                    workers = workers
                        .iter()
                        .map(|w| self.tags.file_label(lang, w))
                        .collect::<Vec<_>>()
                        .join(", ")
                );
                if card.conditions.is_empty() {
                    note.push_str(t_in!(lang, " 완료 조건 없이 완료했다."));
                }
            }
            State::Blocked => {
                let w = mv.waiting.as_deref().ok_or_else(|| {
                    t!(
                        "막힘으로 옮기려면 누구의 무엇을 기다리는지 적어야 합니다: --waiting <기다리는 것>"
                    )
                    .to_string()
                })?;
                waiting_note = Some(format!(
                    " {} {}.",
                    waiting_mark(lang),
                    one_line(t!("기다리는 것"), w)?
                ));
                for (what, v) in [
                    (
                        t!("옮긴 쪽(--by)"),
                        by.as_ref().map(|b| self.tags.file_label(lang, &b.label())),
                    ),
                    (t!("사유(--reason)"), reason.clone()),
                ] {
                    let lower = v.unwrap_or_default().to_ascii_lowercase();
                    if let Some(mark) = WAITING_MARKS
                        .iter()
                        .find(|m| lower.contains(&m.to_ascii_lowercase()))
                    {
                        return Err(t!(
                            "막힘으로 옮길 때 {what}에는 '{mark}'을 쓸 수 없습니다. \
                             기록 줄에서 기다리는 것을 가리는 표시입니다.",
                            what = what,
                            mark = mark
                        ));
                    }
                }
            }
            State::Cancelled => {
                let r = reason.as_ref().ok_or_else(|| {
                    t!("취소하려면 사유가 필요합니다: --reason <사유>. 승인한 쪽도 --by로 주십시오.")
                        .to_string()
                })?;
                let b = by.as_ref().ok_or_else(|| {
                    t!(
                        "취소하려면 승인한 쪽이 필요합니다: --by <승인자>(`company/rules/approvals.md`)."
                    )
                    .to_string()
                })?;
                note = t_in!(
                    lang,
                    " 사유: {reason}. 승인: {who}.",
                    reason = r,
                    who = self.tags.file_label(lang, &b.label())
                );
            }
            State::Waiting => {}
            State::Ended => unreachable!("위에서 거절했다"),
        }
        if matches!(to, State::Doing | State::Review)
            && let Some(b) = &by
        {
            let label = b.label();
            if let Who::Node(id) = b {
                self.tags.claim(*id, number);
            }
            if !workers.contains(&label) {
                workers.push(label.clone());
            }
            note.push_str(&t_in!(
                lang,
                " 작업한 쪽 {who}.",
                who = self.tags.file_label(lang, &b.label())
            ));
        } else if matches!(to, State::Waiting | State::Blocked)
            && let Some(b) = &by
        {
            note.push_str(&t_in!(
                lang,
                " 옮긴 쪽 {who}.",
                who = self.tags.file_label(lang, &b.label())
            ));
        }
        if to != State::Cancelled
            && let Some(r) = &reason
        {
            note.push_str(&t_in!(lang, " 사유: {reason}.", reason = r));
        }

        if let Some(w) = waiting_note {
            note.push_str(&w);
        }
        if let Some(n) = agent {
            note.push_str(&agent_note(lang, n));
        }

        set_state(&mut l.doc, lang, to)?;
        if workers != card.workers {
            set_field(
                &mut l.doc,
                lang,
                F_WORKERS,
                &self.tags.labels_in(lang, &workers),
            );
        }
        append_log(
            &mut l.doc,
            lang,
            today,
            &format!(
                "{} {} → {}.{note}",
                log_status(lang),
                from.word(lang),
                to.word(lang)
            ),
        );
        self.save(&l)?;
        let card = read_card(number, &l.card.file, &l.doc, &self.tags);
        self.stage(number, || sync::Op::Move {
            mv: mv.clone(),
            from: from.as_str().to_string(),
            agent,
            lineage: by_lineage.clone(),
        });
        Ok(self.commit(
            vec![card],
            t_in!(
                lang,
                "카드 {num}: {from} → {to}{agent}",
                num = num,
                from = from.word(lang),
                to = to.word(lang),
                agent = agent_action_in(lang, agent)
            ),
        ))
    }

    pub fn finish(&self, number: u32, by: &str, today: &str) -> Result<Change, String> {
        let lang = self.lang();
        let l = self.load(number)?;
        let num = format!("{number:03}");
        let state = match l.card.state {
            Some(s @ (State::Waiting | State::Doing | State::Review)) => s,
            Some(s) => {
                return Err(t!(
                    "카드 {num}은(는) {state} 상태라 한 번에 끝낼 수 없습니다.",
                    num = num,
                    state = s.shown()
                ));
            }
            None => {
                return Err(t!(
                    "카드 {num}의 상태를 읽을 수 없어 옮기지 않습니다('{state}'). 카드 파일의 `- 상태:` 줄을 고치십시오.",
                    num = num,
                    state = l.card.state_text
                ));
            }
        };
        refuse_overlap(&num, &l.doc)?;
        let left: Vec<String> = l
            .card
            .conditions
            .iter()
            .filter(|c| !c.checked)
            .map(|c| c.text.clone())
            .collect();
        if !left.is_empty() {
            return Err(t!(
                "카드 {num}에 체크하지 않은 완료 조건이 남아 한 번에 끝내지 않았습니다. 확인하고 체크한 뒤 끝내십시오: {list}",
                num = num,
                list = left.join(" / ")
            ));
        }
        if l.card.workers.is_empty() {
            return Err(t!(
                "카드 {num}을(를) 누가 작업했는지 기록이 없어 한 번에 끝낼 수 없습니다.",
                num = num
            ));
        }
        let who = Who::parse(by)?;
        refuse_confirmer(&who)?;
        if is_worker(&l.card.workers, &who.label()) {
            return Err(t!(
                "{who}은(는) 이 카드를 작업한 쪽이라 완료를 확인할 수 없습니다. \
                 작업하지 않은 쪽(다른 세션이나 사람)이 확인해야 합니다. 작업한 쪽: {workers}",
                who = who.shown(),
                workers = l
                    .card
                    .workers
                    .iter()
                    .map(|w| shown_label(w))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        let added = l.card.conditions.is_empty();
        let seen: Vec<String> = l.card.conditions.iter().map(|c| c.text.clone()).collect();
        let original = l.doc.render();
        self.muted.set(true);
        let mut made: Vec<String> = Vec::new();
        let steps = (|| -> Result<Change, String> {
            let lineage = |_: i64| -> Result<Vec<i64>, String> { Ok(Vec::new()) };
            let mut keep = |ch: Change| {
                made.extend(ch.commit.clone());
                ch
            };
            let to = |s: State, by: Option<&str>, reason: Option<&str>| {
                self.move_card(
                    number,
                    &Move {
                        to: s.as_str().to_string(),
                        by: by.map(str::to_string),
                        reason: reason.map(str::to_string),
                        waiting: None,
                    },
                    today,
                    &lineage,
                )
            };
            let line = t_in!(lang, "결과를 보고 받았다").to_string();
            if added {
                keep(self.edit(number, None, Some(std::slice::from_ref(&line)), by, today)?);
            }
            if state == State::Waiting {
                keep(to(State::Doing, None, None)?);
            }
            if added {
                keep(self.check_seen(number, 1, true, today, None, Some(&line), Some(&who))?);
            }
            if state != State::Review {
                keep(to(State::Review, None, None)?);
            }
            to(
                State::Done,
                Some(by),
                Some(t_in!(lang, "결과를 보고 한 번 눌러 끝냈다")),
            )
        })();
        self.muted.set(false);
        self.staged.borrow_mut().take();
        match steps {
            Ok(mut ch) => {
                let op = sync::Op::Finish {
                    by: by.to_string(),
                    from: state.as_str().to_string(),
                    conditions: seen,
                };
                match (&self.recorder, &ch.commit) {
                    (Some(r), Some(last)) => {
                        let mut all = ch.clone();
                        all.commit = Some(
                            std::iter::once(last.clone())
                                .chain(made)
                                .collect::<Vec<_>>()
                                .join(" "),
                        );
                        r(number, &op, &all);
                    }
                    (Some(_), None) => {
                        let mut waiting = unrecorded::load(&self.place);
                        if let Some(e) = waiting.last_mut() {
                            e.number = number;
                            e.op = Some(op);
                            unrecorded::save(&self.place, &waiting);
                        }
                    }
                    _ => {}
                }
                ch.action = t_in!(lang, "카드 {num}: 결과를 받고 끝냄", num = num);
                Ok(ch)
            }
            Err(e) => {
                let mut back = self.load(number)?;
                if back.doc.render() != original {
                    back.doc = Doc::parse(&original);
                    self.save(&back)?;
                    let card = read_card(number, &back.card.file, &back.doc, &self.tags);
                    self.commit(
                        vec![card],
                        t_in!(lang, "카드 {num}: 끝내기를 되돌림", num = num),
                    );
                }
                Err(e)
            }
        }
    }

    pub(crate) fn add_worker(
        &self,
        number: u32,
        by: &str,
        today: &str,
        agent: Option<i64>,
    ) -> Result<Change, String> {
        let lang = self.lang();
        let mut l = self.load(number)?;
        let num = format!("{number:03}");
        let who = Who::parse(by)?;
        let label = who.label();
        let mut workers = l.card.workers.clone();
        if workers.contains(&label) {
            return Ok(Change::none());
        }
        refuse_overlap(&num, &l.doc)?;
        if let Who::Node(id) = who {
            self.tags.claim(id, number);
        }
        workers.push(label.clone());
        set_field(
            &mut l.doc,
            lang,
            F_WORKERS,
            &self.tags.labels_in(lang, &workers),
        );
        let mut note = t_in!(
            lang,
            " 작업한 쪽 {who}.",
            who = self.tags.file_label(lang, &label)
        )
        .to_string();
        if let Some(n) = agent {
            note.push_str(&agent_note(lang, n));
        }
        append_log(&mut l.doc, lang, today, note.trim_start());
        self.save(&l)?;
        let card = read_card(number, &l.card.file, &l.doc, &self.tags);
        Ok(self.commit(
            vec![card],
            t_in!(lang, "카드 {num}: 작업한 쪽 더함", num = num),
        ))
    }

    pub fn check(
        &self,
        number: u32,
        index: usize,
        checked: bool,
        today: &str,
    ) -> Result<Change, String> {
        self.check_as(number, index, checked, today, None)
    }

    pub fn check_as(
        &self,
        number: u32,
        index: usize,
        checked: bool,
        today: &str,
        agent: Option<i64>,
    ) -> Result<Change, String> {
        self.check_seen(number, index, checked, today, agent, None, None)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn check_seen(
        &self,
        number: u32,
        index: usize,
        checked: bool,
        today: &str,
        agent: Option<i64>,
        seen: Option<&str>,
        by: Option<&Who>,
    ) -> Result<Change, String> {
        let lang = self.lang();
        let mut l = self.load(number)?;
        let num = format!("{number:03}");
        if let Some(s) = l.card.state
            && s.is_closed()
        {
            return Err(t!(
                "카드 {num}은(는) 닫힌 상태({state})라 완료 조건을 바꾸지 않습니다.",
                num = num,
                state = s.shown()
            ));
        }
        refuse_overlap(&num, &l.doc)?;
        let lines = condition_lines(&l.doc);
        if lines.is_empty() {
            return Err(t!("카드 {num}에 완료 조건이 없습니다.", num = num));
        }
        let c = index
            .checked_sub(1)
            .and_then(|i| lines.get(i))
            .ok_or_else(|| {
                t!(
                    "카드 {num}의 완료 조건은 1부터 {last}까지입니다: {index}",
                    num = num,
                    last = lines.len(),
                    index = index
                )
            })?;
        if let Some(seen) = seen
            && seen.trim() != c.text.trim()
        {
            return Err(t!(
                "카드 {num}의 완료 조건 {index}번 글이 화면에서 본 것과 다릅니다(지금 글: {text}). 바꾸지 않았습니다. \
                 다시 읽고 확인하십시오.",
                num = num,
                index = index,
                text = c.text
            ));
        }
        let confirm = match by {
            Some(who) if checked => {
                refuse_confirmer(who)?;
                let workers = &l.card.workers;
                let label = who.label();
                if is_worker(workers, &label) {
                    return Err(t!(
                        "{who}은(는) 이 카드를 작업한 쪽이라 확인한 사람으로 체크할 수 없습니다. \
                         작업하지 않은 쪽(다른 세션이나 사람)이 확인해야 합니다. 작업한 쪽: {workers}",
                        who = who.shown(),
                        workers = workers
                            .iter()
                            .map(|w| shown_label(w))
                            .collect::<Vec<_>>()
                            .join(", ")
                    ));
                }
                Some(who.label_in(lang))
            }
            _ => None,
        };
        if c.checked == checked {
            return Err(if checked {
                t!(
                    "카드 {num}의 완료 조건 {index}은(는) 이미 체크돼 있습니다: {text}",
                    num = num,
                    index = index,
                    text = c.text
                )
            } else {
                t!(
                    "카드 {num}의 완료 조건 {index}은(는) 이미 체크돼 있지 않습니다: {text}",
                    num = num,
                    index = index,
                    text = c.text
                )
            });
        }
        let line = &mut l.doc.lines[c.line];
        line.text
            .replace_range(c.mark_at..c.mark_at + 1, if checked { "x" } else { " " });
        let dot = if c.text.ends_with('.') { "" } else { "." };
        let tail = match (agent, &confirm) {
            (Some(n), _) => format!("{dot}{}", agent_note(lang, n)),
            (None, Some(who)) => format!("{dot} {}", t_in!(lang, "확인: {who}", who = who)),
            (None, None) => String::new(),
        };
        let entry = if checked {
            t_in!(
                lang,
                "완료 조건 {index} 체크: {text}{tail}",
                index = index,
                text = c.text,
                tail = tail
            )
        } else {
            t_in!(
                lang,
                "완료 조건 {index} 체크 풂: {text}{tail}",
                index = index,
                text = c.text,
                tail = tail
            )
        };
        append_log(&mut l.doc, lang, today, &entry);
        self.save(&l)?;
        let card = read_card(number, &l.card.file, &l.doc, &self.tags);
        let action = if checked {
            t_in!(
                lang,
                "카드 {num}: 완료 조건 {index} 체크{agent}",
                num = num,
                index = index,
                agent = agent_action_in(lang, agent)
            )
        } else {
            t_in!(
                lang,
                "카드 {num}: 완료 조건 {index} 체크 풂{agent}",
                num = num,
                index = index,
                agent = agent_action_in(lang, agent)
            )
        };
        self.stage(number, || sync::Op::Check {
            text: c.text.clone(),
            checked,
            agent,
        });
        Ok(self.commit(vec![card], action))
    }

    pub fn link_node(
        &self,
        number: u32,
        node_id: i64,
        worker: bool,
        note: Option<&str>,
        today: &str,
    ) -> Result<Change, String> {
        let lang = self.lang();
        let mut l = self.load(number)?;
        let num = format!("{number:03}");
        if let Some(s) = l.card.state
            && s.is_closed()
        {
            return Err(t!(
                "카드 {num}은(는) 닫힌 상태({state})라 세션을 열지 않습니다.",
                num = num,
                state = s.shown()
            ));
        }
        refuse_overlap(&num, &l.doc)?;
        if let Some(old) = l.card.node_id
            && old != node_id
            && !worker
        {
            return Err(t!(
                "카드 {num}에는 이미 노드 {old}이(가) 이어져 있습니다.",
                num = num,
                old = old
            ));
        }
        let who = Who::Node(node_id);
        let label = who.label();
        let mut workers = l.card.workers.clone();
        let worker = worker || (l.card.node_label.is_some() && l.card.node_id.is_none());
        let new_node = l.card.node_label.is_none();
        let new_worker = worker && !workers.contains(&label);
        if !new_node && !new_worker && note.is_none() {
            return Ok(Change {
                cards: vec![l.card],
                ..Change::none()
            });
        }
        if new_node || new_worker {
            self.tags.claim(node_id, number);
        }
        if new_node {
            set_field(&mut l.doc, lang, F_NODE, &self.tags.node_value(node_id));
        }
        if new_worker {
            workers.push(label.clone());
            set_field(
                &mut l.doc,
                lang,
                F_WORKERS,
                &self.tags.labels_in(lang, &workers),
            );
        }
        let mut text = Vec::new();
        if new_worker {
            text.push(t_in!(
                lang,
                "카드 세션 {who}을(를) 열었다. 작업한 쪽에 적었다.",
                who = self.tags.file_label(lang, &who.label())
            ));
        } else if new_node {
            text.push(t_in!(
                lang,
                "카드 노드 {node}을(를) 이었다.",
                node = node_id
            ));
        }
        if let Some(n) = note {
            text.push(n.to_string());
        }
        append_log(&mut l.doc, lang, today, &text.join(" "));
        self.save(&l)?;
        let card = read_card(number, &l.card.file, &l.doc, &self.tags);
        let action = if new_worker {
            t_in!(
                lang,
                "카드 {num}: {who} 세션 연결",
                num = num,
                who = self.tags.file_label(lang, &who.label())
            )
        } else if new_node {
            t_in!(
                lang,
                "카드 {num}: {who} 연결",
                num = num,
                who = self.tags.file_label(lang, &who.label())
            )
        } else {
            format!("{}: worktree", t_in!(lang, "카드 {num}", num = num))
        };
        self.stage(number, || sync::Op::Link {
            node: node_id,
            worker,
            note: note.map(str::to_string),
        });
        Ok(self.commit(vec![card], action))
    }

    pub fn link_review(
        &self,
        number: u32,
        node_id: i64,
        place: &str,
        today: &str,
    ) -> Result<Change, String> {
        self.link_review_as(number, node_id, place, today, None)
    }

    pub fn link_review_as(
        &self,
        number: u32,
        node_id: i64,
        place: &str,
        today: &str,
        role: Option<&str>,
    ) -> Result<Change, String> {
        let lang = self.lang();
        let mut l = self.load(number)?;
        let num = format!("{number:03}");
        if let Some(s) = l.card.state
            && s.is_closed()
        {
            return Err(t!(
                "카드 {num}은(는) 닫힌 상태({state})라 검토 세션을 열지 않습니다.",
                num = num,
                state = s.shown()
            ));
        }
        refuse_overlap(&num, &l.doc)?;
        let who = Who::Node(node_id);
        let label = who.label();
        if l.card.workers.contains(&label)
            || l.card.workers.contains(&format!("{label}@{UNKNOWN_PC}"))
        {
            return Err(t!(
                "{who}은(는) 이 카드를 작업한 쪽이라 검토 세션이 될 수 없습니다.",
                who = who.shown()
            ));
        }
        if l.card.reviewers.contains(&node_id) {
            return Ok(Change {
                cards: vec![l.card],
                ..Change::none()
            });
        }
        let lay = l.doc.layout();
        let mut field: Vec<String> = Vec::new();
        for w in find_field(&l.doc, &lay, F_REVIEW)
            .map(|f| field_value(&l.doc, &f))
            .as_deref()
            .and_then(real_value)
            .unwrap_or_default()
            .split([',', '，'])
            .map(str::trim)
            .filter(|w| self.tags.data_label(w).is_some())
        {
            if !field.iter().any(|f| f == w) {
                field.push(w.to_string());
            }
        }
        field.push(self.tags.field_label(lang, &label));
        set_field(&mut l.doc, lang, F_REVIEW, &field.join(", "));
        let place = one_line(t!("작업 폴더"), place)?;
        let role_note = match role {
            Some(r) => t_in!(
                lang,
                " 역할: {role}. 검토 세션은 읽기만이다.",
                role = one_line(t!("역할"), r)?
            ),
            None => String::new(),
        };
        append_log(
            &mut l.doc,
            lang,
            today,
            &t_in!(
                lang,
                "검토 세션 {who}을(를) 열었다. 작업 세션을 fork하지 않은 새 세션이다. 작업 폴더: {place}.{role}",
                who = self.tags.file_label(lang, &who.label()),
                place = place,
                role = role_note
            ),
        );
        self.save(&l)?;
        let card = read_card(number, &l.card.file, &l.doc, &self.tags);
        self.stage(number, || sync::Op::Review {
            node: node_id,
            place: place.clone(),
            role: role.map(str::to_string),
        });
        Ok(self.commit(
            vec![card],
            t_in!(
                lang,
                "카드 {num}: 검토 세션 {who}",
                num = num,
                who = self.tags.file_label(lang, &who.label())
            ),
        ))
    }

    fn end_targets(
        &self,
        service: &str,
        feature: Option<&str>,
    ) -> Result<(String, String, Option<String>, Vec<Loaded>), String> {
        let service = one_line(t!("서비스"), service)?;
        let feature = feature.map(|f| one_line(t!("기능"), f)).transpose()?;
        let scope = scope_text(lang::ui(), &service, feature.as_deref());
        let mut targets = Vec::new();
        for (n, name) in self.files()? {
            let l = self.load_file(n, &name)?;
            let c = &l.card;
            let matches = c.service.as_deref() == Some(service.as_str())
                && feature
                    .as_deref()
                    .is_none_or(|f| c.feature.as_deref() == Some(f));
            if !matches {
                continue;
            }
            match c.state {
                Some(s) if !s.is_closed() => targets.push(l),
                Some(_) => {}
                None => {
                    return Err(t!(
                        "카드 {num}의 상태를 읽을 수 없어 {scope}의 종료를 멈췄습니다('{state}'). \
                         아무 카드도 바꾸지 않았습니다. 카드 파일의 `- 상태:` 줄을 고친 뒤 다시 하십시오.",
                        num = format!("{n:03}"),
                        scope = scope,
                        state = c.state_text
                    ));
                }
            }
        }
        Ok((scope, service, feature, targets))
    }

    pub fn end_preview(
        &self,
        service: &str,
        feature: Option<&str>,
    ) -> Result<(String, Vec<Card>), String> {
        let (scope, _, _, targets) = self.end_targets(service, feature)?;
        Ok((
            scope,
            targets
                .into_iter()
                .map(|l| {
                    let mut c = l.card;
                    c.log.clear();
                    c
                })
                .collect(),
        ))
    }

    pub fn note(
        &self,
        number: u32,
        text: &str,
        action: &str,
        today: &str,
    ) -> Result<Change, String> {
        let lang = self.lang();
        let mut l = self.load(number)?;
        append_log(&mut l.doc, lang, today, text);
        self.save(&l)?;
        let card = read_card(number, &l.card.file, &l.doc, &self.tags);
        self.stage(number, || sync::Op::Note {
            line: text.to_string(),
            action: action.to_string(),
        });
        Ok(self.commit(
            vec![card],
            format!(
                "{}: {action}",
                t_in!(lang, "카드 {num}", num = format!("{number:03}"))
            ),
        ))
    }

    pub fn set_steps(&self, number: u32, lines: &[String], today: &str) -> Result<Change, String> {
        let lang = self.lang();
        let mut l = self.load(number)?;
        let before = l.doc.render();
        let lay = l.doc.layout();
        let at = match section_of(&lay, S_STEPS) {
            Some(s) => {
                for i in (s.heading + 1..s.end).rev() {
                    l.doc.lines.remove(i);
                }
                s.heading + 1
            }
            None => {
                let at = section_of(&lay, S_LOG).map_or(l.doc.lines.len(), |s| s.heading);
                l.doc.insert(at, format!("## {}", S_STEPS.name(lang)));
                at + 1
            }
        };
        for (k, line) in lines.iter().enumerate() {
            l.doc.insert(at + k, line.clone());
        }
        l.doc.insert(at + lines.len(), String::new());
        if l.doc.render() == before {
            return Ok(Change {
                cards: vec![l.card],
                ..Change::none()
            });
        }
        append_log(
            &mut l.doc,
            lang,
            today,
            &t_in!(lang, "두리가 차례를 적었다({n}개).", n = lines.len()),
        );
        self.save(&l)?;
        let card = read_card(number, &l.card.file, &l.doc, &self.tags);
        self.stage(number, || sync::Op::Steps {
            lines: lines.to_vec(),
        });
        Ok(self.commit(
            vec![card],
            t_in!(lang, "카드 {num}: 차례", num = format!("{number:03}")),
        ))
    }

    pub fn set_service(
        &self,
        number: u32,
        service: Option<&str>,
        by: &str,
        today: &str,
    ) -> Result<Change, String> {
        let lang = self.lang();
        let service = match service.map(str::trim).filter(|s| !s.is_empty()) {
            Some(s) => Some(one_line(t!("서비스"), s)?),
            None => None,
        };
        let by = one_line(t!("바꾼 사람"), by)?;
        let mut l = self.load(number)?;
        let num = format!("{number:03}");
        if l.card.state.is_some_and(State::is_closed)
            || l.card.node_id.is_some()
            || l.card.node_label.is_some()
            || !l.card.workers.is_empty()
        {
            return Err(t!(
                "카드 {num}은(는) 이미 시작했거나 닫혀 서비스를 바꾸지 않습니다. 이어서 새 카드로 만드십시오.",
                num = num
            ));
        }
        if l.card.service == service {
            return Ok(Change {
                cards: vec![l.card],
                ..Change::none()
            });
        }
        let none = t_in!(lang, "없음");
        let before = l.card.service.clone().unwrap_or_else(|| none.to_string());
        let after = service.clone().unwrap_or_else(|| none.to_string());
        set_field(&mut l.doc, lang, F_SCOPE, service.as_deref().unwrap_or(""));
        append_log(
            &mut l.doc,
            lang,
            today,
            &t_in!(
                lang,
                "서비스 바꿈: {before} → {after}({by}).",
                before = before,
                after = after,
                by = by
            ),
        );
        self.save(&l)?;
        let card = read_card(number, &l.card.file, &l.doc, &self.tags);
        self.stage(number, || sync::Op::Service {
            from: l.card.service.clone(),
            to: service.clone(),
            by: by.clone(),
        });
        Ok(self.commit(
            vec![card],
            t_in!(lang, "카드 {num}: 서비스 {after}", num = num, after = after),
        ))
    }

    pub fn set_role(
        &self,
        number: u32,
        role: Option<&str>,
        by: &str,
        today: &str,
    ) -> Result<Change, String> {
        let lang = self.lang();
        let role = match role.map(str::trim).filter(|r| !r.is_empty()) {
            Some(r) => Some(one_line(t!("담당 역할"), r)?),
            None => None,
        };
        let by = one_line(t!("바꾼 사람"), by)?;
        let mut l = self.load(number)?;
        let num = format!("{number:03}");
        if let Some(s) = l.card.state
            && s.is_closed()
        {
            return Err(t!(
                "카드 {num}은(는) 닫힌 상태({state})라 담당 역할을 바꾸지 않습니다.",
                num = num,
                state = s.shown()
            ));
        }
        if l.card.role == role {
            return Ok(Change {
                cards: vec![l.card],
                ..Change::none()
            });
        }
        let none = t_in!(lang, "없음");
        let before = l.card.role.clone().unwrap_or_else(|| none.to_string());
        let after = role.clone().unwrap_or_else(|| none.to_string());
        set_field(&mut l.doc, lang, F_ROLE, role.as_deref().unwrap_or(""));
        append_log(
            &mut l.doc,
            lang,
            today,
            &t_in!(
                lang,
                "담당 역할 바꿈: {before} → {after}({by}).",
                before = before,
                after = after,
                by = by
            ),
        );
        self.save(&l)?;
        let card = read_card(number, &l.card.file, &l.doc, &self.tags);
        self.stage(number, || sync::Op::Role {
            from: l.card.role.clone(),
            to: role.clone(),
            by: by.clone(),
        });
        Ok(self.commit(
            vec![card],
            t_in!(
                lang,
                "카드 {num}: 담당 역할 {after}",
                num = num,
                after = after
            ),
        ))
    }

    pub fn edit(
        &self,
        number: u32,
        title: Option<&str>,
        conditions: Option<&[String]>,
        by: &str,
        today: &str,
    ) -> Result<Change, String> {
        let lang = self.lang();
        let by = one_line(t!("고친 사람"), by)?;
        let title = match title {
            Some(t) => Some(one_line(t!("제목"), t)?),
            None => None,
        };
        let conditions = match conditions {
            Some(cs) => Some(
                cs.iter()
                    .filter(|c| !c.trim().is_empty())
                    .map(|c| one_line(t!("완료 조건"), c))
                    .collect::<Result<Vec<_>, _>>()?,
            ),
            None => None,
        };
        let mut l = self.load(number)?;
        let num = format!("{number:03}");
        if let Some(s) = l.card.state
            && s.is_closed()
        {
            return Err(t!(
                "카드 {num}은(는) 닫힌 상태({state})라 고치지 않습니다.",
                num = num,
                state = s.shown()
            ));
        }
        refuse_overlap(&num, &l.doc)?;
        let mut logs = Vec::new();
        if let Some(t) = &title
            && *t != l.card.title
        {
            let lay = l.doc.layout();
            let heading = format!("# {num} {t}");
            match lay.title {
                Some(i) => l.doc.lines[i].text = heading,
                None => {
                    l.doc.insert(0, heading);
                    l.doc.insert(1, String::new());
                }
            }
            logs.push(t_in!(
                lang,
                "제목 고침: {before} → {after}({by}).",
                before = l.card.title,
                after = cut_title(t),
                by = by
            ));
        }
        if let Some(cs) = &conditions {
            let old: Vec<(String, bool)> = l
                .card
                .conditions
                .iter()
                .map(|c| (c.text.clone(), c.checked))
                .collect();
            let same = old.len() == cs.len() && old.iter().zip(cs).all(|((a, _), b)| a == b);
            if !same {
                let texts: Vec<String> = old.iter().map(|(t, _)| t.clone()).collect();
                for ch in merge::changes(&texts, cs) {
                    let Some(before) = &ch.before else { continue };
                    let checked = old.iter().any(|(t, c)| *c && t == before);
                    logs.push(match (&ch.after, checked) {
                        (Some(after), true) => t_in!(
                            lang,
                            "완료 조건 바꿈(체크 풀림): '{before}' → '{after}'({by}).",
                            before = before,
                            after = after,
                            by = by
                        ),
                        (Some(after), false) => t_in!(
                            lang,
                            "완료 조건 바꿈: '{before}' → '{after}'({by}).",
                            before = before,
                            after = after,
                            by = by
                        ),
                        (None, true) => t_in!(
                            lang,
                            "완료 조건 지움(체크 있었음): '{before}'({by}).",
                            before = before,
                            by = by
                        ),
                        (None, false) => t_in!(
                            lang,
                            "완료 조건 지움: '{before}'({by}).",
                            before = before,
                            by = by
                        ),
                    });
                }
                let lay = l.doc.layout();
                let lines: Vec<usize> = sections_of(&lay, S_CONDITIONS)
                    .into_iter()
                    .flat_map(|s| s.heading + 1..s.end)
                    .filter(|i| !lay.fenced[*i])
                    .filter(|i| check_line(*i, &l.doc.lines[*i].text).is_some())
                    .collect();
                let mut kept: Vec<(String, bool)> = old.clone();
                let new_lines: Vec<String> = cs
                    .iter()
                    .map(|c| {
                        let checked = kept
                            .iter()
                            .position(|(t, _)| t == c)
                            .map(|k| kept.remove(k).1)
                            .unwrap_or(false);
                        format!("- [{}] {c}", if checked { 'x' } else { ' ' })
                    })
                    .collect();
                match section_of(&lay, S_CONDITIONS) {
                    Some(sec) => {
                        let at = lines.first().copied().unwrap_or(sec.heading + 1);
                        for i in lines.iter().rev() {
                            l.doc.lines.remove(*i);
                        }
                        for (k, line) in new_lines.into_iter().enumerate() {
                            l.doc.insert(at + k, line);
                        }
                    }
                    None => {
                        let at = section_of(&lay, S_LOG).map_or(l.doc.lines.len(), |s| s.heading);
                        l.doc.insert(at, format!("## {}", S_CONDITIONS.name(lang)));
                        let n = new_lines.len();
                        for (k, line) in new_lines.into_iter().enumerate() {
                            l.doc.insert(at + 1 + k, line);
                        }
                        l.doc.insert(at + 1 + n, String::new());
                    }
                }
                logs.push(t_in!(
                    lang,
                    "완료 조건 고침: {n}개({by}).",
                    n = cs.len(),
                    by = by
                ));
            }
        }
        if logs.is_empty() {
            return Ok(Change {
                cards: vec![l.card],
                ..Change::none()
            });
        }
        for e in &logs {
            append_log(&mut l.doc, lang, today, e);
        }
        self.save(&l)?;
        let card = read_card(number, &l.card.file, &l.doc, &self.tags);
        self.stage(number, || sync::Op::Edit {
            title_from: l.card.title.clone(),
            title_to: title.clone(),
            conditions_from: l.card.conditions.iter().map(|c| c.text.clone()).collect(),
            conditions_to: conditions.clone(),
            by: by.clone(),
        });
        Ok(self.commit(
            vec![card],
            t_in!(lang, "카드 {num}: 카드 글 고침", num = num),
        ))
    }

    pub fn edit_seen(
        &self,
        number: u32,
        title: Option<&str>,
        conditions: Option<&[String]>,
        seen: &merge::Seen,
        by: &str,
        today: &str,
    ) -> Result<Result<Change, merge::EditClash>, String> {
        let card = self.get(number)?;
        if card.state.is_some_and(State::is_closed) {
            return self.edit(number, title, conditions, by, today).map(Ok);
        }
        let norm = |s: &str| plain_line(s).trim().to_string();
        let list = |l: &[String]| {
            l.iter()
                .map(|s| norm(s))
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
        };
        let now_title = norm(&card.title);
        let now: Vec<String> = card.conditions.iter().map(|c| norm(&c.text)).collect();
        let mut clash = false;
        let title = title.map(|mine| match &seen.title {
            Some(base) => merge::title(&norm(base), &norm(mine), &now_title).unwrap_or_else(|| {
                clash = true;
                norm(mine)
            }),
            None => norm(mine),
        });
        let conditions = conditions.map(|mine| match &seen.conditions {
            Some(base) => {
                let (merged, clashes) = merge::conditions(&list(base), &list(mine), &now, true);
                clash |= !clashes.is_empty();
                merged
            }
            None => mine.to_vec(),
        });
        if clash {
            let mut changes = Vec::new();
            if let Some(base) = seen.title.as_deref().map(&norm)
                && base != now_title
            {
                changes.push(merge::LineChange {
                    kind: merge::LineKind::Changed,
                    title: true,
                    before: Some(base),
                    after: Some(now_title.clone()),
                    who: None,
                });
            }
            if let Some(base) = &seen.conditions {
                changes.extend(merge::changes(&list(base), &now));
            }
            self.name_changes(number, &card.file, &mut changes);
            return Ok(Err(merge::EditClash {
                changes,
                title: title.unwrap_or_else(|| now_title.clone()),
                conditions: conditions.unwrap_or_else(|| now.clone()),
                now_title,
                now_conditions: now,
            }));
        }
        let title = title.filter(|t| *t != now_title);
        let conditions = conditions.filter(|c| *c != now);
        self.edit(number, title.as_deref(), conditions.as_deref(), by, today)
            .map(Ok)
    }

    fn name_changes(&self, number: u32, file: &str, changes: &mut [merge::LineChange]) {
        use crate::git::{self as cmd, Opts};
        const DEPTH: &str = "--max-count=40";
        let read = |args: &[&str]| {
            cmd::text(
                &self.place,
                args,
                &Opts::new(cmd::TIMEOUT).read_only().max_stdout(1024 * 1024),
            )
            .ok()
        };
        let spec = format!(":(literal){file}");
        let Some(log) = read(&["log", DEPTH, "--format=%H%x1f%an", "--", &spec]) else {
            return;
        };
        let revs: Vec<(Card, String)> = log
            .lines()
            .filter_map(|l| {
                let (hash, author) = l.split_once('\u{1f}')?;
                let text = read(&["show", &format!("{hash}:{file}")])?;
                Some((self.parse_card(number, file, &text), plain_name(author)))
            })
            .collect();
        for ch in changes {
            let has = |c: &Card| {
                let is = |t: &str| {
                    let same = |x: &str| plain_line(x).trim() == t;
                    if ch.title {
                        same(&c.title)
                    } else {
                        c.conditions.iter().any(|x| same(&x.text))
                    }
                };
                match (&ch.after, &ch.before) {
                    (Some(after), _) => is(after),
                    (None, Some(before)) => !is(before),
                    (None, None) => false,
                }
            };
            ch.who = revs
                .windows(2)
                .find(|w| has(&w[0].0) && !has(&w[1].0))
                .map(|w| w[0].1.clone());
        }
    }

    pub fn end_scope(
        &self,
        service: &str,
        feature: Option<&str>,
        by: &str,
        today: &str,
    ) -> Result<Change, String> {
        let lang = self.lang();
        let by = Who::parse(by)?;
        let (_, service, feature, mut targets) = self.end_targets(service, feature)?;
        if targets.is_empty() {
            return Ok(Change::none());
        }
        let scope = scope_text(lang, &service, feature.as_deref());
        for l in &mut targets {
            let from = l.card.state.expect("열린 카드만 골랐다");
            set_state(&mut l.doc, lang, State::Ended)?;
            let entry = format!(
                "{} {} → {}. {}",
                log_status(lang),
                from.word(lang),
                State::Ended.word(lang),
                t_in!(
                    lang,
                    "{scope}의 종료를 따랐다. 원래 상태 {from}. 승인: {who}.",
                    scope = scope,
                    from = from.word(lang),
                    who = self.tags.file_label(lang, &by.label())
                )
            );
            append_log(&mut l.doc, lang, today, &entry);
        }
        let mut written = Vec::new();
        let mut failed = Vec::new();
        for l in &targets {
            match self.save(l) {
                Ok(()) => written.push(read_card(l.card.number, &l.card.file, &l.doc, &self.tags)),
                Err(e) => failed.push(e),
            }
        }
        let nums: Vec<String> = written.iter().map(|c| format!("{:03}", c.number)).collect();
        let mut change = if written.is_empty() {
            Change::none()
        } else {
            self.stage(written[0].number, || sync::Op::End {
                service: service.clone(),
                feature: feature.clone(),
                by: by.label(),
            });
            self.commit(
                written,
                t_in!(
                    lang,
                    "카드 {nums}: {scope} 종료를 따라 종료",
                    nums = nums.join(", "),
                    scope = scope
                ),
            )
        };
        if !failed.is_empty() {
            let msg = t!(
                "쓰지 못한 카드가 있습니다: {list}",
                list = failed.join(" / ")
            );
            change.commit_error = Some(match change.commit_error {
                Some(e) => format!("{e} / {msg}"),
                None => msg,
            });
        }
        Ok(change)
    }

    pub fn assign(
        &self,
        number: u32,
        to: Option<&str>,
        by: &str,
        today: &str,
    ) -> Result<Change, String> {
        let lang = self.lang();
        let to = match to.map(str::trim).filter(|r| !r.is_empty()) {
            Some(r) => Some(match Who::parse(r)? {
                Who::Person(p) => p,
                Who::Node(_) => {
                    return Err(t!("맡은 사람은 사람 이름입니다. 노드는 맡을 수 없습니다.").into());
                }
            }),
            None => None,
        };
        let by = one_line(t!("넘긴 사람"), by)?;
        let mut l = self.load(number)?;
        let num = format!("{number:03}");
        if let Some(s) = l.card.state
            && s.is_closed()
        {
            return Err(t!(
                "카드 {num}은(는) 닫힌 상태({state})라 맡은 사람을 바꾸지 않습니다.",
                num = num,
                state = s.shown()
            ));
        }
        if l.card.assignee == to {
            return Ok(Change {
                cards: vec![l.card],
                ..Change::none()
            });
        }
        let none = t_in!(lang, "없음");
        let before = l.card.assignee.clone().unwrap_or_else(|| none.to_string());
        let after = to.clone().unwrap_or_else(|| none.to_string());
        set_field(&mut l.doc, lang, F_ASSIGNEE, to.as_deref().unwrap_or(""));
        append_log(
            &mut l.doc,
            lang,
            today,
            &t_in!(
                lang,
                "맡은 사람: {before} → {after}(넘긴 사람: {by}).",
                before = before,
                after = after,
                by = by
            ),
        );
        self.save(&l)?;
        let card = read_card(number, &l.card.file, &l.doc, &self.tags);
        self.stage(number, || sync::Op::Assign {
            from: l.card.assignee.clone(),
            to: to.clone(),
            by: by.clone(),
        });
        Ok(self.commit(
            vec![card],
            t_in!(
                lang,
                "카드 {num}: 맡은 사람 {after}",
                num = num,
                after = after
            ),
        ))
    }

    pub fn comment(
        &self,
        number: u32,
        author: &str,
        body: &str,
        stamp: &str,
        pc: &str,
    ) -> Result<(Change, Comment), String> {
        let lang = self.lang();
        let author = one_line(t!("쓴 사람"), author)?;
        let body = body.replace("\r\n", "\n").trim().to_string();
        if body.is_empty() {
            return Err(t!("댓글이 비어 있습니다.").into());
        }
        if body.chars().count() > COMMENT_MAX {
            return Err(t!(
                "댓글은 {max}자까지입니다(지금 {n}자).",
                max = COMMENT_MAX,
                n = body.chars().count()
            ));
        }
        let stamp = one_line(t!("시각"), stamp)?;
        let l = self.load(number)?;
        let num = format!("{number:03}");
        let dir = self.place.join(COMMENTS_DIR).join(&num);
        std::fs::create_dir_all(&dir).map_err(|e| {
            t!(
                "댓글 폴더를 만들 수 없습니다: {path}: {e}",
                path = dir.display(),
                e = e
            )
        })?;
        let compact: String = stamp
            .chars()
            .filter(|c| c.is_ascii_alphanumeric())
            .collect();
        let pc: String = pc.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
        let mut name = format!("{compact}-{pc}.md");
        let mut k = 2;
        while dir.join(&name).exists() {
            name = format!("{compact}-{pc}-{k}.md");
            k += 1;
        }
        let (fa, ft) = match lang {
            Lang::Ko => ("쓴 사람", "시각"),
            Lang::En => ("Author", "Time"),
        };
        let text = format!("- {fa}: {author}\n- {ft}: {stamp}\n\n{body}\n");
        std::fs::write(dir.join(&name), text.as_bytes()).map_err(|e| {
            t!(
                "댓글 파일을 쓸 수 없습니다: {path}: {e}",
                path = dir.join(&name).display(),
                e = e
            )
        })?;
        let file = format!("{COMMENTS_DIR}/{num}/{name}");
        let comment = Comment {
            file: file.clone(),
            author,
            at: stamp,
            body,
        };
        self.stage(number, || sync::Op::Comment {
            author: comment.author.clone(),
            body: comment.body.clone(),
            stamp: comment.at.clone(),
        });
        let ch = self.commit_with(
            vec![l.card],
            vec![file],
            t_in!(lang, "카드 {num}: 댓글", num = num),
        );
        Ok((ch, comment))
    }

    pub fn comments(&self, number: u32) -> Vec<Comment> {
        let num = format!("{number:03}");
        let dir = self.place.join(COMMENTS_DIR).join(&num);
        let Ok(rd) = std::fs::read_dir(&dir) else {
            return Vec::new();
        };
        let mut names: Vec<String> = rd
            .flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
            .filter_map(|e| e.file_name().to_str().map(str::to_string))
            .filter(|n| n.to_ascii_lowercase().ends_with(".md") && !n.starts_with('.'))
            .collect();
        names.sort();
        names
            .into_iter()
            .filter_map(|n| {
                let text = std::fs::read_to_string(dir.join(&n)).ok()?;
                Some(parse_comment(&format!("{COMMENTS_DIR}/{num}/{n}"), &text))
            })
            .collect()
    }

    pub fn renumber(&self, old: u32, new: u32, note: &str, today: &str) -> Result<Change, String> {
        let lang = self.lang();
        if self.files()?.iter().any(|(n, _)| *n == new) {
            return Err(t!(
                "카드 {num}이(가) 이미 있습니다.",
                num = format!("{new:03}")
            ));
        }
        let mut l = self.load(old)?;
        let title = l.card.title.clone();
        let lay = l.doc.layout();
        let heading = format!("# {new:03} {title}").trim_end().to_string();
        match lay.title {
            Some(i) => l.doc.lines[i].text = heading,
            None => {
                l.doc.insert(0, heading);
                l.doc.insert(1, String::new());
            }
        }
        append_log(&mut l.doc, lang, today, note);
        let name = file_name(new, &title);
        let new_path = self.cards_dir().join(&name);
        std::fs::write(&new_path, l.doc.render().as_bytes()).map_err(|e| {
            t!(
                "카드 파일을 쓸 수 없습니다: {path}: {e}",
                path = new_path.display(),
                e = e
            )
        })?;
        let _ = std::fs::remove_file(&l.path);
        let mut paths = vec![l.card.file.clone()];
        let from = self.place.join(COMMENTS_DIR).join(format!("{old:03}"));
        let to = self.place.join(COMMENTS_DIR).join(format!("{new:03}"));
        if from.is_dir() {
            for e in std::fs::read_dir(&from).into_iter().flatten().flatten() {
                if let Some(n) = e.file_name().to_str() {
                    paths.push(format!("{COMMENTS_DIR}/{old:03}/{n}"));
                    paths.push(format!("{COMMENTS_DIR}/{new:03}/{n}"));
                }
            }
            std::fs::rename(&from, &to).map_err(|e| {
                t!(
                    "댓글 폴더를 옮길 수 없습니다: {path}: {e}",
                    path = from.display(),
                    e = e
                )
            })?;
        }
        let card = read_card(new, &format!("{CARDS_DIR}/{name}"), &l.doc, &self.tags);
        Ok(self.commit_with(
            vec![card],
            paths,
            t_in!(
                lang,
                "카드 {old} → {new}: 번호 바꿈",
                old = format!("{old:03}"),
                new = format!("{new:03}")
            ),
        ))
    }

    pub fn import(
        &self,
        number: u32,
        title: &str,
        text: &str,
        note: Option<&str>,
        today: &str,
    ) -> Result<Change, String> {
        let lang = self.lang();
        if number > MAX_NUMBER {
            return Err(t!(
                "카드 번호가 {max}에 닿아 더 만들 수 없습니다.",
                max = MAX_NUMBER
            ));
        }
        if self.files()?.iter().any(|(n, _)| *n == number) {
            return Err(t!(
                "카드 {num}이(가) 이미 있습니다.",
                num = format!("{number:03}")
            ));
        }
        let mut doc = Doc::parse(text);
        let lay = doc.layout();
        let heading = format!("# {number:03} {title}").trim_end().to_string();
        match lay.title {
            Some(i) => doc.lines[i].text = heading,
            None => {
                doc.insert(0, heading);
                doc.insert(1, String::new());
            }
        }
        if let Some(n) = note {
            append_log(&mut doc, lang, today, n);
        }
        let dir = self.cards_dir();
        std::fs::create_dir_all(&dir).map_err(|e| {
            t!(
                "카드 폴더를 만들 수 없습니다: {path}: {e}",
                path = dir.display(),
                e = e
            )
        })?;
        let name = file_name(number, title);
        std::fs::write(dir.join(&name), doc.render().as_bytes()).map_err(|e| {
            t!(
                "카드 파일을 쓸 수 없습니다: {path}: {e}",
                path = dir.join(&name).display(),
                e = e
            )
        })?;
        let card = read_card(number, &format!("{CARDS_DIR}/{name}"), &doc, &self.tags);
        self.stage(number, || sync::Op::Import {
            title: title.to_string(),
            text: text.to_string(),
        });
        Ok(self.commit(
            vec![card],
            t_in!(lang, "카드 {num}: 옮겨 옴", num = format!("{number:03}")),
        ))
    }

    fn save(&self, l: &Loaded) -> Result<(), String> {
        let text = l.doc.render();
        let name = l
            .path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let tmp = l.path.with_file_name(format!(".{name}.dendra-tmp"));
        let direct = |e: std::io::Error| {
            let _ = std::fs::remove_file(&tmp);
            std::fs::write(&l.path, text.as_bytes()).map_err(|e2| {
                t!(
                    "카드 파일을 쓸 수 없습니다: {path}: {e2} (임시 파일로도 실패: {e})",
                    path = l.path.display(),
                    e2 = e2,
                    e = e
                )
            })
        };
        if let Err(e) = crate::personal::store::write_synced(&tmp, text.as_bytes()) {
            return direct(e);
        }
        if let Err(e) = std::fs::rename(&tmp, &l.path) {
            return direct(e);
        }
        Ok(())
    }

    fn commit(&self, cards: Vec<Card>, action: String) -> Change {
        self.commit_with(cards, Vec::new(), action)
    }

    fn commit_with(&self, cards: Vec<Card>, extra: Vec<String>, action: String) -> Change {
        let mut paths: Vec<String> = cards.iter().map(|c| c.file.clone()).collect();
        for p in extra {
            if !paths.contains(&p) {
                paths.push(p);
            }
        }
        let waiting = unrecorded::load(&self.place);
        let had_waiting = !waiting.is_empty();
        let mut waiting = self.retry_entries(waiting, &paths);
        let author = self.author.as_ref().map(|a| a());
        let (commit, commit_error) =
            match git::commit_paths_as(&self.place, &paths, &action, author.as_deref()) {
                Ok(h) => (Some(h), None),
                Err(e) => (None, Some(e)),
            };
        let staged = self.staged.borrow_mut().take();
        match &commit {
            Some(hash) => {
                waiting.retain_mut(|e| {
                    let before = e.files.len();
                    e.files.retain(|(p, _)| !paths.contains(p));
                    if e.files.is_empty() && before > 0 {
                        self.record_late(e, hash);
                        return false;
                    }
                    true
                });
            }
            None => {
                let files = paths
                    .iter()
                    .filter_map(|p| unrecorded::read(&self.place, p).map(|t| (p.clone(), t)))
                    .collect::<Vec<_>>();
                for (p, t) in &files {
                    for e in &mut waiting {
                        for f in e.files.iter_mut().filter(|f| f.0 == *p) {
                            f.1 = t.clone();
                        }
                    }
                }
                if !files.is_empty() {
                    let (number, op) = match &staged {
                        Some((n, op)) if !self.muted.get() => (*n, Some(op.clone())),
                        Some((n, _)) => (*n, None),
                        None => (0, None),
                    };
                    waiting.push(unrecorded::Entry {
                        files,
                        action: action.clone(),
                        number,
                        op,
                    });
                }
            }
        }
        if had_waiting || !waiting.is_empty() {
            unrecorded::save(&self.place, &waiting);
        }
        let ch = Change {
            cards,
            action,
            commit,
            commit_error,
            notices: Vec::new(),
        };
        if let (Some(r), Some((n, op)), Some(_)) = (&self.recorder, staged, &ch.commit)
            && !self.muted.get()
        {
            r(n, &op, &ch);
        }
        ch
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Comment {
    pub file: String,
    pub author: String,
    pub at: String,
    pub body: String,
}

pub fn parse_comment(file: &str, text: &str) -> Comment {
    let text = text.replace("\r\n", "\n");
    let (head, body) = match text.split_once("\n\n") {
        Some((h, b)) => (h.to_string(), b.trim().to_string()),
        None => (text.clone(), String::new()),
    };
    let mut author = String::new();
    let mut at = String::new();
    for line in head.lines() {
        if let Some(f) = field_line(0, line) {
            let v = line[f.value_at..].trim().to_string();
            let k = squash(&f.key).to_lowercase();
            if k == squash("쓴 사람") || k == "author" {
                author = v;
            } else if k == squash("시각") || k == "time" {
                at = v;
            }
        }
    }
    Comment {
        file: file.to_string(),
        author,
        at,
        body,
    }
}

fn agent_note(l: Lang, node: i64) -> String {
    t_in!(l, " 노드 {node}의 에이전트가 턴 안에서 했다.", node = node)
}

/// [`agent_action_in`].
pub fn agent_action(agent: Option<i64>) -> String {
    agent_action_in(Lang::Ko, agent)
}

pub fn agent_action_in(l: Lang, agent: Option<i64>) -> String {
    agent
        .map(|n| t_in!(l, " (노드 {node}의 에이전트)", node = n))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests;

use serde::{Deserialize, Serialize};

use super::merge;
use super::{Board, Card, Change, Comment, Move, NewCard, State};
use crate::{t, t_in};

pub const BRANCH: &str = "dendra/board";
pub const PRESENCE_PREFIX: &str = "dendra/presence/";
pub const PRESENCE_FILE: &str = "presence.json";
pub const KEPT_PREFIX: &str = "dendra/kept/board-";
pub const README: &str = "README.md";

/// ([`vet_tree`]).
pub fn allowed_path(path: &str) -> bool {
    if path.contains('\\') {
        return false;
    }
    if path == README {
        return true;
    }
    if let Some(rest) = path.strip_prefix("board/cards/") {
        return !rest.contains('/')
            && rest.to_ascii_lowercase().ends_with(".md")
            && win_name_ok(rest);
    }
    if let Some(rest) = path.strip_prefix("board/comments/") {
        return match rest.split_once('/') {
            Some((num, name)) => {
                !num.is_empty()
                    && num.len() <= 6
                    && num.chars().all(|c| c.is_ascii_digit())
                    && !name.contains('/')
                    && name.to_ascii_lowercase().ends_with(".md")
                    && win_name_ok(name)
            }
            None => false,
        };
    }
    false
}

pub fn win_name_ok(name: &str) -> bool {
    if name.is_empty()
        || name.chars().count() > 200
        || name.starts_with('.')
        || name.ends_with(['.', ' '])
        || name
            .chars()
            .any(|c| c.is_control() || "<>:\"/\\|?*".contains(c))
    {
        return false;
    }
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    let device = matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || ((stem.starts_with("COM") || stem.starts_with("LPT"))
        && stem.len() == 4
        && stem.as_bytes()[3].is_ascii_digit());
    !device
}

pub const MAX_BLOB: u64 = 1024 * 1024;
pub const MAX_PRESENCE: usize = 64 * 1024;

pub fn vet_tree(listing: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for entry in listing.split('\0').filter(|e| !e.is_empty()) {
        let Some((meta, path)) = entry.split_once('\t') else {
            out.push(t!("읽을 수 없는 트리 줄이 있습니다.").to_string());
            continue;
        };
        let mut f = meta.split_whitespace();
        let (mode, _kind, _oid, size) = (
            f.next().unwrap_or_default(),
            f.next().unwrap_or_default(),
            f.next().unwrap_or_default(),
            f.next().unwrap_or_default(),
        );
        let shown: String = path
            .chars()
            .map(|c| if c.is_control() { '?' } else { c })
            .take(120)
            .collect();
        if mode != "100644" && mode != "100755" {
            out.push(t!(
                "{path}: 보통 파일이 아닙니다(링크나 하위 저장소, 모드 {mode}).",
                path = shown,
                mode = mode
            ));
        } else if !allowed_path(path) {
            out.push(t!(
                "{path}: 작업판 밖 파일이거나 Windows에 쓸 수 없는 이름입니다.",
                path = shown
            ));
        } else if size.parse::<u64>().map_or(true, |n| n > MAX_BLOB) {
            out.push(t!(
                "{path}: 너무 큽니다({size}바이트, {max}바이트까지).",
                path = shown,
                size = size,
                max = MAX_BLOB
            ));
        }
    }
    out
}

pub fn readme_text() -> &'static str {
    "# Dendra 작업판 / Dendra board\n\n\
     이 갈래는 Dendra가 카드와 댓글을 자동으로 맞추는 작업판입니다. 손으로 고치지 마십시오. 규칙과 지식은 기본 갈래에\n\
     있습니다.\n\n\
     This branch is the board Dendra keeps in sync automatically (cards and comments). Do not edit it by hand. Rules and\n\
     knowledge live on the default branch.\n"
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Op {
    Create {
        new: NewCard,
        number: u32,
    },
    Import {
        title: String,
        text: String,
    },
    Move {
        mv: Move,
        from: String,
        #[serde(default)]
        agent: Option<i64>,
        #[serde(default)]
        lineage: Vec<i64>,
    },
    Check {
        text: String,
        checked: bool,
        #[serde(default)]
        agent: Option<i64>,
    },
    Finish {
        by: String,
        from: String,
        #[serde(default)]
        conditions: Vec<String>,
    },
    Note {
        line: String,
        action: String,
    },
    Role {
        from: Option<String>,
        to: Option<String>,
        by: String,
    },
    Service {
        from: Option<String>,
        to: Option<String>,
        by: String,
    },
    Edit {
        title_from: String,
        #[serde(default)]
        title_to: Option<String>,
        conditions_from: Vec<String>,
        #[serde(default)]
        conditions_to: Option<Vec<String>>,
        by: String,
    },
    Assign {
        from: Option<String>,
        to: Option<String>,
        by: String,
    },
    Comment {
        author: String,
        body: String,
        stamp: String,
    },
    Steps {
        lines: Vec<String>,
    },
    Link {
        node: i64,
        worker: bool,
        #[serde(default)]
        note: Option<String>,
    },
    Review {
        node: i64,
        place: String,
        #[serde(default)]
        role: Option<String>,
    },
    End {
        service: String,
        #[serde(default)]
        feature: Option<String>,
        by: String,
    },
}

impl Op {
    pub fn who(&self) -> Option<String> {
        match self {
            Op::Move { mv, .. } => mv.by.clone(),
            Op::Role { by, .. }
            | Op::Service { by, .. }
            | Op::Edit { by, .. }
            | Op::Assign { by, .. } => Some(by.clone()),
            Op::Comment { author, .. } => Some(author.clone()),
            Op::End { by, .. } => Some(by.clone()),
            Op::Create { new, .. } => Some(new.requester.clone()),
            _ => None,
        }
    }

    pub fn kind(&self) -> &'static str {
        match self {
            Op::Create { .. } => "create",
            Op::Import { .. } => "import",
            Op::Move { .. } => "move",
            Op::Finish { .. } => "finish",
            Op::Check { .. } => "check",
            Op::Note { .. } => "note",
            Op::Role { .. } => "role",
            Op::Service { .. } => "service",
            Op::Edit { .. } => "edit",
            Op::Assign { .. } => "assign",
            Op::Comment { .. } => "comment",
            Op::Steps { .. } => "steps",
            Op::Link { .. } => "link",
            Op::Review { .. } => "review",
            Op::End { .. } => "end",
        }
    }

    pub fn shown(&self) -> String {
        match self {
            Op::Create { .. } | Op::Import { .. } => t!("카드 만들기").to_string(),
            Op::Move { mv, .. } => {
                let to = State::parse(&mv.to).map_or(mv.to.clone(), |s| s.shown().to_string());
                t!("'{to}'(으)로 옮기기", to = to)
            }
            Op::Finish { .. } => t!("결과를 받고 끝내기").to_string(),
            Op::Check { checked: true, .. } => t!("조건 체크").to_string(),
            Op::Check { checked: false, .. } => t!("조건 체크 풀기").to_string(),
            Op::Note { .. } => t!("기록").to_string(),
            Op::Role { .. } => t!("담당 역할 바꾸기").to_string(),
            Op::Service { .. } => t!("서비스 바꾸기").to_string(),
            Op::Edit { .. } => t!("카드 글 고치기").to_string(),
            Op::Assign { .. } => t!("넘기기").to_string(),
            Op::Comment { .. } => t!("댓글").to_string(),
            Op::Steps { .. } => t!("차례").to_string(),
            Op::Link { .. } | Op::Review { .. } => t!("세션 기록").to_string(),
            Op::End { .. } => t!("종료 따르기").to_string(),
        }
    }

    pub fn typed(&self) -> Option<String> {
        let list = |l: &[String]| l.iter().map(|c| format!("\n- {c}")).collect::<String>();
        let one = |label: &str, v: &str| format!("{label}: {v}");
        let out: Vec<String> = match self {
            Op::Create { new, .. } => [
                Some(one(t!("제목"), &new.title)),
                (!new.conditions.is_empty())
                    .then(|| format!("{}:{}", t!("완료 조건"), list(&new.conditions))),
                new.body
                    .as_deref()
                    .filter(|b| !b.trim().is_empty())
                    .map(|b| one(t!("할 일"), b)),
            ]
            .into_iter()
            .flatten()
            .collect(),
            Op::Edit {
                title_from,
                title_to,
                conditions_from,
                conditions_to,
                ..
            } => [
                title_to
                    .as_ref()
                    .filter(|t| *t != title_from)
                    .map(|t| one(t!("제목"), t)),
                conditions_to
                    .as_ref()
                    .filter(|c| *c != conditions_from)
                    .map(|c| format!("{}:{}", t!("완료 조건"), list(c))),
            ]
            .into_iter()
            .flatten()
            .collect(),
            Op::Role { to, .. } => to.iter().map(|r| one(t!("담당 역할"), r)).collect(),
            Op::Assign { to, .. } => to.iter().map(|w| one(t!("맡은 사람"), w)).collect(),
            Op::Service { to, .. } => to.iter().map(|s| one(t!("서비스"), s)).collect(),
            Op::Move { mv, .. } => [
                mv.waiting.as_ref().map(|w| one(t!("기다리는 것"), w)),
                mv.reason.as_ref().map(|r| one(t!("사유"), r)),
            ]
            .into_iter()
            .flatten()
            .collect(),
            Op::Check { text, .. } => vec![one(t!("완료 조건"), text)],
            Op::Note { line, .. } => vec![line.clone()],
            Op::Comment { body, .. } => vec![one(t!("댓글"), body)],
            _ => Vec::new(),
        };
        (!out.is_empty()).then(|| out.join("\n"))
    }

    pub fn keep_typed(&self, msg: String) -> String {
        match self.typed() {
            Some(typed) => format!("{msg}\n{}\n{typed}", t!("내가 쓴 글:")),
            None => msg,
        }
    }

    pub fn draft(&self) -> Option<Draft> {
        match self {
            Op::Create { new, .. } => Some(Draft {
                title: new.title.clone(),
                conditions: new.conditions.clone(),
                body: new.body.clone().unwrap_or_default(),
            }),
            Op::Edit {
                title_from,
                title_to,
                conditions_from,
                conditions_to,
                ..
            } => Some(Draft {
                title: title_to.as_ref().unwrap_or(title_from).clone(),
                conditions: conditions_to.as_ref().unwrap_or(conditions_from).clone(),
                body: String::new(),
            }),
            _ => None,
        }
    }

    fn on_closed(&self) -> bool {
        matches!(
            self,
            Op::Note { .. } | Op::Comment { .. } | Op::Link { .. } | Op::End { .. }
        )
    }
}

#[derive(Debug)]
pub enum Outcome {
    Applied(Change),
    Same,
    Dropped(String),
    Partial {
        change: Change,
        message: String,
        rest: Box<Op>,
    },
}

pub fn apply(
    board: &Board,
    number: u32,
    op: &Op,
    today: &str,
    author: &dyn Fn(u32) -> String,
) -> Outcome {
    let num = format!("{number:03}");
    let cur = match board.get(number) {
        Ok(c) => c,
        Err(e) => return Outcome::Dropped(op.keep_typed(e)),
    };
    if let Some(s) = cur.state
        && s.is_closed()
        && !op.on_closed()
        && !closed_same(op, s)
    {
        return Outcome::Dropped(op.keep_typed(t!(
            "카드 {num}은(는) {who}님이 이미 {state}(으)로 닫았습니다. 내가 한 {what}은(는) 넣지 않았습니다.",
            num = num,
            who = author(number),
            state = s.shown(),
            what = op.shown()
        )));
    }
    let done = |r: Result<Change, String>| match r {
        Ok(c) => Outcome::Applied(c),
        Err(e) => Outcome::Dropped(op.keep_typed(e)),
    };
    match op {
        Op::Create { .. } | Op::Import { .. } => Outcome::Same,
        Op::Move {
            mv,
            from,
            agent,
            lineage,
        } => {
            let to = State::parse(&mv.to);
            if cur.state.is_some() && cur.state == to {
                if matches!(to, Some(State::Doing | State::Review))
                    && let Some(by) = &mv.by
                {
                    return match board.add_worker(number, by, today, *agent) {
                        Ok(c) if c.cards.is_empty() => Outcome::Same,
                        r => done(r),
                    };
                }
                return Outcome::Same;
            }
            let now = cur.state.map(State::as_str).unwrap_or_default();
            if now != from {
                return Outcome::Dropped(op.keep_typed(t!(
                    "{who}님이 먼저 카드 {num}을(를) '{state}'(으)로 옮겼습니다. 내가 한 {what}은(는) 넣지 않았습니다. 카드를 다시 보고 필요하면 다시 옮기세요.",
                    who = author(number),
                    num = num,
                    state = cur
                        .state
                        .map_or(cur.state_text.clone(), |s| s.shown().to_string()),
                    what = op.shown()
                )));
            }
            let stored = lineage.clone();
            let line = move |id: i64| -> Result<Vec<i64>, String> {
                if stored.first() == Some(&id) {
                    Ok(stored.clone())
                } else {
                    Ok(vec![id])
                }
            };
            done(board.move_card_as(number, mv, today, &line, *agent))
        }
        Op::Finish {
            by,
            from,
            conditions,
        } => {
            if cur.state == Some(State::Done) {
                return Outcome::Same;
            }
            let now: Vec<String> = cur.conditions.iter().map(|c| c.text.clone()).collect();
            if cur.state.map(State::as_str) != Some(from.as_str()) || now != *conditions {
                return Outcome::Dropped(t!(
                    "{who}님이 먼저 카드 {num}을(를) 바꿨습니다. 내가 한 {what}은(는) 넣지 않았습니다. 카드를 다시 보고 끝내세요.",
                    who = author(number),
                    num = num,
                    what = op.shown()
                ));
            }
            done(board.finish(number, by, today))
        }
        Op::Check {
            text,
            checked,
            agent,
        } => match cur.conditions.iter().position(|c| c.text == *text) {
            None => {
                let message = t!(
                    "{who}님이 완료 조건을 고쳐 '{text}' 조건이 없어졌습니다. 내 {what}은(는) 넣지 않았습니다.",
                    who = author(number),
                    text = text,
                    what = op.shown()
                );
                if !*checked {
                    return Outcome::Dropped(message);
                }
                let lang = board.lang();
                let me = board.author.as_ref().map(|a| a()).unwrap_or_default();
                let line = t_in!(
                    lang,
                    "완료 조건 '{text}' 체크는 넣지 않았습니다. 그 조건이 고쳐져 없어졌습니다(체크한 사람 {who}).",
                    text = text,
                    who = super::plain_name(&me)
                );
                let action = t_in!(lang, "체크를 넣지 않음").to_string();
                match board.note(number, &line, &action, today) {
                    Ok(change) => Outcome::Partial {
                        change,
                        message,
                        rest: Box::new(Op::Note { line, action }),
                    },
                    Err(_) => Outcome::Dropped(message),
                }
            }
            Some(i) if cur.conditions[i].checked == *checked => Outcome::Same,
            Some(i) => done(board.check_as(number, i + 1, *checked, today, *agent)),
        },
        Op::Note { line, action } => done(board.note(number, line, action, today)),
        Op::Steps { lines } => done(board.set_steps(number, lines, today)),
        Op::Role { from, to, by } => {
            if cur.role == *to {
                return Outcome::Same;
            }
            if cur.role != *from {
                return Outcome::Dropped(op.keep_typed(t!(
                    "{who}님이 먼저 카드 {num}의 담당 역할을 '{role}'(으)로 바꿨습니다. 내 바꾸기는 넣지 않았습니다.",
                    who = author(number),
                    num = num,
                    role = cur.role.clone().unwrap_or_else(|| t!("없음").to_string())
                )));
            }
            done(board.set_role(number, to.as_deref(), by, today))
        }
        Op::Service { from, to, by } => {
            if cur.service == *to {
                return Outcome::Same;
            }
            if cur.service != *from {
                return Outcome::Dropped(op.keep_typed(t!(
                    "{who}님이 먼저 카드 {num}의 서비스를 바꿨습니다. 내 바꾸기는 넣지 않았습니다.",
                    who = author(number),
                    num = num
                )));
            }
            match board.set_service(number, to.as_deref(), by, today) {
                Ok(ch) => done(Ok(ch)),
                Err(message) => Outcome::Dropped(message),
            }
        }
        Op::Assign { from, to, by } => {
            if cur.assignee == *to {
                return Outcome::Same;
            }
            if cur.assignee != *from {
                return Outcome::Dropped(op.keep_typed(t!(
                    "{who}님이 먼저 카드 {num}을(를) {to}님에게 넘겼습니다. 내 넘기기는 넣지 않았습니다.",
                    who = author(number),
                    num = num,
                    to = cur
                        .assignee
                        .clone()
                        .unwrap_or_else(|| t!("없음").to_string())
                )));
            }
            done(board.assign(number, to.as_deref(), by, today))
        }
        Op::Edit {
            title_from,
            title_to,
            conditions_from,
            conditions_to,
            by,
        } => {
            let now: Vec<String> = cur.conditions.iter().map(|c| c.text.clone()).collect();
            let mut lost = Vec::new();
            let title = title_to.as_ref().and_then(|mine| {
                merge::title(title_from, mine, &cur.title).unwrap_or_else(|| {
                    lost.push(t!(
                        "{who}님이 먼저 제목을 '{now}'(으)로 바꿨습니다. 내가 적은 '{mine}'은(는) 넣지 않았습니다. 다시 고치려면 '고치기'를 누르세요.",
                        who = author(number),
                        now = cur.title,
                        mine = mine
                    ));
                    cur.title.clone()
                })
                .into()
            });
            let title = title.filter(|t| *t != cur.title);
            let conds = conditions_to.as_ref().and_then(|mine| {
                let (merged, clashes) = merge::conditions(conditions_from, mine, &now, false);
                if !clashes.is_empty() {
                    let list = clashes
                        .iter()
                        .map(|c| match (&c.mine, &c.before) {
                            (Some(m), _) => format!("'{m}'"),
                            (None, before) => t!(
                                "'{text}' 지우기",
                                text = before.clone().unwrap_or_default()
                            ),
                        })
                        .collect::<Vec<_>>()
                        .join(", ");
                    lost.push(t!(
                        "{who}님이 먼저 카드 {num}의 완료 조건을 고쳤습니다. 내가 고친 것 가운데 {list}은(는) 넣지 않았습니다. 다시 고치려면 '고치기'를 누르세요.",
                        who = author(number),
                        num = num,
                        list = list
                    ));
                }
                (merged != now).then_some(merged)
            });
            if title.is_none() && conds.is_none() {
                return match lost.is_empty() {
                    true => Outcome::Same,
                    false => Outcome::Dropped(lost.join(" ")),
                };
            }
            match board.edit(number, title.as_deref(), conds.as_deref(), by, today) {
                Ok(change) if lost.is_empty() => Outcome::Applied(change),
                Ok(change) => Outcome::Partial {
                    change,
                    message: lost.join(" "),
                    rest: Box::new(Op::Edit {
                        title_from: cur.title.clone(),
                        title_to: title,
                        conditions_from: now,
                        conditions_to: conds,
                        by: by.clone(),
                    }),
                },
                Err(e) => Outcome::Dropped(op.keep_typed(e)),
            }
        }
        Op::Comment {
            author: who,
            body,
            stamp,
        } => {
            let pc = board.tags().pc.clone().unwrap_or_default();
            done(board.comment(number, who, body, stamp, &pc).map(|(c, _)| c))
        }
        Op::Link { node, worker, note } => {
            match board.link_node(number, *node, *worker, note.as_deref(), today) {
                Ok(c) if c.commit.is_none() => Outcome::Same,
                r => done(r),
            }
        }
        Op::Review { node, place, role } => {
            match board.link_review_as(number, *node, place, today, role.as_deref()) {
                Ok(c) if c.commit.is_none() => Outcome::Same,
                r => done(r),
            }
        }
        Op::End {
            service,
            feature,
            by,
        } => match board.end_scope(service, feature.as_deref(), by, today) {
            Ok(c) if c.commit.is_none() => Outcome::Same,
            r => done(r),
        },
    }
}

fn closed_same(op: &Op, s: State) -> bool {
    matches!(op, Op::Move { mv, .. } if State::parse(&mv.to) == Some(s))
        || matches!(op, Op::Finish { .. } if s == State::Done)
}

pub const MIN_EVERY: u64 = 10;
pub const EVERY_OPEN: u64 = 30;
pub const EVERY_CLOSED: u64 = 300;
pub const MAX_EVERY: u64 = 3600;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum SyncOp {
    Status,
    Watch,
    Now,
    On {
        #[serde(default)]
        every: Option<u64>,
    },
    Off,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Draft {
    pub title: String,
    #[serde(default)]
    pub conditions: Vec<String>,
    #[serde(default)]
    pub body: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardNotice {
    pub message: String,
    #[serde(default)]
    pub told: bool,
    #[serde(default)]
    pub draft: Option<Draft>,
}

#[derive(Debug, Clone, Default)]
pub struct Mine {
    pub titles: std::collections::HashSet<String>,
    pub lines: std::collections::HashSet<String>,
    pub ticks: std::collections::HashSet<String>,
}

impl Mine {
    pub fn add(&mut self, op: &Op) {
        match op {
            Op::Create { new, .. } => {
                self.titles.insert(new.title.clone());
                self.lines.extend(new.conditions.iter().cloned());
            }
            Op::Edit {
                title_from,
                title_to,
                conditions_from,
                conditions_to,
                ..
            } => {
                if let Some(t) = title_to
                    && t != title_from
                {
                    self.titles.insert(t.clone());
                }
                if let Some(to) = conditions_to {
                    for c in to.iter().filter(|c| !conditions_from.contains(c)) {
                        self.lines.insert(c.clone());
                    }
                    self.ticks.retain(|t| to.contains(t));
                }
            }
            Op::Check { text, checked, .. } => {
                if *checked {
                    self.ticks.insert(text.clone());
                } else {
                    self.ticks.remove(text);
                }
            }
            _ => {}
        }
    }
}

pub fn overwritten(before: &Card, after: &Card, mine: &Mine, who: &str) -> Vec<String> {
    let num = format!("{:03}", after.number);
    let who = super::plain_name(who);
    let mut out = Vec::new();
    if before.title != after.title && mine.titles.contains(&before.title) {
        out.push(t!(
            "{who}님이 카드 {num}에 내가 적은 제목 '{before}'을(를) '{after}'(으)로 바꿨습니다.",
            who = who,
            num = num,
            before = before.title,
            after = after.title
        ));
    }
    let texts = |c: &Card| -> Vec<String> { c.conditions.iter().map(|x| x.text.clone()).collect() };
    for ch in merge::changes(&texts(before), &texts(after)) {
        let Some(old) = &ch.before else { continue };
        let ticked = mine.ticks.contains(old)
            && before
                .conditions
                .iter()
                .any(|c| c.checked && c.text == *old);
        if !ticked && !mine.lines.contains(old) {
            continue;
        }
        let mut msg = match &ch.after {
            Some(new) => t!(
                "{who}님이 카드 {num}의 완료 조건 '{before}'을(를) '{after}'(으)로 고쳤습니다.",
                who = who,
                num = num,
                before = old,
                after = new
            ),
            None => t!(
                "{who}님이 카드 {num}의 완료 조건 '{before}'을(를) 지웠습니다.",
                who = who,
                num = num,
                before = old
            ),
        };
        if ticked {
            msg.push(' ');
            msg.push_str(t!("내가 해 둔 체크가 풀렸습니다."));
        }
        out.push(msg);
    }
    out
}

pub fn plain_notice(msg: &str) -> String {
    msg.split('\n')
        .map(super::plain_line)
        .collect::<Vec<_>>()
        .join("\n")
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dropped {
    pub id: i64,
    pub card: u32,
    pub message: String,
    #[serde(default)]
    pub node: Option<i64>,
    pub at: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counters {
    pub ls_remote: u64,
    pub fetch: u64,
    pub push: u64,
    pub rounds: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncView {
    pub available: bool,
    pub on: bool,
    pub every_secs: u64,
    pub interval_secs: u64,
    pub window_open: bool,
    pub pc: String,
    #[serde(default)]
    pub synced_at: Option<String>,
    #[serde(default)]
    pub failing_since: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub auth_needed: bool,
    #[serde(default)]
    pub limited: bool,
    #[serde(default)]
    pub push_stopped: Option<String>,
    #[serde(default)]
    pub stopped: Option<String>,
    pub pending: usize,
    pub waiting_turn: usize,
    #[serde(default)]
    pub banner: Option<String>,
    #[serde(default)]
    pub dropped: Vec<Dropped>,
    #[serde(default)]
    pub told: Vec<Dropped>,
    #[serde(default)]
    pub notices: Vec<String>,
    #[serde(default)]
    pub presence: Vec<Presence>,
    pub counters: Counters,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub alerts: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CardSync {
    #[serde(default)]
    pub pending: bool,
    #[serde(default)]
    pub provisional: bool,
    #[serde(default)]
    pub working: Vec<Working>,
    #[serde(default)]
    pub flags: Vec<Flag>,
    #[serde(default)]
    pub comments: Vec<CommentView>,
    #[serde(default)]
    pub dropped: Vec<CardNotice>,
    #[serde(default)]
    pub synced_at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommentView {
    #[serde(flatten)]
    pub comment: Comment,
    #[serde(default)]
    pub pending: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Working {
    pub name: String,
    pub pc: String,
    pub kind: String,
    pub since: String,
    #[serde(default)]
    pub stale: bool,
    #[serde(default)]
    pub mine: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Presence {
    pub name: String,
    pub pc: String,
    #[serde(default)]
    pub cards: Vec<PresenceCard>,
    pub at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PresenceCard {
    pub card: u32,
    pub kind: String,
    pub since: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Flag {
    pub commit: String,
    pub author: String,
    pub reasons: Vec<String>,
}

pub fn jump_reason(before: &[u32], n: u32) -> Option<String> {
    super::far_jump(before.iter().copied(), n).then(|| {
        t!(
            "카드 번호를 크게 건너뛰었습니다({n}, 앞의 가장 큰 번호 {top}). 새 번호를 정할 때 이 번호는 세지 않습니다.",
            n = format!("{n:03}"),
            top = format!("{:03}", super::top_number(before.iter().copied().filter(|m| *m != n)))
        )
    })
}

pub fn check_comment(
    before: Option<&Comment>,
    after: Option<&Comment>,
    author: &str,
) -> Vec<String> {
    match (before, after) {
        (Some(_), Some(_)) => vec![t!("앞 댓글을 고쳤습니다.").to_string()],
        (Some(_), None) => vec![t!("앞 댓글을 지웠습니다.").to_string()],
        (None, Some(c)) if super::git_name(&c.author) != super::git_name(author) => {
            vec![t!(
                "댓글의 쓴 사람({who})이 올린 사람({author})과 다릅니다.",
                who = super::plain_name(&c.author),
                author = super::plain_name(author)
            )]
        }
        _ => Vec::new(),
    }
}

pub fn check_received(before: Option<&Card>, after: &Card, author: &str) -> Vec<String> {
    let mut out = Vec::new();
    let from = before.and_then(|b| b.state);
    let to = after.state;
    match (before, from, to) {
        (None, _, Some(s)) if s != State::Waiting => out.push(t!(
            "만들자마자 {state}입니다(대기에서 시작하지 않았습니다).",
            state = s.shown()
        )),
        (Some(_), Some(f), Some(t))
            if f != t && !f.next().contains(&t) && !(t == State::Ended && !f.is_closed()) =>
        {
            out.push(t!(
                "흐름 규칙에 없는 길로 옮겼습니다({from} → {to}).",
                from = f.shown(),
                to = t.shown()
            ))
        }
        _ => {}
    }
    if to == Some(State::Done) && from != Some(State::Done) {
        let workers = &after.workers;
        let me = super::git_name(author);
        let mine = super::fold_name(&me);
        if !me.is_empty()
            && workers
                .iter()
                .any(|w| super::fold_name(&super::git_name(w)) == mine)
        {
            out.push(t!(
                "작업한 쪽({who})이 스스로 완료로 옮겼습니다.",
                who = author
            ));
        } else if let Some(who) = confirmer(after) {
            if super::is_worker(workers, &who) {
                out.push(t!(
                    "작업한 쪽({who})이 완료를 확인한 것으로 적혔습니다.",
                    who = who
                ));
            } else if super::is_agent_name(&who) {
                out.push(t!(
                    "에이전트 이름({who})이 완료를 확인한 것으로 적혔습니다.",
                    who = who
                ));
            }
        }
    }
    if let Some(b) = before {
        if !after.log.starts_with(&b.log) {
            out.push(t!("앞 기록 줄을 고치거나 지웠습니다.").to_string());
        }
        let gone: Vec<&String> = b
            .workers
            .iter()
            .filter(|w| !after.workers.contains(w))
            .collect();
        if !gone.is_empty() {
            out.push(t!(
                "작업한 쪽을 지웠습니다: {who}",
                who = gone
                    .iter()
                    .map(|s| s.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        let changed = after
            .conditions
            .iter()
            .filter(|c| {
                b.conditions
                    .iter()
                    .find(|o| o.text == c.text)
                    .is_some_and(|o| o.checked != c.checked)
            })
            .count();
        let added = after.log.len().saturating_sub(b.log.len());
        if changed > added {
            out.push(t!(
                "완료 조건 {n}개의 체크를 바꾸고 기록 줄을 남기지 않았습니다.",
                n = changed
            ));
        }
    }
    out
}

fn confirmer(card: &Card) -> Option<String> {
    let line = card.log.iter().rev().find(|l| {
        l.contains(" 확인: ") || l.contains("Confirmed by ") || l.contains("confirmed by ")
    })?;
    let at = line
        .find(" 확인: ")
        .map(|i| i + " 확인: ".len())
        .or_else(|| {
            line.to_ascii_lowercase()
                .find("confirmed by ")
                .map(|i| i + "confirmed by ".len())
        })?;
    let rest = &line[at..];
    let end = rest.find(['(', '.', ',']).unwrap_or(rest.len());
    let who = rest[..end].trim();
    let who = who
        .strip_prefix("node ")
        .map(|n| format!("노드 {n}"))
        .unwrap_or_else(|| who.to_string());
    Some(who.split('@').next().unwrap_or_default().trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 작업판_자리에서_읽는_파일만_받는다() {
        assert!(allowed_path("board/cards/012-가.md"));
        assert!(allowed_path(
            "board/comments/012/20261220T100000Z-3f9a0c12.md"
        ));
        assert!(allowed_path("README.md"));
        for p in [
            "board/flow.md",
            "board/handoff.md",
            "company/rules/x.md",
            "roles/x/role.md",
            "CODEOWNERS",
            ".claude/settings.json",
            "board/cards/sub/x.md",
            "board/comments/x/y.md",
            "board/cards/aux.md",
            "board/cards/CON.md",
            "board/cards/com1.md",
            "board/cards/012-a:b.md",
            "board/cards/012-a?.md",
            "board/cards/012-끝점.md.",
            "board/cards/012-빈칸.md ",
            "board/cards/.gitattributes.md",
            "board/cards\\012-가.md",
            "board/comments/1234567/a.md",
            "readme.md",
        ] {
            assert!(!allowed_path(p), "{p}");
        }
        assert!(win_name_ok("012-카드~1.md"));
        assert!(win_name_ok("console.md"));
        assert!(win_name_ok("com10.md"));
        assert!(!win_name_ok("lpt9.txt"));
        assert!(!win_name_ok("a\u{1}b.md"));
        assert!(!win_name_ok(&"가".repeat(201)));
    }

    #[test]
    fn 받은_트리를_풀기_전에_거른다() {
        let line = |mode: &str, kind: &str, size: &str, path: &str| {
            format!("{mode} {kind} 0123456789abcdef0123456789abcdef01234567 {size:>7}\t{path}\0")
        };
        let good = [
            line("100644", "blob", "120", "README.md"),
            line("100644", "blob", "2048", "board/cards/001-첫 카드.md"),
            line(
                "100755",
                "blob",
                "10",
                "board/comments/001/20261220T100000Z-3f9a0c12.md",
            ),
        ]
        .concat();
        assert!(vet_tree(&good).is_empty(), "{:?}", vet_tree(&good));
        assert!(vet_tree("").is_empty());
        for (bad, want) in [
            (
                line("120000", "blob", "12", "board/cards/002-링크.md"),
                "120000",
            ),
            (
                line("160000", "commit", "-", "board/cards/003-하위.md"),
                "160000",
            ),
            (
                line("100644", "blob", "5", "board/flow.md"),
                "board/flow.md",
            ),
            (line("100644", "blob", "5", "board/cards/aux.md"), "aux.md"),
            (
                line("100644", "blob", "5", ".gitattributes"),
                ".gitattributes",
            ),
            (
                line(
                    "100644",
                    "blob",
                    &(MAX_BLOB + 1).to_string(),
                    "board/cards/004-큰.md",
                ),
                "004",
            ),
            (
                line("100644", "blob", "-", "board/cards/005-크기 없음.md"),
                "005",
            ),
            ("깨진 줄\0".to_string(), ""),
        ] {
            let got = vet_tree(&format!("{good}{bad}"));
            assert_eq!(got.len(), 1, "{bad:?}: {got:?}");
            assert!(got[0].contains(want), "{want}: {got:?}");
        }
        let got = vet_tree(&line(
            "120000",
            "blob",
            "1",
            "board/cards/006-\u{1b}[31m.md",
        ));
        assert!(!got[0].contains('\u{1b}'), "{got:?}");
    }

    #[test]
    fn 받은_댓글의_쓴_사람을_커밋_작성자와_견준다() {
        let c = |author: &str| super::Comment {
            file: "board/comments/001/a.md".into(),
            author: author.into(),
            at: "2026-12-20T10:00:00Z".into(),
            body: "본문".into(),
        };
        assert!(check_comment(None, Some(&c("김 담당")), "김 담당").is_empty());
        assert!(check_comment(None, Some(&c("김 담당\u{202E}")), " 김 담당").is_empty());
        let r = check_comment(None, Some(&c("이 대표")), "김 담당");
        assert!(
            r.len() == 1 && r[0].contains("이 대표") && r[0].contains("김 담당"),
            "{r:?}"
        );
        assert_eq!(check_comment(Some(&c("김")), Some(&c("김")), "김").len(), 1);
        assert_eq!(check_comment(Some(&c("김")), None, "김").len(), 1);
        assert!(check_comment(None, None, "김").is_empty());
        assert!(check_comment(None, Some(&c("김철수 Jr.")), "김철수 Jr").is_empty());
    }
}

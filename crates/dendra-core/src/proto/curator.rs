use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum CuratorOp {
    Status,
    Run {
        #[serde(default)]
        by: Option<String>,
    },
    Decide {
        id: u32,
        approve: bool,
        #[serde(default)]
        confirm: Option<String>,
        #[serde(default)]
        by: Option<String>,
    },
    EditAccept {
        id: u32,
        text: String,
        #[serde(default)]
        other: bool,
        #[serde(default)]
        rule: bool,
        #[serde(default)]
        replaces: Option<String>,
        #[serde(default)]
        confirm: Option<String>,
        #[serde(default)]
        by: Option<String>,
    },
    Reopen {
        id: u32,
        #[serde(default)]
        by: Option<String>,
    },
    Undo {
        id: u32,
        #[serde(default)]
        by: Option<String>,
    },
    Shorten {
        approve: bool,
        shown: String,
        #[serde(default)]
        confirm: Option<String>,
        #[serde(default)]
        by: Option<String>,
    },
    Allow {
        what: String,
        #[serde(default)]
        by: Option<String>,
    },
    Rule {
        text: String,
        #[serde(default)]
        file: Option<String>,
        #[serde(default)]
        replaces: Option<String>,
        #[serde(default)]
        by: Option<String>,
        #[serde(default)]
        node: Option<i64>,
        #[serde(default)]
        whom: Option<Whom>,
    },
    Confirm {
        id: u32,
        approve: bool,
        #[serde(default)]
        replaces: Option<String>,
        #[serde(default)]
        confirm: Option<String>,
        #[serde(default)]
        by: Option<String>,
    },
    RulePlace {
        id: u32,
        file: String,
    },
    Fact {
        pairs: Vec<(String, String)>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        tried: Vec<(String, String)>,
        #[serde(default)]
        by: Option<String>,
        #[serde(default)]
        node: Option<i64>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        company: bool,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        team: bool,
    },
    FactsAccept {
        id: u32,
        shown: Vec<String>,
        picks: Vec<FactPick>,
        #[serde(default)]
        by: Option<String>,
    },
    FactsFill {
        lines: Vec<FactFill>,
        #[serde(default)]
        by: Option<String>,
    },
    FactEdit {
        #[serde(default)]
        old: Option<String>,
        #[serde(default)]
        name: String,
        #[serde(default)]
        value: Option<String>,
        #[serde(default)]
        tried: bool,
        #[serde(default)]
        by: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        owner: Option<String>,
    },
    WithLinks {
        keys: Vec<String>,
        inner: Box<CuratorOp>,
    },
    LinksAccept {
        id: u32,
        keys: Vec<String>,
        #[serde(default)]
        by: Option<String>,
    },
    LinksAsk {
        id: u32,
    },
    LinksCard {
        id: u32,
        service: String,
        card: u32,
    },
    Revoke {
        line: u32,
        what: String,
        #[serde(default)]
        by: Option<String>,
    },
}

impl CuratorOp {
    pub fn with_by(self, who: String) -> CuratorOp {
        let fill = |b: Option<String>| b.or(Some(who.clone()));
        match self {
            CuratorOp::Status => CuratorOp::Status,
            CuratorOp::Run { by } => CuratorOp::Run { by: fill(by) },
            CuratorOp::Decide {
                id,
                approve,
                confirm,
                by,
            } => CuratorOp::Decide {
                id,
                approve,
                confirm,
                by: fill(by),
            },
            CuratorOp::EditAccept {
                id,
                text,
                other,
                rule,
                replaces,
                confirm,
                by,
            } => CuratorOp::EditAccept {
                id,
                text,
                other,
                rule,
                replaces,
                confirm,
                by: fill(by),
            },
            CuratorOp::RulePlace { id, file } => CuratorOp::RulePlace { id, file },
            CuratorOp::WithLinks { keys, inner } => CuratorOp::WithLinks {
                keys,
                inner: Box::new(inner.with_by(who)),
            },
            CuratorOp::LinksAccept { id, keys, by } => CuratorOp::LinksAccept {
                id,
                keys,
                by: fill(by),
            },
            CuratorOp::LinksAsk { id } => CuratorOp::LinksAsk { id },
            CuratorOp::LinksCard { id, service, card } => {
                CuratorOp::LinksCard { id, service, card }
            }
            CuratorOp::Reopen { id, by } => CuratorOp::Reopen { id, by: fill(by) },
            CuratorOp::Undo { id, by } => CuratorOp::Undo { id, by: fill(by) },
            CuratorOp::Shorten {
                approve,
                shown,
                confirm,
                by,
            } => CuratorOp::Shorten {
                approve,
                shown,
                confirm,
                by: fill(by),
            },
            CuratorOp::Fact {
                pairs,
                tried,
                by,
                node,
                company,
                team,
            } => CuratorOp::Fact {
                pairs,
                tried,
                by: fill(by),
                node,
                company,
                team,
            },
            CuratorOp::FactsAccept {
                id,
                shown,
                picks,
                by,
            } => CuratorOp::FactsAccept {
                id,
                shown,
                picks,
                by: fill(by),
            },
            CuratorOp::FactsFill { lines, by } => CuratorOp::FactsFill {
                lines,
                by: fill(by),
            },
            CuratorOp::FactEdit {
                old,
                name,
                value,
                tried,
                by,
                owner,
            } => CuratorOp::FactEdit {
                old,
                name,
                value,
                tried,
                by: fill(by),
                owner,
            },
            CuratorOp::Allow { what, by } => CuratorOp::Allow { what, by: fill(by) },
            CuratorOp::Rule {
                text,
                file,
                replaces,
                by,
                node,
                whom,
            } => CuratorOp::Rule {
                text,
                file,
                replaces,
                by: fill(by),
                node,
                whom,
            },
            CuratorOp::Confirm {
                id,
                approve,
                replaces,
                confirm,
                by,
            } => CuratorOp::Confirm {
                id,
                approve,
                replaces,
                confirm,
                by: fill(by),
            },
            CuratorOp::Revoke { line, what, by } => CuratorOp::Revoke {
                line,
                what,
                by: fill(by),
            },
        }
    }
}

pub const USAGE: &str = "curator | curator run | curator allow <무엇> | curator rule <규칙> [--file <파일>] [--replaces <옛 줄>] \
     | curator approve|reject <번호> \
     | curator undo <번호> | curator confirm|refuse <번호> | curator revoke <줄> <글>";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub id: u32,
    pub kind: String,
    pub state: String,
    pub what: String,
    pub why: String,
    #[serde(default)]
    pub ask: Option<String>,
    pub change: Change,
    #[serde(default)]
    pub commit: Option<String>,
    #[serde(default)]
    pub paths: Vec<String>,
    #[serde(default)]
    pub undo_commit: Option<String>,
    #[serde(default)]
    pub new_node: Option<i64>,
    pub by: String,
    pub at: String,
    #[serde(default)]
    pub decided_by: Option<String>,
    #[serde(default)]
    pub decided_at: Option<String>,
    #[serde(default)]
    pub no_ask: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub asked: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agreed: Option<Agreed>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reworded: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conflict: Option<Conflict>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replaces: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replaced: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub near: Option<Near>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<LinkRow>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub linked: Vec<LineEdit>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sides: Option<Sides>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub word: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Whom {
    pub role: bool,
    pub why: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sides {
    pub all: String,
    pub role: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub whom: Option<Whom>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Weight {
    pub tokens: u32,
    pub rules: u32,
    pub rules_tokens: u32,
    #[serde(default)]
    pub basic: u32,
    #[serde(default)]
    pub basic_tokens: u32,
    pub facts: u32,
    pub facts_tokens: u32,
    pub tried: u32,
    pub tried_tokens: u32,
    pub done: u32,
    pub done_tokens: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub services: Vec<WeightService>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WeightService {
    pub name: String,
    pub lines: u32,
    pub tokens: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Agreed {
    pub said: String,
    pub yes: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Near {
    pub line: String,
    pub claimed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Conflict {
    pub path: String,
    pub line: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ours: Option<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shorter {
    pub shown: String,
    pub tokens: u32,
    pub files: Vec<ShorterFile>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShorterFile {
    pub path: String,
    pub old: String,
    pub new: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Change {
    Pair {
        old: String,
        new: String,
        old_path: String,
        new_path: String,
        #[serde(default)]
        ordered: bool,
    },
    Archive {
        from: String,
        to: String,
    },
    Shorten {
        files: Vec<String>,
    },
    Edit {
        path: String,
        before: String,
        after: String,
    },
    Merge {
        into: String,
        content: String,
        from: Vec<String>,
    },
    Session {
        node_id: i64,
        how: String,
    },
    NoAsk {
        what: String,
    },
    Facts {
        lines: Vec<FactLine>,
    },
    Add {
        path: String,
        line: String,
    },
    Move {
        line: String,
        from: Vec<String>,
        to: String,
    },
    Links {
        path: String,
        old: String,
        new: String,
        rows: Vec<LineEdit>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        asking: bool,
        #[serde(default, skip_serializing_if = "String::is_empty")]
        read: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        pressed: bool,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        product: Vec<ProductHit>,
    },
    Combine {
        path: String,
        lines: Vec<String>,
        line: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FactLine {
    pub name: String,
    pub value: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub also: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub from: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub was: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub delete: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub tried: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub pasted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub old_company: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub wide: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bare: Option<String>,
}

impl FactLine {
    pub fn lands_on(&self) -> Option<&str> {
        self.owner.as_deref().filter(|_| !self.wide)
    }

    pub fn settle(&mut self, company: Option<bool>) {
        if company.unwrap_or(self.wide) {
            self.owner = None;
        }
        self.wide = false;
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FactPick {
    pub index: u32,
    #[serde(default)]
    pub old: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keep: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub company: Option<bool>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub replace: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub apart: Option<Apart>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Apart {
    pub name: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FactFill {
    pub name: String,
    pub value: String,
    #[serde(default)]
    pub old: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaceRow {
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FactRow {
    pub name: String,
    pub value: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<LinkRow>,
    #[serde(default)]
    pub used: u32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub last: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkRow {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub key: String,
    pub place: String,
    pub old: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub new: Option<String>,
    /// `certain`, `model`, `unsure`, `read`, `apart`, `upper`, `locked`.
    pub kind: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleRow {
    pub place: String,
    pub line: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<LinkRow>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LineEdit {
    pub path: String,
    pub line: u32,
    pub was: String,
    #[serde(default)]
    pub now: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub kind: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProductHit {
    pub service: String,
    pub count: u32,
    pub request: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<ProductLine>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub files: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProductLine {
    pub file: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoAskLine {
    pub line: u32,
    pub what: String,
    pub by: String,
    pub date: String,
    #[serde(default)]
    pub always_ask: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Estimate {
    pub files: u32,
    pub bytes: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub usd: f64,
    pub cap_usd: f64,
    pub model: String,
    pub formula: String,
    pub left_after: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LastRun {
    pub at: String,
    pub cause: String,
    #[serde(default)]
    pub estimate_usd: Option<f64>,
    #[serde(default)]
    pub cost_usd: Option<f64>,
    pub outcome: String,
    pub summary: String,
    pub done: u32,
    pub proposed: u32,
    #[serde(default)]
    pub refused: Vec<String>,
    #[serde(default)]
    pub stopped: bool,
    pub left: u32,
    #[serde(default)]
    pub ledger_id: Option<i64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LineMax {
    pub value: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct View {
    #[serde(default)]
    pub line_max: LineMax,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub health: Option<Health>,
    #[serde(default)]
    pub node_id: Option<i64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub staff: bool,
    pub running: bool,
    #[serde(default)]
    pub ready: Option<i64>,
    #[serde(default)]
    pub estimate: Option<Estimate>,
    #[serde(default)]
    pub last: Option<LastRun>,
    pub items: Vec<Item>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub reopen: Vec<u32>,
    pub no_ask: Vec<NoAskLine>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub no_ask_note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub facts: Option<Vec<FactRow>>,
    #[serde(default)]
    pub places: Vec<PlaceRow>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weight: Option<Weight>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tried: Option<Vec<FactRow>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shorter: Option<Shorter>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rules: Vec<RuleRow>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub names: std::collections::BTreeMap<String, String>,
    pub usage_source: String,
    #[serde(default)]
    pub notices: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Health {
    pub doubts: u32,
    pub missed: u32,
    pub repeats: u32,
}

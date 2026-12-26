use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
pub struct Spec {
    #[serde(default = "ko")]
    pub lang: String,
    pub skeleton: String,
    pub undecided: Vec<String>,
    pub estimate_mark: String,
    pub questions: Vec<Question>,
    #[serde(default)]
    pub chain: String,
    #[serde(default)]
    pub first: Vec<String>,
    #[serde(default)]
    pub steps: Vec<ChainStep>,
    #[serde(default)]
    pub howto: Vec<Howto>,
    #[serde(default)]
    pub terms: Vec<Term>,
    #[serde(default)]
    pub first_cards: Vec<FirstCard>,
}

fn ko() -> String {
    "ko".into()
}

impl Spec {
    pub fn lang(&self) -> dendra_core::lang::Lang {
        dendra_core::lang::Lang::parse(&self.lang).unwrap_or(dendra_core::lang::Lang::Ko)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Sensitive {
    Approver,
    Permission,
    Money,
    Outbound,
    Delete,
}

impl Sensitive {
    pub fn id(self) -> &'static str {
        match self {
            Sensitive::Approver => "approver",
            Sensitive::Permission => "permission",
            Sensitive::Money => "money",
            Sensitive::Outbound => "outbound",
            Sensitive::Delete => "delete",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Sensitive::Approver => dendra_core::t!("승인자"),
            Sensitive::Permission => dendra_core::t!("권한"),
            Sensitive::Money => dendra_core::t!("돈"),
            Sensitive::Outbound => dendra_core::t!("밖으로 보내는 일"),
            Sensitive::Delete => dendra_core::t!("지우는 일"),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct ChainStep {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub why: String,
    pub ask: Vec<String>,
    #[serde(default)]
    pub on: Option<Trigger>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Trigger {
    Count((String, u64)),
    Any(Vec<Trigger>),
    All(Vec<Trigger>),
}

pub const FACTS: [&str; 6] = [
    "cards",
    "cards_done",
    "cards_review",
    "agent_turns",
    "visit_days",
    "services",
];

#[derive(Debug, Clone, Deserialize)]
pub struct Howto {
    pub id: String,
    pub title: String,
    pub body: String,
    #[serde(default)]
    pub on: Option<Trigger>,
    #[serde(default)]
    pub done_on: Option<Trigger>,
    #[serde(default)]
    pub action: Option<String>,
    #[serde(default)]
    pub terms: Vec<String>,
}

pub const ACTIONS: [&str; 4] = ["new_card", "work_on_card", "move_card", "open_questions"];

#[derive(Debug, Clone, Deserialize)]
pub struct Term {
    pub id: String,
    pub word: String,
    pub say: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FirstCard {
    pub kind: String,
    pub title: String,
    #[serde(default)]
    pub done: Vec<String>,
    #[serde(default)]
    pub ask: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Form {
    Text,
    Choice,
    Multi,
    Person,
    Group,
    Derived,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Question {
    pub id: String,
    #[serde(default)]
    pub field: String,
    #[serde(default)]
    pub ask: String,
    pub form: Form,
    #[serde(default)]
    pub options: Vec<Opt>,
    #[serde(default)]
    pub undecided: Undecided,
    #[serde(default)]
    pub when: Option<Cond>,
    #[serde(default)]
    pub derive: Vec<Derive>,
    #[serde(default)]
    pub skip: Option<Skip>,
    #[serde(default)]
    pub quick: Vec<Quick>,
    #[serde(default)]
    pub first: Option<String>,
    #[serde(default)]
    pub check: Option<String>,
    #[serde(default)]
    pub targets: Vec<Target>,
    #[serde(default)]
    pub item: String,
    #[serde(default)]
    pub repeat: Option<Repeat>,
    #[serde(default)]
    pub fields: Vec<Question>,
    #[serde(default)]
    pub copy: Option<String>,
    #[serde(default)]
    pub dir: Option<String>,
    #[serde(default)]
    pub note: String,
    #[serde(default)]
    pub title: String,
    #[serde(default, deserialize_with = "one_or_many")]
    pub later: Vec<Derive>,
    #[serde(default)]
    pub sensitive: Option<Sensitive>,
    #[serde(default)]
    pub no_estimate: bool,
}

impl Question {
    pub fn short(&self) -> String {
        if !self.title.is_empty() {
            return self.title.clone();
        }
        self.field
            .rsplit('>')
            .next()
            .unwrap_or(&self.field)
            .trim()
            .to_string()
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct Opt {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub value: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub custom: bool,
    #[serde(default)]
    pub exclusive: bool,
    #[serde(default)]
    pub when: Option<Cond>,
    #[serde(default)]
    pub group: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Undecided {
    #[serde(default)]
    pub allowed: bool,
    #[serde(default)]
    pub reason: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Derive {
    #[serde(default)]
    pub when: Option<Cond>,
    #[serde(default)]
    pub value: Option<String>,
    #[serde(default)]
    pub choose: Vec<String>,
    #[serde(default)]
    pub lines: Vec<LineT>,
    #[serde(default)]
    pub bullet: String,
    #[serde(default)]
    pub estimate: bool,
    #[serde(default)]
    pub undecided: bool,
    #[serde(default)]
    pub answered: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct LineT {
    #[serde(default)]
    pub when: Option<Cond>,
    pub text: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Skip {
    pub label: String,
    pub value: String,
    #[serde(default)]
    pub estimate: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Quick {
    pub label: String,
    #[serde(default)]
    pub when: Option<Cond>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Repeat {
    #[serde(default)]
    pub solo_when: Option<Cond>,
    #[serde(default)]
    pub more: Option<String>,
    #[serde(default)]
    pub each: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Target {
    pub file: String,
    #[serde(default)]
    pub item: Option<String>,
    #[serde(default)]
    pub cell: Option<(String, usize)>,
    #[serde(default)]
    pub section: Option<String>,
    #[serde(default)]
    pub rows: Option<String>,
    #[serde(default)]
    pub row: Option<String>,
    #[serde(default)]
    pub title: bool,
    #[serde(default)]
    pub value: Option<String>,
    #[serde(default)]
    pub when: Option<Cond>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Cond {
    Is(Vec<String>),
    Tag(Vec<String>),
    #[serde(rename = "some")]
    Has(Vec<String>),
    Not(Box<Cond>),
    All(Vec<Cond>),
    Any(Vec<Cond>),
}

fn one_or_many<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<Derive>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum OneOrMany {
        One(Box<Derive>),
        Many(Vec<Derive>),
    }
    Ok(match OneOrMany::deserialize(d)? {
        OneOrMany::One(x) => vec![*x],
        OneOrMany::Many(v) => v,
    })
}

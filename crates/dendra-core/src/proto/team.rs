use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum TeamOp {
    Show,
    Desk,
    NoSuggest,
    KeepLine {
        line: String,
    },
    Taker {
        title: String,
    },
    Persona {
        role: String,
        values: Vec<String>,
    },
    Remove {
        role: String,
    },
    Undo,
    Redo,
    Apply {
        edits: Vec<Edit>,
        #[serde(default)]
        dry: bool,
    },
    Auto {
        #[serde(default)]
        look: Option<bool>,
        #[serde(default)]
        again: Option<bool>,
        #[serde(default)]
        split: Option<bool>,
    },
    Goal {
        company: Vec<String>,
        #[serde(default)]
        services: Vec<(String, String)>,
        #[serde(default)]
        confirm: Option<String>,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Edit {
    pub role: String,
    #[serde(default)]
    pub up: Option<String>,
    #[serde(default)]
    pub duty: Option<String>,
    #[serde(default)]
    pub remove: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ask {
    pub role: String,
    pub title: String,
    /// `new`, `remove`, `change`.
    pub kind: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub up: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Group {
    pub from: String,
    pub lines: Vec<String>,
    #[serde(default)]
    pub company: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Member {
    pub role: String,
    pub name: String,
    pub duty: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
    #[serde(default)]
    pub persona: Vec<String>,
    pub depth: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    pub own: Vec<String>,
    pub inherited: Vec<Group>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct View {
    pub goal: Vec<String>,
    pub service_goals: Vec<(String, String)>,
    pub services: Vec<String>,
    pub company: Vec<String>,
    pub members: Vec<Member>,
    #[serde(default)]
    pub service_lines: Vec<(String, Vec<String>)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub taker: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub service: Option<String>,
    #[serde(default)]
    pub changes: Vec<String>,
    #[serde(default)]
    pub change_no: u64,
    #[serde(default)]
    pub undo_note: String,
    #[serde(default)]
    pub redo: Vec<String>,
    #[serde(default)]
    pub look_on: bool,
    #[serde(default)]
    pub again_on: bool,
    #[serde(default)]
    pub again_notes: Vec<String>,
    #[serde(default)]
    pub split_on: bool,
    #[serde(default)]
    pub linked: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub desk: Option<Box<Desk>>,
    #[serde(default)]
    pub changed: Vec<String>,
    #[serde(default)]
    pub asking: Vec<Ask>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub preview: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Desk {
    pub starts: Vec<Start>,
    pub jobs: Vec<Job>,
    pub stopped: Vec<Stopped>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggest: Option<u32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub turned: Vec<Turned>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Turned {
    pub line: String,
    pub name: String,
    pub now: String,
    pub value: String,
    pub when: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stopped {
    pub number: u32,
    pub title: String,
    pub why: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Start {
    pub job: u32,
    pub scope: String,
    pub who: String,
    pub lines: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Job {
    pub no: u32,
    pub date: String,
    pub cause: String,
    pub seen_by: Vec<String>,
    pub changed: String,
    pub closed: bool,
    pub roles: Vec<String>,
    pub curator: Vec<u32>,
}

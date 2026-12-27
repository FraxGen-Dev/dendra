use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum SplitOp {
    Show {
        number: u32,
    },
    Edit {
        number: u32,
        index: usize,
        #[serde(default)]
        role: Option<String>,
        #[serde(default)]
        remove: bool,
    },
    Revise {
        number: u32,
        to: usize,
        text: String,
    },
    Marks,
    Stop {
        number: u32,
    },
    Run {
        number: u32,
        plan: bool,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stage {
    pub role: String,
    pub name: String,
    #[serde(default)]
    pub check: bool,
    pub what: String,
    /// `wait`, `run`, `done`, `paused`.
    pub state: String,
    #[serde(default)]
    pub node: Option<i64>,
    #[serde(default)]
    pub returns: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct View {
    pub on: bool,
    pub can_ask: bool,
    #[serde(default)]
    pub quick: bool,
    pub number: u32,
    /// `none`, `ready`, `running`, `paused`, `done`.
    pub status: String,
    #[serde(default)]
    pub why: String,
    #[serde(default)]
    pub stages: Vec<Stage>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stale: Vec<i64>,
    #[serde(default)]
    pub roles: Vec<(String, String)>,
    #[serde(default)]
    pub cost_usd: f64,
    #[serde(default)]
    pub solo: Option<String>,
    #[serde(default)]
    pub plan_node: Option<i64>,
    #[serde(default)]
    pub goes: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Marks {
    #[serde(default)]
    pub quiet: Vec<i64>,
    #[serde(default)]
    pub looks: Vec<i64>,
    #[serde(default)]
    pub running: Vec<i64>,
    #[serde(default)]
    pub labels: Vec<(i64, String)>,
}

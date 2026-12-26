use serde::{Deserialize, Serialize};

use crate::agent::{Absent, Company, Side};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum AgentsOp {
    Show {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        node: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        card: Option<u32>,
    },
    Pick {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        node: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        card: Option<u32>,
        #[serde(default)]
        side: Option<Side>,
    },
    Fresh {
        card: u32,
        side: Side,
    },
    Company {
        #[serde(default)]
        default: Option<Side>,
        other_reviews: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct State {
    pub side: Side,
    #[serde(default)]
    pub absent: Option<Absent>,
    #[serde(default)]
    pub text: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Now {
    #[serde(default)]
    pub node: Option<i64>,
    #[serde(default)]
    pub side: Option<Side>,
    #[serde(default)]
    pub why: Option<String>,
    #[serde(default)]
    pub told: bool,
    #[serde(default)]
    pub refused: Option<String>,
    #[serde(default)]
    pub started: bool,
    #[serde(default)]
    pub picked: Option<Side>,
    #[serde(default)]
    pub can_move: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentsView {
    pub both: bool,
    pub agents: Vec<State>,
    pub company: Company,
    pub can_set: bool,
    #[serde(default)]
    pub staff: bool,
    #[serde(default)]
    pub now: Option<Now>,
}

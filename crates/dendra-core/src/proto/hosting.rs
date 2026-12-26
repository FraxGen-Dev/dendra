use serde::{Deserialize, Serialize};

use crate::hosting::{Host, RequestState};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum HostingOp {
    Status {
        #[serde(default)]
        check: bool,
    },
    Create {
        host: Host,
        path: String,
    },
    Link {
        host: Host,
        path: String,
    },
    Clone {
        host: Host,
        path: String,
        #[serde(default)]
        dest: Option<String>,
        #[serde(default)]
        extra: Option<String>,
    },
    Sync {
        #[serde(default)]
        repo: Option<String>,
        #[serde(default)]
        keep_theirs: bool,
    },
    Share {
        #[serde(default)]
        repo: Option<String>,
        #[serde(default)]
        title: Option<String>,
    },
    Protect {
        #[serde(default)]
        repo: Option<String>,
        owners: Vec<String>,
        #[serde(default)]
        reviews: u8,
        #[serde(default)]
        yes: bool,
    },
    Me {
        #[serde(default)]
        role: Option<crate::hosting::me::PersonRole>,
    },
}

impl HostingOp {
    pub fn writes(&self) -> bool {
        !matches!(
            self,
            HostingOp::Status { .. }
                | HostingOp::Protect { yes: false, .. }
                | HostingOp::Me { role: None }
        )
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoView {
    pub name: String,
    pub main: bool,
    pub folder: String,
    #[serde(default)]
    pub host: Option<Host>,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub remote: Option<String>,
    #[serde(default)]
    pub branch: Option<String>,
    #[serde(default)]
    pub ahead: usize,
    #[serde(default)]
    pub behind: usize,
    #[serde(default)]
    pub guarded: Vec<String>,
    #[serde(default)]
    pub dirty: bool,
    #[serde(default)]
    pub in_progress: bool,
    #[serde(default)]
    pub owners: Vec<String>,
    #[serde(default)]
    pub cli: Option<bool>,
    #[serde(default)]
    pub login: Option<bool>,
    #[serde(default)]
    pub guard: Option<bool>,
    #[serde(default)]
    pub share: Option<Share>,
    #[serde(default)]
    pub lines: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Share {
    pub branch: String,
    #[serde(default)]
    pub url: Option<String>,
    pub title: String,
    pub at: String,
    pub state: RequestState,
    #[serde(default)]
    pub commits: Vec<String>,
    #[serde(default)]
    pub guarded: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Conflict {
    pub repo: String,
    pub files: Vec<String>,
    #[serde(default)]
    pub message: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct View {
    pub repos: Vec<RepoView>,
    #[serde(default)]
    pub done: Vec<String>,
    #[serde(default)]
    pub notices: Vec<String>,
    #[serde(default)]
    pub conflict: Option<Conflict>,
    #[serde(default)]
    pub preview: Option<String>,
    #[serde(default)]
    pub guide: String,
    #[serde(default)]
    pub me: crate::hosting::me::Me,
    #[serde(default)]
    pub me_help: String,
}

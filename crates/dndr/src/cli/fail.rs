#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fail {
    Usage {
        message: String,
        group: Option<&'static str>,
    },
    NoDaemon(String),
    Other(String),
    Turn(String),
}

impl Fail {
    pub fn usage(message: impl Into<String>) -> Fail {
        Fail::Usage {
            message: message.into(),
            group: None,
        }
    }

    pub fn in_group(self, name: &'static str) -> Fail {
        match self {
            Fail::Usage {
                message,
                group: None,
            } => Fail::Usage {
                message,
                group: Some(name),
            },
            other => other,
        }
    }

    pub fn code(&self) -> u8 {
        match self {
            Fail::Other(_) => 1,
            Fail::Usage { .. } => 2,
            Fail::NoDaemon(_) => 3,
            Fail::Turn(_) => 4,
        }
    }

    pub fn message(&self) -> &str {
        match self {
            Fail::Usage { message, .. } => message,
            Fail::NoDaemon(m) | Fail::Other(m) | Fail::Turn(m) => m,
        }
    }
}

impl From<String> for Fail {
    fn from(s: String) -> Self {
        Fail::Other(s)
    }
}

pub fn unexpected(r: dendra_core::proto::Response) -> Fail {
    Fail::Other(dendra_core::t!(
        "예상하지 못한 응답: {r}",
        r = format!("{r:?}")
    ))
}

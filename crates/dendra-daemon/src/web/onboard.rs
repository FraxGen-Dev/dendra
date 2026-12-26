use dendra_core::proto::{Request, Response};
use dendra_core::t;
use serde::Deserialize;

pub trait Onboarding: Send + Sync + 'static {
    fn view(&self, call: &(dyn Fn(&Request) -> Response + Sync)) -> serde_json::Value;
    fn act(
        &self,
        op: OnboardOp,
        call: &(dyn Fn(&Request) -> Response + Sync),
    ) -> Result<serde_json::Value, String>;

    fn ask(
        &self,
        op: &dendra_core::proto::ask::AskOp,
        call: &(dyn Fn(&Request) -> Response + Sync),
    ) -> Result<dendra_core::proto::ask::AskView, String> {
        let _ = (op, call);
        Err(t!("이 Dendra에는 질문함이 없습니다.").into())
    }

    fn sensitive(&self, id: &str) -> bool {
        let _ = id;
        true
    }

    fn chain(&self, call: &(dyn Fn(&Request) -> Response + Sync)) -> serde_json::Value {
        let _ = call;
        serde_json::json!({ "type": "chain" })
    }

    fn chain_act(
        &self,
        op: ChainOp,
        call: &(dyn Fn(&Request) -> Response + Sync),
    ) -> Result<serde_json::Value, String> {
        let _ = (op, call);
        Err(t!("이 Dendra에는 이어지는 질문이 없습니다.").into())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum ChainOp {
    Later { id: String },
    Seen { id: String },
    Term { id: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum OnboardOp {
    Start {
        rev: u64,
    },
    Answer {
        rev: u64,
        #[serde(default)]
        entry: Option<usize>,
        #[serde(default)]
        text: Option<String>,
        #[serde(default)]
        picked: Vec<String>,
    },
    Back {
        rev: u64,
    },
    Location {
        rev: u64,
        path: String,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        email: Option<String>,
    },
    Create {
        rev: u64,
    },
    Connect {
        rev: u64,
        path: String,
        #[serde(default)]
        anyway: bool,
    },
    Reset {
        rev: u64,
    },
    First {
        rev: u64,
        company: String,
        people_mode: String,
        person: String,
        #[serde(default)]
        work: String,
        #[serde(default)]
        line: String,
        #[serde(default)]
        kinds: Vec<String>,
        path: String,
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        email: Option<String>,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 모르는_칸과_모르는_동작은_받지_않는다() {
        let ok: OnboardOp = serde_json::from_str(
            r#"{"op":"answer","rev":3,"entry":1,"text":"가나 상회","picked":[]}"#,
        )
        .unwrap();
        assert_eq!(
            ok,
            OnboardOp::Answer {
                rev: 3,
                entry: Some(1),
                text: Some("가나 상회".into()),
                picked: vec![]
            }
        );
        for bad in [
            r#"{"op":"answer","rev":3,"entry":1,"model":"opus"}"#,
            r#"{"op":"create","rev":1,"repo":"C:\\x"}"#,
            r#"{"op":"shutdown","rev":1}"#,
            r#"{"rev":1}"#,
            r#"{"op":"start"}"#,
        ] {
            assert!(serde_json::from_str::<OnboardOp>(bad).is_err(), "{bad}");
        }
    }
}

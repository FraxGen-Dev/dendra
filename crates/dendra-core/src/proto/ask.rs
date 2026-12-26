use crate::t;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum AskOp {
    List,
    Answer {
        id: String,
        value: String,
        #[serde(default)]
        by: Option<String>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        agent: bool,
    },
    Propose {
        id: String,
        value: String,
        #[serde(default)]
        by: Option<String>,
    },
    Confirm {
        no: u32,
        #[serde(default)]
        by: Option<String>,
    },
    Reject {
        no: u32,
        #[serde(default)]
        by: Option<String>,
    },
}

pub fn usage_text() -> &'static str {
    t!(
        "ask [list] | ask answer <질문 id> <답> [--by <이름>] | ask propose <질문 id> <답> [--by <이름>] | ask confirm|reject <번호> [--by <이름>]"
    )
}

impl AskOp {
    pub fn from_args(args: &[String]) -> Result<AskOp, String> {
        let usage = || t!("사용법: dndr {usage}", usage = usage_text());
        let Some((op, rest)) = args.split_first() else {
            return Ok(AskOp::List);
        };
        let mut words: Vec<&str> = Vec::new();
        let mut by = None;
        let mut it = rest.iter();
        while let Some(x) = it.next() {
            match x.as_str() {
                "--by" => {
                    by = Some(
                        it.next()
                            .cloned()
                            .ok_or_else(|| t!("--by 뒤에 이름이 필요합니다").to_string())?,
                    )
                }
                "--" => words.extend(it.by_ref().map(String::as_str)),
                o if o.starts_with("--") => return Err(t!("ask의 알 수 없는 인자: {o}", o = o)),
                o => words.push(o),
            }
        }
        match op.as_str() {
            "list" if words.is_empty() && by.is_none() => Ok(AskOp::List),
            "answer" | "propose" if words.len() >= 2 => {
                let id = words[0].to_string();
                let value = words[1..].join(" ");
                Ok(if op == "answer" {
                    AskOp::Answer {
                        id,
                        value,
                        by,
                        agent: false,
                    }
                } else {
                    AskOp::Propose { id, value, by }
                })
            }
            "confirm" | "reject" if words.len() == 1 => {
                let no = words[0]
                    .parse::<u32>()
                    .map_err(|_| t!("번호가 아닙니다: {v}", v = words[0]))?;
                Ok(if op == "confirm" {
                    AskOp::Confirm { no, by }
                } else {
                    AskOp::Reject { no, by }
                })
            }
            _ => Err(usage()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskItem {
    pub id: String,
    pub title: String,
    pub ask: String,
    #[serde(default)]
    pub value: Option<String>,
    #[serde(default)]
    pub estimated: bool,
    #[serde(default)]
    pub sensitive: Option<String>,
    pub form: String,
    #[serde(default)]
    pub options: Vec<(String, String)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub custom: Option<String>,
    #[serde(default)]
    pub undecided_ok: bool,
    #[serde(default)]
    pub by: Option<String>,
    #[serde(default)]
    pub at: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskPending {
    pub no: u32,
    pub id: String,
    pub title: String,
    pub ask: String,
    pub value: String,
    #[serde(default)]
    pub current: Option<String>,
    #[serde(default)]
    pub sensitive: Option<String>,
    pub by: String,
    pub at: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AskView {
    pub open: Vec<AskItem>,
    pub answered: Vec<AskItem>,
    pub pending: Vec<AskPending>,
    #[serde(default)]
    pub done: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    #[serde(default)]
    pub notices: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn 인자를_요청으로_읽는다() {
        assert_eq!(AskOp::from_args(&[]).unwrap(), AskOp::List);
        assert_eq!(AskOp::from_args(&s(&["list"])).unwrap(), AskOp::List);
        assert_eq!(
            AskOp::from_args(&s(&["answer", "tone", "존댓말(-습니다)"])).unwrap(),
            AskOp::Answer {
                id: "tone".into(),
                value: "존댓말(-습니다)".into(),
                by: None,
                agent: false
            }
        );
        assert_eq!(
            AskOp::from_args(&s(&[
                "propose",
                "--by",
                "박 대표",
                "approver",
                "김",
                "팀장"
            ]))
            .unwrap(),
            AskOp::Propose {
                id: "approver".into(),
                value: "김 팀장".into(),
                by: Some("박 대표".into())
            }
        );
        assert_eq!(
            AskOp::from_args(&s(&["confirm", "2"])).unwrap(),
            AskOp::Confirm { no: 2, by: None }
        );
        for bad in [
            s(&["answer", "tone"]),
            s(&["confirm", "둘"]),
            s(&["reject"]),
            s(&["delete", "1"]),
            s(&["answer", "tone", "x", "--model", "opus"]),
        ] {
            assert!(AskOp::from_args(&bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn 모르는_칸과_동작은_받지_않는다() {
        let ok: AskOp =
            serde_json::from_str(r#"{"op":"answer","id":"tone","value":"da"}"#).unwrap();
        assert!(matches!(ok, AskOp::Answer { .. }));
        for bad in [
            r#"{"op":"answer","id":"tone"}"#,
            r#"{"op":"erase","id":"tone"}"#,
            r#"{"op":"confirm"}"#,
        ] {
            assert!(serde_json::from_str::<AskOp>(bad).is_err(), "{bad}");
        }
    }
}

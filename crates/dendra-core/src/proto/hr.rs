use crate::t;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum HrOp {
    Status,
    Plan {
        #[serde(default)]
        note: Option<String>,
        #[serde(default)]
        model: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        scope: Option<String>,
    },
    Decide {
        approve: bool,
        items: Vec<u32>,
        #[serde(default)]
        by: Option<String>,
    },
}

pub fn usage_text() -> &'static str {
    t!("hr | hr plan [--model <모델>] [<메모>] | hr approve|reject <번호>... [--by <이름>]")
}

impl HrOp {
    pub fn from_args(args: &[String]) -> Result<HrOp, String> {
        let usage = || t!("사용법: dndr {usage}", usage = usage_text());
        let Some((op, rest)) = args.split_first() else {
            return Ok(HrOp::Status);
        };
        let (mut items, mut note, mut by, mut model) = (Vec::new(), Vec::new(), None, None);
        let mut it = rest.iter();
        while let Some(x) = it.next() {
            let mut value = || {
                it.next()
                    .cloned()
                    .ok_or_else(|| t!("{x} 뒤에 값이 필요합니다", x = x))
            };
            match x.as_str() {
                "--model" => model = Some(value()?),
                "--by" => by = Some(value()?),
                "--" => note.extend(it.by_ref().map(String::as_str)),
                o if o.starts_with("--") => return Err(t!("hr의 알 수 없는 인자: {o}", o = o)),
                o => match o.parse::<u32>() {
                    Ok(n) if op != "plan" => items.push(n),
                    _ => note.push(o),
                },
            }
        }
        let note = (!note.is_empty()).then(|| note.join(" "));
        match op.as_str() {
            "plan" if items.is_empty() && by.is_none() => Ok(HrOp::Plan {
                note,
                model,
                scope: None,
            }),
            "approve" | "reject" if note.is_none() && model.is_none() && !items.is_empty() => {
                Ok(HrOp::Decide {
                    approve: op == "approve",
                    items,
                    by,
                })
            }
            _ => Err(usage()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(v: &[&str]) -> Result<HrOp, String> {
        HrOp::from_args(&v.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn 인자를_읽는다() {
        assert_eq!(a(&[]).unwrap(), HrOp::Status);
        assert_eq!(
            a(&["plan", "--model", "haiku", "마케팅도", "보라"]).unwrap(),
            HrOp::Plan {
                note: Some("마케팅도 보라".into()),
                model: Some("haiku".into()),
                scope: None
            }
        );
        assert_eq!(
            a(&["plan", "3명"]).unwrap(),
            HrOp::Plan {
                note: Some("3명".into()),
                model: None,
                scope: None
            }
        );
        assert_eq!(
            a(&["approve", "1", "3", "--by", "김 대표"]).unwrap(),
            HrOp::Decide {
                approve: true,
                items: vec![1, 3],
                by: Some("김 대표".into())
            }
        );
        assert_eq!(
            a(&["reject", "2"]).unwrap(),
            HrOp::Decide {
                approve: false,
                items: vec![2],
                by: None
            }
        );
        for bad in [
            &["status"][..],
            &["모름"][..],
            &["approve"][..],
            &["reject", "가"][..],
            &["plan", "--by", "x"][..],
            &["plan", "--model"][..],
            &["plan", "--빠름"][..],
        ] {
            assert!(a(bad).is_err(), "{bad:?}");
        }
        let j = serde_json::to_string(&HrOp::Plan {
            note: None,
            model: None,
            scope: None,
        })
        .unwrap();
        assert_eq!(j, r#"{"op":"plan","note":null,"model":null}"#);
    }
}

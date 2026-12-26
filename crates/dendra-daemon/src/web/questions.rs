use dendra_core::proto::ask::AskOp;
use dendra_core::t;
use serde::Deserialize;

use super::http::Resp;
use super::onboard::{ChainOp, Onboarding};
use super::{Server, parse};

#[derive(Debug, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum QuestionBody {
    Answer { id: String, value: String },
    Confirm { no: u32 },
    Reject { no: u32 },
}

pub(super) const QUESTIONS: &str = "/api/questions";
pub(super) const CHAIN: &str = "/api/chain";
pub(super) const COMPANY_NAME: &str = "/api/company/name";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CompanyNameBody {
    name: String,
}

fn company_name_ok(name: &str) -> Result<String, String> {
    let n = name.trim();
    if n.is_empty() {
        return Err(t!("회사 이름을 적으십시오.").into());
    }
    if n.chars().count() > 100 {
        return Err(t!("회사 이름은 100자까지입니다.").into());
    }
    if n.chars().any(char::is_control) {
        return Err(t!("회사 이름은 한 줄로 적으십시오.").into());
    }
    Ok(n.to_string())
}

pub(super) fn default_approver(repo: &std::path::Path) -> Option<String> {
    let path = repo.join("company").join("rules").join("approvals.md");
    if std::fs::metadata(&path).ok()?.len() > 256 * 1024 {
        return None;
    }
    let text = std::fs::read_to_string(&path).ok()?;
    text.lines().find_map(|l| {
        let l = l.trim_start().strip_prefix("- ")?;
        let (k, v) = l.split_once(':')?;
        if !(k.trim() == "기본 승인자" || k.trim().eq_ignore_ascii_case("Default approver")) {
            return None;
        }
        let v = v.trim();
        let blank = v.is_empty()
            || (v.starts_with('<') && v.ends_with('>'))
            || ["미정", "undecided", "tbd"]
                .iter()
                .any(|u| v.eq_ignore_ascii_case(u));
        (!blank).then(|| v.to_string())
    })
}

fn json(v: &serde_json::Value) -> Resp {
    Resp::json(serde_json::to_vec(v).unwrap_or_default())
}

fn error(message: String) -> Resp {
    json(&serde_json::json!({ "type": "error", "message": message }))
}

impl Server {
    fn onboarding(&self) -> Option<&std::sync::Arc<dyn Onboarding>> {
        self.onboard.as_ref()
    }

    pub(super) fn questions_read(&self, path: &str) -> Option<Resp> {
        if path != QUESTIONS && path != CHAIN {
            return None;
        }
        let Some(o) = self.onboarding() else {
            return Some(Resp::text(404, t!("없는 주소입니다.")));
        };
        let call = |r: &dendra_core::proto::Request| self.source.answer(r);
        Some(if path == CHAIN {
            json(&o.chain(&call))
        } else {
            match o.ask(&AskOp::List, &call) {
                Ok(v) => json(&serde_json::json!({ "type": "questions", "view": v })),
                Err(e) => error(e),
            }
        })
    }

    pub(super) fn questions_write(&self, path: &str, body: &[u8]) -> Option<Resp> {
        if path != QUESTIONS && path != CHAIN && path != COMPANY_NAME {
            return None;
        }
        let Some(o) = self.onboarding() else {
            return Some(Resp::text(404, t!("없는 주소입니다.")));
        };
        let call = |r: &dendra_core::proto::Request| self.source.answer(r);
        if path == COMPANY_NAME {
            return Some(self.company_name_set(o.as_ref(), body, &call));
        }
        if path == CHAIN {
            let op: ChainOp = match parse(body) {
                Ok(op) => op,
                Err(why) => return Some(Resp::text(400, &why)),
            };
            return Some(match o.chain_act(op, &call) {
                Ok(v) => json(&v),
                Err(e) => error(e),
            });
        }
        let b: QuestionBody = match parse(body) {
            Ok(b) => b,
            Err(why) => return Some(Resp::text(400, &why)),
        };
        let who = self.requester();
        let by = Some(who.clone().unwrap_or_else(|| "사람".into()));
        let op = match b {
            QuestionBody::Answer { id, value }
                if id == crate::in_turn::COMPANY_NAME && !self.company_direct(&who).0 =>
            {
                AskOp::Propose { id, value, by }
            }
            QuestionBody::Answer { id, value } => AskOp::Answer {
                id,
                value,
                by,
                agent: false,
            },
            QuestionBody::Confirm { no } => {
                if let Err(why) = self.company_confirm_ok(o.as_ref(), no, &who, &call) {
                    return Some(error(why));
                }
                AskOp::Confirm { no, by }
            }
            QuestionBody::Reject { no } => AskOp::Reject { no, by },
        };
        Some(match o.ask(&op, &call) {
            Ok(v) => json(&serde_json::json!({ "type": "questions", "view": v })),
            Err(e) => error(e),
        })
    }
}

impl Server {
    fn company_direct(&self, who: &Option<String>) -> (bool, Option<String>) {
        let approver = self.knowledge_path().and_then(|p| default_approver(&p));
        let direct = match (&approver, who) {
            (None, _) => true,
            (Some(a), Some(w)) => a == w,
            (Some(_), None) => false,
        };
        (direct, approver)
    }

    fn company_confirm_ok(
        &self,
        o: &dyn Onboarding,
        no: u32,
        who: &Option<String>,
        call: &(dyn Fn(&dendra_core::proto::Request) -> dendra_core::proto::Response + Sync),
    ) -> Result<(), String> {
        let (direct, approver) = self.company_direct(who);
        if direct {
            return Ok(());
        }
        let view = o.ask(&AskOp::List, call)?;
        if view
            .pending
            .iter()
            .any(|p| p.no == no && p.id == crate::in_turn::COMPANY_NAME)
        {
            return Err(t!(
                "회사 이름은 기본 승인자({who})만 확인합니다. 승인자에게 몽글의 보고에서 확인해 달라고 하십시오.",
                who = approver.unwrap_or_default()
            ));
        }
        Ok(())
    }

    fn company_name_set(
        &self,
        o: &dyn Onboarding,
        body: &[u8],
        call: &(dyn Fn(&dendra_core::proto::Request) -> dendra_core::proto::Response + Sync),
    ) -> Resp {
        let b: CompanyNameBody = match parse(body) {
            Ok(b) => b,
            Err(why) => return Resp::text(400, &why),
        };
        let name = match company_name_ok(&b.name) {
            Ok(n) => n,
            Err(why) => return Resp::text(400, &why),
        };
        let who = self.requester();
        let (direct, approver) = self.company_direct(&who);
        let by = Some(who.unwrap_or_else(|| "사람".into()));
        let id = crate::in_turn::COMPANY_NAME.to_string();
        let op = if direct {
            AskOp::Answer {
                id,
                value: name.clone(),
                by,
                agent: false,
            }
        } else {
            AskOp::Propose {
                id,
                value: name.clone(),
                by,
            }
        };
        match o.ask(&op, call) {
            Ok(_) if direct => json(&serde_json::json!({
                "type": "company",
                "saved": true,
                "message": t!("회사 이름을 \"{name}\"(으)로 고쳤습니다.", name = name),
            })),
            Ok(_) => json(&serde_json::json!({
                "type": "company",
                "saved": false,
                "message": t!(
                    "회사 이름 \"{name}\"을(를) 승인자({who})의 확인 기다림에 올렸습니다. 승인자가 몽글의 보고에서 확인하면 바뀝니다.",
                    name = name,
                    who = approver.unwrap_or_default()
                ),
            })),
            Err(e) => error(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 화면의_질문함_요청은_적는_사람과_모르는_칸을_받지_않는다() {
        let ok: QuestionBody = parse(br#"{"op":"answer","id":"tone","value":"da"}"#).unwrap();
        assert!(matches!(ok, QuestionBody::Answer { .. }));
        for bad in [
            &br#"{"op":"answer","id":"tone","value":"da","by":"someone"}"#[..],
            br#"{"op":"propose","id":"approver","value":"x"}"#,
            br#"{"op":"confirm","no":1,"by":"x"}"#,
            br#"{"op":"list"}"#,
            br#"{"op":"answer","id":"tone"}"#,
        ] {
            assert!(
                parse::<QuestionBody>(bad).is_err(),
                "{}",
                String::from_utf8_lossy(bad)
            );
        }
        for bad in [
            &br#"{"op":"later","id":"about","x":1}"#[..],
            br#"{"op":"forget"}"#,
        ] {
            assert!(parse::<ChainOp>(bad).is_err());
        }
    }
}

use dendra_core::personal::{self, Op};
use dendra_core::proto::{Request, Response};
use dendra_core::t;
use serde::Deserialize;

use super::http::Resp;
use super::{Server, parse};
use crate::hr::{CHANGED, Item, Pending, fingerprint};

pub const CONFIRM: &str = "수락";
pub const CONFIRM_EN: &str = "accept";

pub fn confirm_word() -> &'static str {
    match dendra_core::lang::ui() {
        dendra_core::lang::Lang::Ko => CONFIRM,
        dendra_core::lang::Lang::En => CONFIRM_EN,
    }
}

pub fn confirm_refused() -> String {
    t!(
        "수락하려면 칸에 \"{word}\"을 직접 쳐야 합니다(붙여 넣은 글은 받지 않습니다).",
        word = confirm_word()
    )
}
const MAX_PICK: usize = 50;
const MAX_KEYS: usize = 100;

pub fn key_ok(k: &str) -> bool {
    (1..=32).contains(&k.len()) && k.bytes().all(|b| b.is_ascii_alphanumeric())
}

pub fn keys_ok(keys: &[String]) -> Result<(), String> {
    if keys.is_empty() || keys.len() > MAX_KEYS {
        return Err(t!("항목을 1개에서 100개까지 고르십시오.").into());
    }
    if !keys.iter().all(|k| key_ok(k)) {
        return Err(t!("항목 이름(key)이 맞지 않습니다.").into());
    }
    Ok(())
}

fn kind_shown(kind: &str) -> String {
    let s = match kind {
        "신설" => t!("새 역할").to_string(),
        "재편" => t!("역할 고치기").to_string(),
        "폐지" => t!("역할 없애기").to_string(),
        other => dendra_core::lang::text_of(dendra_core::lang::ui(), other),
    };
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => s,
    }
}

fn item_json(p: &Pending, i: &Item, repo: Option<&std::path::Path>) -> serde_json::Value {
    let named = |mut s: String| {
        super::plain::names(repo, &mut s);
        s
    };
    let watched = |s: String| {
        s.split_inclusive('\n')
            .map(|l| {
                let field = l.trim_start().trim_start_matches(['-', '*', ' ']);
                if ["구독 범위", "Watches"]
                    .iter()
                    .any(|n| field.starts_with(n))
                {
                    named(l.to_string())
                } else {
                    l.to_string()
                }
            })
            .collect::<String>()
    };
    serde_json::json!({
        "no": i.no,
        "kind": kind_shown(&i.kind),
        "role": i.role,
        "title": named(i.title.clone()),
        "reason": named(i.reason.clone()),
        "class": i.class,
        "ask": named(i.ask.to_string()),
        "opinion": i.opinion,
        "path": i.path,
        "place": dendra_core::personal::names::place_name(dendra_core::lang::ui(), repo, &i.path),
        "before": i.before,
        "after": i.after,
        "shown_before": i.before.clone().map(watched),
        "shown_after": i.after.clone().map(watched),
        "fp": fingerprint(p, i),
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HrPick {
    no: u32,
    fp: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HrDecideBody {
    approve: bool,
    items: Vec<HrPick>,
    #[serde(default)]
    confirm: Option<String>,
    #[serde(default)]
    text: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PersonalPick {
    no: u32,
    key: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PersonalDecideBody {
    approve: bool,
    items: Vec<PersonalPick>,
    #[serde(default)]
    confirm: Option<String>,
}

fn confirmed(approve: bool, confirm: Option<&str>) -> Result<(), Resp> {
    if approve && confirm != Some(confirm_word()) {
        return Err(Resp::text(400, &confirm_refused()));
    }
    Ok(())
}

fn picks_ok(n: usize) -> Result<(), Resp> {
    if n == 0 || n > MAX_PICK {
        return Err(Resp::text(
            400,
            t!("정할 것을 1개에서 50개까지 고르십시오."),
        ));
    }
    Ok(())
}

fn changed() -> Resp {
    Resp::text(
        409,
        dendra_core::lang::text(dendra_core::lang::ui(), CHANGED),
    )
}

fn error(message: String) -> Resp {
    Resp::json(
        serde_json::to_vec(&serde_json::json!({ "type": "error", "message": message }))
            .unwrap_or_default(),
    )
}

impl Server {
    fn approver(&self) -> String {
        self.requester().unwrap_or_else(crate::session::os_user)
    }

    fn personal_list(&self) -> Result<personal::View, String> {
        match self.source.answer(&Request::Personal { op: Op::List }) {
            Response::Personal { view } => Ok(*view),
            Response::Error { message } => Err(message),
            other => Err(t!("알 수 없는 응답: {other}", other = format!("{other:?}"))),
        }
    }

    pub(super) fn approvals(&self) -> Resp {
        let repo = self.knowledge_path();
        let hr = match self.source.hr_pending() {
            Ok(Some(p)) => serde_json::json!({
                "node_id": p.node_id,
                "level": p.level,
                "items": p.items.iter().map(|i| item_json(&p, i, repo.as_deref())).collect::<Vec<_>>(),
                "refused": p.refused.iter().map(|r| {
                    let (mut what, mut why) = (r.what.to_string(), r.why.to_string());
                    super::plain::names(repo.as_deref(), &mut what);
                    super::plain::names(repo.as_deref(), &mut why);
                    serde_json::json!({ "what": what, "why": why })
                }).collect::<Vec<_>>(),
            }),
            Ok(None) => serde_json::Value::Null,
            Err(e) => serde_json::json!({ "error": e, "items": [] }),
        };
        let (personal, personal_error) = match self.personal_list() {
            Ok(v) => (
                v.rows
                    .into_iter()
                    .filter(|r| {
                        r.status == Some(personal::store::Status::Pending) && r.no.is_some()
                    })
                    .collect(),
                None,
            ),
            Err(e) => (Vec::new(), Some(e)),
        };
        let v = serde_json::json!({
            "type": "approvals",
            "by": self.approver(),
            "hr": hr,
            "personal": personal,
            "personal_error": personal_error,
        });
        Resp::json(serde_json::to_vec(&v).unwrap_or_default())
    }

    pub(super) fn hr_decide(&self, body: &[u8]) -> Resp {
        let b: HrDecideBody = match parse(body) {
            Ok(b) => b,
            Err(why) => return Resp::text(400, &why),
        };
        if let Err(r) = picks_ok(b.items.len()).and(confirmed(b.approve, b.confirm.as_deref())) {
            return r;
        }
        let mut picks: Vec<(u32, String)> = b.items.into_iter().map(|p| (p.no, p.fp)).collect();
        let by = self.approver();
        let done = match b.text {
            Some(text) => match picks.pop() {
                Some(pick) if picks.is_empty() && b.approve => {
                    self.source.hr_accept_edited(pick, &text, Some(&by))
                }
                _ => return Resp::text(400, t!("고쳐서 받기는 한 번에 하나만 합니다.")),
            },
            None => self.source.hr_decide(&picks, b.approve, Some(&by)),
        };
        match done {
            Response::Error { message } if message == CHANGED => changed(),
            resp => Resp::json(serde_json::to_vec(&resp).unwrap_or_default()),
        }
    }

    pub(super) fn personal_decide(&self, body: &[u8]) -> Resp {
        let b: PersonalDecideBody = match parse(body) {
            Ok(b) => b,
            Err(why) => return Resp::text(400, &why),
        };
        if let Err(r) = picks_ok(b.items.len()).and(confirmed(b.approve, b.confirm.as_deref())) {
            return r;
        }
        if !b.items.iter().all(|p| key_ok(&p.key)) {
            return Resp::text(400, t!("항목 이름(key)이 맞지 않습니다."));
        }
        let view = match self.personal_list() {
            Ok(v) => v,
            Err(e) => return error(e),
        };
        for pick in &b.items {
            let same = view.rows.iter().any(|r| {
                r.no == Some(pick.no)
                    && r.key == pick.key
                    && r.status == Some(personal::store::Status::Pending)
            });
            if !same {
                return changed();
            }
        }
        let nos: Vec<u32> = b.items.iter().map(|p| p.no).collect();
        let by = self.approver();
        let op = if b.approve {
            Op::Approve { nos, by }
        } else {
            Op::Reject { nos, by }
        };
        self.json(&Request::Personal { op })
    }
}

//!   (`cards::handle_as`).

use dendra_core::board::State;
use dendra_core::proto::Request;
use dendra_core::proto::agents::AgentsOp;
use dendra_core::proto::ask::AskOp;
use dendra_core::proto::curator::CuratorOp;
use dendra_core::proto::hosting::HostingOp;
use dendra_core::proto::hr::HrOp;

use dendra_core::{t, t_in};

use crate::session::Sessions;

pub const COMPANY_NAME: &str = "company_name";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rule {
    Read,
    Check,
    Move,
    Send,
    Note,
    Ask,
    Propose,
    Suggest,
    Company,
    Tools,
    Save,
    Table,
    Shot,
    Deny(&'static str),
}

pub fn rule(req: &Request) -> Rule {
    use Rule::*;
    match req {
        Request::Ping
        | Request::Limits
        | Request::NodeList
        | Request::SessionShow { .. }
        | Request::SessionRunning
        | Request::SessionWait { .. }
        | Request::Delegations { .. }
        | Request::LedgerList { .. }
        | Request::LedgerShow { .. }
        | Request::LedgerStats
        | Request::KnowledgeShow
        | Request::CardList { .. }
        | Request::CardShow { .. }
        | Request::CardFind { .. }
        | Request::FactFind { .. }
        | Request::Find { .. }
        | Request::ServiceList
        | Request::Report { .. }
        | Request::ScheduleList
        | Request::Roles { .. } => Read,
        Request::TurnTools { .. } => Tools,
        Request::ServiceEnd { yes: false, .. } => Read,
        Request::ServiceEnd { yes: true, .. } => Deny(t!("서비스나 기능을 종료하지")),
        Request::Hr { op } => match op {
            HrOp::Status => Read,
            HrOp::Plan { .. } => Deny(t!("두리 계획을 다시 세우지")),
            HrOp::Decide { .. } => Deny(t!("인력계획의 승인 대기를 정하지")),
        },
        Request::Personal { op } => match op {
            dendra_core::personal::Op::List => Read,
            dendra_core::personal::Op::Show { .. } => Deny(t!("개인 설정 항목의 내용을 보지")),
            dendra_core::personal::Op::Copy { .. }
            | dendra_core::personal::Op::Off { .. }
            | dendra_core::personal::Op::On { .. }
            | dendra_core::personal::Op::Approve { .. }
            | dendra_core::personal::Op::Reject { .. } => Deny(t!("개인 설정을 바꾸거나 승인하지")),
        },
        Request::Ask { op } => match op {
            AskOp::List => Read,
            AskOp::Answer { .. } | AskOp::Propose { .. } => Ask,
            AskOp::Confirm { .. } | AskOp::Reject { .. } => {
                Deny(t!("질문함의 확인 기다림을 정하지"))
            }
        },
        Request::CardCheck { .. } => Check,
        Request::CardMove { .. } => Move,
        Request::CardNote { .. } => Note,
        Request::SessionSend { .. } => Send,
        Request::NodeAdd(_) => Deny(t!("노드를 만들지")),
        Request::SessionStart { .. } => Deny(t!("세션을 붙이지")),
        Request::SessionFork { .. } => Deny(t!("세션을 fork하지")),
        Request::SessionInterrupt { .. } => Deny(t!("다른 턴을 멈추지")),
        Request::SessionStop { .. } => Deny(t!("세션을 끝내지")),
        Request::LedgerSetType { .. } => Deny(t!("작업 대장의 유형을 적지")),
        Request::KnowledgeConnect { .. } => Deny(t!("지식 저장소를 바꾸지")),
        Request::CardNew { .. } => Deny(t!("카드를 만들지")),
        Request::CardSession { .. } => Deny(t!("카드 세션을 열지")),
        Request::CardReview { .. } => Deny(t!("검토 세션을 열지")),
        Request::CardCleanup { .. } => Deny(t!("카드 worktree를 정리하지")),
        Request::CardRole { .. } => Deny(t!("카드의 담당 역할을 바꾸지")),
        Request::CardEdit { .. } => Deny(t!("카드의 제목이나 완료 조건을 고치지")),
        Request::CardPropose { .. } => Suggest,
        Request::CardSave { .. } => Save,
        Request::Table { .. } => Table,
        Request::Shot { .. } => Shot,
        Request::CardAssign { .. } => Deny(t!("카드를 맡기거나 넘기지")),
        Request::CardComment { .. } => Deny(t!("카드에 댓글을 달지")),
        Request::BoardSync {
            op: dendra_core::board::sync::SyncOp::Status,
        } => Read,
        Request::BoardSync { .. } => Deny(t!("회사 작업판을 맞추거나 올리지")),
        Request::ServiceAdd { .. } => Deny(t!("서비스를 더하지")),
        Request::WebOpen => Deny(t!("웹 화면을 열지")),
        Request::PickFolder { .. } => Deny(t!("폴더 고르기 창을 띄우지")),
        Request::ScheduleAdd { .. } => Deny(t!("예약을 걸지")),
        Request::ScheduleRemove { .. } => Deny(t!("예약을 지우지")),
        Request::ReadyStart { .. } | Request::ReadySkip { .. } => {
            Deny(t!("시작 기다림을 시작하거나 치우지"))
        }
        Request::Trigger { .. } => Deny(t!("트리거를 받지")),
        Request::Split {
            op:
                dendra_core::proto::split::SplitOp::Show { .. }
                | dendra_core::proto::split::SplitOp::Marks,
        } => Read,
        Request::Split { .. } => Deny(t!("일을 나눠 맡기거나 차례를 고치지")),
        Request::Team {
            op:
                dendra_core::proto::team::TeamOp::Show | dendra_core::proto::team::TeamOp::Taker { .. },
        } => Read,
        Request::Team {
            op:
                dendra_core::proto::team::TeamOp::Persona { .. }
                | dendra_core::proto::team::TeamOp::Remove { .. }
                | dendra_core::proto::team::TeamOp::Apply { .. }
                | dendra_core::proto::team::TeamOp::NoSuggest
                | dendra_core::proto::team::TeamOp::Undo
                | dendra_core::proto::team::TeamOp::Redo
                | dendra_core::proto::team::TeamOp::Auto { .. },
        } => Deny(t!("팀의 역할을 바꾸지")),
        Request::Team {
            op: dendra_core::proto::team::TeamOp::KeepLine { .. },
        } => Deny(t!("조직의 쪽지를 만들거나 끝내지")),
        Request::Team {
            op: dendra_core::proto::team::TeamOp::Desk,
        } => Deny(t!("조직의 쪽지를 만들거나 끝내지")),
        Request::Team { .. } => Deny(t!("회사의 목표를 바꾸지")),
        Request::Curator { op } => match op {
            CuratorOp::Status => Read,
            CuratorOp::Allow { .. } => Propose,
            CuratorOp::Rule { .. } | CuratorOp::Fact { .. } => Company,
            CuratorOp::RulePlace { .. }
            | CuratorOp::FactsAccept { .. }
            | CuratorOp::FactsFill { .. }
            | CuratorOp::FactEdit { .. } => Deny(t!("회사 수첩에 적거나 고치지")),
            CuratorOp::Run { .. } => Deny(t!("폴폴 정리를 시작하지")),
            CuratorOp::WithLinks { .. }
            | CuratorOp::LinksAccept { .. }
            | CuratorOp::LinksAsk { .. }
            | CuratorOp::LinksCard { .. } => Deny(t!("이어진 곳을 바꾸지")),
            CuratorOp::Shorten { .. } => Deny(t!("기본 규칙 글을 바꾸지")),
            CuratorOp::Decide { .. } | CuratorOp::EditAccept { .. } => {
                Deny(t!("폴폴 제안을 정하지"))
            }
            CuratorOp::Reopen { .. } => Deny(t!("폴폴의 제안을 다시 열지")),
            CuratorOp::Undo { .. } => Deny(t!("폴폴이 한 일을 되돌리지")),
            CuratorOp::Confirm { .. } => Deny(t!("확인 기다림을 정하지")),
            CuratorOp::Revoke { .. } => Deny(t!("\"묻지 않고 할 것\"을 취소하지")),
        },
        Request::Hosting {
            op: HostingOp::Me { role: Some(_) },
        } => Deny(t!("자기 자리(직원·승인권자)를 바꾸지")),
        Request::Hosting { op } => {
            if op.writes() {
                Deny(t!(
                    "호스팅(GitHub·GitLab)에 올리거나 받아 오거나 보호를 걸지"
                ))
            } else {
                Read
            }
        }
        Request::Agents { op } => match op {
            AgentsOp::Show { .. } => Read,
            AgentsOp::Pick { .. } | AgentsOp::Fresh { .. } | AgentsOp::Company { .. } => {
                Deny(t!("일하는 에이전트를 바꾸지"))
            }
        },
        Request::Shutdown => Deny(t!("데몬을 끄지")),
    }
}

pub fn sensitive(req: &Request) -> bool {
    rule(req) != Rule::Read
}

fn outside(req: &Request) -> Option<Request> {
    match req {
        Request::Table {
            file,
            spec,
            cwd,
            node: Some(_),
        } => Some(Request::Table {
            file: file.clone(),
            spec: spec.clone(),
            cwd: cwd.clone(),
            node: None,
        }),
        Request::Shot {
            spec,
            node: Some(_),
        } => Some(Request::Shot {
            spec: spec.clone(),
            node: None,
        }),
        Request::CardSave {
            message,
            node: Some(_),
        } => Some(Request::CardSave {
            message: message.clone(),
            node: None,
        }),
        Request::Curator {
            op:
                CuratorOp::Rule {
                    text,
                    file,
                    replaces,
                    by,
                    node: Some(_),
                    whom,
                },
        } => Some(Request::Curator {
            op: CuratorOp::Rule {
                text: text.clone(),
                file: file.clone(),
                replaces: replaces.clone(),
                by: by.clone(),
                node: None,
                whom: whom.clone(),
            },
        }),
        Request::Curator {
            op:
                CuratorOp::Fact {
                    pairs,
                    tried,
                    by,
                    node: Some(_),
                    company,
                    team,
                },
        } => Some(Request::Curator {
            op: CuratorOp::Fact {
                pairs: pairs.clone(),
                tried: tried.clone(),
                by: by.clone(),
                node: None,
                company: *company,
                team: *team,
            },
        }),
        _ => None,
    }
}

pub fn guard(
    req: &Request,
    sessions: &Sessions,
    chain: Option<&[i64]>,
) -> Result<Option<Request>, String> {
    let Some(chain) = chain else {
        if sensitive(req) {
            return Err(t!(
                "요청을 보낸 프로세스를 확인할 수 없어 받지 않았습니다(이미 끝났거나 pid를 알 수 없음). \
                 읽기 말고는(카드 옮기기와 조건 체크, 시작 기다림, 예약, 트리거, 웹 화면 등) 응답을 기다리는 \
                 클라이언트에서만 받습니다."
            )
            .into());
        }
        return Ok(outside(req));
    };
    let Some(&node) = chain.first() else {
        return Ok(outside(req));
    };
    if matches!(rule(req), Rule::Check | Rule::Move)
        && chain.iter().any(|&n| crate::split::holds(sessions, n))
    {
        return Err(t!(
            "나눠 맡긴 차례의 대화는 카드를 옮기거나 조건을 체크하지 않습니다. 끝나면 Dendra가 합니다."
        )
        .into());
    }
    match rule(req) {
        Rule::Read => Ok(None),
        Rule::Send => {
            let Request::SessionSend {
                options, node_id, ..
            } = req
            else {
                unreachable!("Send는 SessionSend만");
            };
            send_allowed(options, node)?;
            send_narrow(sessions, chain, *node_id)?;
            Ok(None)
        }
        Rule::Tools => Ok(Some(Request::TurnTools { node: Some(node) })),
        Rule::Table => {
            let Request::Table { file, spec, .. } = req else {
                unreachable!("Table은 Table만");
            };
            Ok(Some(Request::Table {
                file: file.clone(),
                spec: spec.clone(),
                cwd: None,
                node: Some(node),
            }))
        }
        Rule::Shot => {
            let Request::Shot { spec, .. } = req else {
                unreachable!("Shot은 Shot만");
            };
            Ok(Some(Request::Shot {
                spec: spec.clone(),
                node: Some(node),
            }))
        }
        Rule::Save => {
            let Request::CardSave { message, .. } = req else {
                unreachable!("Save는 CardSave만");
            };
            if sessions.chain_unattended(chain) {
                return Err(t!(
                    "저장하지 않았습니다. 사람 없이 시작된 턴(예약, 넘기기, 트리거)에서는 Dendra가 커밋하지 않습니다. 파일은 \
                     작업 폴더에 그대로 있습니다."
                )
                .into());
            }
            Ok(Some(Request::CardSave {
                message: message.clone(),
                node: Some(node),
            }))
        }
        Rule::Deny(what) => Err(deny_text(req, node, what)),
        Rule::Ask => {
            let Request::Ask { op } = req else {
                unreachable!("Ask는 질문함만");
            };
            ask(sessions, chain, op).map(|op| Some(Request::Ask { op }))
        }
        Rule::Propose => {
            let Request::Curator {
                op: CuratorOp::Allow { what, .. },
            } = req
            else {
                unreachable!("Propose는 폴폴 allow만");
            };
            Ok(Some(Request::Curator {
                op: CuratorOp::Allow {
                    what: what.clone(),
                    by: Some(agent_by(sessions, node)),
                },
            }))
        }
        Rule::Company
            if matches!(
                req,
                Request::Curator {
                    op: CuratorOp::Fact { .. }
                }
            ) =>
        {
            let Request::Curator {
                op:
                    CuratorOp::Fact {
                        pairs,
                        tried,
                        company,
                        team,
                        ..
                    },
            } = req
            else {
                unreachable!();
            };
            direct_person_turn(sessions, chain).map_err(|node| {
                t!(
                    "회사 수첩에 올리지 않았습니다. 이 요청은 에이전트 턴(노드 {node}) 안에서 왔지만, 그 턴은 사람이 이 대화에 \
                     직접 쓴 메시지로 시작되지 않았습니다(맡긴 일, 예약, 넘기기, Dendra가 지은 요청). 사람에게 값을 알리고 \
                     화면의 \"회사 수첩\"에 직접 적어 달라고 하십시오.",
                    node = node
                )
            })?;
            Ok(Some(Request::Curator {
                op: CuratorOp::Fact {
                    pairs: pairs.clone(),
                    tried: tried.clone(),
                    by: Some(agent_by(sessions, node)),
                    node: Some(node),
                    company: *company,
                    team: *team,
                },
            }))
        }
        Rule::Company => {
            let Request::Curator {
                op:
                    CuratorOp::Rule {
                        text,
                        file,
                        replaces,
                        whom,
                        ..
                    },
            } = req
            else {
                unreachable!("Company는 폴폴 rule만");
            };
            rule_suggest(sessions, chain)?;
            Ok(Some(Request::Curator {
                op: CuratorOp::Rule {
                    text: text.clone(),
                    file: file.clone(),
                    replaces: replaces.clone(),
                    by: Some(agent_by(sessions, node)),
                    node: Some(node),
                    whom: whom.clone(),
                },
            }))
        }
        Rule::Suggest => {
            let Request::CardPropose { number, .. } = req else {
                unreachable!("Suggest는 CardPropose만");
            };
            own_card(sessions, *number, node, t!("에 완료 조건을 제안하지"))?;
            Ok(None)
        }
        Rule::Check => {
            let Request::CardCheck { number, .. } = req else {
                unreachable!("Check는 CardCheck만");
            };
            if !crate::cards::works_on(sessions, *number, node)?
                && crate::cards::is_card_reviewer(
                    sessions,
                    &crate::cards::card(sessions, *number)?,
                    node,
                )?
            {
                review_check(sessions, chain, *number)?;
            } else {
                own_card(sessions, *number, node, t!("의 완료 조건을 바꾸지"))?;
            }
            Ok(None)
        }
        Rule::Note => {
            let Request::CardNote { number, text, by } = req else {
                unreachable!("Note는 CardNote만");
            };
            review_note(sessions, chain, *number)?;
            let me = format!("노드 {node}");
            if by.as_deref().is_some_and(|b| b.trim() != me) {
                eprintln!(
                    "dndr daemon: {}",
                    t!(
                        "노드 {node}의 턴 안에서 온 카드 {number} 기록의 --by {by}를 {me}로 바꾼다.",
                        node = node,
                        number = number,
                        by = format!("{:?}", by.as_deref().unwrap_or_default()),
                        me = me
                    )
                );
            }
            Ok(Some(Request::CardNote {
                number: *number,
                text: text.clone(),
                by: Some(me),
            }))
        }
        Rule::Move => {
            let Request::CardMove {
                number,
                to,
                by,
                reason,
                waiting,
            } = req
            else {
                unreachable!("Move는 CardMove만");
            };
            card_move(sessions, chain, *number, to)?;
            let me = format!("노드 {node}");
            if by.as_deref().is_some_and(|b| b.trim() != me) {
                eprintln!(
                    "dndr daemon: {}",
                    t!(
                        "노드 {node}의 턴 안에서 온 카드 {number} 옮기기의 --by {by}를 {me}로 바꾼다.",
                        node = node,
                        number = number,
                        by = format!("{:?}", by.as_deref().unwrap_or_default()),
                        me = me
                    )
                );
            }
            Ok(Some(Request::CardMove {
                number: *number,
                to: to.clone(),
                by: Some(me),
                reason: reason.clone(),
                waiting: waiting.clone(),
            }))
        }
    }
}

fn direct_person_turn(sessions: &Sessions, chain: &[i64]) -> Result<(), i64> {
    let node = chain[0];
    if chain.len() != 1 || sessions.chain_unattended(chain) || sessions.turn_request(node).is_none()
    {
        return Err(node);
    }
    Ok(())
}

fn rule_suggest(sessions: &Sessions, chain: &[i64]) -> Result<(), String> {
    if let Err(node) = direct_person_turn(sessions, chain) {
        return Err(t!(
            "회사 규칙 제안을 올리지 않았습니다. 이 요청은 에이전트 턴(노드 {node}) 안에서 왔지만, 그 턴은 사람이 이 대화에 \
             직접 쓴 메시지로 시작되지 않았습니다(맡긴 일, 예약, 넘기기, Dendra가 지은 요청). 회사 규칙 제안은 사람이 \
             대화에서 직접 말한 규칙만 올립니다. 사람에게 규칙을 알리고, 올리려면 이 대화에 직접 말해 달라고 하십시오.",
            node = node
        ));
    }
    Ok(())
}

fn ask(sessions: &Sessions, chain: &[i64], op: &AskOp) -> Result<AskOp, String> {
    let node = chain[0];
    let me = agent_by(sessions, node);
    if let AskOp::Answer { id, .. } | AskOp::Propose { id, .. } = op
        && id == COMPANY_NAME
    {
        return Err(t!(
            "회사 이름은 사람이 Dendra 화면에서 고칩니다. 에이전트는 회사 이름을 적거나 올리지 않습니다. 사람에게 \
             \"화면 위쪽 회사 이름 옆의 '고치기'를 누르시면 됩니다(승인자가 아니면 승인자가 확인한 뒤 바뀝니다)\"라고 \
             안내하십시오."
        )
        .into());
    }
    match op {
        AskOp::Answer { id, value, .. } => {
            if sessions.chain_unattended(chain) {
                return Err(t!(
                    "질문함의 {id}에 답하지 않았습니다. 이 요청은 사람 없이 시작된 에이전트 턴(노드 {node})의 줄기에서 \
                     왔습니다. 사람이 하지 않은 답을 회사 지식에 적지 않습니다. 사람에게 묻거나 `dndr ask propose`로 \
                     올리십시오.",
                    id = id,
                    node = node
                ));
            }
            if sessions.onboarding().is_none_or(|o| o.sensitive(id)) {
                return Err(t!(
                    "질문함의 {id}에 답하지 않았습니다. 승인자, 권한, 돈, 밖으로 보내는 일, 지우는 일에 관한 질문은 \
                     에이전트가 적지 않습니다. `dndr ask propose {id} <답>`으로 확인 기다림에 올리면 사람이 \
                     Dendra 화면에서 확인합니다.",
                    id = id
                ));
            }
            Ok(AskOp::Answer {
                id: id.clone(),
                value: value.clone(),
                by: Some(me),
                agent: true,
            })
        }
        AskOp::Propose { id, value, .. } => Ok(AskOp::Propose {
            id: id.clone(),
            value: value.clone(),
            by: Some(me),
        }),
        AskOp::List | AskOp::Confirm { .. } | AskOp::Reject { .. } => Err(t!(
            "질문함의 이 요청은 에이전트 턴 안에서 받지 않습니다. 사람이 Dendra 화면에서 합니다."
        )
        .into()),
    }
}

fn send_allowed(options: &dendra_core::adapter::TurnOptions, node: i64) -> Result<(), String> {
    let mut wide = Vec::new();
    if !options.allowed_tools.is_empty() {
        wide.push("--allowed-tools");
    }
    if options.permission_mode.is_some() {
        wide.push(t!("권한 방식"));
    }
    if options.tools.is_some() {
        wide.push(t!("도구 목록"));
    }
    if wide.is_empty() {
        return Ok(());
    }
    Err(t!(
        "에이전트 턴(노드 {node}) 안에서 보낸 것을 받지 않았습니다. 턴 안의 보내기에는 {what}을(를) 줄 수 없습니다. 다른 \
         세션의 권한을 회사 설정보다 넓힐 수 있기 때문입니다. 그 선택 사항 없이 보내거나 사람이 \
         보내십시오.",
        node = node,
        what = wide.join(", ")
    ))
}

fn send_narrow(sessions: &Sessions, chain: &[i64], target: i64) -> Result<(), String> {
    use dendra_core::law::Grants;
    let repo = sessions.knowledge_repo().ok().flatten();
    let sender = chain
        .iter()
        .map(|n| sessions.role_law(*n, repo.as_deref()).grants)
        .fold(Grants::ALL, Grants::and);
    let receiver_law = sessions.role_law(target, repo.as_deref());
    if receiver_law.review_may_check()
        && !chain
            .iter()
            .all(|n| sessions.role_law(*n, repo.as_deref()).review_may_check())
    {
        return Err(t!(
            "에이전트 턴(노드 {node}) 안에서 노드 {target}에 보낸 것을 받지 않았습니다. 받는 노드는 완료 조건을 체크할 수 있는 \
             검토 세션({role})이고 보낸 쪽은 그렇지 않아, 보내면 급을 넘게 됩니다. 사람이 그 검토 세션에 직접 \
             보내십시오.",
            node = chain.first().copied().unwrap_or_default(),
            target = target,
            role = receiver_law.label()
        ));
    }
    let receiver = receiver_law.grants;
    if !receiver.wider_than(sender) {
        return Ok(());
    }
    Err(t!(
        "에이전트 턴(노드 {node}) 안에서 노드 {target}에 보낸 것을 받지 않았습니다. 받는 노드의 권한({to})이 보낸 쪽({from})보다 \
         넓어, 보내면 역할 권한을 넘게 됩니다. 사람이 보내거나 받는 노드에 같거나 좁은 역할을 \
         주십시오.",
        node = chain.first().copied().unwrap_or_default(),
        target = target,
        to = receiver.text(),
        from = sender.text()
    ))
}

fn deny_text(req: &Request, node: i64, what: &str) -> String {
    let why = match req {
        Request::WebOpen => t!(" 웹 화면은 사람이 여는 곳입니다."),
        Request::PickFolder { .. } => t!(" 폴더는 사람이 웹 화면에서 고릅니다."),
        Request::ReadyStart { .. } | Request::ReadySkip { .. } => {
            t!(" 사람이 누르는 것입니다(에이전트가 누르면 구독으로 사람 없이 도는 셈이다).")
        }
        Request::ScheduleAdd { .. } => {
            t!(" 사람 없이 도는 실행은 사람이 `dndr schedule add`로 겁니다.")
        }
        Request::Trigger { .. } => t!(" 트리거는 남(웹훅, 동료)의 요청입니다."),
        Request::CardReview { .. } => {
            t!(" 검토 세션은 사람이 엽니다(작업한 쪽이 자기 검토를 만들지 않게).")
        }
        Request::CardSession { .. } => {
            t!(" 카드 세션을 열면 그 노드가 작업한 쪽이 되므로 사람이 엽니다.")
        }
        _ => "",
    };
    t!(
        "에이전트 턴(노드 {node}) 안에서는 {what} 않습니다.{why} 턴 안에서는 읽기, 자기 카드의 조건 체크와 검토 요청, \
         검토 세션의 완료 확인과 검토 결과 기록(팀장급·기본 역할을 맡은 검토 세션은 조건 체크도), 세션에 보내기만 받습니다. \
         사람이 하십시오.",
        node = node,
        what = what,
        why = why
    )
}

fn card_move(sessions: &Sessions, chain: &[i64], number: u32, to: &str) -> Result<(), String> {
    let node = chain[0];
    match State::parse(to) {
        Some(State::Review) => own_card(sessions, number, node, t!("을(를) 검토로 옮기지")),
        Some(State::Done) => {
            if sessions.chain_unattended(chain) {
                return Err(t!(
                    "카드 {no}을(를) 완료로 옮기지 않았습니다. 이 요청은 사람 없이 시작된 에이전트 턴(노드 \
                     {node})의 줄기에서 왔습니다. 사람 없이 도는 실행은 어느 카드도 완료로 옮기지 않습니다(완료되면 \
                     넘기기가 다시 사람 없이 이어진다). 검토로 옮기고 사람에게 알리십시오.",
                    no = no(number),
                    node = node
                ));
            }
            done_allowed(sessions, number, chain, Unworked::Done)?;
            let card = crate::cards::card(sessions, number)?;
            if !crate::cards::is_card_reviewer(sessions, &card, node)? {
                return Err(t!(
                    "카드 {no}을(를) 완료로 옮기지 않았습니다. 이 요청은 에이전트 턴(노드 {node}) 안에서 왔고, \
                     노드 {node}은(는) 이 카드의 검토 세션이 아닙니다. 턴 안의 완료는 그 카드의 검토 세션(`dndr card \
                     review`로 연 것)만 합니다. 사람이 확인하거나 검토 세션을 여십시오.",
                    no = no(number),
                    node = node
                ));
            }
            if chain.len() != 1 {
                return Err(t!(
                    "카드 {no}을(를) 완료로 옮기지 않았습니다. 이 요청은 검토 세션(노드 {node})의 턴 안에서 \
                     왔지만, 그 턴은 다른 에이전트 턴(노드 {from})이 보낸 것입니다. 턴 안의 완료는 사람이 그 검토 세션에 \
                     직접 보낸 턴에서만 합니다. 사람이 검토 세션에 보내거나 직접 확인하십시오.",
                    no = no(number),
                    node = node,
                    from = chain[1..]
                        .iter()
                        .map(|n| n.to_string())
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
            }
            Ok(())
        }
        _ => Err(t!(
            "카드 {no}을(를) {to}(으)로 옮기지 않았습니다. 이 요청은 에이전트 턴(노드 {node}) 안에서 \
             왔습니다. 에이전트는 자기가 작업하는 카드를 검토로 옮기는 것과, 검토 세션의 완료 확인만 합니다. \
             다른 상태로 옮기는 것은 사람이 합니다.",
            no = no(number),
            to = to,
            node = node
        )),
    }
}

fn review_note(sessions: &Sessions, chain: &[i64], number: u32) -> Result<(), String> {
    let node = chain[0];
    let card = crate::cards::card(sessions, number)?;
    if !crate::cards::is_card_reviewer(sessions, &card, node)? {
        return Err(t!(
            "카드 {no}의 기록에 적지 않았습니다. 이 요청은 에이전트 턴(노드 {node}) 안에서 왔고, 노드 {node}은(는) \
             이 카드의 검토 세션이 아닙니다. 턴 안에서 카드 기록에 적는 것은 그 카드의 검토 세션(검토 결과)만 합니다. \
             한 일과 확인한 것은 답에 적고, 이 거절은 답에 적지 마십시오.",
            no = no(number),
            node = node
        ));
    }
    if card.state != Some(State::Review) {
        return Err(t!(
            "카드 {no}의 기록에 적지 않았습니다. 이 카드는 검토 중이 아닙니다({state}). 검토 결과는 검토 중인 카드에만 \
             적습니다.",
            no = no(number),
            state = card.state_text
        ));
    }
    done_allowed(sessions, number, chain, Unworked::Note)
}

fn review_check(sessions: &Sessions, chain: &[i64], number: u32) -> Result<(), String> {
    let node = chain[0];
    if sessions.chain_unattended(chain) {
        return Err(t!(
            "카드 {no}의 완료 조건을 바꾸지 않았습니다. 이 요청은 사람 없이 시작된 에이전트 턴(노드 {node})의 \
             줄기에서 왔습니다. 검토 세션의 조건 체크는 완료 옮기기처럼 사람이 시작한 줄기에서만 받습니다. \
             확인한 것은 검토 결과로 적고(`card note`) 사람에게 알리십시오.",
            no = no(number),
            node = node
        ));
    }
    let why = match review_refusal(sessions, chain, number)? {
        None => return Ok(()),
        Some(NoCheck::NotReview { text: state, .. }) => {
            return Err(t!(
                "카드 {no}의 완료 조건을 바꾸지 않았습니다. 이 카드는 검토 중이 아닙니다({state}). 검토 세션의 조건 \
                 체크는 검토 중인 카드에만 합니다.",
                no = no(number),
                state = state
            ));
        }
        Some(NoCheck::Worked(w)) => return Err(unworked_text(number, chain, Unworked::Check, w)),
        Some(NoCheck::NoRole) => t!("이 검토 세션은 역할 없이 열렸습니다").to_string(),
        Some(NoCheck::NoFile(shown)) => t!(
            "이 검토 세션의 역할 {shown}의 역할 파일을 찾거나 읽지 못했습니다",
            shown = shown
        ),
        Some(NoCheck::OwnRole) => {
            t!("두리가 세운 팀장은 자기 역할이 맡은 카드를 검토해 체크하지 않습니다").to_string()
        }
        Some(NoCheck::Rank { shown, file, rank }) => t!(
            "이 검토 세션의 역할 {shown}({file})의 급이 {rank}입니다",
            shown = shown,
            file = file,
            rank = rank
        ),
    };
    Err(t!(
        "카드 {no}의 완료 조건을 바꾸지 않았습니다. 이 요청은 검토 세션(노드 {node})의 턴 안에서 왔고, {why}. \
         검토 세션은 맡은 역할이 팀장급(역할 파일의 `- 급: 팀장`)이거나 기본 세 역할(비서, 폴폴, 두리)일 때만 \
         조건을 체크합니다. 역할은 사람이 검토 세션을 열 때 정합니다(`dndr card review <번호> --role \
         <역할>`). 확인한 것은 검토 결과로 적으십시오(`card note`). 체크는 작업한 쪽이나 사람이 합니다.",
        no = no(number),
        node = node,
        why = why
    ))
}

#[derive(Clone, Copy)]
enum Unworked {
    Done,
    Note,
    Check,
}

fn own_card(sessions: &Sessions, number: u32, node: i64, what: &str) -> Result<(), String> {
    if crate::cards::works_on(sessions, number, node)? {
        return Ok(());
    }
    Err(t!(
        "카드 {no}{what} 않았습니다. 이 요청은 에이전트 턴(노드 {node}) 안에서 왔고, 노드 {node}은(는) 이 카드를 \
         작업한 쪽이 아닙니다. 에이전트는 자기가 작업하는 카드의 조건 체크와 검토 요청만 합니다. \
         `--by`에 적은 이름은 보지 않습니다.",
        no = no(number),
        what = what,
        node = node
    ))
}

fn done_allowed(
    sessions: &Sessions,
    number: u32,
    chain: &[i64],
    what: Unworked,
) -> Result<(), String> {
    match worker_in_chain(sessions, &crate::cards::card(sessions, number)?, chain) {
        Some(w) => Err(unworked_text(number, chain, what, w)),
        None => Ok(()),
    }
}

fn worker_in_chain(
    sessions: &Sessions,
    card: &dendra_core::board::Card,
    chain: &[i64],
) -> Option<i64> {
    let mut workers: Vec<i64> = card
        .workers
        .iter()
        .filter_map(|w| crate::cards::worker_node(w).or_else(|| dendra_core::board::narrow_node(w)))
        .collect();
    workers.extend(card.node_id);
    workers.extend(
        card.node_label
            .as_deref()
            .and_then(dendra_core::board::narrow_node),
    );
    chain.iter().find_map(|&n| {
        let lineage = crate::cards::lineage(sessions, n).unwrap_or_else(|_| vec![n]);
        lineage.into_iter().find(|x| workers.contains(x))
    })
}

fn unworked_text(number: u32, chain: &[i64], what: Unworked, w: i64) -> String {
    let node = chain[0];
    match what {
        Unworked::Done => t!(
            "카드 {no}을(를) 완료로 옮기지 않았습니다. 이 요청은 돌고 있는 에이전트 턴(노드 {node}) 안에서 \
             왔고, 그 줄기의 노드 {w}이(가) 이 카드를 작업했습니다. 완료는 작업하지 않은 쪽(사람 또는 다른 세션)이 \
             확인합니다. `--by`에 적은 이름은 보지 않습니다. 검토로 옮기고 사람에게 알리십시오.",
            no = no(number),
            node = node,
            w = w
        ),
        Unworked::Note => t!(
            "카드 {no}의 기록에 검토 결과를 적지 않았습니다. 이 요청은 돌고 있는 에이전트 턴(노드 {node}) \
             안에서 왔고, 그 줄기의 노드 {w}이(가) 이 카드를 작업했습니다. 검토 결과는 작업하지 않은 쪽이 \
             적습니다(작업한 쪽이 검토 세션에게 시킨 기록은 받지 않습니다). 사람이 검토 세션에 직접 보내십시오.",
            no = no(number),
            node = node,
            w = w
        ),
        Unworked::Check => t!(
            "카드 {no}의 완료 조건을 바꾸지 않았습니다. 이 요청은 검토 세션(노드 {node})의 턴 안에서 왔지만, \
             그 줄기의 노드 {w}이(가) 이 카드를 작업했습니다. 작업한 쪽이 검토 세션에게 시킨 체크는 받지 않습니다. \
             사람이 검토 세션에 직접 보내십시오.",
            no = no(number),
            node = node,
            w = w
        ),
    }
}

enum NoCheck {
    NotReview {
        text: String,
        state: Option<State>,
    },
    Worked(i64),
    NoRole,
    NoFile(String),
    OwnRole,
    Rank {
        shown: String,
        file: String,
        rank: String,
    },
}

fn review_refusal(
    sessions: &Sessions,
    chain: &[i64],
    number: u32,
) -> Result<Option<NoCheck>, String> {
    let card = crate::cards::card(sessions, number)?;
    if card.state != Some(State::Review) {
        return Ok(Some(NoCheck::NotReview {
            text: card.state_text,
            state: card.state,
        }));
    }
    if let Some(w) = worker_in_chain(sessions, &card, chain) {
        return Ok(Some(NoCheck::Worked(w)));
    }
    let repo = sessions.knowledge_repo().ok().flatten();
    let law = sessions.role_law(chain[0], repo.as_deref());
    if law.review_may_check() {
        if let (Some(repo), Some(dir), Some(worker)) = (
            &repo,
            law.reviewer.as_ref().and_then(|r| r.dir()),
            &card.role,
        ) && dendra_core::law::role(repo, worker).dir() == Some(dir)
            && crate::hr::appointed_lead(sessions, repo, dir)
        {
            return Ok(Some(NoCheck::OwnRole));
        }
        return Ok(None);
    }
    Ok(Some(match &law.reviewer {
        None => NoCheck::NoRole,
        Some(r) if r.file.is_none() => NoCheck::NoFile(r.shown().to_string()),
        Some(r) => NoCheck::Rank {
            shown: r.shown().to_string(),
            file: r.file.clone().unwrap_or_default(),
            rank: r.rank_text(),
        },
    }))
}

pub(crate) fn review_now(sessions: &Sessions, number: u32, node: i64) -> (bool, String) {
    let chain = [node];
    let worker = match crate::cards::works_on(sessions, number, node) {
        Ok(w) => w,
        Err(e) => return (false, t!("카드를 읽지 못함: {e}", e = e)),
    };
    if worker {
        return (
            true,
            t!("이 세션이 작업한 쪽이라 작업 세션의 규칙으로").to_string(),
        );
    }
    match review_refusal(sessions, &chain, number) {
        Err(e) => (false, t!("읽지 못함: {e}", e = e)),
        Ok(None) => (true, t!("사람이 시작한 턴에서만").to_string()),
        Ok(Some(why)) => (
            false,
            match why {
                NoCheck::NotReview { state: Some(s), .. } => {
                    t!("카드가 검토 중이 아님({s})", s = s.shown())
                }
                NoCheck::NotReview { state: None, .. } => t!("카드의 상태를 읽지 못함").to_string(),
                NoCheck::Worked(w) => t!("노드 {w}이(가) 이 카드를 작업함", w = w),
                NoCheck::NoRole => t!("맡은 역할 없음").to_string(),
                NoCheck::NoFile(shown) => t!("역할 {shown}의 역할 파일을 찾지 못함", shown = shown),
                NoCheck::OwnRole => t!("자기 역할이 맡은 카드").to_string(),
                NoCheck::Rank { shown, rank, .. } => {
                    t!("역할 {shown}의 급이 {rank}", shown = shown, rank = rank)
                }
            },
        ),
    }
}

fn no(number: u32) -> String {
    format!("{number:03}")
}

fn agent_by(sessions: &Sessions, node: i64) -> String {
    t_in!(sessions.repo_lang(), "노드 {node}의 에이전트", node = node)
}

#[cfg(test)]
mod tests {
    use super::*;
    use dendra_core::personal::Op;

    fn mv(to: &str) -> Request {
        Request::CardMove {
            number: 1,
            to: to.into(),
            by: Some("이 대표".into()),
            reason: None,
            waiting: None,
        }
    }

    fn every_kind() -> Vec<(Request, &'static str)> {
        let s = String::new;
        let all = vec![
            (Request::Ping, "읽기"),
            (
                Request::Team {
                    op: dendra_core::proto::team::TeamOp::Goal {
                        company: Vec::new(),
                        services: Vec::new(),
                        confirm: None,
                    },
                },
                "거절",
            ),
            (Request::Limits, "읽기"),
            (
                Request::NodeAdd(dendra_core::store::NewNode {
                    parent_id: None,
                    kind: "card".into(),
                    title: "x".into(),
                }),
                "거절",
            ),
            (Request::NodeList, "읽기"),
            (
                Request::SessionStart {
                    node_id: 1,
                    cwd: s(),
                },
                "거절",
            ),
            (
                Request::SessionSend {
                    node_id: 1,
                    message: s(),
                    options: Default::default(),
                },
                "보내기",
            ),
            (Request::SessionInterrupt { node_id: 1 }, "거절"),
            (Request::SessionStop { node_id: 1 }, "거절"),
            (
                Request::SessionFork {
                    node_id: 1,
                    title: s(),
                    kind: None,
                    at: None,
                },
                "거절",
            ),
            (Request::SessionShow { node_id: 1 }, "읽기"),
            (Request::SessionRunning, "읽기"),
            (Request::TurnTools { node: None }, "도구"),
            (
                Request::SessionWait {
                    delegation: Some(1),
                    timeout_secs: Some(600),
                },
                "읽기",
            ),
            (Request::Delegations { from_node: None }, "읽기"),
            (
                Request::LedgerList {
                    node_id: None,
                    limit: None,
                },
                "읽기",
            ),
            (Request::LedgerShow { id: 1 }, "읽기"),
            (
                Request::LedgerSetType {
                    id: 1,
                    request_type: s(),
                },
                "거절",
            ),
            (Request::LedgerStats, "읽기"),
            (
                Request::KnowledgeConnect {
                    path: s(),
                    hr_plan: None,
                    anyway: false,
                },
                "거절",
            ),
            (Request::KnowledgeShow, "읽기"),
            (
                Request::CardNew {
                    title: s(),
                    service: None,
                    feature: None,
                    role: None,
                    conditions: vec![],
                    body: None,
                    requester: None,
                },
                "거절",
            ),
            (Request::CardList { state: None }, "읽기"),
            (Request::CardShow { number: 1 }, "읽기"),
            (
                Request::FactFind {
                    word: String::new(),
                },
                "읽기",
            ),
            (mv("검토"), "옮기기"),
            (
                Request::CardNote {
                    number: 1,
                    text: s(),
                    by: None,
                },
                "기록",
            ),
            (
                Request::CardCheck {
                    number: 1,
                    index: 1,
                    undo: false,
                    seen: None,
                    by: None,
                },
                "체크",
            ),
            (
                Request::CardSession {
                    number: 1,
                    cwd: None,
                },
                "거절",
            ),
            (
                Request::CardReview {
                    number: 1,
                    fresh: false,
                    role: None,
                },
                "거절",
            ),
            (Request::CardCleanup { number: 1 }, "거절"),
            (
                Request::CardEdit {
                    number: 1,
                    title: Some(s()),
                    conditions: None,
                    by: None,
                    seen: None,
                },
                "거절",
            ),
            (
                Request::CardSave {
                    message: s(),
                    node: None,
                },
                "저장",
            ),
            (
                Request::Table {
                    file: s(),
                    spec: Default::default(),
                    cwd: None,
                    node: None,
                },
                "표",
            ),
            (
                Request::CardPropose {
                    number: 1,
                    conditions: vec![s()],
                },
                "조건 제안",
            ),
            (
                Request::CardRole {
                    number: 1,
                    role: Some(s()),
                    by: None,
                },
                "거절",
            ),
            (
                Request::CardAssign {
                    number: 1,
                    to: Some(s()),
                    by: None,
                    note: None,
                },
                "거절",
            ),
            (
                Request::CardComment {
                    number: 1,
                    body: s(),
                    by: None,
                },
                "거절",
            ),
            (
                Request::BoardSync {
                    op: dendra_core::board::sync::SyncOp::Status,
                },
                "읽기",
            ),
            (
                Request::ServiceAdd {
                    name: s(),
                    repo: s(),
                },
                "거절",
            ),
            (Request::ServiceList, "읽기"),
            (
                Request::ServiceEnd {
                    service: s(),
                    feature: None,
                    by: s(),
                    yes: true,
                },
                "거절",
            ),
            (
                Request::Report {
                    since: None,
                    until: None,
                    service: None,
                },
                "읽기",
            ),
            (Request::Hr { op: HrOp::Status }, "읽기"),
            (Request::Personal { op: Op::List }, "읽기"),
            (Request::WebOpen, "거절"),
            (
                Request::PickFolder {
                    purpose: dendra_core::proto::FolderPurpose::Repo,
                    start: None,
                },
                "거절",
            ),
            (
                Request::ScheduleAdd {
                    node_id: None,
                    card: None,
                    at: s(),
                    every: None,
                    message: s(),
                    permission: None,
                    auth: None,
                    model: None,
                    budget_usd: None,
                    max_runs: None,
                    expires: None,
                },
                "거절",
            ),
            (Request::ScheduleList, "읽기"),
            (Request::ScheduleRemove { id: 1 }, "거절"),
            (Request::ReadyStart { id: 1, by: None }, "거절"),
            (Request::ReadySkip { id: 1, by: None }, "거절"),
            (
                Request::Trigger {
                    from: s(),
                    node_id: None,
                    card: None,
                    message: s(),
                },
                "거절",
            ),
            (
                Request::Curator {
                    op: CuratorOp::Status,
                },
                "읽기",
            ),
            (Request::Shutdown, "거절"),
            (
                Request::Hosting {
                    op: dendra_core::proto::hosting::HostingOp::Share {
                        repo: None,
                        title: None,
                    },
                },
                "거절",
            ),
            (Request::Ask { op: AskOp::List }, "읽기"),
            (
                Request::Roles {
                    node: Some(1),
                    role: None,
                    card: None,
                },
                "읽기",
            ),
            (
                Request::Agents {
                    op: AgentsOp::Show {
                        node: None,
                        card: Some(1),
                    },
                },
                "읽기",
            ),
            (
                Request::Shot {
                    spec: Box::new(dendra_core::proto::ShotSpec {
                        file: s(),
                        sizes: vec![(390, 844)],
                        wait: 0,
                        script: None,
                    }),
                    node: None,
                },
                "찍기",
            ),
        ];
        for (r, _) in &all {
            match r {
                Request::Ping
                | Request::Limits
                | Request::NodeAdd(_)
                | Request::NodeList
                | Request::SessionStart { .. }
                | Request::SessionSend { .. }
                | Request::SessionInterrupt { .. }
                | Request::SessionStop { .. }
                | Request::SessionFork { .. }
                | Request::SessionShow { .. }
                | Request::SessionRunning
                | Request::TurnTools { .. }
                | Request::SessionWait { .. }
                | Request::Delegations { .. }
                | Request::LedgerList { .. }
                | Request::LedgerShow { .. }
                | Request::LedgerSetType { .. }
                | Request::LedgerStats
                | Request::KnowledgeConnect { .. }
                | Request::KnowledgeShow
                | Request::CardNew { .. }
                | Request::CardList { .. }
                | Request::CardShow { .. }
                | Request::CardFind { .. }
                | Request::FactFind { .. }
                | Request::Find { .. }
                | Request::CardMove { .. }
                | Request::CardCheck { .. }
                | Request::CardNote { .. }
                | Request::CardSession { .. }
                | Request::CardReview { .. }
                | Request::CardCleanup { .. }
                | Request::CardRole { .. }
                | Request::CardEdit { .. }
                | Request::CardPropose { .. }
                | Request::CardSave { .. }
                | Request::Table { .. }
                | Request::Shot { .. }
                | Request::CardAssign { .. }
                | Request::CardComment { .. }
                | Request::BoardSync { .. }
                | Request::ServiceAdd { .. }
                | Request::ServiceList
                | Request::ServiceEnd { .. }
                | Request::Report { .. }
                | Request::Hr { .. }
                | Request::Personal { .. }
                | Request::WebOpen
                | Request::PickFolder { .. }
                | Request::ScheduleAdd { .. }
                | Request::ScheduleList
                | Request::ScheduleRemove { .. }
                | Request::ReadyStart { .. }
                | Request::ReadySkip { .. }
                | Request::Trigger { .. }
                | Request::Ask { .. }
                | Request::Curator { .. }
                | Request::Team { .. }
                | Request::Split { .. }
                | Request::Roles { .. }
                | Request::Hosting { .. }
                | Request::Agents { .. }
                | Request::Shutdown => {}
            }
        }
        all
    }

    fn label(r: Rule) -> &'static str {
        match r {
            Rule::Read => "읽기",
            Rule::Check => "체크",
            Rule::Move => "옮기기",
            Rule::Send => "보내기",
            Rule::Note => "기록",
            Rule::Ask => "질문함",
            Rule::Propose => "제안",
            Rule::Suggest => "조건 제안",
            Rule::Company => "규칙 제안",
            Rule::Tools => "도구",
            Rule::Save => "저장",
            Rule::Table => "표",
            Rule::Shot => "찍기",
            Rule::Deny(_) => "거절",
        }
    }

    #[test]
    fn 화면_말이_영어면_거절_글이_영어고_판정은_같다() {
        use dendra_core::lang::{self, Lang};
        for (r, _) in every_kind() {
            let ko = label(rule(&r));
            let en = lang::with(Lang::En, || label(rule(&r)));
            assert_eq!(ko, en, "{r:?}");
        }
        let Rule::Deny(what) = lang::with(Lang::En, || rule(&Request::WebOpen)) else {
            panic!("웹 화면 열기는 거절");
        };
        assert_eq!(what, "open the web screen");
        let text = lang::with(Lang::En, || deny_text(&Request::WebOpen, 3, what));
        assert!(
            text.starts_with(
                "Inside an agent turn (node 3), Dendra does not open the web screen. The web screen is for \
                 people to open. Inside a turn it accepts only reads"
            ),
            "{text}"
        );
        assert!(text.ends_with("Have a person do it."), "{text}");
        let Rule::Deny(what) = rule(&Request::WebOpen) else {
            panic!("웹 화면 열기는 거절");
        };
        assert!(
            deny_text(&Request::WebOpen, 3, what)
                .starts_with("에이전트 턴(노드 3) 안에서는 웹 화면을 열지 않습니다.")
        );
    }

    #[test]
    fn 턴_안에서는_팀_그림을_고치지_못한다() {
        use dendra_core::proto::team::TeamOp;
        for op in [
            TeamOp::Apply {
                edits: Vec::new(),
                dry: false,
            },
            TeamOp::Apply {
                edits: Vec::new(),
                dry: true,
            },
            TeamOp::NoSuggest,
            TeamOp::KeepLine {
                line: "마감일: 25일".into(),
            },
        ] {
            assert!(matches!(rule(&Request::Team { op }), Rule::Deny(_)));
        }
    }

    #[test]
    fn 턴_안의_요청은_표대로_받거나_거절한다() {
        let all = every_kind();
        let kinds: std::collections::HashSet<_> =
            all.iter().map(|(r, _)| std::mem::discriminant(r)).collect();
        assert_eq!(kinds.len(), all.len(), "같은 종류가 두 번 있다");
        assert_eq!(all.len(), 60, "요청 종류 수가 바뀌었다");
        for (r, want) in &all {
            assert_eq!(label(rule(r)), *want, "{r:?}");
            assert_eq!(sensitive(r), *want != "읽기", "{r:?}");
        }
        let roles = Request::Roles {
            node: None,
            role: None,
            card: Some(1),
        };
        assert_eq!(label(rule(&roles)), "읽기");
        assert!(!sensitive(&roles));
        let end = |yes| Request::ServiceEnd {
            service: "결제".into(),
            feature: None,
            by: "이 대표".into(),
            yes,
        };
        assert_eq!(rule(&end(false)), Rule::Read);
        assert!(matches!(rule(&end(true)), Rule::Deny(_)));
        {
            use dendra_core::board::sync::SyncOp;
            for op in [
                SyncOp::Now,
                SyncOp::On { every: Some(30) },
                SyncOp::Off,
                SyncOp::Watch,
            ] {
                let r = Request::BoardSync { op };
                assert!(
                    matches!(rule(&r), Rule::Deny(w) if w.contains("작업판")),
                    "{r:?}"
                );
                assert!(sensitive(&r));
            }
        }
        {
            use dendra_core::hosting::Host;
            use dendra_core::proto::hosting::HostingOp as H;
            let host = |op| Request::Hosting { op };
            let protect = |yes| H::Protect {
                repo: None,
                owners: vec!["@kim".into()],
                reviews: 0,
                yes,
            };
            assert_eq!(rule(&host(H::Status { check: true })), Rule::Read);
            assert_eq!(rule(&host(protect(false))), Rule::Read);
            assert_eq!(rule(&host(H::Me { role: None })), Rule::Read);
            use dendra_core::hosting::me::PersonRole;
            for r in [PersonRole::Approver, PersonRole::Staff] {
                assert!(
                    matches!(rule(&host(H::Me { role: Some(r) })), Rule::Deny(w) if w.contains("자리")),
                    "{r:?}"
                );
            }
            for op in [
                protect(true),
                H::Create {
                    host: Host::Github,
                    path: "a/b".into(),
                },
                H::Link {
                    host: Host::Gitlab,
                    path: "a/b".into(),
                },
                H::Clone {
                    host: Host::Github,
                    path: "a/b".into(),
                    dest: None,
                    extra: Some("인사".into()),
                },
                H::Sync {
                    repo: None,
                    keep_theirs: false,
                },
                H::Sync {
                    repo: None,
                    keep_theirs: true,
                },
                H::Share {
                    repo: None,
                    title: None,
                },
            ] {
                assert!(matches!(rule(&host(op.clone())), Rule::Deny(_)), "{op:?}");
                assert!(sensitive(&host(op)));
            }
        }
        for op in [
            HrOp::Plan {
                note: None,
                model: None,
                scope: None,
            },
            HrOp::Plan {
                note: None,
                model: None,
                scope: Some("hr".into()),
            },
            HrOp::Decide {
                approve: true,
                items: vec![1],
                by: None,
            },
        ] {
            assert!(matches!(rule(&Request::Hr { op }), Rule::Deny(_)));
        }
        assert!(matches!(
            rule(&Request::Personal {
                op: Op::Show { key: "k".into() }
            }),
            Rule::Deny(_)
        ));
        for op in [
            Op::Copy { keys: vec![] },
            Op::Off { keys: vec![] },
            Op::On { keys: vec![] },
            Op::Approve {
                nos: vec![1],
                by: "x".into(),
            },
            Op::Reject {
                nos: vec![1],
                by: "x".into(),
            },
        ] {
            assert!(matches!(rule(&Request::Personal { op }), Rule::Deny(_)));
        }
        for to in ["완료", "진행", "취소", "대기", "막힘", "없는 상태"] {
            assert_eq!(rule(&mv(to)), Rule::Move, "{to}");
        }
        let a = |op| rule(&Request::Ask { op });
        let (id, value) = (String::from("tone"), String::from("da"));
        assert_eq!(
            a(AskOp::Answer {
                id: id.clone(),
                value: value.clone(),
                by: None,
                agent: false
            }),
            Rule::Ask
        );
        assert_eq!(
            a(AskOp::Propose {
                id,
                value,
                by: None
            }),
            Rule::Ask
        );
        assert!(matches!(
            a(AskOp::Confirm { no: 1, by: None }),
            Rule::Deny(_)
        ));
        assert!(matches!(
            a(AskOp::Reject { no: 1, by: None }),
            Rule::Deny(_)
        ));
        let by = || Some("이 대표".to_string());
        assert_eq!(
            rule(&Request::Curator {
                op: CuratorOp::Allow {
                    what: "오타 고치기".into(),
                    by: by(),
                }
            }),
            Rule::Propose
        );
        let rule_op = Request::Curator {
            op: CuratorOp::Rule {
                text: "'할인' 대신 '혜택'".into(),
                file: None,
                replaces: None,
                by: by(),
                node: Some(99),
                whom: None,
            },
        };
        assert_eq!(rule(&rule_op), Rule::Company);
        assert!(sensitive(&rule_op));
        for op in [
            CuratorOp::Run { by: by() },
            CuratorOp::Decide {
                id: 1,
                approve: true,
                confirm: None,
                by: by(),
            },
            CuratorOp::Undo { id: 1, by: by() },
            CuratorOp::Shorten {
                approve: true,
                shown: "x".into(),
                confirm: None,
                by: by(),
            },
            CuratorOp::Confirm {
                id: 1,
                approve: true,
                confirm: None,
                replaces: None,
                by: by(),
            },
            CuratorOp::Revoke {
                line: 1,
                what: "x".into(),
                by: by(),
            },
        ] {
            let r = Request::Curator { op };
            assert!(matches!(rule(&r), Rule::Deny(_)), "{r:?}");
            assert!(sensitive(&r));
        }
    }

    struct FakeBox;
    impl crate::web::Onboarding for FakeBox {
        fn view(
            &self,
            _: &(dyn Fn(&Request) -> dendra_core::proto::Response + Sync),
        ) -> serde_json::Value {
            serde_json::Value::Null
        }
        fn act(
            &self,
            _: crate::web::OnboardOp,
            _: &(dyn Fn(&Request) -> dendra_core::proto::Response + Sync),
        ) -> Result<serde_json::Value, String> {
            Err("없음".into())
        }
        fn sensitive(&self, id: &str) -> bool {
            !matches!(id, "tone" | "people.0.contact")
        }
    }

    fn sessions(onboarding: bool) -> Sessions {
        let s = Sessions::new(
            dendra_core::store::Store::open_in_memory().unwrap(),
            Box::new(dendra_core::adapter::claude::ClaudeAdapter),
            crate::transcript::Backup::new(std::env::temp_dir().join("dendra 시험 쓰지 않는 사본")),
        );
        if onboarding {
            s.with_onboarding(Some(std::sync::Arc::new(FakeBox)))
        } else {
            s
        }
    }

    #[test]
    fn 턴_안의_질문함_답은_민감한_질문이면_거절하고_적는_쪽은_그_노드다() {
        let s = sessions(true);
        let ask = |id: &str, propose: bool| {
            let (id, value, by) = (
                id.to_string(),
                "값".to_string(),
                Some("이 대표".to_string()),
            );
            Request::Ask {
                op: if propose {
                    AskOp::Propose { id, value, by }
                } else {
                    AskOp::Answer {
                        id,
                        value,
                        by,
                        agent: false,
                    }
                },
            }
        };
        for id in ["tone", "people.0.contact"] {
            let r = guard(&ask(id, false), &s, Some(&[7])).unwrap().unwrap();
            assert_eq!(
                r,
                Request::Ask {
                    op: AskOp::Answer {
                        id: id.into(),
                        value: "값".into(),
                        by: Some("노드 7의 에이전트".into()),
                        agent: true
                    }
                }
            );
        }
        for id in [
            "approver",
            "sys_code_access",
            "external_exception",
            "없는 질문",
        ] {
            let e = guard(&ask(id, false), &s, Some(&[7])).unwrap_err();
            assert!(e.contains("dndr ask propose"), "{e}");
            let r = guard(&ask(id, true), &s, Some(&[7])).unwrap().unwrap();
            assert!(
                matches!(&r, Request::Ask { op: AskOp::Propose { by: Some(b), .. } } if b == "노드 7의 에이전트"),
                "{r:?}"
            );
        }
        for propose in [false, true] {
            let e = guard(&ask(COMPANY_NAME, propose), &s, Some(&[7])).unwrap_err();
            assert!(e.contains("회사 이름 옆의 '고치기'"), "{e}");
            assert!(!e.contains("dndr ask propose"), "{e}");
        }
        assert_eq!(
            guard(&ask(COMPANY_NAME, false), &s, Some(&[])).unwrap(),
            None
        );
        assert_eq!(guard(&ask("approver", false), &s, Some(&[])).unwrap(), None);
        assert!(guard(&ask("tone", false), &s, None).is_err());
        assert_eq!(
            guard(&Request::Ask { op: AskOp::List }, &s, None).unwrap(),
            None
        );
        let e = guard(
            &Request::Ask {
                op: AskOp::Confirm { no: 1, by: None },
            },
            &s,
            Some(&[7]),
        )
        .unwrap_err();
        assert!(e.contains("확인 기다림"), "{e}");
        let bare = sessions(false);
        let e = guard(&ask("tone", false), &bare, Some(&[7])).unwrap_err();
        assert!(!e.contains("  "), "{e:?}");
        let e = guard(&ask("approver", false), &s, Some(&[7])).unwrap_err();
        assert!(!e.contains("  "), "{e:?}");
        for op in [
            AskOp::List,
            AskOp::Confirm { no: 1, by: None },
            AskOp::Reject { no: 1, by: None },
        ] {
            assert!(super::ask(&s, &[7], &op).is_err(), "{op:?}");
        }
    }

    #[test]
    fn 턴_안에서는_일하는_에이전트를_바꾸지_못한다() {
        use dendra_core::agent::Side;
        for op in [
            AgentsOp::Pick {
                node: Some(1),
                card: None,
                side: Some(Side::Codex),
            },
            AgentsOp::Pick {
                node: None,
                card: Some(1),
                side: None,
            },
            AgentsOp::Fresh {
                card: 1,
                side: Side::Codex,
            },
            AgentsOp::Company {
                default: Some(Side::Codex),
                other_reviews: false,
            },
        ] {
            let r = Request::Agents { op };
            assert!(matches!(rule(&r), Rule::Deny(_)), "{r:?}");
            assert!(sensitive(&r), "{r:?}");
        }
    }

    #[test]
    fn 턴_안에서는_폴더_고르기_창을_거절한다() {
        use dendra_core::proto::FolderPurpose;
        let s = sessions(false);
        for purpose in [
            FolderPurpose::New,
            FolderPurpose::Knowledge,
            FolderPurpose::Repo,
        ] {
            let r = Request::PickFolder {
                purpose,
                start: Some(r"C:\가 나\다".into()),
            };
            let e = guard(&r, &s, Some(&[7])).unwrap_err();
            assert!(
                e.starts_with("에이전트 턴(노드 7) 안에서는 폴더 고르기 창을 띄우지 않습니다."),
                "{e}"
            );
            assert!(e.contains("사람이 웹 화면에서 고릅니다"), "{e}");
            assert!(guard(&r, &s, None).is_err());
            assert_eq!(guard(&r, &s, Some(&[])).unwrap(), None);
        }
    }

    #[test]
    fn 회사_규칙_제안은_사람이_직접_보낸_턴에서만_받는다() {
        let s = sessions(false);
        let r = Request::Curator {
            op: CuratorOp::Rule {
                text: "끝에 '골목커피 드림'을 붙인다".into(),
                file: Some("company/style/README.md".into()),
                replaces: None,
                by: Some("대표".into()),
                node: Some(3),
                whom: None,
            },
        };
        for chain in [&[7_i64][..], &[7, 8][..]] {
            let e = guard(&r, &s, Some(chain)).unwrap_err();
            assert!(e.starts_with("회사 규칙 제안을 올리지 않았습니다."), "{e}");
            assert!(
                e.contains("사람이 이 대화에 직접 쓴 메시지로 시작되지 않았습니다"),
                "{e}"
            );
        }
        assert!(guard(&r, &s, None).is_err());
        assert_eq!(
            guard(&r, &s, Some(&[])).unwrap(),
            Some(Request::Curator {
                op: CuratorOp::Rule {
                    text: "끝에 '골목커피 드림'을 붙인다".into(),
                    file: Some("company/style/README.md".into()),
                    replaces: None,
                    by: Some("대표".into()),
                    node: None,
                    whom: None,
                },
            })
        );
        let plain = Request::Curator {
            op: CuratorOp::Rule {
                text: "끝에 '골목커피 드림'을 붙인다".into(),
                file: None,
                replaces: None,
                by: None,
                node: None,
                whom: None,
            },
        };
        assert_eq!(guard(&plain, &s, Some(&[])).unwrap(), None);
    }

    #[test]
    fn 수첩은_턴_안에서_올리기만_받는다() {
        let s = sessions(false);
        let pairs = vec![("전화".to_string(), "02-123-4567".to_string())];
        let fact = |node| Request::Curator {
            op: CuratorOp::Fact {
                pairs: pairs.clone(),
                tried: Vec::new(),
                by: Some("대표".into()),
                node,
                company: false,
                team: false,
            },
        };
        for chain in [&[7_i64][..], &[7, 8][..]] {
            let e = guard(&fact(None), &s, Some(chain)).unwrap_err();
            assert!(e.starts_with("회사 수첩에 올리지 않았습니다."), "{e}");
        }
        assert!(guard(&fact(None), &s, None).is_err());
        s.test_asked(7, "우리 전화 02-123-4567이야");
        let Some(Request::Curator {
            op: CuratorOp::Fact { by, node, .. },
        }) = guard(&fact(Some(99)), &s, Some(&[7])).unwrap()
        else {
            panic!("fact");
        };
        assert_eq!(node, Some(7));
        assert_ne!(by.as_deref(), Some("대표"));
        assert_eq!(
            guard(&fact(Some(99)), &s, Some(&[])).unwrap(),
            Some(fact(None))
        );
        for op in [
            CuratorOp::FactsAccept {
                id: 1,
                shown: Vec::new(),
                picks: Vec::new(),
                by: None,
            },
            CuratorOp::FactsFill {
                lines: Vec::new(),
                by: None,
            },
            CuratorOp::FactEdit {
                old: None,
                name: "전화".into(),
                value: Some("1".into()),
                tried: false,
                by: None,
                owner: None,
            },
            CuratorOp::Confirm {
                id: 1,
                approve: true,
                replaces: None,
                confirm: None,
                by: None,
            },
        ] {
            let r = Request::Curator { op };
            assert!(matches!(rule(&r), Rule::Deny(_)), "{r:?}");
            assert!(guard(&r, &s, Some(&[7])).is_err());
        }
    }
}

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use dendra_core::adapter::{Adapter, AuthKind, AuthUse, AuthWant, TurnOptions, env_present};
use dendra_core::agent::{self, Absent, COMPANY_FILE, Can, Choice, Facts, Side, choose};
use dendra_core::lang;
use dendra_core::proto::Response;
use dendra_core::proto::agents::{AgentsOp, AgentsView, Now, State};
use dendra_core::store::{NewNode, Node};
use dendra_core::{t, t_in};

use crate::session::{Sessions, lock};

pub type Absents = [Option<Absent>; 2];

pub type Look = dyn Fn() -> Absents + Send + Sync;

const FRESH: Duration = Duration::from_secs(60);
const STALE: Duration = Duration::from_secs(600);

pub(crate) struct Both {
    pub(crate) codex: Box<dyn Adapter>,
    look: Arc<Look>,
    seen: Arc<Mutex<Seen>>,
    first: Mutex<()>,
}

static CHANGED: AtomicU64 = AtomicU64::new(0);

pub(crate) fn forget() {
    CHANGED.fetch_add(1, Ordering::SeqCst);
}

#[derive(Default)]
struct Seen {
    at: Option<Instant>,
    turn: u64,
    got: Absents,
    looking: bool,
}

impl Both {
    pub(crate) fn new(codex: Box<dyn Adapter>, look: Box<Look>) -> Both {
        Both {
            codex,
            look: look.into(),
            seen: Arc::default(),
            first: Mutex::new(()),
        }
    }

    fn absents(&self) -> Absents {
        let turn = CHANGED.load(Ordering::SeqCst);
        let age = |s: &Seen| s.at.filter(|_| s.turn == turn).map(|t| t.elapsed());
        {
            let mut s = lock(&self.seen);
            match age(&s) {
                Some(a) if a < FRESH => return s.got,
                Some(a) if a < STALE => {
                    if !s.looking {
                        s.looking = true;
                        let (look, seen) = (Arc::clone(&self.look), Arc::clone(&self.seen));
                        std::thread::spawn(move || {
                            let got = look();
                            *lock(&seen) = Seen {
                                at: Some(Instant::now()),
                                turn,
                                got,
                                looking: false,
                            };
                        });
                    }
                    return s.got;
                }
                _ => {}
            }
        }
        let _one = lock(&self.first);
        {
            let s = lock(&self.seen);
            if age(&s).is_some_and(|a| a < FRESH) {
                return s.got;
            }
        }
        let got = (self.look)();
        *lock(&self.seen) = Seen {
            at: Some(Instant::now()),
            turn,
            got,
            looking: false,
        };
        got
    }
}

pub(crate) fn look_here() -> Absents {
    use dendra_core::adapter::{claude, codex};
    let found = [claude::resolve_exe().ok(), codex::resolve_exe().ok()];
    let [Some(c), Some(x)] = &found else {
        return found.map(|e| e.is_none().then_some(Absent::NotInstalled));
    };
    let logged_out = |side: Side, exe: &Path| {
        let by_key = match side {
            Side::Claude => claude::ClaudeAdapter.auth(AuthWant::Inherit, &env_present),
            Side::Codex => codex::CodexAdapter::default().auth(AuthWant::Inherit, &env_present),
        }
        .is_ok_and(|a| a.kind != AuthKind::Login || a.env.is_some());
        if by_key {
            return None;
        }
        let args = crate::install::status_args(side.id()).unwrap_or_default();
        (crate::ready::login(&crate::ready::System, exe, args) == Some(false))
            .then_some(Absent::LoggedOut)
    };
    std::thread::scope(|s| {
        let c = s.spawn(|| logged_out(Side::Claude, c));
        let x = logged_out(Side::Codex, x);
        [c.join().unwrap_or_default(), x]
    })
}

const PICK_KEY: &str = "agent_pick:";
const WHY_KEY: &str = "agent_why:";

impl Sessions {
    pub fn with_codex(mut self, codex: Box<dyn Adapter>, look: Box<Look>) -> Self {
        self.both = Some(Both::new(codex, look));
        self
    }

    pub(crate) fn two_agents(&self) -> bool {
        let repo = self.knowledge_repo().ok().flatten();
        self.both
            .as_ref()
            .is_some_and(|b| self.absents(b, repo.as_deref()).iter().all(Option::is_none))
    }

    fn absents(&self, both: &Both, repo: Option<&Path>) -> Absents {
        let mut a = both.absents();
        if a[0] == Some(Absent::LoggedOut)
            && repo.is_some_and(dendra_core::personal::company_signs_in)
        {
            a[0] = None;
        }
        a
    }

    pub(crate) fn adapter_of(&self, provider: &str) -> Option<&dyn Adapter> {
        std::iter::once(&self.adapter)
            .chain(self.both.iter().map(|b| &b.codex))
            .map(AsRef::as_ref)
            .find(|a| a.provider() == provider)
    }

    pub(crate) fn auth_to(
        &self,
        node_id: i64,
        options: &TurnOptions,
        want: AuthWant,
    ) -> Result<AuthUse, String> {
        let side = self.decide(node_id, options)?.map(|c| c.side);
        side.and_then(|s| self.adapter_of(s.id()))
            .unwrap_or(self.adapter.as_ref())
            .auth(want, &env_present)
    }

    pub(crate) fn decide(
        &self,
        node_id: i64,
        options: &TurnOptions,
    ) -> Result<Option<Choice>, String> {
        let Some(both) = &self.both else {
            return Ok(None);
        };
        let (node, started) = {
            let st = self.store();
            let node = st
                .get_node(node_id)?
                .ok_or_else(|| t!("노드 {n}이 없습니다.", n = node_id))?;
            (node, st.session_started(node_id)?)
        };
        let repo = self.knowledge_repo()?;
        let law = self.role_law(node_id, repo.as_deref());
        let side = node.provider.as_deref().and_then(Side::parse);
        let going = side.filter(|_| started || node.fork_point.is_some());
        let mut f = Facts {
            going,
            role: law.agent(),
            ..Facts::default()
        };
        if going.is_none() {
            f.picked = self.picked(node_id)?;
            let company = repo.as_deref().map(agent::company).unwrap_or_default();
            f.company = company.default;
            if company.other_reviews && law.is_review() {
                f.worked = crate::cards::reviewed_side(self, node_id);
            }
            let [c, x] = self.absents(both, repo.as_deref());
            f.claude.absent = c;
            f.codex.absent = x;
        }
        self.fill_unfit(
            &mut f,
            repo.as_deref(),
            node.cwd.as_deref(),
            law.grants,
            options,
        );
        choose(&f).map(Some)
    }

    fn fill_unfit(
        &self,
        f: &mut Facts,
        repo: Option<&Path>,
        cwd: Option<&str>,
        grants: dendra_core::law::Grants,
        options: &TurnOptions,
    ) {
        if let Some(m) = options
            .model
            .as_deref()
            .filter(|m| Side::of_model(m) == Some(Side::Codex))
        {
            f.claude.unfit = Some(t!("고른 모델({model})은 Codex 것입니다", model = m));
        }
        let no_codex =
            f.going == Some(Side::Claude) || f.codex.absent.is_some() && f.claude.absent.is_none();
        if no_codex {
            return;
        }
        f.codex.unfit = dendra_core::personal::codex_unfit(
            self.data_dir().unwrap_or(Path::new("")),
            repo,
            cwd.map(Path::new),
            grants,
            options,
        );
    }

    pub(crate) fn same_side(&self, node_id: i64, options: &TurnOptions) -> Result<(), String> {
        let Some(own) = self.decide(node_id, &TurnOptions::default())? else {
            return Ok(());
        };
        let asked = self.decide(node_id, options)?.map_or(own.side, |c| c.side);
        if asked == own.side {
            return Ok(());
        }
        Err(t!(
            "에이전트 턴 안에서 노드 {node}에 보낸 것을 받지 않았습니다. 그 대화는 아직 시작하지 않았고 {own}이(가) 맡기로 \
             정해져 있는데, 준 모델이나 비용 상한대로면 {asked}이(가) 하게 됩니다. 일하는 에이전트는 사람만 바꿉니다. 그 선택 \
             사항 없이 보내거나 사람이 보내십시오.",
            node = node_id,
            own = own.side.shown(),
            asked = asked.shown()
        ))
    }

    pub(crate) fn settle(
        &self,
        node_id: i64,
        options: &TurnOptions,
    ) -> Result<Option<Choice>, String> {
        self.settle_as(node_id, options, false)
    }

    pub(crate) fn settle_as(
        &self,
        node_id: i64,
        options: &TurnOptions,
        mine: bool,
    ) -> Result<Option<Choice>, String> {
        let Some(c) = self.decide(node_id, options)? else {
            return Ok(None);
        };
        if c.why == agent::Why::Going {
            return Ok(Some(c));
        }
        let st = self.store();
        if !mine && self.is_running(node_id) {
            return Ok(Some(c));
        }
        if st.set_provider(node_id, c.side.id())? {
            let v = serde_json::to_string(&c).map_err(|e| e.to_string())?;
            st.set_setting(&format!("{WHY_KEY}{node_id}"), &v)?;
        }
        Ok(Some(c))
    }

    fn picked(&self, node_id: i64) -> Result<Option<Side>, String> {
        Ok(self
            .store()
            .setting(&format!("{PICK_KEY}{node_id}"))?
            .as_deref()
            .and_then(Side::parse))
    }
}

pub(crate) fn handle(sessions: &Sessions, op: &AgentsOp) -> Response {
    let r = match op {
        AgentsOp::Show { node, card } => view(sessions, *node, *card),
        AgentsOp::Pick { node, card, side } => pick(sessions, *node, *card, *side),
        AgentsOp::Fresh { card, side } => fresh(sessions, *card, *side),
        AgentsOp::Company {
            default,
            other_reviews,
        } => set_company(
            sessions,
            agent::Company {
                default: *default,
                other_reviews: *other_reviews,
            },
        ),
    };
    match r {
        Ok(v) => Response::Agents { view: Box::new(v) },
        Err(message) => Response::Error { message },
    }
}

fn view(sessions: &Sessions, node: Option<i64>, card: Option<u32>) -> Result<AgentsView, String> {
    let Some(both) = &sessions.both else {
        return Ok(AgentsView::default());
    };
    let repo = sessions.knowledge_repo()?;
    let absents = sessions.absents(both, repo.as_deref());
    let company = repo.as_deref().map(agent::company).unwrap_or_default();
    let staff = sessions
        .data_dir()
        .is_some_and(dendra_core::hosting::me::is_staff);
    let now = match (node, card) {
        (Some(n), _) => Some(now_of(sessions, n)?),
        (None, Some(c)) => {
            let card = crate::cards::card(sessions, c)?;
            Some(match crate::cards::work_node(sessions, &card)? {
                Some(n) if n.native_session_id.is_some() => {
                    let mut now = now_of(sessions, n.id)?;
                    now.can_move = now.started
                        && now.side.is_some_and(|s| {
                            crate::cards::place_beside(sessions, &card)
                                .and_then(|(top, cwd)| sessions.could(&top, &cwd, s.other()))
                                .is_ok()
                        });
                    now
                }
                _ => soon(sessions, both, &card)?,
            })
        }
        (None, None) => None,
    };
    Ok(AgentsView {
        both: absents.iter().all(|a| *a != Some(Absent::NotInstalled)),
        agents: Side::ALL
            .into_iter()
            .zip(absents)
            .map(|(side, absent)| State {
                side,
                absent,
                text: absent.map(|a| a.text().to_string()),
            })
            .collect(),
        company,
        can_set: repo.is_some() && !staff,
        staff,
        now,
    })
}

fn now_with(node: Option<i64>, c: Result<Choice, String>, started: bool) -> Now {
    let (choice, refused) = match c {
        Ok(c) => (Some(c), None),
        Err(e) => (None, Some(e)),
    };
    Now {
        node,
        side: choice.as_ref().map(|c| c.side),
        why: choice.as_ref().map(Choice::text),
        told: choice.as_ref().is_some_and(|c| c.instead.is_some()),
        refused,
        started,
        picked: None,
        can_move: false,
    }
}

fn now_of(sessions: &Sessions, node_id: i64) -> Result<Now, String> {
    let (node, started, kept) = {
        let st = sessions.store();
        let node = st
            .get_node(node_id)?
            .ok_or_else(|| t!("노드 {n}이 없습니다.", n = node_id))?;
        let kept = st
            .setting(&format!("{WHY_KEY}{node_id}"))?
            .and_then(|v| serde_json::from_str::<Choice>(&v).ok());
        let started = st.session_started(node_id)? || sessions.is_running(node_id);
        (node, started, kept)
    };
    let side = node.provider.as_deref().and_then(Side::parse);
    let fixed = started || node.fork_point.is_some();
    let mut now = match side.filter(|_| fixed) {
        Some(side) => {
            let c = kept.filter(|c| c.side == side).unwrap_or(Choice {
                side,
                why: agent::Why::Going,
                name: None,
                instead: None,
            });
            now_with(Some(node_id), Ok(c), true)
        }
        None => match sessions.decide(node_id, &TurnOptions::default()) {
            Ok(Some(c)) => now_with(Some(node_id), Ok(c), false),
            Ok(None) => Now::default(),
            Err(e) => now_with(Some(node_id), Err(e), false),
        },
    };
    now.picked = sessions.picked(node_id)?;
    Ok(now)
}

fn soon(sessions: &Sessions, both: &Both, card: &dendra_core::board::Card) -> Result<Now, String> {
    use dendra_core::law::NodeLaw;
    let repo = sessions.knowledge_repo()?;
    let names: Vec<String> = card
        .role
        .iter()
        .filter(|r| !r.trim().is_empty())
        .cloned()
        .collect();
    let law = repo
        .as_deref()
        .and_then(|r| NodeLaw::of(r, &names))
        .unwrap_or_else(NodeLaw::no_role);
    let company = repo.as_deref().map(agent::company).unwrap_or_default();
    let [c, x] = sessions.absents(both, repo.as_deref());
    let mut f = Facts {
        role: law.agent(),
        company: company.default,
        claude: Can {
            absent: c,
            unfit: None,
        },
        codex: Can {
            absent: x,
            unfit: None,
        },
        ..Facts::default()
    };
    let has_code = match &card.service {
        Some(s) => sessions.store().services()?.iter().any(|v| v.name == *s),
        None => false,
    };
    let place = repo.as_deref().and_then(Path::to_str).filter(|_| !has_code);
    sessions.fill_unfit(
        &mut f,
        repo.as_deref(),
        place,
        law.grants,
        &TurnOptions::default(),
    );
    Ok(now_with(None, choose(&f), false))
}

fn pick(
    sessions: &Sessions,
    node: Option<i64>,
    card: Option<u32>,
    side: Option<Side>,
) -> Result<AgentsView, String> {
    let id = match (node, card) {
        (Some(n), _) => n,
        (None, Some(c)) => crate::cards::ensure_card_session(sessions, c)?.id,
        (None, None) => return Err(t!("카드나 노드를 주십시오.").into()),
    };
    {
        let st = sessions.store();
        if sessions.is_running(id) {
            return Err(crate::session::busy(id));
        }
        let n = st
            .get_node(id)?
            .ok_or_else(|| t!("노드 {n}이 없습니다.", n = id))?;
        if st.session_started(id)? || n.fork_point.is_some() {
            return Err(t!(
                "이미 시작한 대화는 에이전트를 바꿀 수 없습니다. 카드에서 다른 에이전트로 새 대화를 여십시오."
            )
            .into());
        }
        let key = format!("{PICK_KEY}{id}");
        match side {
            Some(s) => st.set_setting(&key, s.id())?,
            None => st.remove_setting(&key)?,
        }
    }
    let _ = sessions.settle(id, &TurnOptions::default());
    sessions.notify_change();
    view(sessions, Some(id), None)
}

fn fresh(sessions: &Sessions, number: u32, side: Side) -> Result<AgentsView, String> {
    if sessions.both.is_none() {
        return Err(t!("에이전트가 하나뿐이라 바꿀 수 없습니다.").into());
    }
    let card = crate::cards::card(sessions, number)?;
    let begun = match crate::cards::work_node(sessions, &card)? {
        Some(n) => sessions.store().session_started(n.id)?,
        None => false,
    };
    if !begun {
        return pick(sessions, None, Some(number), Some(side));
    }
    let node = crate::cards::new_work_session(sessions, number, side)?;
    sessions.notify_change();
    view(sessions, Some(node.id), None)
}

impl Sessions {
    pub(crate) fn could(&self, top: &Node, cwd: &str, side: Side) -> Result<(), String> {
        let Some(both) = &self.both else {
            return Ok(());
        };
        let repo = self.knowledge_repo()?;
        let law = self.role_law(top.id, repo.as_deref());
        let mut f = Facts {
            picked: Some(side),
            ..Facts::default()
        };
        [f.claude.absent, f.codex.absent] = self.absents(both, repo.as_deref());
        self.fill_unfit(
            &mut f,
            repo.as_deref(),
            Some(cwd),
            law.grants,
            &TurnOptions::default(),
        );
        match choose(&f)? {
            c if c.side == side => Ok(()),
            c => Err(t!(
                "{agent}(으)로 새 대화를 열지 않았습니다: {why}",
                agent = side.shown(),
                why = c.instead.map(|i| i.reason).unwrap_or_default()
            )),
        }
    }

    pub(crate) fn start_beside(
        &self,
        top: &Node,
        title: &str,
        cwd: &str,
        side: Side,
    ) -> Result<Node, String> {
        let node = self.store().add_node(&NewNode {
            parent_id: Some(top.id),
            kind: "card".into(),
            title: title.to_string(),
        })?;
        self.store()
            .set_setting(&format!("{PICK_KEY}{}", node.id), side.id())?;
        self.start(node.id, cwd)
    }
}

fn set_company(sessions: &Sessions, new: agent::Company) -> Result<AgentsView, String> {
    if sessions
        .data_dir()
        .is_some_and(dendra_core::hosting::me::is_staff)
    {
        return Err(dendra_core::hosting::words::staff_cannot_approve());
    }
    let repo = sessions.knowledge_repo()?.ok_or(t!(
        "연결한 회사 지식 저장소가 없습니다. `dndr connect <경로>`로 연결하십시오."
    ))?;
    {
        let _g = crate::cards::board_lock();
        let path = repo.join(dendra_core::paths::native(COMPANY_FILE));
        let old = match std::fs::read_to_string(&path) {
            Ok(t) => Some(t),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => {
                return Err(t!(
                    "파일을 읽지 못했습니다: {path}: {e}",
                    path = COMPANY_FILE,
                    e = e
                ));
            }
        };
        let l = lang::repo(&repo);
        let text = agent::company_text(l, old.as_deref(), &new);
        if old.as_deref() != Some(text.as_str()) {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
            }
            dendra_core::personal::store::write_atomic(&path, text.as_bytes())?;
            dendra_core::board::git::commit_paths(
                &repo,
                &[COMPANY_FILE.to_string()],
                t_in!(l, "일하는 에이전트의 회사 설정을 바꿈"),
            )?;
        }
    }
    sessions.notify_change();
    view(sessions, None, None)
}

#[cfg(test)]
mod tests;

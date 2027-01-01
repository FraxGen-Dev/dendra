use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::time::{Duration, Instant};

use dendra_core::adapter::{AuthKind, AuthWant, TurnOptions, UNATTENDED_MODES};
use dendra_core::board::handoff::usd_cents;
use dendra_core::board::one_line;
use dendra_core::proto::{Request, Response};
use dendra_core::store::{NewReadyRun, NewSchedule, ReadyRun, Schedule};
use dendra_core::{t, t_in};

use crate::session::{RunBy, Sessions};

pub const TICK: Duration = Duration::from_secs(15);

pub const MIN_EVERY_MINUTES: i64 = 10;

pub fn login_waits() -> &'static str {
    t!(
        "구독 로그인으로는 사람 없이 시작하지 않습니다. 예약과 넘기기는 준비만 하고 \
         \"시작 기다림\"으로 올립니다. 웹 화면에서 누르거나 `dndr schedule start <준비 번호>`로 시작하십시오. \
         API 키(`ANTHROPIC_API_KEY`)나 회사의 클라우드 사업자 설정이면 사람 없이 돕니다."
    )
}

#[derive(Debug)]
pub struct Job {
    pub reserved: Option<u64>,
    pub node_id: i64,
    pub message: String,
    pub options: TurnOptions,
    pub by: RunBy,
    pub after: After,
    pub slot: Option<crate::session::Slot>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum After {
    Nothing,
    Schedule(i64),
    Ready {
        id: i64,
        schedule: Option<i64>,
        card: Option<u32>,
    },
}

pub type Queue = Sender<Job>;

pub fn start(sessions: Arc<Sessions>, tick: Duration) {
    let (tx, rx) = channel::<Job>();
    sessions.set_queue(tx);
    recover(&sessions);
    std::thread::spawn(move || worker(sessions, rx, tick));
}

fn worker(sessions: Arc<Sessions>, rx: Receiver<Job>, tick: Duration) {
    let mut last = Instant::now() - tick;
    loop {
        if last.elapsed() >= tick {
            last = Instant::now();
            due(&sessions);
            crate::curator::tick(&sessions);
            crate::hr::again::tick(&sessions);
            crate::cards::retry_unrecorded(&sessions);
        }
        let wait = tick.saturating_sub(last.elapsed());
        match rx.recv_timeout(wait) {
            Ok(job) => spawn_job(&sessions, job),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

fn company_key(kind: &str, id: i64) -> String {
    format!("{kind}_company\u{1f}{id}")
}

fn company_now(sessions: &Sessions) -> Option<String> {
    let repo = sessions.knowledge_repo().ok().flatten()?;
    crate::board_sync::company_of(&repo)
}

fn note_company(sessions: &Sessions, kind: &str, id: i64) {
    if let Some(c) = company_now(sessions) {
        let _ = sessions.store().set_setting(&company_key(kind, id), &c);
    }
}

fn of_other_company(sessions: &Sessions, kind: &str, id: i64) -> bool {
    let had = sessions
        .store()
        .setting(&company_key(kind, id))
        .ok()
        .flatten();
    matches!((had, company_now(sessions)), (Some(a), Some(b)) if a != b)
}

fn recover(sessions: &Sessions) {
    let lost = sessions.store().ready_never_ran().unwrap_or_default();
    for r in lost {
        let why = t!("시작하기 전에 데몬이 끝났습니다.");
        if let (Some(card), "handoff") = (r.card, r.source.as_str())
            && let Err(e) = crate::handoff::unbegin(sessions, card, why)
        {
            eprintln!(
                "dndr daemon: {}",
                t!(
                    "카드 {card}을(를) 대기로 되돌리지 못했다: {e}",
                    card = format!("{card:03}"),
                    e = e
                )
            );
        }
        if let Err(e) = crate::delegate::reopen_ready(sessions, r.id, why) {
            eprintln!(
                "dndr daemon: {}",
                t!(
                    "시작 기다림 {id}을(를) 되돌리지 못했다: {e}",
                    id = r.id,
                    e = e
                )
            );
        }
    }
    let old = sessions.store().schedules().unwrap_or_default();
    for s in old {
        let known = sessions.store().setting(&company_key("schedule", s.id));
        if matches!(known, Ok(None)) {
            note_company(sessions, "schedule", s.id);
        }
    }
}

fn due(sessions: &Arc<Sessions>) {
    let taken = {
        let mut st = sessions.store();
        st.take_due_schedules()
    };
    match taken {
        Ok(list) => {
            if list.is_empty() {
                return;
            }
            let limits = schedule_limits(sessions);
            for s in list {
                if of_other_company(sessions, "schedule", s.id) {
                    let why = t!("돌리지 않음: 다른 회사에서 건 예약이다");
                    if let Err(e) = sessions.store().schedule_ran(s.id, why, None) {
                        eprintln!(
                            "dndr daemon: {}",
                            t!("예약 {id}의 결과를 적지 못했다: {e}", id = s.id, e = e)
                        );
                    }
                    continue;
                }
                let mut job = schedule_job(&s);
                let want = *job
                    .options
                    .max_budget_cents
                    .get_or_insert(limits.per_run_cents);
                match sessions.auth_to(job.node_id, &job.options, job.by.auth) {
                    Ok(a) if a.kind == AuthKind::Login => prepare_schedule(sessions, &s, job),
                    _ => match reserve_schedule(sessions, &limits, want) {
                        Ok(cents) => {
                            job.options.max_budget_cents = Some(cents);
                            job.reserved = Some(cents);
                            spawn_job(sessions, job)
                        }
                        Err(why) => {
                            eprintln!(
                                "dndr daemon: {}",
                                t!("예약 {id}: {why}", id = s.id, why = why)
                            );
                            if let Err(e) = sessions.store().schedule_ran(s.id, &why, None) {
                                eprintln!(
                                    "dndr daemon: {}",
                                    t!("예약 {id}의 결과를 적지 못했다: {e}", id = s.id, e = e)
                                );
                            }
                        }
                    },
                }
            }
        }
        Err(e) => eprintln!(
            "dndr daemon: {}",
            t!("예약을 읽지 못했다(다음에 다시 본다): {e}", e = e)
        ),
    }
}

pub(crate) fn schedule_limits(
    sessions: &Sessions,
) -> dendra_core::board::unattended::ScheduleLimits {
    sessions
        .knowledge_repo()
        .ok()
        .flatten()
        .map(|r| dendra_core::board::unattended::schedule_limits(&r))
        .unwrap_or_default()
}

pub(crate) fn reserve_schedule(
    sessions: &Sessions,
    limits: &dendra_core::board::unattended::ScheduleLimits,
    want: u64,
) -> Result<u64, String> {
    use std::sync::atomic::Ordering::SeqCst;
    let _g = crate::session::lock(&sessions.caps);
    let (done, spent) = sessions.store().cause_last_day("schedule")?;
    let pending = sessions.schedules_pending.load(SeqCst);
    let held = sessions.schedules_cents.load(SeqCst);
    let left = left_cents(limits.per_day_cents, spent, held);
    if done + pending >= limits.per_day {
        return Err(t!(
            "돌리지 않음: 최근 24시간 사람 없는 예약이 {n}번으로 하루 상한 {max}번에 닿았다(company/rules/unattended.md의 \
             \"하루 예약 횟수\")",
            n = done + pending,
            max = limits.per_day
        ));
    }
    if too_little(left, want) {
        return Err(t!(
            "돌리지 않음: 최근 24시간 사람 없는 예약 비용 ${spent}이(가) 하루 상한 ${max}에 닿았다 \
             (company/rules/unattended.md의 \"하루 예약 비용(USD)\")",
            spent = format!("{:.2}", spent + held as f64 / 100.0),
            max = format!("{:.2}", limits.per_day_cents as f64 / 100.0)
        ));
    }
    let cents = want.min(left);
    sessions.schedules_pending.fetch_add(1, SeqCst);
    sessions.schedules_cents.fetch_add(cents, SeqCst);
    Ok(cents)
}

fn left_cents(per_day: u64, spent: f64, held: u64) -> u64 {
    let spent = (spent * 100.0).ceil().max(0.0) as u64;
    per_day.saturating_sub(spent).saturating_sub(held)
}

fn too_little(left: u64, want: u64) -> bool {
    left == 0 || left < want.min(10)
}

fn give_back(
    count: &std::sync::atomic::AtomicU32,
    held: &std::sync::atomic::AtomicU64,
    cents: u64,
) {
    use std::sync::atomic::Ordering::SeqCst;
    let _ = count.try_update(SeqCst, SeqCst, |n| n.checked_sub(1));
    let _ = held.try_update(SeqCst, SeqCst, |n| Some(n.saturating_sub(cents)));
}

pub(crate) fn release_schedule(sessions: &Sessions, cents: u64) {
    give_back(
        &sessions.schedules_pending,
        &sessions.schedules_cents,
        cents,
    );
}

pub fn schedule_job(s: &Schedule) -> Job {
    Job {
        reserved: None,
        node_id: s.node_id,
        message: s.message.clone(),
        options: TurnOptions {
            model: s.model.clone(),
            permission_mode: Some(s.permission_mode.clone()),
            no_prompts: true,
            max_budget_cents: s.max_budget_cents.and_then(|c| u64::try_from(c).ok()),
            ..TurnOptions::default()
        },
        by: RunBy {
            cause: "schedule",
            cause_ref: Some(t!("예약 {id}", id = s.id)),
            auth: if s.auth == "api_key" {
                AuthWant::ApiKey
            } else {
                AuthWant::Login
            },
            requester: Some(s.created_by.clone()),
            via: Vec::new(),
            slot: None,
            tree: None,
        },
        after: After::Schedule(s.id),
        slot: None,
    }
}

fn prepare_schedule(sessions: &Sessions, s: &Schedule, job: Job) {
    let r = (|| -> Result<String, String> {
        let waiting = sessions
            .store()
            .ready_list(true)?
            .into_iter()
            .find(|r| r.schedule_id == Some(s.id));
        if let Some(w) = waiting {
            return Ok(t!(
                "시작 기다림(준비 {id}이 아직 기다려 더 쌓지 않음)",
                id = w.id
            ));
        }
        let r = prepare(
            sessions,
            &NewReadyRun {
                node_id: job.node_id,
                card: s.card,
                message: job.message,
                options: job.options,
                auth: "login".into(),
                source: "schedule".into(),
                source_ref: t!("예약 {id}", id = s.id),
                schedule_id: Some(s.id),
            },
        )?;
        Ok(t!("시작 기다림(준비 {id})", id = r.id))
    })();
    let outcome = r.unwrap_or_else(|e| short(&t!("준비하지 못함: {e}", e = e)));
    eprintln!(
        "dndr daemon: {}",
        t!("예약 {id}: {outcome}", id = s.id, outcome = outcome)
    );
    if let Err(e) = sessions.store().schedule_ran(s.id, &outcome, None) {
        eprintln!(
            "dndr daemon: {}",
            t!("예약 {id}의 결과를 적지 못했다: {e}", id = s.id, e = e)
        );
    }
}

pub(crate) fn prepare(sessions: &Sessions, n: &NewReadyRun) -> Result<ReadyRun, String> {
    let r = sessions.store().add_ready(n)?;
    if n.card.is_some() {
        note_company(sessions, "ready", r.id);
    }
    if let Some(card) = n.card {
        let noted = crate::cards::open(sessions).and_then(|(board, today)| {
            let rl = dendra_core::lang::repo(board.root());
            let text = t_in!(
                rl,
                "시작 기다림(준비 {id}): {src}이(가) 구독 로그인이라 준비만 했다. 사람이 웹 화면에서 누르거나 \
                 `dndr schedule start {id}`로 시작한다.",
                id = r.id,
                src = n.source_ref
            );
            let _g = crate::cards::board_lock();
            board
                .note(card, &text, t_in!(rl, "시작 기다림"), &today)
                .map(|_| ())
        });
        if let Err(e) = noted {
            eprintln!(
                "dndr daemon: {}",
                t!(
                    "카드 {card}에 시작 기다림을 적지 못했다: {e}",
                    card = format!("{card:03}"),
                    e = e
                )
            );
        }
    }
    Ok(r)
}

fn start_ready(sessions: &Sessions, id: i64, by: Option<&str>) -> Result<Response, String> {
    let _g = crate::session::lock(&sessions.ready_lock);
    let r = sessions
        .store()
        .ready(id)?
        .ok_or_else(|| t!("시작 기다림 {id}이(가) 없습니다.", id = id))?;
    if r.state != "waiting" {
        return Err(t!(
            "시작 기다림 {id}은(는) 이미 정해졌습니다({state}, {by}).",
            id = id,
            state = r.state,
            by = r.decided_by.unwrap_or_default()
        ));
    }
    if of_other_company(sessions, "ready", id) {
        return Err(t!(
            "시작 기다림 {id}은(는) 다른 회사의 일입니다. 그 회사를 다시 연결한 뒤 시작하십시오.",
            id = id
        ));
    }
    let by = match by {
        Some(b) => one_line(t!("시작한 사람"), b)?,
        None => sessions.me_name(),
    };
    let mut options = r.options.clone();
    let mut notices = Vec::new();
    let message = if crate::curator::is_ready(&r) {
        crate::curator::ready_message(sessions)?
    } else {
        r.message.clone()
    };
    let auth = if r.source == "handoff" {
        let card = r.card.ok_or(t!("넘기기 시작 기다림에 카드가 없습니다."))?;
        let (permission, left, unknown) = crate::handoff::recheck(sessions, card)?;
        notices.extend(unknown);
        options.permission_mode = Some(permission);
        options.max_budget_cents = Some(left.max(1));
        AuthWant::Inherit
    } else if r.auth == "login" {
        AuthWant::Login
    } else {
        AuthWant::Inherit
    };
    let mut slot = crate::delegate::hold(
        sessions,
        r.node_id,
        &RunBy {
            cause: "person",
            ..RunBy::person()
        },
    )?;
    let r = sessions.store().decide_ready(id, "started", &by)?;
    let reopen = |e: String| -> String {
        if let Err(e2) = crate::delegate::reopen_ready(sessions, id, &e) {
            eprintln!(
                "dndr daemon: {}",
                t!(
                    "시작 기다림 {id}을(를) 되돌리지 못했다: {e2}",
                    id = id,
                    e2 = e2
                )
            );
        }
        t!(
            "시작 기다림 {id}을(를) 시작하지 못해 다시 기다리게 했습니다: {e}",
            id = id,
            e = e
        )
    };
    let begun = match (r.card, r.source.as_str()) {
        (Some(card), "handoff") => Some(card),
        _ => None,
    };
    if let Some(card) = begun {
        crate::handoff::begin(sessions, card, r.node_id).map_err(reopen)?;
        notices.push(t!(
            "카드 {no}을(를) 진행으로 옮겼습니다. 완료는 일하지 않은 쪽이 확인합니다.",
            no = format!("{card:03}")
        ));
    }
    let queued = sessions.enqueue(Job {
        reserved: None,
        node_id: r.node_id,
        message,
        options,
        by: RunBy {
            cause: "person",
            cause_ref: Some(t!("{src}에서 준비됨", src = r.source_ref)),
            auth,
            requester: Some(by.clone()),
            via: Vec::new(),
            slot: Some(slot.token()),
            tree: None,
        },
        after: After::Ready {
            id: r.id,
            schedule: r.schedule_id,
            card: begun,
        },
        slot: Some(slot.take()),
    });
    if let Err(e) = queued {
        let e = match begun.map(|card| crate::handoff::unbegin(sessions, card, &e)) {
            Some(Err(e2)) => t!("{e} (카드를 대기로 되돌리지 못했다: {e2})", e = e, e2 = e2),
            _ => e,
        };
        return Err(reopen(e));
    }
    notices.insert(
        0,
        t!(
            "시작 기다림 {id}을(를) {by}의 시작으로 돌립니다({src}에서 준비됨). 결과는 작업 대장에 남습니다.",
            id = id,
            by = by,
            src = dendra_core::store::ready_source_label(&r.source_ref)
        ),
    );
    Ok(Response::Started {
        node_id: r.node_id,
        notices,
    })
}

pub(crate) fn spawn_job(sessions: &Arc<Sessions>, job: Job) {
    let s = Arc::clone(sessions);
    std::thread::spawn(move || run_job(&s, job));
}

pub fn run_job(sessions: &Sessions, mut job: Job) {
    let r = sessions.send_job(job.node_id, &job.message, &job.options, &job.by);
    let seat = job
        .slot
        .as_ref()
        .map_or(job.node_id, crate::session::Slot::node_id);
    let freed = job.slot.take().is_some_and(crate::session::Slot::release);
    let r = match r {
        Ok(rep) => Ok(rep),
        Err(f) if f.recorded => Err(short(&f.message)),
        Err(f) => Err(not_started(sessions, &job, &f.message)),
    };
    match (job.by.cause, job.reserved) {
        ("trigger", Some(c)) => give_back(&sessions.triggers_pending, &sessions.triggers_cents, c),
        (_, Some(c)) => release_schedule(sessions, c),
        _ => {}
    }
    if crate::curator::owns(sessions, job.node_id) {
        crate::curator::after_run(sessions, &r, &job.by);
    } else if crate::curator::linked::owns(&job.by) {
        crate::curator::after_links(sessions, job.node_id, &r, &job.by);
    }
    if crate::curator::fill::owns(&job.by) {
        crate::curator::fill::after(sessions, job.node_id, &r, &job.by);
    }
    if crate::curator::check::owns(&job.by) {
        crate::curator::check::after(sessions, job.node_id, &r);
    }
    let (outcome, ledger) = match &r {
        Ok(rep) => (
            if rep.is_error {
                t!("{outcome}(오류)", outcome = rep.outcome)
            } else {
                rep.outcome.clone()
            },
            rep.ledger_id,
        ),
        Err(e) => (short(e), None),
    };
    let what = job.by.cause_ref.as_deref().unwrap_or(job.by.cause);
    eprintln!(
        "dndr daemon: {}",
        t!(
            "사람 없이 돈 실행({what}, 노드 {node_id}): {outcome}",
            what = what,
            node_id = job.node_id,
            outcome = outcome
        )
    );
    let schedule = match job.after {
        After::Nothing => None,
        After::Schedule(id) => Some(id),
        After::Ready { id, schedule, card } => {
            if r.is_err() {
                if let Some(card) = card
                    && let Err(e) = crate::handoff::unbegin(sessions, card, &outcome)
                {
                    eprintln!(
                        "dndr daemon: {}",
                        t!(
                            "카드 {card}을(를) 대기로 되돌리지 못했다: {e}",
                            card = format!("{card:03}"),
                            e = e
                        )
                    );
                }
                if let Err(e) = crate::delegate::reopen_ready(sessions, id, &outcome) {
                    eprintln!(
                        "dndr daemon: {}",
                        t!(
                            "시작 기다림 {id}을(를) 되돌리지 못했다: {e}",
                            id = id,
                            e = e
                        )
                    );
                }
            } else if let Err(e) = sessions.store().ready_ran(id, ledger) {
                eprintln!(
                    "dndr daemon: {}",
                    t!(
                        "시작 기다림 {id}의 대장 줄을 적지 못했다: {e}",
                        id = id,
                        e = e
                    )
                );
            }
            schedule
        }
    };
    if let Some(id) = schedule
        && let Err(e) = sessions.store().schedule_ran(id, &outcome, ledger)
    {
        eprintln!(
            "dndr daemon: {}",
            t!("예약 {id}의 결과를 적지 못했다: {e}", id = id, e = e)
        );
    }
    if freed {
        crate::delegate::after_release(sessions, seat);
    }
}

fn not_started(sessions: &Sessions, job: &Job, e: &str) -> String {
    let why = t!("돌리지 못함: {why}", why = short(e));
    if matches!(job.by.cause, "trigger" | "handoff")
        && let Err(e2) = sessions.record_not_started(job.node_id, &job.message, &job.by, &why)
    {
        eprintln!(
            "dndr daemon: {}",
            t!(
                "트리거를 노드 {node_id}에서 {why} (대장에 적지 못했다: {e2})",
                node_id = job.node_id,
                why = why,
                e2 = e2
            )
        );
    }
    why
}

fn short(e: &str) -> String {
    let first = e.lines().next().unwrap_or_default();
    let mut s: String = first.chars().take(200).collect();
    if first.chars().count() > 200 {
        s.push('…');
    }
    s
}

pub fn handle(req: &Request, sessions: &Sessions) -> Response {
    let r = match req {
        Request::ScheduleAdd {
            node_id,
            card,
            at,
            every,
            message,
            permission,
            auth,
            model,
            budget_usd,
            max_runs,
            expires,
        } => add(
            sessions,
            &Add {
                node_id: *node_id,
                card: *card,
                at,
                every: every.as_deref(),
                message,
                permission: permission.as_deref(),
                auth: auth.as_deref(),
                model: model.as_deref(),
                budget_usd: budget_usd.as_deref(),
                max_runs: *max_runs,
                expires: expires.as_deref(),
            },
        ),
        Request::ScheduleList => {
            let st = sessions.store();
            st.schedules().and_then(|schedules| {
                Ok(Response::Schedules {
                    schedules,
                    ready: st.ready_list(true)?,
                    notices: Vec::new(),
                })
            })
        }
        Request::ScheduleRemove { id } => {
            sessions
                .store()
                .remove_schedule(*id)
                .map(|()| Response::Schedules {
                    schedules: Vec::new(),
                    ready: Vec::new(),
                    notices: vec![t!(
                        "예약 {id}을(를) 지웠습니다. 대장 줄과 시작 기다림은 그대로 둡니다.",
                        id = id
                    )],
                })
        }
        Request::ReadyStart { id, by } => start_ready(sessions, *id, by.as_deref()),
        Request::ReadySkip { id, by } => {
            let by = by.clone().unwrap_or_else(|| sessions.me_name());
            sessions
                .store()
                .decide_ready(*id, "skipped", &by)
                .map(|r| Response::Schedules {
                    schedules: Vec::new(),
                    notices: vec![t!(
                        "시작 기다림 {id}({src})을(를) 시작하지 않고 치웠습니다.",
                        id = id,
                        src = dendra_core::store::ready_source_label(&r.source_ref)
                    )],
                    ready: vec![r],
                })
        }
        Request::Trigger {
            from,
            node_id,
            card,
            message,
        } => trigger(sessions, from, *node_id, *card, message),
        other => Err(t!(
            "예약 요청이 아닙니다: {req}",
            req = format!("{other:?}")
        )),
    };
    r.unwrap_or_else(|message| Response::Error { message })
}

struct Add<'a> {
    node_id: Option<i64>,
    card: Option<u32>,
    at: &'a str,
    every: Option<&'a str>,
    message: &'a str,
    permission: Option<&'a str>,
    auth: Option<&'a str>,
    model: Option<&'a str>,
    budget_usd: Option<&'a str>,
    max_runs: Option<u32>,
    expires: Option<&'a str>,
}

pub fn every_minutes(v: &str) -> Result<i64, String> {
    let v = v.trim();
    let bad = || {
        t!(
            "반복 간격을 읽을 수 없습니다: '{v}'. `30m`, `2h`, `1d`, `1w`처럼 씁니다(가장 짧게 {min}분).",
            v = v,
            min = MIN_EVERY_MINUTES
        )
    };
    let unit = v.chars().last().ok_or_else(bad)?;
    let n: i64 = v[..v.len() - unit.len_utf8()].parse().map_err(|_| bad())?;
    let per = match unit {
        'm' => 1,
        'h' => 60,
        'd' => 1440,
        'w' => 10080,
        _ => return Err(bad()),
    };
    let m = n.checked_mul(per).ok_or_else(bad)?;
    if m < MIN_EVERY_MINUTES {
        return Err(t!(
            "반복은 {min}분보다 짧게 할 수 없습니다: {v}. 구독 한도는 보통의 개인 사용을 전제로 합니다.",
            min = MIN_EVERY_MINUTES,
            v = v
        ));
    }
    Ok(m)
}

fn expires_utc(sessions: &Sessions, v: &str) -> Result<String, String> {
    let t = v.trim();
    let b = t.as_bytes();
    let date_only = b.len() == 10
        && b[4] == b'-'
        && b[7] == b'-'
        && b.iter()
            .enumerate()
            .all(|(i, c)| i == 4 || i == 7 || c.is_ascii_digit());
    let text = if date_only {
        format!("{t} 23:59:59.999")
    } else {
        t.to_string()
    };
    sessions
        .store()
        .local_to_utc(&text)
        .map_err(|e| t!("만료(--expires): {e}", e = e))
}

fn target(sessions: &Sessions, node_id: Option<i64>, card: Option<u32>) -> Result<i64, String> {
    match (node_id, card) {
        (Some(_), Some(_)) => Err(t!("노드와 카드 중 하나만 주십시오.").into()),
        (None, None) => Err(t!("보낼 노드나 카드를 주십시오.").into()),
        (None, Some(n)) => Ok(crate::cards::ensure_card_session(sessions, n)?.id),
        (Some(id), None) => {
            let node = sessions
                .store()
                .get_node(id)?
                .ok_or_else(|| t!("노드 {n}이 없습니다.", n = id))?;
            if node.native_session_id.is_none() {
                return Err(t!(
                    "노드 {node_id}에는 세션이 없습니다. `dndr session start {node_id} --cwd <폴더>`를 먼저 하십시오.",
                    node_id = id
                ));
            }
            Ok(id)
        }
    }
}

fn add(sessions: &Sessions, a: &Add<'_>) -> Result<Response, String> {
    if let Some(card) = a.card {
        crate::board_sync::refuse_provisional(sessions, card)?;
    }
    let message = a.message.trim();
    if message.is_empty() {
        return Err(t!("보낼 메시지가 비어 있습니다.").into());
    }
    let mode = a.permission.unwrap_or("dontAsk").trim();
    if !UNATTENDED_MODES.contains(&mode) {
        return Err(t!(
            "권한 방식 {mode}은(는) 사람 없이 쓰지 않습니다(회사 설정보다 넓다). 쓸 수 있는 것: {modes}",
            mode = mode,
            modes = UNATTENDED_MODES.join(", ")
        ));
    }
    let auth = match a.auth.unwrap_or("login").trim() {
        "login" | "구독" => "login",
        "api_key" | "api-key" | "API키" => "api_key",
        other => {
            return Err(t!(
                "인증은 login(본인 구독 로그인)이나 api_key입니다: {other}",
                other = other
            ));
        }
    };
    let plan = sessions.auth_for(if auth == "api_key" {
        AuthWant::ApiKey
    } else {
        AuthWant::Login
    })?;
    let every = a.every.map(every_minutes).transpose()?;
    let budget = match a.budget_usd {
        Some(v) => usd_cents(v)
            .filter(|c| *c > 0)
            .ok_or_else(|| t!("비용 상한은 `0.50`처럼 달러로 적습니다: {v}", v = v))?,
        None => schedule_limits(sessions).per_run_cents,
    };
    let model = match a.model {
        Some(m) => Some(one_line(t!("모델"), m)?),
        None => None,
    };
    let next_at = sessions.store().local_to_utc(a.at)?;
    let now = sessions.store().now()?;
    if next_at <= now && every.is_none() {
        return Err(t!(
            "이미 지난 시각입니다: {at}. 앞으로의 시각을 주십시오.",
            at = a.at.trim()
        ));
    }
    let max_runs = match a.max_runs {
        None => None,
        Some(0) => return Err(t!("돌 횟수(--max-runs)는 1 이상입니다.").into()),
        Some(_) if every.is_none() => {
            return Err(t!(
                "돌 횟수(--max-runs)는 반복(--every) 예약에만 줍니다. 반복이 없으면 한 번만 돕니다."
            )
            .into());
        }
        Some(n) => Some(i64::from(n)),
    };
    let expires_at = match a.expires {
        Some(v) => {
            let e = expires_utc(sessions, v)?;
            if e <= next_at {
                return Err(t!(
                    "만료(--expires {v})가 첫 실행 시각보다 앞입니다. 만료 시각부터는 돌지 않습니다.",
                    v = v.trim()
                ));
            }
            Some(e)
        }
        None => None,
    };
    let node_id = target(sessions, a.node_id, a.card)?;
    let limited = TurnOptions {
        max_budget_cents: Some(budget),
        ..TurnOptions::default()
    };
    sessions.decide(node_id, &limited)?;
    let created_by = sessions.me_name();
    let s = sessions.store().add_schedule(&NewSchedule {
        node_id,
        card: a.card,
        message: message.to_string(),
        next_at,
        every_minutes: every,
        permission_mode: mode.to_string(),
        auth: auth.to_string(),
        model,
        max_budget_cents: i64::try_from(budget).ok(),
        created_by,
        max_runs,
        expires_at,
    })?;
    note_company(sessions, "schedule", s.id);
    let mut notices = Vec::new();
    match plan.kind {
        AuthKind::Login => notices.push(
            t!(
                "본인 구독 로그인이라 때가 되면 준비만 하고 \"시작 기다림\"으로 올립니다. 웹 화면에서 누르거나 \
                 `dndr schedule start <준비 번호>`로 시작하십시오. 데몬이 켜져 있을 때만 준비합니다."
            )
            .to_string(),
        ),
        AuthKind::Cloud => notices.push(t!(
            "회사의 클라우드 사업자 설정({env})으로 돕니다. 데몬이 켜져 있을 때만 돕니다.",
            env = plan.env.as_deref().unwrap_or_default()
        )),
        _ => notices.push(t!("API 키로 돕니다. 데몬이 켜져 있을 때만 돕니다.").to_string()),
    }
    if s.max_runs.is_some() || s.expires_at.is_some() {
        notices.push(
            t!(
                "돌 횟수나 만료에 닿으면 예약을 끄고(지우지 않습니다) 마지막 결과에 까닭을 적습니다. 때가 되어 가져간 \
                 것은 모두 한 번으로 셉니다(돌렸거나, 시작 기다림으로 준비했거나, 하루 상한 때문에 돌리지 않은 것)."
            )
            .to_string(),
        );
    }
    notices.push(
        t!(
            "권한 방식이 막는 것은 허락 요청뿐입니다. 작업 폴더의 `.claude/settings.json` 허용 규칙과 훅, 회사 설정의 \
             허용 규칙은 사람 없이도 그대로 적용됩니다."
        )
        .to_string(),
    );
    Ok(Response::Schedules {
        schedules: vec![s],
        ready: Vec::new(),
        notices,
    })
}

fn trigger(
    sessions: &Sessions,
    from: &str,
    node_id: Option<i64>,
    card: Option<u32>,
    message: &str,
) -> Result<Response, String> {
    let from = one_line(t!("보낸 쪽"), from)?;
    if message.trim().is_empty() {
        return Err(t!("보낼 메시지가 비어 있습니다.").into());
    }
    sessions.auth_for(AuthWant::ApiKey).map_err(|e| {
        t!(
            "남의 트리거({from})는 API 키가 설정된 경우에만 받습니다. 본인 구독 로그인으로는 돌리지 않습니다. {e}",
            from = from,
            e = e
        )
    })?;
    let limits = sessions
        .knowledge_repo()?
        .map(|r| dendra_core::board::unattended::trigger_limits(&r))
        .unwrap_or_default();
    let caps = crate::session::lock(&sessions.caps);
    let (done, spent) = sessions.store().cause_last_day("trigger")?;
    let pending = sessions
        .triggers_pending
        .load(std::sync::atomic::Ordering::SeqCst);
    let held = sessions
        .triggers_cents
        .load(std::sync::atomic::Ordering::SeqCst);
    let left = left_cents(limits.per_day_cents, spent, held);
    if done + pending >= limits.per_day {
        return Err(t!(
            "남의 트리거({from})를 받지 않았습니다. 최근 24시간 트리거가 {n}번으로 하루 상한 {max}번에 닿았습니다 \
             (company/rules/unattended.md의 \"하루 트리거 횟수\").",
            from = from,
            n = done + pending,
            max = limits.per_day
        ));
    }
    if too_little(left, limits.per_run_cents) {
        return Err(t!(
            "남의 트리거({from})를 받지 않았습니다. 최근 24시간 트리거 비용 ${spent}이(가) 하루 상한 ${max}에 \
             닿았습니다(company/rules/unattended.md의 \"하루 트리거 비용(USD)\").",
            from = from,
            spent = format!("{:.2}", spent + held as f64 / 100.0),
            max = format!("{:.2}", limits.per_day_cents as f64 / 100.0)
        ));
    }
    let cents = limits.per_run_cents.min(left);
    let node_id = target(sessions, node_id, card)?;
    let limited = TurnOptions {
        max_budget_cents: Some(cents),
        ..TurnOptions::default()
    };
    sessions.auth_to(node_id, &limited, AuthWant::ApiKey)?;
    let mut by = RunBy {
        cause: "trigger",
        cause_ref: Some(from.clone()),
        auth: AuthWant::ApiKey,
        requester: Some(from.clone()),
        via: Vec::new(),
        slot: None,
        tree: None,
    };
    let slot = sessions.hold(node_id, &by).map_err(|e| {
        t!(
            "남의 트리거({from})를 받지 않았습니다. {e}",
            from = from,
            e = e
        )
    })?;
    by.slot = Some(slot.token());
    sessions
        .triggers_pending
        .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    sessions
        .triggers_cents
        .fetch_add(cents, std::sync::atomic::Ordering::SeqCst);
    drop(caps);
    let queued = sessions.enqueue(Job {
        reserved: Some(cents),
        node_id,
        message: message.to_string(),
        options: TurnOptions {
            permission_mode: Some("dontAsk".into()),
            no_prompts: true,
            max_budget_cents: Some(cents),
            ..TurnOptions::default()
        },
        by,
        after: After::Nothing,
        slot: Some(slot),
    });
    if let Err(e) = queued {
        give_back(&sessions.triggers_pending, &sessions.triggers_cents, cents);
        return Err(e);
    }
    Ok(Response::Started {
        node_id,
        notices: vec![t!(
            "API 키로 사람 없이 돌립니다(한 번 비용 상한 ${max}). 결과는 작업 대장에 남습니다.",
            max = format!("{:.2}", cents as f64 / 100.0)
        )],
    })
}

#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use dendra_core::board::State;
use dendra_core::lang;
use dendra_core::personal::team;
use dendra_core::proto::team::{Desk, Job, Start};

use crate::hr::again;
use crate::session::Sessions;

const REST: Duration = Duration::from_secs(600);
static LAST: Mutex<Option<(PathBuf, String, Instant)>> = Mutex::new(None);

fn stale(repo: &Path) -> bool {
    let Ok(Some(head)) = dendra_core::git::head(repo, dendra_core::git::TIMEOUT) else {
        return true;
    };
    let mut last = LAST.lock().unwrap_or_else(|p| p.into_inner());
    if last
        .as_ref()
        .is_some_and(|(r, h, at)| r == repo && *h == head && at.elapsed() < REST)
    {
        return false;
    }
    *last = Some((repo.to_path_buf(), head, Instant::now()));
    true
}

pub(crate) fn view(sessions: &Sessions) -> Result<Desk, String> {
    let Some(repo) = sessions.knowledge_repo()? else {
        return Ok(Desk::default());
    };
    let on = again::enabled(sessions, &repo);
    if on && stale(&repo) {
        again::collect(sessions, &repo)?;
        again::curator_turn(sessions, &repo);
    }
    again::finish(sessions, &repo);
    let ul = lang::ui();
    let mut starts: Vec<Start> = Vec::new();
    for n in again::notes(sessions, &repo).iter().filter(|_| on) {
        let line = n.line(ul, sessions, &repo);
        match starts.iter_mut().find(|s| s.scope == n.to) {
            Some(s) => {
                if !s.lines.contains(&line) {
                    s.lines.push(line)
                }
            }
            None => starts.push(Start {
                job: n.job,
                scope: n.to.clone(),
                who: again::who(ul, &repo, &n.to),
                lines: vec![line],
            }),
        }
    }
    let proposals = proposals(sessions)?;
    let mut jobs: Vec<Job> = again::jobs(sessions, &repo)
        .iter()
        .filter(|j| !j.closed || !j.changed.is_empty())
        .map(|j| job(sessions, &repo, j, &proposals))
        .collect();
    jobs.reverse();
    let suggest = if starts.is_empty() {
        suggest(sessions, &repo)?
    } else {
        None
    };
    Ok(Desk {
        suggest,
        starts,
        jobs,
        stopped: crate::split::stopped(sessions, &repo),
    })
}

const SUGGEST_AFTER: usize = 10;

fn no_key(repo: &Path) -> String {
    format!("team_suggest_no:{}", repo.display())
}

pub(crate) fn no_suggest(sessions: &Sessions, repo: &Path) -> Result<(), String> {
    sessions.store().set_setting(&no_key(repo), "1")
}

fn suggest(sessions: &Sessions, repo: &Path) -> Result<Option<u32>, String> {
    if matches!(sessions.store().setting(&no_key(repo)), Ok(Some(_)))
        || team::members(repo).iter().any(|m| !m.base)
        || crate::hr::pending(sessions)?.is_some()
        || !again::notes(sessions, repo).is_empty() && again::enabled(sessions, repo)
    {
        return Ok(None);
    }
    let (board, _) = crate::cards::open(sessions)?;
    let done = board
        .list()?
        .0
        .iter()
        .filter(|c| c.state == Some(State::Done))
        .count();
    Ok((done >= SUGGEST_AFTER).then_some(done as u32))
}

fn proposals(sessions: &Sessions) -> Result<Vec<(u32, Vec<String>)>, String> {
    let view = crate::curator::view(sessions)?;
    Ok(view
        .items
        .iter()
        .filter(|i| matches!(i.state.as_str(), "waiting" | "confirm"))
        .map(|i| {
            let v = serde_json::to_value(&i.change).unwrap_or_default();
            let mut marks = Vec::new();
            walk(&v, &mut marks);
            (i.id, marks)
        })
        .collect())
}

fn walk(v: &serde_json::Value, marks: &mut Vec<String>) {
    match v {
        serde_json::Value::String(s) => marks.extend(
            s.lines()
                .map(|l| again::line_mark(l.strip_prefix("- ").unwrap_or(l))),
        ),
        serde_json::Value::Array(a) => a.iter().for_each(|x| walk(x, marks)),
        serde_json::Value::Object(o) => o.values().for_each(|x| walk(x, marks)),
        _ => {}
    }
}

fn job(sessions: &Sessions, repo: &Path, j: &again::Job, proposals: &[(u32, Vec<String>)]) -> Job {
    let ul = lang::ui();
    Job {
        no: j.no,
        date: j.at.clone(),
        cause: again::cause(ul, sessions, repo, j),
        seen_by: j.reviewed.iter().map(|r| again::who(ul, repo, r)).collect(),
        changed: again::changed_said(ul, j),
        closed: j.closed,
        roles: j.waiting.iter().map(|w| w.0.clone()).collect(),
        curator: proposals
            .iter()
            .filter(|p| p.1.iter().any(|m| j.marks.contains(m)))
            .map(|p| p.0)
            .collect(),
    }
}

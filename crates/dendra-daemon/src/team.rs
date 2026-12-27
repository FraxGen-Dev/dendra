use std::path::Path;

use dendra_core::personal::company::{self, Snapshot};
use dendra_core::personal::team::{self, GOALS};
use dendra_core::personal::{shorter, weight};
use dendra_core::proto::Response;
use dendra_core::proto::team::{Ask, Group, Member, TeamOp, View};
use dendra_core::{lang, t_in};

use crate::session::Sessions;

pub(crate) fn handle(sessions: &Sessions, op: &TeamOp) -> Response {
    let made = match op {
        TeamOp::Show => view(sessions),
        TeamOp::Desk => crate::desk::view(sessions).map(|d| View {
            desk: Some(Box::new(d)),
            ..View::default()
        }),
        TeamOp::NoSuggest => sessions
            .knowledge_repo()
            .and_then(|r| r.map_or(Ok(()), |r| crate::desk::no_suggest(sessions, &r)))
            .map(|()| View::default()),
        TeamOp::KeepLine { line } => sessions
            .knowledge_repo()
            .and_then(|r| r.map_or(Ok(()), |r| crate::desk::keep_line(sessions, &r, line)))
            .map(|()| View::default()),
        TeamOp::Taker { title } => Ok(View {
            taker: crate::cards::pick_role(sessions, title).1,
            service: guess_service(sessions, title),
            ..View::default()
        }),
        TeamOp::Persona { role, values } => {
            crate::hr::person_role(sessions, role, Some(values)).and_then(|()| view(sessions))
        }
        TeamOp::Remove { role } => {
            crate::hr::person_role(sessions, role, None).and_then(|()| view(sessions))
        }
        TeamOp::Apply { edits, dry } => crate::hr::person_batch(sessions, edits, *dry)
            .and_then(|preview| view(sessions).map(|v| View { preview, ..v })),
        TeamOp::Undo => crate::hr::undo_change(sessions, false).and_then(|()| view(sessions)),
        TeamOp::Redo => crate::hr::undo_change(sessions, true).and_then(|()| view(sessions)),
        TeamOp::Auto { look, again, split } => set_auto(sessions, *look, *again, *split),
        TeamOp::Goal {
            company,
            services,
            confirm,
        } => crate::curator::save_goal(sessions, company, services, confirm.as_deref())
            .and_then(|linked| view(sessions).map(|v| View { linked, ..v })),
    };
    match made {
        Ok(view) => Response::Team {
            view: Box::new(view),
        },
        Err(message) => Response::Error { message },
    }
}

fn guess_service(sessions: &Sessions, title: &str) -> Option<String> {
    let repo = sessions.knowledge_repo().ok()??;
    let name = dendra_core::personal::index::of(&repo)
        .ok()?
        .service_for(title)?;
    repo.join("services").join(&name).is_dir().then_some(name)
}

fn set_auto(
    sessions: &Sessions,
    look: Option<bool>,
    again: Option<bool>,
    split: Option<bool>,
) -> Result<View, String> {
    let repo = sessions
        .knowledge_repo()?
        .ok_or(dendra_core::t!("지식 저장소가 연결되지 않았습니다"))?;
    if let Some(on) = look {
        crate::hr::look::set_enabled(sessions, &repo, on)?;
    }
    if let Some(on) = again {
        crate::hr::again::set_enabled(sessions, &repo, on)?;
    }
    if let Some(on) = split {
        crate::split::set_enabled(sessions, &repo, on)?;
    }
    view(sessions)
}

fn view(sessions: &Sessions) -> Result<View, String> {
    let services = sessions
        .store()
        .services()
        .map(|v| v.into_iter().map(|s| s.name).collect())
        .unwrap_or_default();
    let Some(repo) = sessions.knowledge_repo()? else {
        return Ok(View {
            services,
            ..View::default()
        });
    };
    let mut v = read(&repo, &services)?;
    for m in &mut v.members {
        m.why = crate::hr::why_of(sessions, &repo, &m.role);
    }
    let last = crate::hr::last_change(sessions, &repo);
    (v.change_no, v.changes) = (last.no, last.lines);
    (v.undo_note, v.redo) = (last.undo_note, last.redo);
    v.changed = last.roles;
    v.asking = asking(sessions, &repo);
    v.look_on = crate::hr::look::enabled(sessions, &repo);
    v.again_on = crate::hr::again::enabled(sessions, &repo);
    v.split_on = crate::split::enabled(sessions, &repo);
    if v.again_on {
        v.again_notes = crate::hr::again::notes(sessions, &repo)
            .iter()
            .map(|n| n.line(lang::ui(), sessions, &repo))
            .collect();
    }
    v.services = services;
    Ok(v)
}

fn asking(sessions: &Sessions, repo: &Path) -> Vec<Ask> {
    let l = lang::repo(repo);
    crate::hr::pending(sessions)
        .ok()
        .flatten()
        .into_iter()
        .flat_map(|p| p.items)
        .map(|i| {
            let kind = match (&i.before, &i.after) {
                (None, _) => "new",
                (_, None) => "remove",
                _ => "change",
            };
            let up = i
                .before
                .is_none()
                .then_some(i.after.as_deref())
                .flatten()
                .and_then(|a| crate::hr::up_of(a, l))
                .map(|u| {
                    team::members(repo)
                        .into_iter()
                        .find(|m| m.dir == u || m.title == u)
                        .map_or(u, |m| m.dir)
                });
            Ask {
                role: i.role,
                title: i.title,
                kind: kind.into(),
                up,
            }
        })
        .collect()
}

fn read(repo: &Path, services: &[String]) -> Result<View, String> {
    let l = lang::repo(repo);
    let rules = company::rules_in(repo, &Snapshot::of(repo)?)?.rules;
    let lines = |path: &dyn Fn(&str) -> bool| -> Vec<String> {
        rules
            .iter()
            .filter(|r| path(&r.path) && r.path != dendra_core::agent::COMPANY_FILE)
            .flat_map(|r| weight::bullets(&r.body))
            .filter(|l| !shorter::shipped_line(l))
            .map(|l| {
                dendra_core::personal::names::folder_words(l.trim().trim_start_matches("- "))
                    .into_owned()
            })
            .collect()
    };
    let company_lines =
        lines(&|p| team::role_of(p).is_none() && !p.starts_with("services/") && p != GOALS);
    let mut goal = Vec::new();
    let mut service_goals = Vec::new();
    for r in rules.iter().filter(|r| r.path == GOALS) {
        for (s, text) in team::goal_lines(&r.body) {
            match s {
                Some(s) => service_goals.push((s, text)),
                None => goal.push(text),
            }
        }
    }
    let all = team::members(repo);
    let own = |dir: &str| {
        let path = team::rules_path(dir);
        lines(&|p| p == path)
    };
    let name = |dir: &str| {
        all.iter()
            .find(|m| m.dir == dir)
            .map_or_else(|| dir.to_string(), |m| m.title.clone())
    };
    let mut tree: Vec<&team::Member> = all.iter().filter(|m| !m.base).collect();
    tree.sort_by_key(|m| m.chain.clone());
    let members = tree
        .into_iter()
        .map(|m| {
            let mut inherited = vec![Group {
                from: t_in!(l, "회사").to_string(),
                lines: company_lines.clone(),
                company: true,
            }];
            inherited.extend(m.chain[..m.chain.len() - 1].iter().map(|d| Group {
                from: name(d),
                lines: own(d),
                company: false,
            }));
            inherited.retain(|g| !g.lines.is_empty());
            Member {
                role: m.dir.clone(),
                name: m.title.clone(),
                duty: m.duty.clone(),
                why: None,
                persona: {
                    let text =
                        std::fs::read_to_string(repo.join("roles").join(&m.dir).join("role.md"))
                            .unwrap_or_default();
                    let said = dendra_core::law::persona_of(l, &text);
                    dendra_core::law::PERSONA_FIELDS
                        .iter()
                        .map(|(ko, en)| {
                            said.iter()
                                .find(|(n, _)| n == ko || n == en)
                                .map_or_else(String::new, |(_, v)| v.clone())
                        })
                        .collect()
                },
                depth: m.chain.len() as u32 - 1,
                parent: m.parent().map(str::to_string),
                own: own(&m.dir),
                inherited,
                problem: m.problem.map(|p| p.name_in(lang::ui()).to_string()),
            }
        })
        .collect();
    Ok(View {
        changes: Vec::new(),
        change_no: 0,
        undo_note: String::new(),
        redo: Vec::new(),
        look_on: false,
        again_on: false,
        split_on: false,
        again_notes: Vec::new(),
        goal,
        service_goals,
        services: Vec::new(),
        company: company_lines,
        members,
        taker: None,
        service: None,
        service_lines: services
            .iter()
            .filter_map(|s| {
                let under = format!("services/{s}/");
                let v = lines(&|p| p.starts_with(&under));
                (!v.is_empty()).then(|| (s.clone(), v))
            })
            .collect(),
        linked: 0,
        desk: None,
        changed: Vec::new(),
        asking: Vec::new(),
        preview: Vec::new(),
    })
}

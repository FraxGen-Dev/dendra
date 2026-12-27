use std::path::{Path, PathBuf};

use dendra_core::board::State;
use dendra_core::lang::Lang;
use dendra_core::paths::{self, final_path};
use dendra_core::reading::{self, Scope};
use dendra_core::t_in;

use crate::session::Sessions;

pub(crate) fn company_scope(sessions: &Sessions, node: i64, deny_too: bool) -> Option<Scope> {
    let repo = sessions.knowledge_repo().ok().flatten()?;
    if reading::company_rule(&repo, deny_too, reading::read_rule) {
        return None;
    }
    let mut roots: Vec<PathBuf> = vec![final_path(&repo).ok()?];
    let data = final_path(sessions.data_dir()?).ok()?;
    let mut cards: Vec<PathBuf> = Vec::new();
    let own = crate::cards::services_of(sessions, node);
    let whole = own.is_empty()
        && !crate::cards::mine_of(sessions, node).0.is_empty()
        && !crate::cards::reviews_any(sessions, node).unwrap_or(true)
        && !sessions.chain_unattended(&[node]);
    let services = if whole {
        let all = sessions.store().services().unwrap_or_default();
        all.into_iter().map(|s| s.name).collect()
    } else {
        own
    };
    for service in services {
        if !whole {
            cards.extend(card_folders(sessions, &data, &service));
        }
        let Some(svc) = sessions.store().service(&service).ok().flatten() else {
            continue;
        };
        if let Ok(dir) = final_path(Path::new(&svc.repo)) {
            roots.push(dir);
        }
    }
    Some(Scope {
        roots,
        work: None,
        cards,
        data: Some(data),
        drafts: Vec::new(),
    })
}

fn finished_drafts(sessions: &Sessions, data: &Path) -> Vec<PathBuf> {
    let finished: Vec<(i64, String)> = crate::cards::all(sessions)
        .unwrap_or_default()
        .into_iter()
        .filter(|c| c.state == Some(State::Done))
        .filter_map(|c| Some((c.node_id?, c.service?)))
        .collect();
    let top = data.join("worktrees");
    sessions
        .store()
        .worktrees()
        .unwrap_or_default()
        .into_iter()
        .filter(|w| {
            finished
                .iter()
                .any(|(n, s)| *n == w.node_id && *s == w.service)
        })
        .filter_map(|w| {
            let wt = registered(&top, Path::new(&w.path))?;
            let at = wt.join("drafts");
            if !std::fs::symlink_metadata(&at).ok()?.is_dir() {
                return None;
            }
            let real = final_path(&at).ok()?;
            let here = real.parent() == Some(wt.as_path())
                && real
                    .file_name()
                    .is_some_and(|n| n.eq_ignore_ascii_case("drafts"));
            here.then_some(real)
        })
        .collect()
}

fn registered(top: &Path, at: &Path) -> Option<PathBuf> {
    if !std::fs::symlink_metadata(at).ok()?.is_dir() {
        return None;
    }
    let real = final_path(at).ok()?;
    let deep = real.strip_prefix(top).ok()?.components().count() >= 2;
    deep.then_some(real)
}

fn card_folders(sessions: &Sessions, data: &Path, service: &str) -> Vec<PathBuf> {
    let top = data.join("worktrees");
    sessions
        .store()
        .worktrees_of(service)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|w| registered(&top, Path::new(&w.path)))
        .collect()
}

pub(crate) fn real_text(sessions: &Sessions, path: &str, cwd: &Path) -> String {
    let services = sessions.store().services().unwrap_or_default();
    let known = sessions.knowledge_repo().ok().flatten();
    let places = std::iter::once(cwd.to_path_buf())
        .chain(known)
        .chain(sessions.data_dir().map(Path::to_path_buf))
        .chain(services.into_iter().map(|s| PathBuf::from(s.repo)));
    for place in places {
        let probe = format!("{}/x", path.trim_end_matches(['/', '\\']));
        let rest = crate::words::shown_path(&probe, &place);
        if rest == probe {
            continue;
        }
        let Ok(at) = final_path(&place) else {
            continue;
        };
        let rest = rest[..rest.len() - 1].trim_end_matches('/');
        return if rest.is_empty() { at } else { at.join(rest) }
            .to_string_lossy()
            .into_owned();
    }
    path.to_string()
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Auto {
    Allow,
    Refuse(String),
    Ask,
}

pub(crate) fn top_write(
    sessions: &Sessions,
    tool: &str,
    input: &serde_json::Value,
    cwd: &Path,
    rl: Lang,
) -> Auto {
    let key = match tool {
        "Write" | "Edit" | "MultiEdit" => "file_path",
        "NotebookEdit" => "notebook_path",
        _ => return Auto::Ask,
    };
    let found = || {
        let repo = sessions.knowledge_repo().ok().flatten()?;
        let top = final_path(&repo).ok()?;
        if final_path(cwd).ok()? != top {
            return None;
        }
        let given = Path::new(input.get(key)?.as_str()?);
        let at = paths::on_this_pc(&top.join(given))?;
        let name = at.file_name()?.to_str()?.to_string();
        (at.parent() == Some(top.as_path()) && !name.starts_with('.')).then_some((repo, at, name))
    };
    let Some((repo, at, name)) = found() else {
        return Auto::Ask;
    };
    match std::fs::symlink_metadata(&at) {
        Ok(m) if m.is_file() && !reading::company_asks_writes(&repo) => Auto::Allow,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Auto::Refuse(t_in!(
            rl,
            "회사 폴더 맨 위에는 새 파일을 만들지 않습니다. 사람에게 묻지 말고 `drafts/{name}`에 쓰십시오. 사람이 맨 위라고 \
             말했으면 다른 데 둔 까닭을 답에 한 줄로 적으십시오.",
            name = name
        )),
        _ => Auto::Ask,
    }
}

fn own_temp(data: Option<&Path>, cwd: &Path) -> Option<PathBuf> {
    use dendra_core::{isolate::LOW_TMP, paths};
    let data = paths::final_path(data?).ok()?;
    let cwd = paths::final_path(cwd).ok()?;
    let rel = cwd
        .strip_prefix(data.join(dendra_core::isolate::WORKTREES))
        .ok()?;
    if rel.components().count() != 2 {
        return None;
    }
    paths::final_path(&data.join(LOW_TMP).join(rel)).ok()
}

pub(crate) fn auto_read(
    sessions: &Sessions,
    node: i64,
    tool: &str,
    input: &serde_json::Value,
    cwd: &Path,
    rl: Lang,
) -> Auto {
    if !matches!(tool, "Read" | "Grep" | "Glob") {
        return Auto::Ask;
    }
    let Some(mut scope) = company_scope(sessions, node, false) else {
        return Auto::Ask;
    };
    let mut seen = input.clone();
    let key = if tool == "Read" { "file_path" } else { "path" };
    if let Some(p) = input.get(key).and_then(serde_json::Value::as_str) {
        seen[key] = real_text(sessions, p, cwd).into();
    }
    let input = &seen;
    if scope.tool(tool, input, cwd).is_ok() {
        return Auto::Allow;
    }
    if tool == "Read"
        && let Some(data) = scope.data.clone()
    {
        scope.drafts = finished_drafts(sessions, &data);
        if !scope.drafts.is_empty() && scope.tool(tool, input, cwd).is_ok() {
            return Auto::Allow;
        }
    }
    if tool == "Read"
        && let Some(own) = own_temp(scope.data.as_deref(), cwd)
    {
        let own = Scope {
            roots: Vec::new(),
            work: None,
            cards: vec![own],
            data: scope.data.clone(),
            drafts: Vec::new(),
        };
        if own.tool(tool, input, cwd).is_ok() {
            return Auto::Allow;
        }
    }
    if !scope.over_data(tool, input, cwd) {
        return Auto::Ask;
    }
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from);
    scope.work = Scope::work_folder(cwd, scope.data.as_deref(), home.as_deref());
    let places: Vec<String> = scope
        .places(cwd)
        .iter()
        .map(|p| format!("- {}", p.display()))
        .collect();
    Auto::Refuse(t_in!(
        rl,
        "이 폴더는 Dendra의 데이터 폴더를 품고 있어 통째로 찾을 수 없습니다(사람에게 묻지 않고 거절했습니다). \
         아래 폴더 중 하나를 path로 적어 다시 찾으십시오.\n{places}",
        places = places.join("\n")
    ))
}

pub(crate) fn table_scope(sessions: &Sessions, node: i64) -> Option<(Scope, PathBuf)> {
    let mut scope = company_scope(sessions, node, true)?;
    let cwd = sessions.store().get_node(node).ok()??.cwd?;
    let cwd = final_path(Path::new(&cwd)).ok()?;
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from);
    scope.work = Scope::work_folder(&cwd, scope.data.as_deref(), home.as_deref());
    Some((scope, cwd))
}

#[cfg(test)]
mod tests;

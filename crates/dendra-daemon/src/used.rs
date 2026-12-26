use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use dendra_core::personal::facts::{self, PATH, TRIED_PATH};
use dendra_core::personal::used::{self, Item, Kind};
use serde::{Deserialize, Serialize};

use crate::session::Sessions;

const PREFIX: &str = "used:";
const GIT_TIME: Duration = Duration::from_secs(5);

pub(crate) struct Snapshot {
    repo: PathBuf,
    facts: String,
    tried: String,
    other: Vec<(Kind, facts::Fact, String)>,
}

#[derive(Serialize, Deserialize)]
struct Kept {
    node: i64,
    repo: String,
    day: String,
    items: Vec<Item>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    left: Vec<String>,
}

fn others(repo: &std::path::Path, service: Option<&str>) -> Vec<(Kind, facts::Fact, String)> {
    use dendra_core::personal::index;
    let Ok(x) = index::of(repo) else {
        return Vec::new();
    };
    x.items
        .iter()
        .filter_map(|i| {
            let kind = match i.kind {
                index::Kind::Decision => Kind::Decision,
                index::Kind::Howto => Kind::Howto,
                index::Kind::Rule if service.is_some() && i.service.as_deref() == service => {
                    Kind::Rule
                }
                _ => return None,
            };
            let (name, value) = i.text.split_once(": ").unwrap_or((&i.text, ""));
            let fact = facts::Fact {
                at: 0,
                name: name.to_string(),
                value: value.to_string(),
            };
            Some((kind, fact, i.path.clone()))
        })
        .collect()
}

pub(crate) fn snapshot(sessions: &Sessions, node: i64) -> Option<Snapshot> {
    let service = crate::curator::service_of_node(sessions, node);
    let repo = sessions.knowledge_repo().ok().flatten()?;
    Some(Snapshot {
        facts: facts::committed(&repo),
        other: others(&repo, service.as_deref()),
        tried: facts::committed_at(&repo, TRIED_PATH),
        repo,
    })
}

pub(crate) fn record(
    sessions: &Sessions,
    node: i64,
    turn: i64,
    snap: &Snapshot,
    message: &str,
    answer: &str,
) {
    let mut said = crate::curator::facts::sources(sessions, node, None);
    said.push(message.to_string());
    said.extend(crate::cards::conditions_of(sessions, node));
    let finished = crate::cards::finished_elsewhere(sessions, node, used::may_name(answer));
    let given = sessions
        .done_given
        .lock()
        .ok()
        .and_then(|m| m.get(&node).cloned())
        .unwrap_or_default();
    let items = used::used(
        answer,
        &used::Known {
            facts: &snap.facts,
            tried: &snap.tried,
            finished: &finished,
            said: &said,
            given: &given,
            other: &snap.other,
        },
    );
    if items.is_empty() {
        return;
    }
    let store = sessions.store();
    let day = store.now().unwrap_or_default().chars().take(10).collect();
    let kept = Kept {
        node,
        repo: snap.repo.to_string_lossy().into_owned(),
        day,
        items,
        left: sessions
            .rules_left
            .lock()
            .ok()
            .and_then(|m| m.get(&node).cloned())
            .unwrap_or_default(),
    };
    let Ok(v) = serde_json::to_string(&kept) else {
        return;
    };
    if let Err(e) = store.set_setting(&format!("{PREFIX}{turn}"), &v) {
        eprintln!("dndr daemon: {e}");
    }
}

fn kept(sessions: &Sessions, turn: i64) -> Option<Kept> {
    let v = sessions
        .store()
        .setting(&format!("{PREFIX}{turn}"))
        .ok()??;
    serde_json::from_str(&v).ok()
}

#[derive(Debug, Clone, Serialize)]
pub struct TurnUsed {
    pub turn_id: i64,
    pub items: Vec<Item>,
}

pub fn of_node(sessions: &Sessions, node: i64) -> Result<Vec<TurnUsed>, String> {
    let turns = sessions.store().turns(node)?;
    Ok(turns
        .iter()
        .filter_map(|t| {
            let k = kept(sessions, t.id)?;
            (k.node == node).then_some(TurnUsed {
                turn_id: t.id,
                items: k.items,
            })
        })
        .collect())
}

#[derive(Debug, Clone, Serialize)]
pub struct Detail {
    #[serde(flatten)]
    pub item: Item,
    pub by: String,
    pub on: String,
    pub gone: bool,
}

pub fn detail(sessions: &Sessions, node: i64, turn: i64) -> Result<Vec<Detail>, String> {
    let Some(k) = kept(sessions, turn).filter(|k| k.node == node) else {
        return Ok(Vec::new());
    };
    let repo = PathBuf::from(&k.repo);
    let book = facts::committed(&repo);
    let tried = facts::committed_at(&repo, TRIED_PATH);
    Ok(k.items
        .into_iter()
        .map(|item| {
            let (mut by, mut on, mut gone) = (String::new(), String::new(), false);
            match item.kind {
                Kind::Fact | Kind::Tried => {
                    let (text, path) = if item.kind == Kind::Fact {
                        (&book, PATH)
                    } else {
                        (&tried, TRIED_PATH)
                    };
                    match written_line(text, &item.line) {
                        Some(raw) => {
                            (by, on) = last_commit(&repo, Some(&raw), path).unwrap_or_default();
                        }
                        None => gone = true,
                    }
                }
                Kind::Decision | Kind::Howto | Kind::Rule => {
                    (by, on) = last_commit(&repo, None, &item.path).unwrap_or_default();
                }
                Kind::Left => {}
                Kind::Done => {
                    if let Some(n) = item.card {
                        let path = format!("board/cards/{n:03}-*");
                        (by, on) = last_commit(&repo, None, &path).unwrap_or_default();
                    }
                }
            }
            Detail { item, by, on, gone }
        })
        .chain(k.left.into_iter().map(|path| Detail {
            item: Item {
                kind: Kind::Left,
                text: path,
                line: String::new(),
                card: None,
                path: String::new(),
            },
            by: String::new(),
            on: String::new(),
            gone: false,
        }))
        .collect())
}

fn written_line(text: &str, line: &str) -> Option<String> {
    let at = facts::parse(text)
        .into_iter()
        .find(|f| {
            f.line()
                .chars()
                .filter(|c| !c.is_control())
                .collect::<String>()
                == line
        })?
        .at;
    text.lines().nth(at).map(str::to_string)
}

fn last_commit(repo: &Path, text: Option<&str>, path: &str) -> Option<(String, String)> {
    let pick = text.map(|t| format!("-S{t}"));
    let mut args = vec![
        "log",
        "-n1",
        "--no-show-signature",
        "--no-textconv",
        "--no-ext-diff",
        "--format=%an%x1f%as",
    ];
    args.extend(pick.as_deref());
    args.extend(["--", path]);
    let o = dendra_core::git::Opts::new(GIT_TIME)
        .read_only()
        .max_stdout(4096);
    let out = dendra_core::git::run(repo, &args, &o).ok()?;
    if !out.success {
        return None;
    }
    let text = out.stdout_text();
    let (by, on) = text.trim().split_once('\u{1f}')?;
    Some((by.chars().take(60).collect(), on.to_string()))
}

pub(crate) fn counts(sessions: &Sessions, repo: &Path) -> HashMap<(bool, String), (u32, String)> {
    let here = repo.to_string_lossy();
    let mut out: HashMap<(bool, String), (u32, String)> = HashMap::new();
    for (_, v) in sessions.store().settings_under(PREFIX).unwrap_or_default() {
        let Ok(k) = serde_json::from_str::<Kept>(&v) else {
            continue;
        };
        if k.repo != here {
            continue;
        }
        for i in k
            .items
            .into_iter()
            .filter(|i| matches!(i.kind, Kind::Fact | Kind::Tried))
        {
            let e = out.entry((i.kind == Kind::Tried, i.line)).or_default();
            e.0 += 1;
            if k.day > e.1 {
                e.1.clone_from(&k.day);
            }
        }
    }
    out
}

#[cfg(test)]
mod service_rule_tests {
    use super::{Kind, others};

    #[test]
    fn only_the_cards_service_rules_are_compared() {
        let tmp = crate::scratch::Scratch::new("서비스 규칙");
        let repo = tmp.to_path_buf();
        for (service, line) in [("shop", "버튼 색은 주황"), ("blog", "글 끝에 날짜")] {
            let dir = repo.join("services").join(service);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(
                dir.join("done.md"),
                format!("---\nkind: rule\n---\n# 끝\n\n- {line}\n"),
            )
            .unwrap();
        }
        crate::scratch::git_repo(
            &repo,
            None,
            &[("user.name", "a"), ("user.email", "a@example.invalid")],
            &[],
            "규칙",
        );
        let names = |service| {
            others(&repo, service)
                .into_iter()
                .filter(|(k, _, _)| *k == Kind::Rule)
                .map(|(_, f, _)| f.name)
                .collect::<Vec<_>>()
        };
        assert_eq!(names(Some("shop")), ["버튼 색은 주황"]);
        assert!(names(None).is_empty());
    }
}

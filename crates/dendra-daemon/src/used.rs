use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use dendra_core::lang;
use dendra_core::personal::facts::{self, PATH, TRIED_PATH};
use dendra_core::personal::names::place_name;
use dendra_core::personal::rules_note::{self, Scope};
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
    rules: Vec<(String, String)>,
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

fn others(repo: &Path) -> Vec<(Kind, facts::Fact, String)> {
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
                _ => return None,
            };
            let (name, value) = i.text.split_once(": ").unwrap_or((&i.text, ""));
            let fact = facts::Fact {
                at: 0,
                name: name.to_string(),
                value: value.to_string(),
                owner: None,
            };
            Some((kind, fact, i.path.clone()))
        })
        .collect()
}

fn rules_of(data: &Path, repo: &Path, scope: &Scope) -> Vec<(String, String)> {
    let Ok((mut rules, _)) = rules_note::session_rules(data, repo, scope, false) else {
        return Vec::new();
    };
    rules.retain(|r| r.path != rules_note::SERVICES_INDEX);
    dendra_core::personal::index::rule_lines(&rules)
}

pub(crate) fn snapshot(sessions: &Sessions, node: i64) -> Option<Snapshot> {
    let repo = sessions.knowledge_repo().ok().flatten()?;
    let rules = sessions.data_dir().map_or_else(Vec::new, |data| {
        rules_of(data, &repo, &crate::cards::service_scope(sessions, node))
    });
    Some(Snapshot {
        facts: facts::committed(&repo),
        other: others(&repo),
        rules,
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
            rules: &snap.rules,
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
    #[serde(skip_serializing_if = "String::is_empty")]
    pub place: String,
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
            let mut place = String::new();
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
                Kind::Decision | Kind::Howto => {
                    (by, on) = last_commit(&repo, None, &item.path).unwrap_or_default();
                }
                Kind::Rule => {
                    match written_rule(&repo, &item.path, &item.line) {
                        Some(raw) => {
                            (by, on) =
                                last_commit(&repo, Some(&raw), &item.path).unwrap_or_default();
                        }
                        None => gone = true,
                    }
                    place = place_name(lang::ui(), Some(&repo), &item.path);
                }
                Kind::Left => {}
                Kind::Done => {
                    if let Some(n) = item.card {
                        let path = format!("board/cards/{n:03}-*");
                        (by, on) = last_commit(&repo, None, &path).unwrap_or_default();
                    }
                }
            }
            Detail {
                item,
                by,
                on,
                gone,
                place,
            }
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
            place: String::new(),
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

fn written_rule(repo: &Path, path: &str, line: &str) -> Option<String> {
    let text = facts::committed_at(repo, path);
    dendra_core::personal::index::written_rule(&text, line)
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
mod rule_tests {
    use super::{Scope, rules_of, written_rule};

    #[test]
    fn 회사_규칙과_그_일의_서비스와_역할_규칙만_견준다() {
        let tmp = crate::scratch::Scratch::new("받은 규칙");
        let repo = tmp.join("지식 저장소");
        for (path, line) in [
            ("company/rules/work.md", "견적서는 30일 동안 유효하다"),
            ("services/shop/done.md", "버튼 색은 주황"),
            ("services/blog/done.md", "글 끝에 날짜"),
            ("roles/sales/rules.md", "답장은 12시간 안에"),
            ("roles/dev/rules.md", "시험을 같이 넣는다"),
        ] {
            let file = repo.join(path);
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, format!("---\nkind: rule\n---\n# 끝\n\n- {line}\n")).unwrap();
        }
        crate::scratch::git_repo(
            &repo,
            None,
            &[("user.name", "a"), ("user.email", "a@example.invalid")],
            &[],
            "규칙",
        );
        let data = tmp.join("data");
        let paths = |scope: &Scope| {
            rules_of(&data, &repo, scope)
                .into_iter()
                .map(|(_, p)| p)
                .collect::<Vec<_>>()
        };
        let mine = Scope::Path(
            vec!["sales".into()],
            Box::new(Scope::Cards(vec!["shop".into()])),
        );
        assert_eq!(
            paths(&mine),
            [
                "company/rules/work.md",
                "roles/sales/rules.md",
                "services/shop/done.md"
            ]
        );
        assert_eq!(paths(&Scope::Cards(Vec::new())).len(), 5);
        assert_eq!(
            written_rule(
                &repo,
                "company/rules/work.md",
                "견적서는 30일 동안 유효하다"
            )
            .as_deref(),
            Some("- 견적서는 30일 동안 유효하다")
        );
        assert_eq!(
            written_rule(&repo, "company/rules/work.md", "없는 줄"),
            None
        );
    }
}

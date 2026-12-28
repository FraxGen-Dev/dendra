use super::*;
use dendra_core::personal::index::{self, Index, Kind};
use dendra_core::personal::suspect::{self, Status};
use dendra_core::personal::{links, weight};

const ASK_PAIRS: usize = 40;
const ASKED_KEEP: usize = 4000;
const LOOKED_KEEP: usize = 20_000;
const LINES_PER_DAY: usize = 200;
const MISSED_KEEP: usize = 100;
const MISSED: &str = "knowledge_find_missed";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Doubt {
    pub old: String,
    pub new: String,
    pub old_path: String,
    pub new_path: String,
    pub ordered: bool,
    pub free: bool,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub(super) struct Look {
    #[serde(default)]
    pub pairs: Vec<Doubt>,
    #[serde(default)]
    pub lines: Vec<u64>,
}

#[derive(Default)]
struct Entered(HashMap<String, Vec<(i64, String)>>);

impl Entered {
    fn at(&mut self, repo: &Path, path: &str, text: &str) -> Option<i64> {
        let lines = self.0.entry(path.to_string()).or_insert_with(|| {
            let out = git_text(repo, &["blame", "--line-porcelain", "HEAD", "--", path])
                .unwrap_or_default();
            let mut at = None;
            let mut lines = Vec::new();
            for line in out.lines() {
                if let Some(t) = line.strip_prefix("committer-time ") {
                    at = t.trim().parse().ok();
                } else if let (Some(body), Some(at)) = (line.strip_prefix('\t'), at) {
                    lines.push((at, links::squeeze(body)));
                }
            }
            lines
        });
        let want = links::squeeze(text.trim_end_matches('…'));
        lines.iter().find(|l| l.1.contains(&want)).map(|l| l.0)
    }
}

fn later(repo: &Path, x: &Index, seen: &mut Entered, a: usize, b: usize) -> Option<bool> {
    let (p, q) = (&x.items[a], &x.items[b]);
    if p.path != q.path && !p.date.is_empty() && !q.date.is_empty() && p.date != q.date {
        return Some(p.date < q.date);
    }
    let at = (
        seen.at(repo, &p.path, &p.text),
        seen.at(repo, &q.path, &q.text),
    );
    match at {
        (Some(m), Some(n)) if m != n => Some(m < n),
        _ => (p.path == q.path).then_some(b > a),
    }
}

fn free(old: &index::Item, new: &index::Item) -> bool {
    matches!(
        (old.kind, new.kind),
        (Kind::Fact, Kind::Fact) | (Kind::Tried, Kind::Tried | Kind::Fact)
    ) && ![old, new].iter().any(|i| {
        links::values(&i.text)
            .iter()
            .any(|v| matches!(v.unit, "원" | "$"))
    }) && rules::check(&format!("- {}", old.text), &format!("- {}", new.text))
        .is_ok_and(|a| !a.any())
}

pub(super) fn to_look(repo: &Path, st: &State, changed: &[String]) -> Look {
    let mut out = Look::default();
    let Ok(x) = index::of(repo) else {
        return out;
    };
    let looked: HashSet<u64> = st.looked.iter().copied().collect();
    let asked: HashSet<u64> = st.asked.iter().copied().collect();
    let mut sources: Vec<usize> = (0..x.items.len())
        .filter(|i| {
            let y = &x.items[*i];
            suspect::comparable(y.kind)
                && x.current(*i)
                && !(y.kind == Kind::Rule && weight::from_template(&y.text))
                && !looked.contains(&suspect::line_key(&y.text))
        })
        .collect();
    sources.sort_by_key(|i| (!changed.contains(&x.items[*i].path), std::cmp::Reverse(*i)));
    let mut seen = HashSet::new();
    let mut entered = Entered::default();
    for i in sources {
        let me = &x.items[i];
        let key = suspect::line_key(&me.text);
        let new: Vec<(usize, (u64, u64))> = x
            .similar(i, suspect::SIMILAR)
            .into_iter()
            .map(|j| {
                (
                    j,
                    suspect::pair_key(key, suspect::line_key(&x.items[j].text)),
                )
            })
            .filter(|(_, p)| {
                !x.both.contains(p) && !asked.contains(&pair_id(*p)) && !seen.contains(p)
            })
            .collect();
        if out.pairs.len() + new.len() > ASK_PAIRS || out.lines.len() == LINES_PER_DAY {
            break;
        }
        out.lines.push(key);
        for (j, p) in new {
            seen.insert(p);
            let order = later(repo, &x, &mut entered, i, j);
            let (o, n) = if order == Some(false) { (j, i) } else { (i, j) };
            let (o, n) = (&x.items[o], &x.items[n]);
            out.pairs.push(Doubt {
                old: o.text.clone(),
                new: n.text.clone(),
                old_path: o.path.clone(),
                new_path: n.path.clone(),
                ordered: order.is_some(),
                free: order.is_some() && free(o, n),
            });
        }
    }
    out
}

fn pair_id(p: (u64, u64)) -> u64 {
    p.0.wrapping_mul(0x0100_0000_01b3) ^ p.1
}

fn key(d: &Doubt) -> u64 {
    pair_id(suspect::pair_key(
        suspect::line_key(&d.old),
        suspect::line_key(&d.new),
    ))
}

pub(super) fn note(repo: &Path, look: &Look) -> String {
    let rows: Vec<_> = look
        .pairs
        .iter()
        .map(|d| {
            (
                d.old.as_str(),
                d.old_path.as_str(),
                d.new.as_str(),
                d.new_path.as_str(),
                d.ordered,
            )
        })
        .collect();
    suspect::note(lang::repo(repo), &rows)
}

pub(super) fn looked(st: &mut State, look: &Look) {
    st.asked.extend(look.pairs.iter().map(key));
    st.looked.extend(look.lines.iter().copied());
    let over = st.asked.len().saturating_sub(ASKED_KEEP);
    st.asked.drain(..over);
    let over = st.looked.len().saturating_sub(LOOKED_KEEP);
    st.looked.drain(..over);
}

pub(super) fn record(
    sessions: &Sessions,
    repo: &Path,
    old: &str,
    new: &str,
    status: Status,
    by: &str,
) -> Result<(String, Vec<String>), String> {
    let l = lang::repo(repo);
    let today = sessions.store().today()?;
    let mut adds = Vec::new();
    if status == Status::Done {
        adds.push((
            links::CHANGES_PATH,
            links::changes_head(l).to_string(),
            links::change_line(&today, old, new, by),
        ));
    }
    adds.push((
        suspect::CHECKED_PATH,
        t_in!(
            l,
            "# 가려 본 것\n\n값이 달라 보여 견줘 본 두 줄. wait는 바뀐 것 같아 확인 중, done은 바뀜, both는 둘 다 맞음이다. \
             다시 묻지 않는다.\n\n"
        )
        .to_string(),
        suspect::checked_line(&today, status, old, new),
    ));
    let _b = crate::cards::board_lock();
    let mut files = Vec::new();
    for (path, head_text, line) in &adds {
        let file = native(repo, path);
        let was = std::fs::read_to_string(&file).ok();
        let mut t = was.clone().unwrap_or_default();
        if file.exists()
            && committed_text(repo, path).map(|c| c.replace('\r', "")) != Ok(t.replace('\r', ""))
        {
            return Err(t!(
                "{path}에 커밋하지 않은 고침이 있어 적지 않았습니다.",
                path = path
            ));
        }
        if t.is_empty() {
            t = head_text.clone();
        }
        if !t.ends_with('\n') {
            t.push('\n');
        }
        t.push_str(line);
        t.push('\n');
        files.push((file, t, path.to_string(), was));
    }
    let paths: Vec<String> = files.iter().map(|f| f.2.clone()).collect();
    let what = format!("{}: {}", commit_prefix(l), paths.join(", "));
    let done = (|| {
        for (file, t, ..) in &files {
            if let Some(dir) = file.parent() {
                std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
            }
            std::fs::write(file, t).map_err(|e| e.to_string())?;
        }
        dendra_core::board::git::commit_paths_as(repo, &paths, &what, None)
    })();
    if done.is_err() {
        for (file, _, _, was) in &files {
            let _ = match was {
                Some(w) => std::fs::write(file, w),
                None => std::fs::remove_file(file),
            };
        }
    }
    Ok((done?, paths))
}

fn still(repo: &Path, d: &Doubt) -> bool {
    let Ok(x) = index::of(repo) else {
        return false;
    };
    let has = |text: &str| (0..x.items.len()).any(|i| x.current(i) && x.items[i].text == text);
    has(&d.old) && has(&d.new)
}

pub(super) fn judged(
    sessions: &Sessions,
    repo: &Path,
    st: &mut State,
    d: &Doubt,
    verdict: &str,
    tainted: bool,
    by: &str,
) -> Result<bool, String> {
    if !still(repo, d) {
        return Ok(false);
    }
    let (ask, status) = match verdict {
        "both" => (false, Some(Status::Both)),
        "changed" if d.free && !tainted => (false, Some(Status::Done)),
        "changed" => (true, d.ordered.then_some(Status::Wait)),
        "unsure" => (true, None),
        _ => return Ok(false),
    };
    if let Some(status) = status {
        record(sessions, repo, &d.old, &d.new, status, by)?;
    }
    if ask {
        let at = now_text(sessions);
        let what = t!("{new} (전: {old})", new = one(&d.new), old = one(&d.old));
        push(
            st,
            Item {
                kind: "pair".into(),
                state: "confirm".into(),
                what,
                why: t!("값이 달라 보입니다").to_string(),
                change: Change::Pair {
                    old: d.old.clone(),
                    new: d.new.clone(),
                    old_path: d.old_path.clone(),
                    new_path: d.new_path.clone(),
                    ordered: d.ordered,
                },
                by: by.to_string(),
                at,
                ..blank()
            },
        );
    }
    Ok(true)
}

pub(crate) fn found(sessions: &Sessions, repo: &Path, words: &[String]) -> Result<(), String> {
    let x = index::of(repo)?;
    let Some(first) = words.first() else {
        return Ok(());
    };
    let hit = |w: &[String]| !x.matched(w).is_empty();
    if !hit(words) {
        let mut missed = missed_list(sessions);
        let line = one(&words.join(" / "));
        if !missed.contains(&line) {
            missed.push(line);
            let over = missed.len().saturating_sub(MISSED_KEEP);
            missed.drain(..over);
            sessions.store().set_setting(
                MISSED,
                &serde_json::to_string(&missed).map_err(|e| e.to_string())?,
            )?;
        }
        return Ok(());
    }
    if words.len() < 2 || hit(std::slice::from_ref(first)) {
        return Ok(());
    }
    propose_also(sessions, repo, &x, first, &words[1..])
}

fn propose_also(
    sessions: &Sessions,
    repo: &Path,
    x: &index::Index,
    word: &str,
    others: &[String],
) -> Result<(), String> {
    let word = word.trim();
    let n = word.chars().count();
    if !(2..=20).contains(&n) || !word.chars().all(|c| c.is_alphanumeric() || c == ' ') {
        return Ok(());
    }
    let facts: Vec<&index::Item> = x
        .matched(others)
        .into_iter()
        .map(|i| &x.items[i])
        .filter(|i| i.kind == Kind::Fact)
        .collect();
    let [fact] = facts.as_slice() else {
        return Ok(());
    };
    let text = committed_text(repo, &fact.path)?;
    let owned = |line: &str| {
        use dendra_core::personal::facts::{split_also, split_owner};
        let owner = split_owner(split_also(line).0).1;
        owner.map(|o| t_in!(lang::repo(repo), "역할 {name}", name = o))
    };
    let Some(before) = text.lines().find(|line| {
        line.starts_with("- ") && line.contains(fact.name.as_str()) && owned(line) == fact.owner
    }) else {
        return Ok(());
    };
    let (value, mut also) = dendra_core::personal::facts::split_also(before);
    also.push(word);
    let after = format!(
        "{value}{}",
        dendra_core::personal::facts::also_suffix(lang::repo(repo), &also)
    );
    let _g = lock();
    let mut st = load(sessions)?;
    let same = |i: &Item| matches!(&i.change, Change::Edit { before: b, .. } if b == before);
    if st.items.iter().any(same) {
        return Ok(());
    }
    let at = now_text(sessions);
    push(
        &mut st,
        Item {
            kind: "fact".into(),
            state: "confirm".into(),
            what: t!(
                "\"{word}\"(으)로도 찾게 하기: {name}",
                word = word,
                name = fact.name
            ),
            why: t!("이 말로는 못 찾고 다른 말로 찾았습니다").to_string(),
            change: Change::Edit {
                path: fact.path.clone(),
                before: before.to_string(),
                after,
            },
            by: node_title().to_string(),
            at,
            ..blank()
        },
    );
    save(sessions, &st)
}

fn now_text(sessions: &Sessions) -> String {
    sessions.store().now().unwrap_or_default()
}

fn blank() -> Item {
    serde_json::from_value(serde_json::json!({
        "id": 0, "kind": "", "state": "", "what": "", "why": "", "by": "", "at": "",
        "change": {"type": "no_ask", "what": ""},
    }))
    .expect("빈 항목")
}

fn missed_list(sessions: &Sessions) -> Vec<String> {
    sessions
        .store()
        .setting(MISSED)
        .ok()
        .flatten()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

pub(super) fn health(sessions: &Sessions, repo: &Path, items: &[Item]) -> Option<Health> {
    let x = index::of(repo).ok()?;
    let waiting = items
        .iter()
        .filter(|i| i.state == "confirm" && matches!(i.change, Change::Pair { .. }))
        .count();
    Some(Health {
        doubts: waiting as u32,
        missed: missed_list(sessions)
            .iter()
            .filter(|m| {
                let words: Vec<String> = m.split(" / ").map(String::from).collect();
                x.matched(&words).is_empty()
            })
            .count() as u32,
        repeats: suspect::repeats(&x.items) as u32,
    })
}

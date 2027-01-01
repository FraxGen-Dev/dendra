use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use dendra_core::adapter::AuthWant;
use dendra_core::lang;
use dendra_core::personal::{done, facts as book, index, suspect};
use dendra_core::proto::TurnReport;
use dendra_core::proto::curator::{Change, CuratorOp, FactLine};
use dendra_core::{t, t_in};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::*;
use crate::session::{RunBy, Sessions};
use crate::unattended::{After, Job};

mod near;
mod read;
mod weigh;

use read::{Found, Kind};

pub(crate) const QUIET: &str = "fill";
const REF: &str = "문서 읽기:";
const AT_ONCE: usize = 2;
const DOCS_MAX: usize = 20;
const CHUNKS_MAX: usize = 300;
const CANDS_MAX: usize = 3000;
const FAILS_MAX: u32 = 3;
const DECISIONS_DIR: &str = "company/decisions";

#[derive(Debug, Clone)]
pub enum FillOp {
    View,
    Add {
        name: String,
        data: String,
    },
    Start,
    Stop,
    Drop {
        doc: u32,
    },
    Put {
        picks: Vec<Pick>,
        by: Option<String>,
    },
    Discard {
        ids: Vec<u32>,
    },
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pick {
    pub id: u32,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub value: Option<String>,
    #[serde(default)]
    pub old: Option<String>,
    #[serde(default)]
    pub replace: bool,
    #[serde(default)]
    pub only: Option<Vec<String>>,
    #[serde(default)]
    pub confirm: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Store {
    next: u32,
    docs: Vec<Doc>,
    cands: Vec<Cand>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Doc {
    id: u32,
    name: String,
    chars: usize,
    chunks: u32,
    done: Vec<u32>,
    failed: Vec<u32>,
    reading: bool,
    secrets: u32,
    #[serde(default)]
    already: u32,
    #[serde(default)]
    sizes: Vec<u32>,
    dropped: u32,
    cost: f64,
    streak: u32,
    note: String,
    #[serde(default)]
    to_weigh: Vec<u32>,
}

impl Doc {
    fn read_all(&self) -> bool {
        self.done.len() + self.failed.len() >= self.chunks as usize
    }

    fn left(&self) -> bool {
        !self.read_all() || !self.failed.is_empty() || !self.to_weigh.is_empty()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Cand {
    id: u32,
    doc: u32,
    found: Found,
    #[serde(default)]
    weighed: Option<Weighed>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Weighed {
    changed: Vec<(String, Option<String>)>,
    same: Option<String>,
    clash: Vec<u32>,
}

const WEIGH: u32 = 1 << 20;

type Asked = (PathBuf, String, u32, Vec<u32>, Vec<String>, Vec<String>);
static ASKED: Mutex<Vec<Asked>> = Mutex::new(Vec::new());

static LOCK: Mutex<()> = Mutex::new(());
static LIVE: Mutex<Vec<(PathBuf, String, u32, u32)>> = Mutex::new(Vec::new());
static HANDING: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

struct Handing(PathBuf);

impl Handing {
    fn new(data: &Path) -> Handing {
        held(&HANDING).push(data.to_path_buf());
        Handing(data.to_path_buf())
    }
}

impl Drop for Handing {
    fn drop(&mut self) {
        let mut all = held(&HANDING);
        if let Some(at) = all.iter().position(|x| *x == self.0) {
            all.remove(at);
        }
    }
}

fn held<T>(m: &'static Mutex<T>) -> std::sync::MutexGuard<'static, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

fn head_of(key: &str) -> String {
    format!("{:016x}-", suspect::line_key(key))
}

struct Place {
    repo: PathBuf,
    key: String,
    data: PathBuf,
}

impl Place {
    fn of(sessions: &Sessions) -> Result<Place, String> {
        let repo = repo_of(sessions)?;
        let data = sessions
            .data_dir()
            .ok_or_else(|| t!("데이터 폴더가 없어 문서를 받지 못합니다.").to_string())?
            .to_path_buf();
        Ok(Place {
            key: repo.display().to_string(),
            repo,
            data,
        })
    }

    fn dir(&self) -> PathBuf {
        self.data.join("fill")
    }

    fn head(&self) -> String {
        head_of(&self.key)
    }

    fn file(&self, doc: u32) -> PathBuf {
        self.dir().join(format!("{}{doc}.json", self.head()))
    }

    fn load(&self, sessions: &Sessions) -> Result<Store, String> {
        let text = sessions
            .store()
            .setting(&format!("curator_fill:{}", self.key))?;
        Ok(text
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default())
    }

    fn save(&self, sessions: &Sessions, st: &Store) -> Result<(), String> {
        let text = serde_json::to_string(st).map_err(|e| e.to_string())?;
        sessions
            .store()
            .set_setting(&format!("curator_fill:{}", self.key), &text)
    }

    fn chunks(&self, doc: u32) -> Option<Vec<String>> {
        serde_json::from_str(&std::fs::read_to_string(self.file(doc)).ok()?).ok()
    }

    fn live(&self, doc: u32) -> Vec<u32> {
        held(&LIVE)
            .iter()
            .filter(|x| x.0 == self.data && x.1 == self.key && x.2 == doc)
            .map(|x| x.3)
            .collect()
    }

    fn forget(&self, doc: u32, chunk: u32) {
        held(&LIVE)
            .retain(|x| !(x.0 == self.data && x.1 == self.key && x.2 == doc && x.3 == chunk));
    }

    fn busy(&self) -> bool {
        held(&LIVE)
            .iter()
            .any(|x| x.0 == self.data && x.1 == self.key)
            || held(&HANDING).contains(&self.data)
    }

    fn tidy(&self, st: &mut Store) {
        if !self.busy() {
            st.docs.iter_mut().for_each(|d| d.reading = false);
        }
        let head = self.head();
        let keep: Vec<PathBuf> = st
            .docs
            .iter()
            .filter(|d| !(d.read_all() && d.failed.is_empty()))
            .map(|d| self.file(d.id))
            .collect();
        for e in std::fs::read_dir(self.dir())
            .into_iter()
            .flatten()
            .flatten()
        {
            if e.file_name().to_string_lossy().starts_with(&head) && !keep.contains(&e.path()) {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
}

fn base64(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() / 4 * 3);
    let (mut bits, mut n) = (0u32, 0u32);
    for c in s.trim_end_matches('=').bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        bits = (bits << 6) | u32::from(v);
        n += 6;
        if n >= 8 {
            n -= 8;
            out.push((bits >> n) as u8);
        }
    }
    Some(out)
}

pub(crate) fn handle(sessions: &Sessions, op: FillOp) -> Result<Value, String> {
    let place = Place::of(sessions)?;
    let mut notes = Vec::new();
    if matches!(op, FillOp::Add { .. } | FillOp::Start) && is_staff(&place) {
        return Err(staff_refused());
    }
    match op {
        FillOp::View => {}
        FillOp::Add { name, data } => add(sessions, &place, &name, &data)?,
        FillOp::Start => {
            let _busy = Handing::new(&place.data);
            {
                let _g = held(&LOCK);
                let mut st = place.load(sessions)?;
                place.tidy(&mut st);
                for d in &mut st.docs {
                    if d.left() {
                        d.failed.clear();
                        d.streak = 0;
                        d.note.clear();
                        d.reading = true;
                    }
                }
                place.save(sessions, &st)?;
            }
            pump(sessions, &place)?;
        }
        FillOp::Stop => {
            let _g = held(&LOCK);
            let mut st = place.load(sessions)?;
            st.docs.iter_mut().for_each(|d| d.reading = false);
            place.save(sessions, &st)?;
        }
        FillOp::Drop { doc } => {
            let _g = held(&LOCK);
            let mut st = place.load(sessions)?;
            st.docs.retain(|d| d.id != doc);
            st.cands.retain(|c| c.doc != doc);
            place.tidy(&mut st);
            place.save(sessions, &st)?;
        }
        FillOp::Discard { ids } => {
            let _g = held(&LOCK);
            let mut st = place.load(sessions)?;
            st.cands.retain(|c| !ids.contains(&c.id));
            settle(&mut st);
            place.save(sessions, &st)?;
        }
        FillOp::Put { picks, by } => notes = put(sessions, &place, &picks, by.as_deref())?,
    }
    view(sessions, &place, notes)
}

fn settle(st: &mut Store) {
    let Store { docs, cands, .. } = st;
    for d in docs.iter_mut() {
        d.to_weigh.retain(|id| cands.iter().any(|c| c.id == *id));
    }
    docs.retain(|d| d.left() || cands.iter().any(|c| c.doc == d.id));
}

fn add(sessions: &Sessions, place: &Place, name: &str, data: &str) -> Result<(), String> {
    let name = name.rsplit(['/', '\\']).next().unwrap_or_default().trim();
    if data.len() > read::FILE_MAX / 3 * 4 + 8 {
        return Err(t!(
            "파일이 너무 큽니다({n}MB까지). 나눠서 넣어 주세요.",
            n = read::FILE_MAX / 1024 / 1024
        ));
    }
    let bytes = base64(data).ok_or_else(|| t!("파일을 받지 못했습니다.").to_string())?;
    let doc = read::extract(name, &bytes)?;
    let chunks = read::chunks(&doc);
    let _g = held(&LOCK);
    let mut st = place.load(sessions)?;
    place.tidy(&mut st);
    let waiting: usize = st
        .docs
        .iter()
        .map(|d| d.chunks as usize - d.done.len().min(d.chunks as usize))
        .sum();
    if st.docs.len() >= DOCS_MAX || waiting + chunks.len() > CHUNKS_MAX {
        return Err(t!(
            "한 번에 넣을 수 있는 양을 넘었습니다. 넣어 둔 것을 먼저 읽고 정한 뒤 나머지를 넣어 주세요."
        )
        .into());
    }
    st.next += 1;
    let id = st.next;
    std::fs::create_dir_all(place.dir()).map_err(|e| e.to_string())?;
    let text = serde_json::to_string(&chunks).map_err(|e| e.to_string())?;
    std::fs::write(place.file(id), text).map_err(|e| e.to_string())?;
    st.docs.push(Doc {
        id,
        name: if name.is_empty() {
            t!("붙인 글").into()
        } else {
            done::clean(name, 80)
        },
        chars: doc.text.chars().count(),
        chunks: chunks.len() as u32,
        sizes: chunks.iter().map(|c| c.len() as u32).collect(),
        secrets: doc.secrets,
        ..Doc::default()
    });
    place.save(sessions, &st)
}

fn pump(sessions: &Sessions, place: &Place) -> Result<(), String> {
    if is_staff(place) {
        return Ok(());
    }
    let known = known_now(place)?;
    loop {
        let job = {
            let _g = held(&LOCK);
            let mut st = place.load(sessions)?;
            let running = held(&LIVE)
                .iter()
                .filter(|x| x.0 == place.data && x.1 == place.key)
                .count();
            if running >= AT_ONCE || st.cands.len() >= CANDS_MAX {
                return Ok(());
            }
            let next = st.docs.iter().filter(|d| d.reading).find_map(|d| {
                let live = place.live(d.id);
                (0..d.chunks)
                    .find(|c| !d.done.contains(c) && !d.failed.contains(c) && !live.contains(c))
                    .map(|c| (d.id, c))
            });
            let Some((doc, chunk)) = next else {
                let Some((doc, message)) = next_weighing(place, &mut st, &known, &now(sessions))
                else {
                    place.save(sessions, &st)?;
                    return Ok(());
                };
                place.save(sessions, &st)?;
                let job = job(sessions, place, doc, WEIGH, message)?;
                held(&LIVE).push((place.data.clone(), place.key.clone(), doc, WEIGH));
                drop(_g);
                if let Err(e) = sessions.enqueue(job) {
                    place.forget(doc, WEIGH);
                    return Err(e);
                }
                continue;
            };
            let Some(text) = place
                .chunks(doc)
                .and_then(|c| c.into_iter().nth(chunk as usize))
            else {
                if let Some(d) = st.docs.iter_mut().find(|d| d.id == doc) {
                    d.reading = false;
                    d.note = t!("넣어 둔 글이 없어졌습니다. 버리고 다시 넣어 주세요.").into();
                }
                place.save(sessions, &st)?;
                continue;
            };
            let message = read::prompt(lang::repo(&place.repo), &text);
            let job = job(sessions, place, doc, chunk, message)?;
            held(&LIVE).push((place.data.clone(), place.key.clone(), doc, chunk));
            (job, doc, chunk)
        };
        let (job, doc, chunk) = job;
        if let Err(e) = sessions.enqueue(job) {
            place.forget(doc, chunk);
            return Err(e);
        }
    }
}

fn next_weighing(place: &Place, st: &mut Store, known: &Known, now: &str) -> Option<(u32, String)> {
    let Store { docs, cands, .. } = st;
    for d in docs.iter_mut().filter(|d| d.reading && d.read_all()) {
        if !place.live(d.id).is_empty() {
            continue;
        }
        d.to_weigh.retain(|id| cands.iter().any(|c| c.id == *id));
        let batch: Vec<&Cand> = cands
            .iter()
            .filter(|c| d.to_weigh.contains(&c.id))
            .take(weigh::NEW_MAX)
            .collect();
        let news: Vec<String> = batch.iter().map(|c| line_of(&c.found)).collect();
        let olds = known.shortlist(&batch);
        if batch.is_empty() || (olds.is_empty() && batch.len() < 2) {
            d.to_weigh.clear();
            d.reading = false;
            continue;
        }
        let ids: Vec<u32> = batch.iter().map(|c| c.id).collect();
        let message = weigh::prompt(
            lang::repo(&place.repo),
            now.get(..10).unwrap_or_default(),
            &olds,
            &news,
        );
        let mut asked = held(&ASKED);
        asked.retain(|a| !(a.0 == place.data && a.1 == place.key && a.2 == d.id));
        asked.push((place.data.clone(), place.key.clone(), d.id, ids, news, olds));
        return Some((d.id, message));
    }
    None
}

fn after_weighing(
    place: &Place,
    st: &mut Store,
    at: usize,
    r: &Result<TurnReport, String>,
    cut: bool,
) {
    let doc = st.docs[at].id;
    let asked = {
        let mut all = held(&ASKED);
        all.iter()
            .position(|a| a.0 == place.data && a.1 == place.key && a.2 == doc)
            .map(|i| all.remove(i))
    };
    let Some((_, _, _, ids, news, olds)) = asked.filter(|_| !cut) else {
        return;
    };
    if let Ok(rep) = r {
        st.docs[at].cost += rep.cost_usd.unwrap_or(0.0);
    }
    let verdict = match r {
        Ok(rep) if !rep.is_error => weigh::answer(&rep.text, &olds, &news),
        _ => None,
    };
    st.docs[at].to_weigh.retain(|id| !ids.contains(id));
    let Some(v) = verdict else {
        st.docs[at].note =
            t!("지금 회사에 적힌 것과 견주지 못한 것이 있습니다. 바뀐 값이 있는지 직접 봐 주세요.")
                .into();
        return;
    };
    let mut out: Vec<Weighed> = vec![Weighed::default(); ids.len()];
    for (n, o, line) in v.changed {
        out[n].changed.push((olds[o].clone(), line));
    }
    for (n, o) in v.same {
        out[n].same.get_or_insert_with(|| olds[o].clone());
    }
    for (a, b) in v.clash {
        out[a].clash.push(ids[b]);
        out[b].clash.push(ids[a]);
    }
    for (id, w) in ids.iter().zip(out) {
        if let Some(c) = st.cands.iter_mut().find(|c| c.id == *id) {
            c.weighed = Some(w);
        }
    }
}

fn line_of(f: &Found) -> String {
    let line = if f.kind == Kind::Rule {
        f.value.clone()
    } else {
        format!("{}: {}", f.name, f.value)
    };
    if line.contains(f.quote.trim_end_matches('.')) {
        line
    } else {
        format!("{line} ({})", f.quote)
    }
}

fn is_staff(place: &Place) -> bool {
    dendra_core::hosting::me::is_staff(&place.data)
}

fn staff_refused() -> String {
    t!("문서로 채우기는 승인하는 분의 PC에서 합니다.").into()
}

fn label() -> String {
    t!("폴폴 문서 읽기").into()
}

fn job(
    sessions: &Sessions,
    place: &Place,
    doc: u32,
    chunk: u32,
    message: String,
) -> Result<Job, String> {
    let (node_id, options) = blank_session(sessions, &place.repo, label(), QUIET)?;
    Ok(Job {
        reserved: None,
        node_id,
        message,
        options,
        by: RunBy {
            cause: "person",
            cause_ref: Some(format!("{REF}{}{doc}:{chunk}", place.head())),
            auth: AuthWant::Inherit,
            requester: Some(sessions.me_name()),
            via: Vec::new(),
            slot: None,
            tree: None,
        },
        after: After::Nothing,
        slot: None,
    })
}

pub(crate) fn owns(by: &RunBy) -> bool {
    by.cause_ref.as_deref().is_some_and(|r| r.starts_with(REF))
}

pub(crate) fn after(sessions: &Sessions, node: i64, r: &Result<TurnReport, String>, by: &RunBy) {
    if let Err(e) = after_inner(sessions, node, r, by) {
        eprintln!("dndr daemon: {}", t!("폴폴 실행 뒤 처리 실패: {e}", e = e));
    }
}

fn after_inner(
    sessions: &Sessions,
    node: i64,
    r: &Result<TurnReport, String>,
    by: &RunBy,
) -> Result<(), String> {
    let _ = sessions.store().set_node_status(node, Some("archived"));
    let Some((mark, doc, chunk)) = by
        .cause_ref
        .as_deref()
        .and_then(|r| r.strip_prefix(REF))
        .and_then(|r| r.split_once('-'))
        .and_then(|(mark, rest)| {
            let (d, c) = rest.split_once(':')?;
            Some((
                format!("{mark}-"),
                d.parse::<u32>().ok()?,
                c.parse::<u32>().ok()?,
            ))
        })
    else {
        return Ok(());
    };
    let data = sessions.data_dir().map(Path::to_path_buf);
    let _busy = data.as_deref().map(Handing::new);
    let locked = held(&LOCK);
    held(&LIVE).retain(|x| {
        !(data.as_ref() == Some(&x.0) && head_of(&x.1) == mark && x.2 == doc && x.3 == chunk)
    });
    let place = Place::of(sessions)?;
    if place.head() != mark {
        return Ok(());
    }
    let cut = matches!(r, Ok(rep) if rep.outcome == "daemon_stopped");
    {
        let _g = locked;
        let mut st = place.load(sessions)?;
        let text = place
            .chunks(doc)
            .and_then(|c| c.into_iter().nth(chunk as usize));
        let Some(at) = st.docs.iter().position(|d| d.id == doc) else {
            return Ok(());
        };
        if chunk == WEIGH {
            after_weighing(&place, &mut st, at, r, cut);
            settle(&mut st);
            place.save(sessions, &st)?;
            drop(_g);
            return if cut { Ok(()) } else { pump(sessions, &place) };
        }
        if cut || st.docs[at].done.contains(&chunk) {
            return Ok(());
        }
        let found = match (r, &text) {
            (Ok(rep), Some(text)) if !rep.is_error => read::answer(&rep.text, text),
            _ => None,
        };
        if let Ok(rep) = r {
            st.docs[at].cost += rep.cost_usd.unwrap_or(0.0);
        }
        match found {
            Some((found, dropped)) => {
                st.docs[at].done.push(chunk);
                st.docs[at].streak = 0;
                st.docs[at].dropped += dropped;
                for f in found {
                    if st.cands.len() < CANDS_MAX && !st.cands.iter().any(|c| twin(&c.found, &f)) {
                        st.next += 1;
                        st.cands.push(Cand {
                            id: st.next,
                            doc,
                            found: f,
                            weighed: None,
                        });
                    }
                }
            }
            None => {
                let d = &mut st.docs[at];
                d.failed.push(chunk);
                d.streak += 1;
                let why = match r {
                    Err(e) => done::clean(e, 200),
                    Ok(rep) if rep.is_error => done::clean(&rep.outcome, 80),
                    Ok(_) => t!("답의 꼴이 달랐습니다").into(),
                };
                d.note = t!("읽지 못한 조각이 있습니다: {why}", why = why);
                if d.streak >= FAILS_MAX {
                    d.reading = false;
                }
            }
        }
        if st.docs[at].read_all() {
            st.docs[at].to_weigh = st
                .cands
                .iter()
                .filter(|c| c.doc == doc && c.weighed.is_none() && c.found.kind != Kind::Tried)
                .map(|c| c.id)
                .collect();
            if st.docs[at].to_weigh.is_empty() {
                st.docs[at].reading = false;
            }
            if st.docs[at].failed.is_empty() {
                let _ = std::fs::remove_file(place.file(doc));
            }
        }
        place.save(sessions, &st)?;
    }
    if cut {
        return Ok(());
    }
    pump(sessions, &place)
}

// ---------------------------------------------------------------------------------------------

fn twin(a: &Found, b: &Found) -> bool {
    a.kind == b.kind
        && match a.kind {
            Kind::Rule => rules::near_equal(&a.value, &b.value),
            _ => book::key(&a.name) == book::key(&b.name) && facts::same_value(&a.value, &b.value),
        }
}

fn clash(a: &Found, b: &Found) -> bool {
    let digits = |s: &str| -> String { s.chars().filter(char::is_ascii_digit).collect() };
    book::key(&a.name) == book::key(&b.name)
        && !twin(a, b)
        && if a.kind != b.kind {
            a.kind != Kind::Tried
                && b.kind != Kind::Tried
                && near::numbers_differ(&a.value, &b.value)
        } else if a.kind == Kind::Rule {
            rules::similar(&a.value, &b.value) && digits(&a.value) != digits(&b.value)
        } else {
            true
        }
}

struct Line {
    kind: Kind,
    text: String,
    path: String,
    name: Option<String>,
    bare: String,
}

fn bare_squeeze(s: &str) -> String {
    rules::bare(s)
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect()
}

const SAME_MIN: usize = 8;

struct Known {
    near: near::Lines,
    lines: Vec<Line>,
    named: HashMap<(bool, String), usize>,
    exact: HashMap<String, usize>,
    by_text: HashMap<String, usize>,
    words: HashMap<String, Vec<usize>>,
    idx: Arc<index::Index>,
}

#[derive(Clone)]
enum Against {
    New,
    Same,
    Differs {
        olds: Vec<Old>,
        named: bool,
        alike: bool,
    },
}

#[derive(Clone)]
struct Old {
    text: String,
    path: String,
    kind: Kind,
    line: Option<String>,
}

fn shown_as(olds: &[Old]) -> String {
    olds.iter()
        .map(|o| o.text.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

fn decision_parts<'a>(title: &'a str, text: &'a str) -> Option<(&'a str, &'a str)> {
    let line = text.strip_prefix(title)?.trim_start_matches(':').trim();
    let name = title.trim_start_matches(|c: char| c.is_ascii_digit() || c == ' ' || c == '-');
    let value = match line.split_once(':') {
        Some((h, v)) if ["결정", "Decision"].contains(&h.trim()) => v.trim(),
        Some((h, _))
            if [
                "이유",
                "검토한 대안",
                "결정자",
                "이전 결정",
                "Reason",
                "Why",
                "Alternatives",
                "Decided by",
            ]
            .contains(&h.trim()) =>
        {
            return None;
        }
        _ => line,
    };
    Some((name, value))
}

fn ours(path: &str, text: &str) -> bool {
    if text.contains(['<', '‹']) {
        return false;
    }
    let guide = (path.ends_with("README.md") && path != RULE_FILE)
        || path.contains("/_template/")
        || path.starts_with("board/")
        || path.starts_with("skills/")
        || path.starts_with('.')
        || !path.contains('/')
        || BASE_ROLES
            .iter()
            .any(|r| path.starts_with(&format!("roles/{r}/")));
    !guide && !dendra_core::personal::slim::shipped_text(text)
}

impl Old {
    fn fixable(&self) -> bool {
        match self.kind {
            Kind::Decision => false,
            Kind::Rule => {
                (self.path.starts_with("company/")
                    && !self
                        .path
                        .eq_ignore_ascii_case(dendra_core::personal::team::GOALS))
                    || dendra_core::personal::team::role_of(&self.path).is_some()
                    || super::service_of_rule(&self.path).is_some()
            }
            _ => true,
        }
    }
}

impl Line {
    fn old(&self, line: Option<String>) -> Old {
        Old {
            text: self.text.clone(),
            path: self.path.clone(),
            kind: self.kind,
            line,
        }
    }
}

impl Known {
    fn judged(&self, c: &Cand) -> Against {
        let plain = self.against(&c.found);
        let Some(w) = &c.weighed else {
            return plain;
        };
        let alive = |text: &String| self.by_text.get(text).map(|i| &self.lines[*i]);
        let mut olds: Vec<Old> = w
            .changed
            .iter()
            .filter_map(|(text, line)| Some(alive(text)?.old(line.clone())))
            .collect();
        match plain {
            Against::Same => Against::Same,
            Against::Differs {
                olds: own,
                named: true,
                ..
            } => {
                let first = own.into_iter().next();
                match first
                    .as_ref()
                    .and_then(|o| olds.iter().position(|x| x.text == o.text))
                {
                    Some(at) => olds.swap(0, at),
                    None => olds.splice(0..0, first).for_each(drop),
                }
                Against::Differs {
                    olds,
                    named: true,
                    alike: false,
                }
            }
            _ if !olds.is_empty() => Against::Differs {
                olds,
                named: false,
                alike: false,
            },
            _ => match w.same.as_ref().and_then(alive) {
                Some(l) => Against::Differs {
                    olds: vec![l.old(None)],
                    named: false,
                    alike: true,
                },
                None => Against::New,
            },
        }
    }

    fn shortlist(&self, batch: &[&Cand]) -> Vec<String> {
        let count = self.by_text.len();
        if count <= weigh::KNOWN_ALL {
            return self
                .lines
                .iter()
                .filter(|l| l.kind != Kind::Tried)
                .map(|l| l.text.clone())
                .collect();
        }
        let ranked: Vec<Vec<&String>> = batch
            .iter()
            .map(|c| {
                let mut near: Vec<&String> = match self.against(&c.found) {
                    Against::Differs { olds, .. } => olds
                        .iter()
                        .filter_map(|o| self.by_text.get_key_value(&o.text).map(|x| x.0))
                        .collect(),
                    _ => Vec::new(),
                };
                near.extend(
                    self.idx
                        .rank(&[index_query(&line_of(&c.found))], &index::Scope::default())
                        .into_iter()
                        .filter_map(|i| self.by_text.get_key_value(&self.idx.items[i].text))
                        .map(|x| x.0)
                        .take(SHORTLIST_EACH),
                );
                near
            })
            .collect();
        let mut out: Vec<String> = Vec::new();
        for place in 0..SHORTLIST_EACH {
            for near in &ranked {
                if let Some(t) = near.get(place)
                    && out.len() < weigh::KNOWN_MAX
                    && !out.contains(t)
                {
                    out.push((*t).clone());
                }
            }
        }
        out
    }

    fn of(repo: &Path, idx: Arc<index::Index>) -> Known {
        let mut k = Known {
            near: near::Lines::default(),
            lines: Vec::new(),
            named: HashMap::new(),
            exact: HashMap::new(),
            by_text: HashMap::new(),
            words: HashMap::new(),
            idx: idx.clone(),
        };
        for f in book::parse(&book::committed_at(repo, book::PATH))
            .into_iter()
            .filter(|f| f.owner.is_none())
        {
            let text = f.line();
            if let Some((name, value)) = book::split(&text) {
                let value = book::split_also(&value).0.to_string();
                k.push(Kind::Fact, Some(&name), &value, &text, book::PATH);
            }
        }
        for x in &idx.items {
            match x.kind {
                index::Kind::Rule if ours(&x.path, &x.text) => {
                    k.push(Kind::Rule, None, &x.text, &x.text, &x.path)
                }
                index::Kind::Decision => {
                    if let Some((name, value)) = decision_parts(&x.name, &x.text) {
                        k.push(Kind::Decision, Some(name), value, &x.text, &x.path);
                    }
                }
                _ => {}
            }
        }
        for f in book::parse(&book::committed_at(repo, book::TRIED_PATH))
            .into_iter()
            .filter(|f| f.owner.is_none())
        {
            let text = f.line();
            if let Some((name, value)) = book::split(&text) {
                k.push(Kind::Tried, Some(&name), &value, &text, book::TRIED_PATH);
            }
        }
        k
    }

    fn push(&mut self, kind: Kind, name: Option<&str>, value: &str, text: &str, path: &str) {
        let at = self.lines.len();
        let bare = bare_squeeze(value);
        if kind != Kind::Tried {
            self.near.push(near::Sense::of(name, value));
            self.exact.entry(bare.clone()).or_insert(at);
            self.by_text.entry(text.to_string()).or_insert(at);
        }
        if let (Kind::Fact | Kind::Tried, Some(n)) = (kind, name) {
            self.named
                .entry((kind == Kind::Tried, book::key(n)))
                .or_insert(at);
        }
        if kind == Kind::Rule {
            for t in rules::terms(text) {
                let list = self.words.entry(near::key(&t)).or_default();
                if list.last() != Some(&at) {
                    list.push(at);
                }
            }
        }
        self.lines.push(Line {
            kind,
            text: text.to_string(),
            path: path.to_string(),
            name: name.map(book::key),
            bare,
        });
    }

    fn against(&self, f: &Found) -> Against {
        let differs = |l: &Line, named: bool| Against::Differs {
            olds: vec![l.old(None)],
            named,
            alike: false,
        };
        let bare = bare_squeeze(&f.value);
        if matches!(f.kind, Kind::Fact | Kind::Tried) {
            let at = (f.kind == Kind::Tried, book::key(&f.name));
            if let Some(l) = self.named.get(&at).map(|i| &self.lines[*i]) {
                let value = book::split(&l.text).map(|(_, v)| v).unwrap_or_default();
                let value = book::split_also(&value).0;
                return if facts::same_value(value, &f.value) {
                    Against::Same
                } else {
                    differs(l, true)
                };
            }
            if f.kind == Kind::Tried {
                return Against::New;
            }
        }
        if let Some(l) = self.exact.get(&bare).map(|i| &self.lines[*i])
            && (l.kind == f.kind || bare.chars().count() >= SAME_MIN)
            && (l.kind, f.kind) != (Kind::Fact, Kind::Fact)
        {
            return Against::Same;
        }
        match f.kind {
            Kind::Rule => {
                let mut at: Vec<usize> = rules::terms(&f.value)
                    .iter()
                    .filter_map(|t| self.words.get(&near::key(t)))
                    .flatten()
                    .copied()
                    .collect();
                at.sort_unstable();
                at.dedup();
                if at
                    .iter()
                    .any(|i| rules::near_equal(&self.lines[*i].text, &f.value))
                {
                    return Against::Same;
                }
            }
            Kind::Decision
                if !bare.is_empty()
                    && self
                        .lines
                        .iter()
                        .any(|l| l.kind == Kind::Decision && l.bare.contains(&bare)) =>
            {
                return Against::Same;
            }
            _ => {}
        }
        let name = (f.kind != Kind::Rule).then_some(f.name.as_str());
        if let Some(at) = self.near.changed(&near::Sense::of(name, &f.value)) {
            return differs(&self.lines[at], false);
        }
        let own = book::key(&f.name);
        match self.lines.iter().find(|l| {
            l.kind != Kind::Tried
                && l.name.as_ref() == Some(&own)
                && near::numbers_differ(&l.text, &f.value)
        }) {
            Some(l) => differs(l, false),
            None => Against::New,
        }
    }
}

#[cfg(test)]
pub(super) fn shortlist_for_measure(repo: &Path, news: &[(String, String)]) -> Vec<Vec<String>> {
    let known = Known::of(repo, index::of(repo).unwrap());
    let cands: Vec<Cand> = news
        .iter()
        .map(|(name, value)| Cand {
            id: 0,
            doc: 0,
            found: Found {
                kind: Kind::Fact,
                name: name.clone(),
                value: value.clone(),
                quote: String::new(),
            },
            weighed: None,
        })
        .collect();
    let all: Vec<&Cand> = cands.iter().collect();
    all.chunks(weigh::NEW_MAX)
        .map(|b| known.shortlist(b))
        .collect()
}

const SHORTLIST_EACH: usize = 6;

fn index_query(text: &str) -> dendra_core::personal::pick::Query {
    dendra_core::personal::pick::Query::words(text)
}

struct Seen {
    data: PathBuf,
    key: String,
    known: Arc<Known>,
    memo: HashMap<u32, (Found, Option<Weighed>, Against)>,
}

static SEEN: Mutex<Vec<Seen>> = Mutex::new(Vec::new());

fn known_now(place: &Place) -> Result<Arc<Known>, String> {
    let mut all = held(&SEEN);
    let at = seen_at(place, &mut all)?;
    Ok(all[at].known.clone())
}

fn compared(place: &Place, cands: &[Cand]) -> Result<HashMap<u32, Against>, String> {
    let mut all = held(&SEEN);
    let at = seen_at(place, &mut all)?;
    let Seen { known, memo, .. } = &mut all[at];
    let mut out = HashMap::with_capacity(cands.len());
    for c in cands {
        let kept = memo
            .entry(c.id)
            .or_insert_with(|| (c.found.clone(), c.weighed.clone(), known.judged(c)));
        if kept.0 != c.found || kept.1 != c.weighed {
            *kept = (c.found.clone(), c.weighed.clone(), known.judged(c));
        }
        out.insert(c.id, kept.2.clone());
    }
    Ok(out)
}

fn seen_at(place: &Place, all: &mut Vec<Seen>) -> Result<usize, String> {
    let idx = index::of(&place.repo)?;
    let at = all
        .iter()
        .position(|s| s.data == place.data && s.key == place.key);
    Ok(match at {
        Some(at) if Arc::ptr_eq(&all[at].known.idx, &idx) => at,
        _ => {
            let seen = Seen {
                data: place.data.clone(),
                key: place.key.clone(),
                known: Arc::new(Known::of(&place.repo, idx)),
                memo: HashMap::new(),
            };
            match at {
                Some(at) => {
                    all[at] = seen;
                    at
                }
                None => {
                    all.push(seen);
                    all.len() - 1
                }
            }
        }
    })
}

fn needs_typing(kind: Kind, value: &str, old: Option<&str>) -> bool {
    matches!(kind, Kind::Rule | Kind::Decision)
        && rules::check(old.unwrap_or_default(), &format!("- {value}")).map_or(true, |a| a.any())
}

fn as_rule(kind: Kind, name: &str, value: &str) -> String {
    if kind == Kind::Fact {
        format!("{name}: {value}")
    } else {
        value.to_string()
    }
}

fn wants_word(f: &Found, a: &Against) -> bool {
    needs_typing(f.kind, &f.value, None)
        || match a {
            Against::Differs { olds, .. } => olds.iter().any(|o| match (o.kind, &o.line) {
                (Kind::Rule, Some(l)) => needs_typing(Kind::Rule, l, Some(&o.text)),
                (Kind::Rule, None) => needs_typing(
                    Kind::Rule,
                    &as_rule(f.kind, &f.name, &f.value),
                    Some(&o.text),
                ),
                _ => needs_typing(f.kind, &f.value, Some(&o.text)),
            }),
            _ => false,
        }
}

#[cfg(test)]
thread_local! {
    pub(super) static MEANWHILE: std::cell::Cell<Option<Box<dyn FnOnce()>>> = const { std::cell::Cell::new(None) };
}

fn moved(before: &[Cand], now: &[Cand]) -> Vec<Cand> {
    let old: HashMap<u32, &Cand> = before.iter().map(|c| (c.id, c)).collect();
    now.iter()
        .filter(|c| {
            old.get(&c.id)
                .is_none_or(|o| o.found != c.found || o.weighed != c.weighed)
        })
        .cloned()
        .collect()
}

fn view(sessions: &Sessions, place: &Place, notes: Vec<String>) -> Result<Value, String> {
    let first = {
        let _g = held(&LOCK);
        place.load(sessions)?
    };
    let mut against = compared(place, &first.cands)?;
    #[cfg(test)]
    if let Some(f) = MEANWHILE.take() {
        f();
    }
    let _g = held(&LOCK);
    let mut st = place.load(sessions)?;
    let late = moved(&first.cands, &st.cands);
    if !late.is_empty() {
        against.extend(compared(place, &late)?);
    }
    let was: Vec<bool> = st.docs.iter().map(|d| d.reading).collect();
    place.tidy(&mut st);
    let mut changed = was != st.docs.iter().map(|d| d.reading).collect::<Vec<_>>();
    let mut already = HashMap::<u32, u32>::new();
    let mut shown = Vec::new();
    st.cands.retain(|c| match against.get(&c.id) {
        Some(Against::Same) => {
            *already.entry(c.doc).or_default() += 1;
            false
        }
        Some(a) => {
            shown.push((c.clone(), a.clone()));
            true
        }
        None => true,
    });
    for d in &mut st.docs {
        if let Some(n) = already.get(&d.id) {
            d.already += n;
            changed = true;
        }
    }
    if changed {
        place.save(sessions, &st)?;
    }
    let mut names = HashMap::<String, Vec<usize>>::new();
    for (i, (c, _)) in shown.iter().enumerate() {
        names.entry(book::key(&c.found.name)).or_default().push(i);
    }
    let candidates: Vec<Value> = shown
        .iter()
        .map(|(c, a)| {
            let f = &c.found;
            let (olds, named, alike) = match a {
                Against::Differs { olds, named, alike } => (olds.as_slice(), *named, *alike),
                _ => (&[][..], false, false),
            };
            let old = (!olds.is_empty()).then(|| shown_as(olds));
            let told = c
                .weighed
                .iter()
                .flat_map(|w| w.clash.iter().copied())
                .filter(|id| *id != c.id && shown.iter().any(|(o, _)| o.id == *id));
            let others: Vec<u32> = names[&book::key(&f.name)]
                .iter()
                .map(|i| &shown[*i].0)
                .filter(|o| o.id != c.id && clash(&o.found, f))
                .map(|o| o.id)
                .chain(told)
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .collect();
            json!({
                "id": c.id,
                "doc": c.doc,
                "kind": f.kind,
                "name": f.name,
                "value": f.value,
                "quote": f.quote,
                "old": old,
                "olds": olds.iter().map(|o| json!({ "text": o.text, "line": o.line.as_ref().filter(|_| o.fixable()) })).collect::<Vec<_>>(),
                "alike": alike,
                "can_replace": !alike && olds.iter().any(Old::fixable),
                "can_both": !olds.is_empty() && !named,
                "clash": others,
                "word": wants_word(f, a),
            })
        })
        .collect();
    let waiting: Vec<&Doc> = st.docs.iter().filter(|d| !d.reading && d.left()).collect();
    let mut left = (0u64, 0u64);
    for d in &waiting {
        for (n, bytes) in d.sizes.iter().enumerate() {
            if !d.done.contains(&(n as u32)) {
                left = (left.0 + 1, left.1 + u64::from(*bytes));
            }
        }
    }
    let lines = known_now(place)?.by_text.len();
    let weighs: u64 = waiting
        .iter()
        .filter(|_| lines > 0)
        .map(|d| {
            let unread: u64 = d
                .sizes
                .iter()
                .enumerate()
                .filter(|(n, _)| !d.done.contains(&(*n as u32)))
                .map(|(_, bytes)| u64::from(*bytes))
                .sum();
            (d.to_weigh.len() as u64 + unread / 120)
                .div_ceil(weigh::NEW_MAX as u64)
                .max(1)
        })
        .sum();
    let staff = dendra_core::hosting::me::is_staff(&place.data);
    let docs: Vec<Value> = st
        .docs
        .iter()
        .map(|d| {
            json!({
                "id": d.id,
                "name": d.name,
                "chars": d.chars,
                "chunks": d.chunks,
                "done": d.done.len(),
                "failed": d.failed.len(),
                "reading": d.reading,
                "waiting": !d.reading && d.left(),
                "weighing": d.reading && d.read_all(),
                "secrets": d.secrets,
                "dropped": d.dropped,
                "already": d.already,
                "cost": d.cost,
                "note": d.note,
            })
        })
        .collect();
    Ok(json!({
        "type": "fill",
        "staff": staff,
        "docs": docs,
        "candidates": candidates,
        "estimate": (left.0 + weighs > 0).then(|| json!({
            "chunks": left.0 + weighs,
            "usd": estimate_usd(left.0, left.1) + weigh_usd(weighs, lines),
        })),
        "file_max": read::FILE_MAX,
        "notes": notes,
    }))
}

fn estimate_usd(chunks: u64, bytes: u64) -> f64 {
    let text = bytes.div_ceil(BYTES_PER_TOKEN) as f64;
    let input = text + 5_000.0 * chunks as f64;
    let output = text * 0.8 + 300.0 * chunks as f64;
    (input * PRICE_IN + output * PRICE_OUT) / 1_000_000.0
}

fn weigh_usd(times: u64, lines: usize) -> f64 {
    let input = 3_000.0 + 35.0 * lines.min(weigh::KNOWN_MAX) as f64;
    times as f64 * (input * PRICE_IN + 600.0 * PRICE_OUT) / 1_000_000.0
}

// ---------------------------------------------------------------------------------------------

fn put(
    sessions: &Sessions,
    place: &Place,
    picks: &[Pick],
    by: Option<&str>,
) -> Result<Vec<String>, String> {
    if dendra_core::hosting::me::is_staff(&place.data) {
        return Err(dendra_core::hosting::words::staff_cannot_approve());
    }
    let by = who(by);
    let repo = &place.repo;
    let known = Known::of(repo, index::of(repo)?);
    let _g = held(&LOCK);
    let mut st = place.load(sessions)?;
    let applied = applied_ids(sessions);
    let mut refused: Vec<String> = Vec::new();
    let mut book_lines: Vec<(u32, FactLine)> = Vec::new();
    let mut decisions: Vec<(u32, String, String)> = Vec::new();
    let mut gone: Vec<(u32, FactLine)> = Vec::new();
    let mut put_in: Vec<u32> = Vec::new();
    for p in picks {
        let Some(c) = st.cands.iter().find(|c| c.id == p.id).cloned() else {
            continue;
        };
        let f = &c.found;
        let name = p.name.as_deref().unwrap_or(&f.name).trim().to_string();
        let value = p.value.as_deref().unwrap_or(&f.value).trim().to_string();
        let (olds, named) = match known.judged(&c) {
            Against::New => (Vec::new(), false),
            Against::Same => {
                put_in.push(c.id);
                continue;
            }
            Against::Differs { olds, named, .. } => (olds, named),
        };
        let shown = (!olds.is_empty()).then(|| shown_as(&olds));
        let wanted = |o: &&Old| o.fixable() && p.only.as_ref().is_none_or(|l| l.contains(&o.text));
        let first = olds.iter().find(wanted);
        let (old, path, was) = match first {
            Some(o) => (Some(o.text.clone()), Some(o.path.clone()), Some(o.kind)),
            None => (None, None, None),
        };
        let mut no = |why: &str| refused.push(format!("{}: {why}", done::clean(&name, 40)));
        if p.old != shown {
            no(t!(
                "그사이 바뀌었습니다. 새로 보인 값을 보고 다시 누르십시오."
            ));
            continue;
        }
        if name.is_empty() || value.is_empty() || (p.replace && first.is_none()) {
            no(t!("이름과 값을 적어 주세요."));
            continue;
        }
        if [&name, &value, &format!("{name}: {value}")]
            .iter()
            .any(|s| facts::secret_line(s))
        {
            no(t!("비밀번호나 번호처럼 보이는 글은 넣지 않습니다."));
            continue;
        }
        let mut named = named;
        if name != f.name || value != f.value {
            let edited = Found {
                name: name.clone(),
                value: value.clone(),
                ..f.clone()
            };
            match known.against(&edited) {
                Against::Same => {
                    put_in.push(c.id);
                    continue;
                }
                Against::Differs {
                    olds: there,
                    named: true,
                    ..
                } => {
                    let there = shown_as(&there);
                    if !p.old.iter().any(|o| o.lines().any(|l| l == there)) {
                        no(&t!(
                            "같은 이름의 값이 이미 있습니다: {line}",
                            line = done::clean(&there, 120)
                        ));
                        continue;
                    }
                    named = true;
                }
                _ => named = false,
            }
        }
        let touched = name != f.name || value != f.value;
        let fixable: Vec<&Old> = olds.iter().filter(wanted).collect();
        if p.replace && !touched && fixable.iter().all(|o| o.line.is_some()) {
            match fix_in_place(sessions, repo, &fixable, p, &by) {
                Ok(lines) if lines.is_empty() => put_in.push(c.id),
                Ok(lines) => book_lines.extend(lines.into_iter().map(|l| (c.id, l))),
                Err(e) => no(&e),
            }
            continue;
        }
        let swap = was.filter(|k| p.replace && *k != f.kind);
        if swap == Some(Kind::Fact)
            && let Some((n, v)) = old.as_deref().and_then(book::split)
        {
            gone.push((
                c.id,
                FactLine {
                    also: String::new(),
                    name: n,
                    value: v,
                    from: String::new(),
                    old: old.clone(),
                    was: None,
                    delete: true,
                    tried: false,
                    pasted: false,
                    owner: None,
                    old_company: None,
                    wide: false,
                    bare: None,
                },
            ));
        }
        let (kind, value) = if swap == Some(Kind::Rule) {
            (Kind::Rule, as_rule(f.kind, &name, &value))
        } else {
            (f.kind, value)
        };
        let same_kind = was == Some(kind);
        match kind {
            Kind::Fact | Kind::Tried => {
                if named && !p.replace {
                    no(t!("같은 이름의 값이 이미 있습니다. 바꾸거나 버려 주세요."));
                    continue;
                }
                match facts::check(&name, &value) {
                    Ok((name, value)) => {
                        let tried = f.kind == Kind::Tried;
                        if book_lines.iter().any(|(_, l)| {
                            l.tried == tried && book::key(&l.name) == book::key(&name)
                        }) {
                            no(t!("같은 이름을 함께 골랐습니다. 하나만 넣어 주세요."));
                            continue;
                        }
                        book_lines.push((
                            c.id,
                            FactLine {
                                also: String::new(),
                                name,
                                value,
                                from: f.quote.clone(),
                                old: old.filter(|_| p.replace && same_kind),
                                was: None,
                                delete: false,
                                tried,
                                pasted: false,
                                owner: None,
                                old_company: None,
                                wide: false,
                                bare: None,
                            },
                        ));
                    }
                    Err(e) => no(&e),
                }
            }
            Kind::Rule => {
                let replaces = old.filter(|_| p.replace && same_kind);
                match put_rule(
                    sessions,
                    repo,
                    &value,
                    path.filter(|_| p.replace && same_kind),
                    replaces,
                    p,
                    &by,
                ) {
                    Ok(()) => put_in.push(c.id),
                    Err(e) => no(&e),
                }
            }
            Kind::Decision => {
                let checked = rule_line(&value).and_then(|value| {
                    if needs_typing(Kind::Decision, &value, None)
                        && p.confirm.as_deref() != Some(crate::web::approve::confirm_word())
                    {
                        return Err(crate::web::approve::confirm_refused());
                    }
                    rules::check("", &value)?;
                    Ok(value)
                });
                match checked {
                    Ok(value) => decisions.push((c.id, done::clean(&name, 40), value)),
                    Err(e) => no(&e),
                }
            }
        }
    }
    if !book_lines.is_empty() {
        let ids: Vec<u32> = book_lines.iter().map(|x| x.0).collect();
        let lines: Vec<FactLine> = book_lines.into_iter().map(|x| x.1).collect();
        let _c = lock();
        let mut cst = load(sessions)?;
        let why = t!("{by} 님이 문서에서 골라 넣음", by = by);
        match facts::put(sessions, repo, &mut cst, lines, why, by.clone()) {
            Ok(()) => {
                save(sessions, &cst)?;
                put_in.extend(ids);
            }
            Err(e) => refused.push(e),
        }
    }
    if !decisions.is_empty() {
        match put_decisions(sessions, repo, &decisions, &by) {
            Ok(()) => put_in.extend(decisions.iter().map(|d| d.0)),
            Err(e) => refused.push(e),
        }
    }
    let mut left: Vec<FactLine> = Vec::new();
    for (id, l) in gone {
        if put_in.contains(&id) && !left.iter().any(|x| x.old == l.old) {
            left.push(l);
        }
    }
    if !left.is_empty() {
        let _c = lock();
        let mut cst = load(sessions)?;
        let why = t!("{by} 님이 문서에서 고른 새 값으로 바꿈", by = by);
        match facts::put(sessions, repo, &mut cst, left, why, by.clone()) {
            Ok(()) => save(sessions, &cst)?,
            Err(e) => refused.push(e),
        }
    }
    let chosen: Vec<Found> = st
        .cands
        .iter()
        .filter(|c| put_in.contains(&c.id))
        .map(|c| c.found.clone())
        .collect();
    st.cands
        .retain(|c| !put_in.contains(&c.id) && !chosen.iter().any(|f| clash(f, &c.found)));
    settle(&mut st);
    place.save(sessions, &st)?;
    if let Err(e) = after_press(sessions, &applied, false) {
        eprintln!("dndr daemon: {e}");
    }
    let mut notes = Vec::new();
    if !put_in.is_empty() {
        notes.push(t!(
            "{n}개를 넣었습니다. 다음 일부터 씁니다.",
            n = put_in.len()
        ));
    }
    notes.extend(refused);
    Ok(notes)
}

fn fix_in_place(
    sessions: &Sessions,
    repo: &Path,
    olds: &[&Old],
    p: &Pick,
    by: &str,
) -> Result<Vec<FactLine>, String> {
    let mut lines = Vec::new();
    for o in olds {
        let line = o.line.as_deref().unwrap_or_default();
        if o.kind == Kind::Fact {
            let (name, _) = book::split(&o.text).ok_or_else(|| t!("이름과 값을 적어 주세요."))?;
            let value = match book::split(line) {
                Some((n, v)) if book::key(&n) == book::key(&name) => v,
                _ => line.to_string(),
            };
            let (name, value) = facts::check(&name, &value)?;
            lines.push(FactLine {
                also: String::new(),
                name,
                value,
                from: String::new(),
                old: Some(o.text.clone()),
                was: None,
                delete: false,
                tried: false,
                pasted: false,
                owner: None,
                old_company: None,
                wide: false,
                bare: None,
            });
        } else {
            rules::check("", &rule_line(line)?)?;
            if needs_typing(Kind::Rule, line, Some(&o.text))
                && p.confirm.as_deref() != Some(crate::web::approve::confirm_word())
            {
                return Err(crate::web::approve::confirm_refused());
            }
        }
    }
    for o in olds.iter().filter(|o| o.kind == Kind::Rule) {
        put_rule(
            sessions,
            repo,
            o.line.as_deref().unwrap_or_default(),
            Some(o.path.clone()),
            Some(o.text.clone()),
            p,
            by,
        )?;
    }
    Ok(lines)
}

fn put_rule(
    sessions: &Sessions,
    repo: &Path,
    value: &str,
    path: Option<String>,
    replaces: Option<String>,
    p: &Pick,
    by: &str,
) -> Result<(), String> {
    let line = rule_line(value)?;
    rules::check("", &line)?;
    let path = rule_place(
        repo,
        path.as_deref().unwrap_or(if rules::about_writing(&line) {
            RULE_FILE
        } else {
            WORK_FILE
        }),
    )?;
    let id = {
        let _c = lock();
        let mut cst = load(sessions)?;
        let item = plain_item(
            sessions,
            "rule_add",
            "confirm",
            t_in!(
                lang::repo(repo),
                "회사 규칙에 한 줄 더함: {path}",
                path = path
            ),
            Change::Add { path, line },
            by,
        );
        let mut item = item;
        item.replaces = replaces.clone();
        push(&mut cst, item);
        save(sessions, &cst)?;
        cst.next
    };
    let r = super::handle(
        sessions,
        &CuratorOp::Confirm {
            id,
            approve: true,
            replaces,
            confirm: p.confirm.clone(),
            by: Some(by.to_string()),
        },
    );
    if let dendra_core::proto::Response::Error { message } = r {
        let _c = lock();
        let mut cst = load(sessions)?;
        cst.items.retain(|i| i.id != id);
        save(sessions, &cst)?;
        return Err(message);
    }
    Ok(())
}

fn plain_item(
    sessions: &Sessions,
    kind: &str,
    state: &str,
    what: String,
    change: Change,
    by: &str,
) -> Item {
    Item {
        id: 0,
        kind: kind.into(),
        state: state.into(),
        what,
        why: t!("{by} 님이 문서에서 골라 넣음", by = by),
        ask: None,
        change,
        commit: None,
        paths: Vec::new(),
        undo_commit: None,
        new_node: None,
        by: by.to_string(),
        at: now(sessions),
        decided_by: None,
        decided_at: None,
        no_ask: None,
        asked: Vec::new(),
        node: None,
        conflict: None,
        replaces: None,
        replaced: None,
        near: None,
        links: Vec::new(),
        linked: Vec::new(),
        sides: None,
        word: false,
        agreed: None,
        reworded: false,
    }
}

fn put_decisions(
    sessions: &Sessions,
    repo: &Path,
    list: &[(u32, String, String)],
    by: &str,
) -> Result<(), String> {
    let _c = lock();
    let mut cst = load(sessions)?;
    no_reparse(repo, DECISIONS_DIR)?;
    let dir = native(repo, DECISIONS_DIR);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let mut no = std::fs::read_dir(&dir)
        .map_err(|e| e.to_string())?
        .flatten()
        .filter_map(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            n.split(['-', '.']).next()?.parse::<u32>().ok()
        })
        .max()
        .unwrap_or(0);
    let repo_lang = lang::repo(repo);
    let date = sessions.store().today()?;
    let mut paths = Vec::new();
    let mut whole = String::new();
    let back = |paths: &[String]| {
        for p in paths {
            let _ = std::fs::remove_file(native(repo, p));
        }
    };
    for (_, name, value) in list {
        no += 1;
        let slug: String = name
            .split(|c: char| !c.is_alphanumeric())
            .filter(|w| !w.is_empty())
            .collect::<Vec<_>>()
            .join("-")
            .chars()
            .take(30)
            .collect();
        let path = format!("{DECISIONS_DIR}/{no:04}-{slug}.md");
        let text = t_in!(
            repo_lang,
            "# {no} {name}\n\n- 날짜: {date}\n- 결정: {value}\n",
            no = format!("{no:04}"),
            name = name,
            date = date,
            value = value
        );
        if let Err(e) = std::fs::write(native(repo, &path), &text) {
            back(&paths);
            return Err(e.to_string());
        }
        whole.push_str(&text);
        paths.push(path);
    }
    let names: Vec<&str> = list.iter().map(|d| d.1.as_str()).collect();
    let what = t_in!(repo_lang, "정한 것 적기: {names}", names = names.join(", "));
    let done = {
        let _b = crate::cards::board_lock();
        dendra_core::board::git::commit_paths_as(repo, &paths, &what, Some(by))
    };
    let commit = done.inspect_err(|_| back(&paths))?;
    let mut item = plain_item(
        sessions,
        "decision_add",
        "applied",
        what,
        Change::Edit {
            path: paths[0].clone(),
            before: String::new(),
            after: whole,
        },
        by,
    );
    item.commit = Some(commit);
    item.paths = paths;
    item.decided_by = Some(by.to_string());
    item.decided_at = Some(now(sessions));
    push(&mut cst, item);
    save(sessions, &cst)
}

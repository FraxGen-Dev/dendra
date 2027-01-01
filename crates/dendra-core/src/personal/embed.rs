use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::{Duration, Instant};

use super::index::{Item, Kind};

const DIMS: usize = 768;
const BATCH: usize = 16;
const TEXT_MOST: usize = 1_200;
const READY: usize = 90;
const ASK_MOST: Duration = Duration::from_millis(300);
const FILL_MOST: Duration = Duration::from_secs(120);
const MAGIC: &[u8; 8] = b"dndrvec1";

pub trait Model: Send + Sync {
    fn embed(&self, texts: &[String], most: Duration) -> Result<Vec<Vec<f32>>, String>;
}

pub struct Embed {
    model: Box<dyn Model>,
    file: PathBuf,
    known: RwLock<HashMap<u64, Box<[i8]>>>,
    ready: AtomicBool,
}

static NOW: RwLock<Option<Arc<Embed>>> = RwLock::new(None);

pub fn set(e: Option<Arc<Embed>>) {
    *NOW.write().unwrap_or_else(PoisonError::into_inner) = e;
}

fn now() -> Option<Arc<Embed>> {
    NOW.read().unwrap_or_else(PoisonError::into_inner).clone()
}

fn said(x: &Item) -> Option<String> {
    (x.kind != Kind::Log).then(|| {
        let file = x.path.rsplit('/').next().unwrap_or_default();
        let title = match x.kind {
            Kind::Rule | Kind::Howto if !x.head.is_empty() => &x.head,
            Kind::Decision => &x.name,
            _ => file.strip_suffix(".md").unwrap_or(file),
        };
        let text = x.text.strip_prefix(title).map_or(x.text.as_str(), |t| {
            t.strip_prefix(": ").unwrap_or(x.text.as_str())
        });
        let text: String = text.chars().take(TEXT_MOST).collect();
        format!("title: {title} | text: {text}")
    })
}

fn key(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn small(v: &[f32]) -> Option<Box<[i8]>> {
    let len = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if v.len() != DIMS || !len.is_finite() || len <= 0.0 {
        return None;
    }
    Some(
        v.iter()
            .map(|x| (x / len * 512.0).round().clamp(-127.0, 127.0) as i8)
            .collect(),
    )
}

fn near(a: &[i8], b: &[i8]) -> i32 {
    a.iter()
        .zip(b)
        .map(|(a, b)| i32::from(*a) * i32::from(*b))
        .sum()
}

impl Embed {
    pub fn open(model: Box<dyn Model>, file: PathBuf) -> Self {
        let known = RwLock::new(load(&file).unwrap_or_default());
        Self {
            model,
            file,
            known,
            ready: AtomicBool::new(false),
        }
    }

    fn known(&self) -> std::sync::RwLockReadGuard<'_, HashMap<u64, Box<[i8]>>> {
        self.known.read().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn fill(&self, items: &[Item], go: &dyn Fn() -> bool) -> Result<usize, String> {
        let all: Vec<(u64, String)> = items
            .iter()
            .filter_map(said)
            .map(|t| (key(&t), t))
            .collect();
        let live: HashSet<u64> = all.iter().map(|x| x.0).collect();
        let look = |known: &HashMap<u64, Box<[i8]>>| {
            let have = live.iter().filter(|k| known.contains_key(k)).count();
            let ok = !live.is_empty() && have * 100 >= live.len() * READY;
            self.ready.store(ok, Ordering::Relaxed);
        };
        look(&self.known());
        let mut seen = HashSet::new();
        let mut left: Vec<(u64, String)> = {
            let known = self.known();
            all.into_iter()
                .filter(|(k, _)| !known.contains_key(k) && seen.insert(*k))
                .collect()
        };
        left.sort_by_key(|x| x.1.len());
        let (mut done, mut kept) = (0, Instant::now());
        for part in left.chunks(BATCH) {
            if !go() {
                break;
            }
            let texts: Vec<String> = part.iter().map(|x| x.1.clone()).collect();
            let got = self.model.embed(&texts, FILL_MOST)?;
            if got.len() != part.len() {
                return Err("모델이 준 수가 줄 수와 다르다".into());
            }
            let got: Vec<_> = got
                .iter()
                .map(|v| small(v).ok_or("모델이 준 수를 읽을 수 없다"))
                .collect::<Result<_, _>>()?;
            let mut known = self.known.write().unwrap_or_else(PoisonError::into_inner);
            known.extend(part.iter().map(|x| x.0).zip(got));
            if !self.ready.load(Ordering::Relaxed) {
                look(&known);
            }
            drop(known);
            done += part.len();
            if kept.elapsed() > Duration::from_secs(30) {
                self.keep()?;
                kept = Instant::now();
            }
        }
        let mut known = self.known.write().unwrap_or_else(PoisonError::into_inner);
        let dead = known.len() > live.len() * 2 + BATCH;
        if dead {
            known.retain(|k, _| live.contains(k));
        }
        drop(known);
        if done > 0 || dead {
            self.keep()?;
        }
        Ok(done)
    }

    fn keep(&self) -> Result<(), String> {
        let known = self.known();
        let mut out = Vec::with_capacity(8 + known.len() * (8 + DIMS));
        out.extend_from_slice(MAGIC);
        for (k, v) in known.iter() {
            out.extend_from_slice(&k.to_le_bytes());
            out.extend(v.iter().map(|x| *x as u8));
        }
        drop(known);
        let part = self.file.with_extension("part");
        std::fs::write(&part, out)
            .and_then(|()| std::fs::rename(&part, &self.file))
            .map_err(|e| format!("뜻의 셈을 남기지 못했다: {e}"))
    }

    pub(super) fn rank(
        &self,
        keys: &[(usize, u64)],
        ask: Option<Box<[i8]>>,
        most: usize,
        open: &dyn Fn(usize) -> bool,
    ) -> Vec<usize> {
        {
            let known = self.known();
            let have = keys.iter().filter(|(_, k)| known.contains_key(k)).count();
            if keys.is_empty() || have * 100 < keys.len() * READY {
                return Vec::new();
            }
        }
        let Some(ask) = ask else {
            return Vec::new();
        };
        let known = self.known();
        let mut out: Vec<(i32, usize)> = keys
            .iter()
            .filter(|(i, _)| open(*i))
            .filter_map(|(i, k)| Some((near(known.get(k)?, &ask), *i)))
            .collect();
        out.sort_unstable_by(|a, b| b.cmp(a));
        out.truncate(most);
        out.into_iter().map(|x| x.1).collect()
    }
}

fn count(model: &Embed, ask: &str) -> Option<Box<[i8]>> {
    let ask: String = ask.chars().take(TEXT_MOST).collect();
    let ask = [format!("task: search result | query: {ask}")];
    let got = model.model.embed(&ask, ASK_MOST).ok()?;
    small(got.first()?)
}

pub(super) struct Asked {
    pub(super) model: Arc<Embed>,
    run: std::thread::JoinHandle<Option<Box<[i8]>>>,
}

pub(super) fn ask(words: &[String]) -> Option<Asked> {
    let model = now().filter(|m| !words.is_empty() && m.ready.load(Ordering::Relaxed))?;
    let (with, ask) = (Arc::clone(&model), words.join(" "));
    let run = std::thread::spawn(move || count(&with, &ask));
    Some(Asked { model, run })
}

impl Asked {
    pub(super) fn rank(
        self,
        keys: &[(usize, u64)],
        most: usize,
        open: &dyn Fn(usize) -> bool,
    ) -> Vec<usize> {
        let ask = self.run.join().unwrap_or_default();
        self.model.rank(keys, ask, most, open)
    }
}

pub(super) fn keys(items: &[Item]) -> Vec<(usize, u64)> {
    let each = |(i, x): (usize, &Item)| said(x).map(|t| (i, key(&t)));
    items.iter().enumerate().filter_map(each).collect()
}

fn load(file: &Path) -> Option<HashMap<u64, Box<[i8]>>> {
    let all = std::fs::read(file).ok()?;
    let body = all.strip_prefix(MAGIC)?;
    let (rows, rest) = body.as_chunks::<{ 8 + DIMS }>();
    if !rest.is_empty() {
        return None;
    }
    rows.iter()
        .map(|r| {
            let (k, v) = r.split_first_chunk::<8>()?;
            Some((u64::from_le_bytes(*k), v.iter().map(|x| *x as i8).collect()))
        })
        .collect()
}

pub struct Local {
    port: u16,
    key: String,
    fill: Mutex<()>,
}

impl Local {
    pub fn new(port: u16, key: String) -> Self {
        Self {
            port,
            key,
            fill: Mutex::new(()),
        }
    }
}

impl Model for Local {
    fn embed(&self, texts: &[String], most: Duration) -> Result<Vec<Vec<f32>>, String> {
        let _one =
            (texts.len() > 1).then(|| self.fill.lock().unwrap_or_else(PoisonError::into_inner));
        let till = Instant::now() + most;
        let body = serde_json::json!({ "input": texts }).to_string();
        let got = post(self.port, &self.key, &body, till)
            .map_err(|e| format!("뜻 모델이 답하지 않는다: {e}"))?;
        read(&got, texts.len()).ok_or_else(|| "뜻 모델의 답을 읽을 수 없다".into())
    }
}

fn post(port: u16, key: &str, body: &str, till: Instant) -> std::io::Result<Vec<u8>> {
    let left = || {
        till.checked_duration_since(Instant::now())
            .filter(|d| !d.is_zero())
            .ok_or(std::io::ErrorKind::TimedOut)
    };
    let to = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let mut s = TcpStream::connect_timeout(&to, left()?)?;
    s.set_nodelay(true)?;
    s.set_write_timeout(Some(left()?))?;
    let head = format!(
        "POST /v1/embeddings HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {key}\r\n\
         Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    s.write_all(head.as_bytes())?;
    s.write_all(body.as_bytes())?;
    let (mut out, mut part) = (Vec::new(), [0u8; 16 * 1024]);
    loop {
        s.set_read_timeout(Some(left()?))?;
        match s.read(&mut part)? {
            0 => return Ok(out),
            n => out.extend_from_slice(&part[..n]),
        }
    }
}

fn read(all: &[u8], n: usize) -> Option<Vec<Vec<f32>>> {
    #[derive(serde::Deserialize)]
    struct One {
        index: usize,
        embedding: Vec<f32>,
    }
    #[derive(serde::Deserialize)]
    struct All {
        data: Vec<One>,
    }
    let at = all.windows(4).position(|w| w == b"\r\n\r\n")?;
    let head = std::str::from_utf8(&all[..at]).ok()?;
    if head.split_whitespace().nth(1)? != "200" {
        return None;
    }
    let mut got: All = serde_json::from_slice(&all[at + 4..]).ok()?;
    got.data.sort_by_key(|x| x.index);
    let right = got.data.len() == n && got.data.iter().enumerate().all(|(i, x)| x.index == i);
    right.then(|| got.data.into_iter().map(|x| x.embedding).collect())
}

#[cfg(test)]
#[path = "embed_tests.rs"]
mod tests;

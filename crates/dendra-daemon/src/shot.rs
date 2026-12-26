use std::io::{BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use dendra_core::proto::{Response, ShotSpec};
use dendra_core::reading::Scope;
use dendra_core::t;

use crate::session::Sessions;

pub(crate) const SIZES: usize = 3;
const WAIT_MOST: u32 = 10_000;
const FILE_MOST: u64 = 10 << 20;
const ALL_MOST: u64 = 40 << 20;
const REQUESTS: usize = 300;
const NOTES: usize = 20;
const DEADLINE: Duration = Duration::from_secs(20);
const QUEUE: usize = 3;

static ONE: Mutex<()> = Mutex::new(());
static WAITING: AtomicUsize = AtomicUsize::new(0);

const CSP: &str = "default-src 'self' 'unsafe-inline' 'unsafe-eval' data: blob:; object-src 'none'; base-uri 'self'; \
                   form-action 'self'; webrtc 'block'; sandbox allow-scripts allow-same-origin allow-forms";

#[derive(Debug, Clone, Copy)]
pub(crate) struct Guard {
    pub csp: bool,
    pub walls: bool,
    pub virtual_time: bool,
}

impl Default for Guard {
    fn default() -> Self {
        Guard {
            csp: true,
            walls: true,
            virtual_time: true,
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct Shots {
    pub files: Vec<(u32, u32, PathBuf)>,
    pub notes: Vec<String>,
}

pub(crate) fn handle(sessions: &Sessions, spec: &ShotSpec, node: Option<i64>) -> Response {
    match take(sessions, spec, node) {
        Ok((text, files)) => Response::Shot { text, files },
        Err(message) => Response::Error { message },
    }
}

fn take(
    sessions: &Sessions,
    spec: &ShotSpec,
    node: Option<i64>,
) -> Result<(String, Vec<String>), String> {
    let Some(node) = node else {
        return Err(t!("화면 찍기는 에이전트의 턴에서만 받습니다.").into());
    };
    let refused = || {
        t!("이 대화의 작업 폴더를 읽어도 되는지 정할 수 없어 찍지 않았습니다(회사 설정이 읽기를 묻게 했거나 작업 폴더가 없습니다).")
            .to_string()
    };
    let (scope, _) = crate::allow::table_scope(sessions, node).ok_or_else(refused)?;
    let work = scope.work.clone().ok_or_else(refused)?;
    let data = sessions.data_dir().ok_or_else(refused)?.to_path_buf();
    let browser = browser().ok_or_else(|| {
        t!("이 PC에 Edge나 Chrome이 없어 찍지 못합니다. Dendra는 브라우저를 싣지 않습니다.")
            .to_string()
    })?;
    if WAITING.fetch_add(1, Ordering::SeqCst) >= QUEUE {
        WAITING.fetch_sub(1, Ordering::SeqCst);
        return Err(t!("찍기가 밀려 있습니다. 잠시 뒤에 다시 부르십시오.").into());
    }
    let shots = shoot(
        &browser,
        &scope,
        &work,
        &data.join("shots"),
        spec,
        Guard::default(),
    );
    WAITING.fetch_sub(1, Ordering::SeqCst);
    let shots = shots?;
    let sizes: Vec<String> = shots
        .files
        .iter()
        .map(|(w, h, _)| format!("{w}x{h}"))
        .collect();
    let mut text = t!(
        "찍었습니다: {file} ({sizes})",
        file = spec.file,
        sizes = sizes.join(", ")
    );
    if shots.notes.is_empty() {
        text.push('\n');
        text.push_str(t!("쪽에서 본 오류는 없습니다."));
    } else {
        text.push('\n');
        text.push_str(t!("쪽의 오류와 막힌 것:"));
        for n in &shots.notes {
            text.push_str("\n- ");
            text.push_str(n);
        }
    }
    text.push('\n');
    text.push_str(t!(
        "그림이 담긴 임시 파일의 주소는 사람이 열 수 없으니 답에 적지 않습니다."
    ));
    let files = shots
        .files
        .iter()
        .map(|(_, _, p)| p.to_string_lossy().into_owned())
        .collect();
    Ok((text, files))
}

pub(crate) fn browser() -> Option<PathBuf> {
    if !cfg!(windows) {
        return None;
    }
    let places = ["ProgramFiles(x86)", "ProgramFiles", "LOCALAPPDATA"];
    let exes = [
        r"Microsoft\Edge\Application\msedge.exe",
        r"Google\Chrome\Application\chrome.exe",
    ];
    exes.iter()
        .flat_map(|exe| {
            places
                .iter()
                .filter_map(std::env::var_os)
                .map(move |base| PathBuf::from(base).join(exe))
        })
        .find(|p| p.is_file())
}

fn relative(scope: &Scope, work: &Path, file: &str) -> Option<String> {
    let (_, at) = scope.open(file, work).ok()?;
    let at: Vec<_> = at.components().collect();
    let base: Vec<_> = work.components().collect();
    let same = |a: &std::path::Component, b: &std::path::Component| {
        a.as_os_str().to_string_lossy().to_lowercase()
            == b.as_os_str().to_string_lossy().to_lowercase()
    };
    if at.len() <= base.len() || !base.iter().zip(&at).all(|(a, b)| same(a, b)) {
        return None;
    }
    let parts: Vec<String> = at[base.len()..]
        .iter()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
        .collect();
    Some(parts.join("/"))
}

fn read_inside(scope: &Scope, work: &Path, rel: &str) -> Option<Vec<u8>> {
    let plain = !rel.is_empty()
        && !rel.contains(['\\', ':', '\0'])
        && rel
            .split('/')
            .all(|p| !p.is_empty() && p != "." && p != "..");
    if !plain {
        return None;
    }
    let mut at = work.to_path_buf();
    for part in rel.split('/') {
        at.push(part);
        if std::fs::symlink_metadata(&at)
            .ok()?
            .file_type()
            .is_symlink()
        {
            return None;
        }
    }
    let (file, real) = scope.open(&at.to_string_lossy(), work).ok()?;
    if real.to_string_lossy().to_lowercase() != at.to_string_lossy().to_lowercase() {
        return None;
    }
    let mut out = Vec::new();
    file.take(FILE_MOST + 1).read_to_end(&mut out).ok()?;
    (out.len() as u64 <= FILE_MOST).then_some(out)
}

struct Served {
    scope: Scope,
    work: PathBuf,
    host: String,
    target: String,
    script: Option<Vec<u8>>,
    wait: u32,
    frame: Mutex<(u32, u32)>,
    guard: Guard,
    stop: AtomicBool,
    requests: AtomicUsize,
    bytes: AtomicUsize,
    notes: Mutex<Vec<String>>,
}

impl Served {
    fn note(&self, text: String) {
        let text: String = text.chars().filter(|c| !c.is_control()).take(300).collect();
        let mut notes = self.notes.lock().unwrap_or_else(|e| e.into_inner());
        if notes.len() < NOTES && !notes.contains(&text) {
            notes.push(text);
        }
    }
}

pub(crate) fn shoot(
    browser: &Path,
    scope: &Scope,
    work: &Path,
    into: &Path,
    spec: &ShotSpec,
    guard: Guard,
) -> Result<Shots, String> {
    if spec.sizes.is_empty() || spec.sizes.len() > SIZES {
        return Err(t!("크기는 하나에서 셋까지입니다.").into());
    }
    if spec
        .sizes
        .iter()
        .any(|&(w, h)| !(200..=2000).contains(&w) || !(200..=3000).contains(&h))
    {
        return Err(t!("크기는 폭 200~2000, 높이 200~3000입니다.").into());
    }
    let only = Scope {
        work: Some(work.to_path_buf()),
        data: scope.data.clone(),
        ..Scope::default()
    };
    let not_here = |file: &str| {
        t!(
            "`{file}`을(를) 열 수 없습니다. 작업 폴더 안의 파일만 되고, 비밀 파일, .git, 링크는 안 됩니다.",
            file = file
        )
    };
    let target = relative(&only, work, &spec.file)
        .filter(|r| {
            let r = r.to_lowercase();
            r.ends_with(".html") || r.ends_with(".htm")
        })
        .filter(|r| read_inside(&only, work, r).is_some())
        .ok_or_else(|| not_here(&spec.file))?;
    let script = spec
        .script
        .as_deref()
        .map(|s| {
            relative(&only, work, s)
                .and_then(|r| read_inside(&only, work, &r))
                .ok_or_else(|| not_here(s))
        })
        .transpose()?;
    let failed = |e: std::io::Error| t!("찍지 못했습니다: {e}", e = e);
    std::fs::create_dir_all(into).map_err(failed)?;
    forget(into);
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(failed)?;
    listener.set_nonblocking(true).map_err(failed)?;
    let port = listener.local_addr().map_err(failed)?.port();
    let host = format!("s{}.invalid", crate::web::gate::random_hex(16)?);
    let wait = spec.wait.min(WAIT_MOST);
    let served = Arc::new(Served {
        scope: only,
        work: work.to_path_buf(),
        host,
        target,
        script,
        wait,
        frame: Mutex::new((0, 0)),
        guard,
        stop: AtomicBool::new(false),
        requests: AtomicUsize::new(0),
        bytes: AtomicUsize::new(0),
        notes: Mutex::new(Vec::new()),
    });
    let accept = {
        let served = served.clone();
        std::thread::spawn(move || {
            while !served.stop.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let served = served.clone();
                        std::thread::spawn(move || answer(&served, stream));
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(10)),
                }
            }
        })
    };
    let mut shots = Shots::default();
    let mut result = Ok(());
    let one_browser = ONE.lock().unwrap_or_else(|e| e.into_inner());
    for &(w, h) in &spec.sizes {
        *served.frame.lock().unwrap_or_else(|e| e.into_inner()) = (w, h);
        match one(browser, into, &served, port, (w, h)) {
            Ok(png) => shots.files.push((w, h, png)),
            Err(e) => {
                result = Err(e);
                break;
            }
        }
    }
    drop(one_browser);
    served.stop.store(true, Ordering::SeqCst);
    let _ = accept.join();
    shots.notes = served
        .notes
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone();
    result.map(|()| shots)
}

fn forget(into: &Path) {
    let Ok(entries) = std::fs::read_dir(into) else {
        return;
    };
    let old = SystemTime::now() - Duration::from_secs(600);
    for e in entries.flatten() {
        if e.metadata()
            .and_then(|m| m.modified())
            .is_ok_and(|t| t < old)
        {
            let _ = std::fs::remove_dir_all(e.path());
            let _ = std::fs::remove_file(e.path());
        }
    }
}

fn profile(dir: &Path, walls: bool) -> std::io::Result<()> {
    let default = dir.join("Default");
    std::fs::create_dir_all(&default)?;
    let mut prefs = serde_json::json!({
        "download": {"default_directory": dir.join("dl").to_string_lossy(), "prompt_for_download": false},
        "download_restrictions": 3,
        "signin": {"allowed": false},
    });
    if walls {
        prefs["webrtc"] = serde_json::json!({"ip_handling_policy": "disable_non_proxied_udp"});
    }
    std::fs::write(default.join("Preferences"), prefs.to_string())
}

fn flags(
    profile: &Path,
    png: &Path,
    port: u16,
    (w, h): (u32, u32),
    wait: u32,
    guard: Guard,
) -> Vec<String> {
    let mut v: Vec<String> = [
        "--headless=new",
        "--disable-gpu",
        "--no-first-run",
        "--no-default-browser-check",
        "--disable-extensions",
        "--disable-component-extensions-with-background-pages",
        "--disable-sync",
        "--disable-background-networking",
        "--disable-component-update",
        "--disable-default-apps",
        "--disable-quic",
        "--dns-prefetch-disable",
        "--mute-audio",
        "--hide-scrollbars",
        "--force-device-scale-factor=1",
    ]
    .map(String::from)
    .to_vec();
    if guard.walls {
        v.extend(
            [
                "--proxy-bypass-list=<-loopback>",
                "--host-resolver-rules=MAP * ~NOTFOUND , EXCLUDE 127.0.0.1",
                "--webrtc-ip-handling-policy=disable_non_proxied_udp",
            ]
            .map(String::from),
        );
    }
    v.push(format!("--user-data-dir={}", profile.display()));
    v.push(format!("--proxy-server=http://127.0.0.1:{port}"));
    v.push(format!("--window-size={w},{h}"));
    let clock = if guard.virtual_time {
        "--virtual-time-budget"
    } else {
        "--timeout"
    };
    v.push(format!("{clock}={}", wait + 4000));
    v.push(format!("--screenshot={}", png.display()));
    v
}

fn one(
    browser: &Path,
    into: &Path,
    served: &Served,
    port: u16,
    size: (u32, u32),
) -> Result<PathBuf, String> {
    let failed = |e: std::io::Error| t!("찍지 못했습니다: {e}", e = e);
    let name = crate::web::gate::random_hex(8)?;
    let dir = into.join(format!("p-{name}"));
    let png = into.join(format!("{name}-{}x{}.png", size.0, size.1));
    profile(&dir, served.guard.walls).map_err(failed)?;
    let mut cmd = Command::new(browser);
    cmd.args(flags(&dir, &png, port, size, served.wait, served.guard))
        .arg(format!("http://{}/__frame", served.host))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let (mut child, job) = dendra_core::proc::spawn_in_job(&mut cmd).map_err(failed)?;
    let start = Instant::now();
    let mut seen = (0u64, Instant::now());
    let done = loop {
        std::thread::sleep(Duration::from_millis(50));
        let len = std::fs::metadata(&png).map(|m| m.len()).unwrap_or(0);
        if len != seen.0 {
            seen = (len, Instant::now());
        }
        let empty = job.active_processes().is_ok_and(|n| n == 0);
        if len > 0 && (empty || seen.1.elapsed() > Duration::from_millis(700)) {
            break true;
        }
        if empty && start.elapsed() > Duration::from_secs(2) || start.elapsed() > DEADLINE {
            break false;
        }
    };
    let _ = job.kill_all(Duration::from_secs(5));
    let _ = child.wait();
    drop(job);
    for _ in 0..40 {
        if std::fs::remove_dir_all(&dir).is_ok() || !dir.exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    if done {
        Ok(png)
    } else {
        let _ = std::fs::remove_file(&png);
        Err(t!(
            "{secs}초 안에 찍지 못해 브라우저를 끝냈습니다. 끝없이 도는 스크립트가 있는지 보십시오.",
            secs = DEADLINE.as_secs()
        ))
    }
}

fn answer(served: &Served, stream: TcpStream) {
    let _ = stream.set_nonblocking(false);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let mut reader = BufReader::new((&stream).take(16 * 1024));
    let mut head = Vec::new();
    loop {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => return,
            Ok(_) if line == "\r\n" || line == "\n" => break,
            Ok(_) => head.push(line.trim_end().to_string()),
        }
    }
    let Some(first) = head.first() else { return };
    let mut it = first.split(' ');
    let (method, url) = (it.next().unwrap_or(""), it.next().unwrap_or(""));
    let ours = format!("http://{}/", served.host);
    let Some(path) = url.strip_prefix(&ours).filter(|_| method == "GET") else {
        let from_page = head.iter().any(|l| {
            l.split_once(':').is_some_and(|(k, v)| {
                k.eq_ignore_ascii_case("referer") && v.trim().starts_with(&ours)
            })
        });
        if from_page {
            served.note(t!("바깥 주소는 막았습니다: {url}", url = url));
        }
        return reply(served, &stream, "403 Forbidden", "text/plain", b"");
    };
    if served.requests.fetch_add(1, Ordering::SeqCst) >= REQUESTS {
        return reply(served, &stream, "429 Too Many Requests", "text/plain", b"");
    }
    let (path, query) = path.split_once('?').unwrap_or((path, ""));
    let path = path.split('#').next().unwrap_or("");
    match path {
        "__frame" => {
            let (w, h) = *served.frame.lock().unwrap_or_else(|e| e.into_inner());
            let page = frame(w, h, &encode(&served.target));
            reply(
                served,
                &stream,
                "200 OK",
                "text/html; charset=utf-8",
                page.as_bytes(),
            )
        }
        "__do.js" => match &served.script {
            Some(s) => reply(
                served,
                &stream,
                "200 OK",
                "text/javascript; charset=utf-8",
                s,
            ),
            None => reply(served, &stream, "404 Not Found", "text/plain", b""),
        },
        "__note" => {
            let text = decode(query);
            let (kind, text) = text.split_once('|').unwrap_or(("", &text));
            served.note(match kind {
                "error" => t!("오류: {text}", text = text),
                "reject" => t!("처리하지 않은 거절: {text}", text = text),
                "console" => format!("console.error: {text}"),
                "blocked" => t!("막힌 것: {text}", text = text),
                _ => text.to_string(),
            });
            reply(served, &stream, "204 No Content", "text/plain", b"")
        }
        _ => {
            let rel = decode(path);
            match read_inside(&served.scope, &served.work, &rel) {
                Some(mut body) => {
                    if served.bytes.fetch_add(body.len(), Ordering::SeqCst) as u64 > ALL_MOST {
                        served.note(t!("읽은 파일이 너무 커서 그만 주었습니다.").into());
                        return reply(served, &stream, "413 Too Large", "text/plain", b"");
                    }
                    let kind = content_type(&rel);
                    if kind.starts_with("text/html") {
                        let target = rel.eq_ignore_ascii_case(&served.target);
                        let run = (target && served.script.is_some()).then_some(served.wait);
                        body = inject(&body, run);
                    }
                    reply(served, &stream, "200 OK", kind, &body)
                }
                None => {
                    if rel != "favicon.ico" {
                        served.note(t!(
                            "읽지 못한 파일: {file} (없거나, 작업 폴더 밖이거나, 막힌 파일)",
                            file = rel
                        ));
                    }
                    reply(served, &stream, "404 Not Found", "text/plain", b"")
                }
            }
        }
    }
}

fn reply(served: &Served, mut stream: &TcpStream, status: &str, kind: &str, body: &[u8]) {
    let mut head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nCache-Control: no-store\r\n\
         X-DNS-Prefetch-Control: off\r\nConnection: close\r\n",
        body.len()
    );
    if served.guard.csp {
        head.push_str("Content-Security-Policy: ");
        head.push_str(CSP);
        head.push_str("\r\n");
    }
    head.push_str("\r\n");
    let _ = stream
        .write_all(head.as_bytes())
        .and_then(|()| stream.write_all(body))
        .and_then(|()| stream.flush());
}

fn frame(w: u32, h: u32, src: &str) -> String {
    format!(
        "<!doctype html><meta charset=\"utf-8\"><body style=\"margin:0;overflow:hidden\">\
         <iframe src=\"/{src}\" style=\"border:0;display:block;width:{w}px;height:{h}px\"></iframe>"
    )
}

fn inject(body: &[u8], run: Option<u32>) -> Vec<u8> {
    let mut script = String::from(
        "<script>(()=>{const s=(k,m)=>{try{new Image().src='/__note?'+encodeURIComponent(k+'|'+String(m).slice(0,300))}catch(e){}};\
         addEventListener('error',e=>{if(e.message)s('error',e.message+' ('+String(e.filename||'').split('/').pop()+':'+e.lineno+')')},true);\
         addEventListener('unhandledrejection',e=>s('reject',e.reason));\
         addEventListener('securitypolicyviolation',e=>s('blocked',e.blockedURI||e.violatedDirective));\
         const c=console.error.bind(console);console.error=(...a)=>{s('console',a.join(' '));c(...a)};",
    );
    if let Some(wait) = run {
        script.push_str(&format!(
            "addEventListener('load',()=>setTimeout(()=>{{const d=document.createElement('script');d.src='/__do.js';\
             document.documentElement.appendChild(d)}},{wait}));"
        ));
    }
    script.push_str("})()</script>");
    let start = body.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(body);
    let skip = start
        .iter()
        .position(|b| !b.is_ascii_whitespace())
        .unwrap_or(0);
    let at = if start[skip..]
        .get(..9)
        .is_some_and(|h| h.eq_ignore_ascii_case(b"<!doctype"))
    {
        start[skip..]
            .iter()
            .position(|&b| b == b'>')
            .map_or(0, |p| skip + p + 1)
    } else {
        0
    };
    let mut out = start[..at].to_vec();
    out.extend_from_slice(script.as_bytes());
    out.extend_from_slice(&start[at..]);
    out
}

fn content_type(rel: &str) -> &'static str {
    let ext = rel.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "ico" => "image/x-icon",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "ttf" => "font/ttf",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "ogg" => "audio/ogg",
        _ => "text/plain; charset=utf-8",
    }
}

fn encode(path: &str) -> String {
    path.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-_./~".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

fn decode(text: &str) -> String {
    let b = text.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |x: u8| (x as char).to_digit(16);
        if b[i] == b'%'
            && i + 2 < b.len()
            && let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2]))
        {
            out.push((h * 16 + l) as u8);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
#[path = "shot_tests.rs"]
mod tests;

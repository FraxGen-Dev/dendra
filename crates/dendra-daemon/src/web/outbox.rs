use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use dendra_core::proto::{Request, Response};
use dendra_core::t;

use super::Source;
use super::changes::{self, Fail, bad};
use super::http::{Req, Resp};

const MAX_DOWNLOAD: u64 = 20 * 1024 * 1024;

/// `GET /api/changes/raw`.
pub fn raw(src: &dyn Source, req: &Req) -> Resp {
    let read = || -> Result<Vec<u8>, Fail> {
        let node: i64 = req
            .query_value("node")
            .and_then(|n| n.parse().ok())
            .ok_or_else(|| bad(400, t!("노드 번호(node)가 숫자여야 합니다.")))?;
        let path = req
            .query_value("path")
            .and_then(changes::percent_decode)
            .ok_or_else(|| bad(400, t!("파일 경로(path)가 없거나 읽을 수 없습니다.")))?;
        let full = changes::listed_file(src, node, &path)?;
        let size = std::fs::metadata(&full)
            .map_err(|_| bad(404, t!("파일을 읽을 수 없습니다.")))?
            .len();
        if size > MAX_DOWNLOAD {
            return Err(bad(
                413,
                t!("파일이 커서 내려받지 않습니다. \"폴더에서 보기\"로 여십시오."),
            ));
        }
        std::fs::read(&full).map_err(|_| bad(404, t!("파일을 읽을 수 없습니다.")))
    };
    match read() {
        Ok(body) => Resp::new(200, "application/octet-stream", body)
            .with("Content-Disposition", "attachment"),
        Err((status, why)) => Resp::text(status, &why),
    }
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct RevealBody {
    card: u32,
    file: String,
}

/// `POST /api/file/reveal`.
pub fn reveal(src: &dyn Source, body: &[u8]) -> Resp {
    let b: RevealBody = match super::parse(body) {
        Ok(b) => b,
        Err(why) => return Resp::text(400, &why),
    };
    match card_file(src, b.card, &b.file) {
        Ok(path) => match src.reveal(&path) {
            Ok(()) => Resp::json(br#"{"type":"revealed"}"#.to_vec()),
            Err(why) => Resp::text(503, &why),
        },
        Err((status, why)) => Resp::text(status, &why),
    }
}

fn card_file(src: &dyn Source, number: u32, file: &str) -> Result<PathBuf, Fail> {
    let card = match src.answer(&Request::CardShow { number }) {
        Response::Card { card } => card,
        Response::Error { message } => return Err((404, message)),
        _ => return Err(bad(503, t!("데몬의 응답을 읽지 못했습니다."))),
    };
    let mut nodes: Vec<i64> = card
        .workers
        .iter()
        .filter_map(|w| dendra_core::board::own_node(w))
        .chain(card.node_id)
        .chain(card.reviewers.iter().copied())
        .collect();
    nodes.sort_unstable_by(|a, b| b.cmp(a));
    nodes.dedup();
    let mut why = bad(404, t!("이 대화가 건드린 파일이 아닙니다."));
    for node in nodes {
        match changes::listed_file(src, node, file) {
            Ok(path) => return Ok(path),
            Err(e) if e.0 == 403 || why.0 != 403 => why = e,
            Err(_) => {}
        }
    }
    Err(why)
}

fn reveal_command(path: &Path) -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let windir = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
        let mut c = Command::new(Path::new(&windir).join("explorer.exe"));
        let shown = path.to_string_lossy().replace('/', "\\");
        let shown = shown.strip_prefix(r"\\?\").unwrap_or(&shown);
        c.raw_arg(format!("/select,\"{shown}\""));
        c
    }
    #[cfg(not(windows))]
    {
        let mut c = Command::new("xdg-open");
        c.arg(path.parent().unwrap_or(path));
        c
    }
}

pub fn open_folder(path: &Path) -> Result<(), String> {
    let mut child = reveal_command(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| t!("폴더를 열지 못했습니다: {e}", e = e))?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

#[cfg(test)]
pub(super) fn command_line(path: &Path) -> (String, Vec<String>) {
    let c = reveal_command(path);
    let text = |s: &std::ffi::OsStr| s.to_string_lossy().into_owned();
    (text(c.get_program()), c.get_args().map(text).collect())
}

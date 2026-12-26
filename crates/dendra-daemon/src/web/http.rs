use dendra_core::t;
use std::io::{self, BufRead, Read, Write};
use std::net::TcpStream;
use std::time::Instant;

pub const MAX_HEAD: u64 = 16 * 1024;
pub const MAX_BODY: u64 = 256 * 1024;
const MAX_HEADERS: usize = 64;

pub struct Deadline {
    stream: TcpStream,
    until: Instant,
}

impl Deadline {
    pub fn new(stream: TcpStream, until: Instant) -> Deadline {
        Deadline { stream, until }
    }
}

impl Read for Deadline {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let left = self.until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                t!("요청을 다 받기 전에 기한이 지났습니다"),
            ));
        }
        self.stream.set_read_timeout(Some(left))?;
        self.stream.read(buf)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Req {
    pub method: String,
    pub path: String,
    pub query: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Req {
    pub fn header(&self, name: &str) -> Option<&str> {
        let mut found = self.headers.iter().filter(|(n, _)| n == name);
        let first = found.next()?;
        match found.next() {
            Some(_) => None,
            None => Some(first.1.as_str()),
        }
    }

    pub fn repeated(&self, name: &str) -> bool {
        self.headers.iter().filter(|(n, _)| n == name).count() > 1
    }

    pub fn query_value(&self, key: &str) -> Option<&str> {
        self.query.split('&').find_map(|kv| {
            let (k, v) = kv.split_once('=')?;
            (k == key).then_some(v)
        })
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct Bad(pub u16, pub &'static str);

pub fn read_request(r: &mut impl BufRead) -> Result<Req, Bad> {
    let mut budget = MAX_HEAD;
    let line = read_line(r, &mut budget)?.ok_or(Bad(400, t!("빈 요청")))?;
    let mut parts = line.split(' ');
    let (Some(method), Some(target), Some(version), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err(Bad(400, t!("요청 줄의 꼴이 틀렸습니다")));
    };
    if version != "HTTP/1.1" && version != "HTTP/1.0" {
        return Err(Bad(505, t!("HTTP/1.1만 받습니다")));
    }
    if method.is_empty() || !method.bytes().all(|b| b.is_ascii_uppercase()) {
        return Err(Bad(400, t!("요청 방법의 꼴이 틀렸습니다")));
    }
    if !target.starts_with('/') {
        return Err(Bad(400, t!("경로는 /로 시작해야 합니다")));
    }
    let (path, query) = match target.split_once('?') {
        Some((p, q)) => (p, q),
        None => (target, ""),
    };
    let mut headers = Vec::new();
    loop {
        let line = read_line(r, &mut budget)?
            .ok_or(Bad(400, t!("머리가 끝나기 전에 연결이 닫혔습니다")))?;
        if line.is_empty() {
            break;
        }
        if headers.len() >= MAX_HEADERS {
            return Err(Bad(431, t!("머리가 너무 많습니다")));
        }
        let (name, value) = line
            .split_once(':')
            .ok_or(Bad(400, t!("머리의 꼴이 틀렸습니다")))?;
        if name.is_empty() || name.bytes().any(|b| b <= b' ' || b >= 0x7f) {
            return Err(Bad(400, t!("머리 이름의 꼴이 틀렸습니다")));
        }
        headers.push((name.to_ascii_lowercase(), value.trim().to_string()));
    }
    Ok(Req {
        method: method.to_string(),
        path: path.to_string(),
        query: query.to_string(),
        headers,
        body: Vec::new(),
    })
}

pub fn read_body(r: &mut impl BufRead, req: &Req, max: u64) -> Result<Vec<u8>, Bad> {
    if req.headers.iter().any(|(n, _)| n == "transfer-encoding") {
        return Err(Bad(501, t!("Transfer-Encoding은 받지 않습니다")));
    }
    if req.repeated("content-length") {
        return Err(Bad(400, t!("같은 머리가 둘 있습니다")));
    }
    let len: u64 = req
        .header("content-length")
        .ok_or(Bad(411, t!("본문 길이(Content-Length)가 없습니다")))?
        .parse()
        .map_err(|_| Bad(400, t!("본문 길이의 꼴이 틀렸습니다")))?;
    if len > max {
        return Err(Bad(413, t!("본문이 너무 깁니다")));
    }
    let mut body = vec![0u8; len as usize];
    r.read_exact(&mut body)
        .map_err(|_| Bad(408, t!("본문을 다 받지 못했습니다")))?;
    Ok(body)
}

fn read_line(r: &mut impl BufRead, budget: &mut u64) -> Result<Option<String>, Bad> {
    let mut buf = Vec::new();
    let n = r
        .by_ref()
        .take(*budget)
        .read_until(b'\n', &mut buf)
        .map_err(|_| Bad(408, t!("요청을 제때 다 받지 못했습니다")))?;
    *budget -= n as u64;
    if n == 0 {
        if *budget == 0 {
            return Err(Bad(431, t!("요청 머리가 너무 깁니다")));
        }
        return Ok(None);
    }
    if buf.last() != Some(&b'\n') {
        return Err(Bad(431, t!("요청 머리가 너무 깁니다")));
    }
    buf.pop();
    if buf.last() == Some(&b'\r') {
        buf.pop();
    }
    String::from_utf8(buf)
        .map(Some)
        .map_err(|_| Bad(400, t!("요청 머리가 UTF-8이 아닙니다")))
}

#[derive(Debug)]
pub struct Resp {
    pub status: u16,
    pub headers: Vec<(&'static str, String)>,
    pub body: Vec<u8>,
}

impl Resp {
    pub fn new(status: u16, content_type: &'static str, body: impl Into<Vec<u8>>) -> Resp {
        Resp {
            status,
            headers: vec![("Content-Type", content_type.to_string())],
            body: body.into(),
        }
    }

    pub fn text(status: u16, msg: &str) -> Resp {
        Resp::new(status, "text/plain; charset=utf-8", format!("{msg}\n"))
    }

    pub fn json(body: Vec<u8>) -> Resp {
        Resp::new(200, "application/json; charset=utf-8", body)
    }

    pub fn with(mut self, name: &'static str, value: impl Into<String>) -> Resp {
        self.headers.push((name, value.into()));
        self
    }
}

pub const SECURITY_HEADERS: &[(&str, &str)] = &[
    (
        "Content-Security-Policy",
        "default-src 'none'; script-src 'self'; style-src 'self'; connect-src 'self'; \
         img-src 'self' data:; font-src 'self'; base-uri 'none'; form-action 'none'; \
         frame-ancestors 'none'",
    ),
    ("X-Content-Type-Options", "nosniff"),
    ("X-Frame-Options", "DENY"),
    ("Referrer-Policy", "no-referrer"),
    ("Cross-Origin-Opener-Policy", "same-origin"),
    ("Cross-Origin-Resource-Policy", "same-origin"),
];

pub const NO_STORE: &str = "no-store";

pub fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        204 => "No Content",
        303 => "See Other",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        409 => "Conflict",
        411 => "Length Required",
        413 => "Content Too Large",
        415 => "Unsupported Media Type",
        431 => "Request Header Fields Too Large",
        503 => "Service Unavailable",
        501 => "Not Implemented",
        505 => "HTTP Version Not Supported",
        _ => "Error",
    }
}

pub fn write_response(w: &mut impl Write, resp: &Resp) -> io::Result<()> {
    let mut head = format!("HTTP/1.1 {} {}\r\n", resp.status, reason(resp.status));
    for (n, v) in SECURITY_HEADERS {
        head.push_str(&format!("{n}: {v}\r\n"));
    }
    if !resp
        .headers
        .iter()
        .any(|(n, _)| n.eq_ignore_ascii_case("cache-control"))
    {
        head.push_str(&format!("Cache-Control: {NO_STORE}\r\n"));
    }
    for (n, v) in &resp.headers {
        head.push_str(&format!("{n}: {v}\r\n"));
    }
    head.push_str(&format!(
        "Content-Length: {}\r\nConnection: close\r\n\r\n",
        resp.body.len()
    ));
    w.write_all(head.as_bytes())?;
    w.write_all(&resp.body)?;
    w.flush()
}

pub fn write_stream_head(w: &mut impl Write) -> io::Result<()> {
    let mut head = String::from("HTTP/1.1 200 OK\r\n");
    for (n, v) in SECURITY_HEADERS {
        head.push_str(&format!("{n}: {v}\r\n"));
    }
    head.push_str(&format!("Cache-Control: {NO_STORE}\r\n"));
    head.push_str("Content-Type: text/event-stream; charset=utf-8\r\nConnection: close\r\n\r\n");
    w.write_all(head.as_bytes())?;
    w.flush()
}

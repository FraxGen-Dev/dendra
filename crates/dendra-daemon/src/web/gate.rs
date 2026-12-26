use dendra_core::t;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use super::http::{Req, Resp};

pub const TOKEN_TTL: Duration = Duration::from_secs(120);
const MAX_TOKENS: usize = 16;
pub const MAX_WINDOWS: usize = 32;
pub const KEY_HEADER: &str = "x-dendra-key";
pub(super) const OPEN_FILES: [&str; 4] = [
    "/closed.css",
    "/fonts/1.3.9/Pretendard-Regular.woff2",
    "/fonts/1.3.9/Pretendard-SemiBold.woff2",
    "/fonts/1.3.9/Pretendard-Bold.woff2",
];

#[derive(Debug, PartialEq, Eq)]
pub enum Pass {
    Page,
    Api { key: String },
    Exchanged { cookie: Option<String>, key: String },
}

struct Window {
    cookie: String,
    key: String,
}

pub struct Gate {
    port: u16,
    tokens: Mutex<Vec<(String, Instant)>>,
    windows: Mutex<Vec<Window>>,
}

impl Gate {
    pub fn new(port: u16) -> Gate {
        Gate {
            port,
            tokens: Mutex::new(Vec::new()),
            windows: Mutex::new(Vec::new()),
        }
    }

    pub fn cookie_name(&self) -> String {
        format!("dndr_{}", self.port)
    }

    pub fn issue(&self) -> Result<String, String> {
        let t = random_hex(32)?;
        let mut tokens = self.tokens.lock().unwrap_or_else(|e| e.into_inner());
        tokens.retain(|(_, at)| at.elapsed() < TOKEN_TTL);
        if tokens.len() >= MAX_TOKENS {
            tokens.remove(0);
        }
        tokens.push((t.clone(), Instant::now()));
        Ok(t)
    }

    fn consume(&self, token: &str) -> bool {
        let mut tokens = self.tokens.lock().unwrap_or_else(|e| e.into_inner());
        tokens.retain(|(_, at)| at.elapsed() < TOKEN_TTL);
        match tokens.iter().position(|(t, _)| same(t, token)) {
            Some(i) => {
                tokens.remove(i);
                true
            }
            None => false,
        }
    }

    pub(super) fn add_window(
        &self,
        cookie: Option<&str>,
    ) -> Result<(Option<String>, String), String> {
        let key = random_hex(32)?;
        let fresh = random_hex(32)?;
        let mut windows = self.windows.lock().unwrap_or_else(|e| e.into_inner());
        let keep = cookie.filter(|c| windows.iter().any(|w| same(&w.cookie, c)));
        let (cookie, new) = match keep {
            Some(c) => (c.to_string(), None),
            None => (fresh.clone(), Some(fresh)),
        };
        while windows.len() >= MAX_WINDOWS {
            windows.remove(0);
        }
        windows.push(Window {
            cookie,
            key: key.clone(),
        });
        Ok((new, key))
    }

    fn live_cookie<'a>(&self, req: &'a Req) -> Option<&'a str> {
        let v = cookie(req, &self.cookie_name())?;
        let windows = self.windows.lock().unwrap_or_else(|e| e.into_inner());
        windows.iter().any(|w| same(&w.cookie, v)).then_some(v)
    }

    fn key_ok(&self, cookie: &str, key: &str) -> bool {
        let windows = self.windows.lock().unwrap_or_else(|e| e.into_inner());
        windows
            .iter()
            .any(|w| same(&w.cookie, cookie) && same(&w.key, key))
    }

    pub fn alive(&self, key: &str) -> bool {
        let windows = self.windows.lock().unwrap_or_else(|e| e.into_inner());
        windows.iter().any(|w| same(&w.key, key))
    }

    pub fn check(&self, req: &Req) -> Result<Pass, Resp> {
        if !self.host_ok(req) {
            return Err(Resp::text(
                403,
                t!("거절: 이 화면의 주소(Host)가 아닙니다."),
            ));
        }
        if ["origin", "cookie", "sec-fetch-site", KEY_HEADER]
            .iter()
            .any(|h| req.repeated(h))
        {
            return Err(Resp::text(400, t!("거절: 같은 머리가 둘 있습니다.")));
        }
        let origin = req.header("origin");
        let site = req.header("sec-fetch-site");
        let writes = req.method != "GET";
        if writes {
            if !origin.is_some_and(|o| self.origin_ok(o))
                || site.is_some_and(|s| s != "same-origin")
            {
                return Err(Resp::text(
                    403,
                    t!("거절: 상태를 바꾸는 요청은 이 화면에서만 보낼 수 있습니다(Origin)."),
                ));
            }
        } else {
            if origin.is_some_and(|o| !self.origin_ok(o)) {
                return Err(Resp::text(
                    403,
                    t!("거절: 다른 곳(Origin)에서 온 요청입니다."),
                ));
            }
            if site.is_some_and(|s| s != "same-origin" && s != "none") {
                return Err(Resp::text(403, t!("거절: 다른 사이트에서 온 요청입니다.")));
            }
        }
        if !writes
            && req.path == "/"
            && let Some(t) = req.query_value("t")
        {
            return self.exchange(req, t);
        }
        if !writes && OPEN_FILES.contains(&req.path.as_str()) {
            return Ok(Pass::Page);
        }
        let Some(cookie) = self.live_cookie(req) else {
            if !writes && !req.path.starts_with("/api/") {
                return Err(closed_page(
                    401,
                    t!("이 창의 주소만으로는 Dendra를 열 수 없습니다. 이 창은 닫아도 됩니다."),
                ));
            }
            return Err(reopen());
        };
        if !writes && !req.path.starts_with("/api/") {
            return Ok(Pass::Page);
        }
        match req.header(KEY_HEADER) {
            Some(k) if self.key_ok(cookie, k) => Ok(Pass::Api { key: k.to_string() }),
            _ => Err(reopen()),
        }
    }

    fn exchange(&self, req: &Req, token: &str) -> Result<Pass, Resp> {
        if self.consume(token) {
            let (cookie, key) = self
                .add_window(self.live_cookie(req))
                .map_err(|e| Resp::text(503, &e))?;
            return Ok(Pass::Exchanged { cookie, key });
        }
        if self.live_cookie(req).is_some() {
            return Ok(Pass::Page);
        }
        Err(closed_page(
            403,
            t!("이 창의 주소는 이미 쓰였거나 시간이 지났습니다. 이 창은 닫아도 됩니다."),
        ))
    }

    pub fn set_cookie(&self, cookie: &str) -> String {
        format!(
            "{}={cookie}; Path=/; HttpOnly; SameSite=Strict",
            self.cookie_name()
        )
    }

    fn host_ok(&self, req: &Req) -> bool {
        let Some(host) = req.header("host") else {
            return false;
        };
        let port = self.port.to_string();
        let Some((name, p)) = host.rsplit_once(':') else {
            return false;
        };
        p == port && (name == "127.0.0.1" || name.eq_ignore_ascii_case("localhost"))
    }

    fn origin_ok(&self, origin: &str) -> bool {
        let Some(rest) = origin.strip_prefix("http://") else {
            return false;
        };
        let Some((name, p)) = rest.rsplit_once(':') else {
            return false;
        };
        p == self.port.to_string()
            && (name == "127.0.0.1" || name.eq_ignore_ascii_case("localhost"))
    }
}

fn reopen() -> Resp {
    Resp::text(
        401,
        t!("이 창의 연결이 끝났습니다. Dendra 아이콘을 다시 누르십시오."),
    )
}

fn closed_page(status: u16, why: &str) -> Resp {
    let esc = super::html_escape;
    let body = format!(
        include_str!("page/closed.html"),
        lang = dendra_core::lang::ui().code(),
        say = esc(t!("이 아이콘입니다요!")),
        head = esc(t!("Dendra 아이콘을 다시 눌러 주세요")),
        how = esc(t!(
            "바탕 화면이나 시작 메뉴에 있습니다. 누르면 새 창이 열립니다."
        )),
        keep = esc(t!(
            "하던 카드와 대화는 그대로 있고, 시킨 일도 끝까지 합니다."
        )),
        why = esc(why),
    );
    Resp::new(status, "text/html; charset=utf-8", body)
}

fn cookie<'a>(req: &'a Req, name: &str) -> Option<&'a str> {
    req.header("cookie")?.split(';').find_map(|kv| {
        let (k, v) = kv.trim().split_once('=')?;
        (k == name).then_some(v)
    })
}

fn same(a: &str, b: &str) -> bool {
    a.len() == b.len()
        && a.bytes()
            .zip(b.bytes())
            .fold(0u8, |acc, (x, y)| acc | (x ^ y))
            == 0
}

pub fn random_hex(n: usize) -> Result<String, String> {
    let mut buf = vec![0u8; n];
    fill_random(&mut buf)?;
    Ok(buf.iter().map(|b| format!("{b:02x}")).collect())
}

#[cfg(windows)]
fn fill_random(buf: &mut [u8]) -> Result<(), String> {
    use windows_sys::Win32::Security::Cryptography::{
        BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom,
    };
    let len = u32::try_from(buf.len()).map_err(|_| t!("난수 길이가 너무 깁니다").to_string())?;
    let st = unsafe {
        BCryptGenRandom(
            std::ptr::null_mut(),
            buf.as_mut_ptr(),
            len,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    if st == 0 {
        Ok(())
    } else {
        Err(t!(
            "운영체제 난수를 얻지 못했습니다(NTSTATUS {st})",
            st = format!("{st:#x}")
        ))
    }
}

#[cfg(not(windows))]
fn fill_random(buf: &mut [u8]) -> Result<(), String> {
    use std::io::Read;
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(buf))
        .map_err(|e| t!("운영체제 난수를 얻지 못했습니다: {e}", e = e))
}

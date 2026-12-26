use std::sync::Mutex;

use dendra_core::adapter::AuthKind;
use dendra_core::adapter::limit::{LimitInfo, LimitWindow};
use dendra_core::proto::LimitSeen;

#[derive(Default)]
pub struct Limits(Mutex<Vec<LimitSeen>>);

pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

impl Limits {
    pub fn record(&self, provider: &str, auth: AuthKind, info: LimitInfo, at: i64) {
        let mut all = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let i = match all
            .iter()
            .position(|s| s.provider == provider && s.auth == auth.as_str())
        {
            Some(i) => i,
            None => {
                all.push(LimitSeen {
                    provider: provider.to_string(),
                    auth: auth.as_str().to_string(),
                    seen_at: at,
                    status: String::new(),
                    windows: Vec::new(),
                });
                all.len() - 1
            }
        };
        let seen = &mut all[i];
        seen.seen_at = at;
        seen.status = info.status;
        for w in info.windows {
            match seen.windows.iter_mut().find(|o| o.name == w.name) {
                Some(o) => *o = w,
                None => seen.windows.push(w),
            }
        }
        seen.windows.sort_by(|a, b| a.name.cmp(&b.name));
    }

    pub fn current(&self, at: i64) -> Vec<LimitSeen> {
        let all = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let fresh = |w: &LimitWindow| w.resets_at.is_none_or(|r| r > at);
        all.iter()
            .filter_map(|s| {
                let windows: Vec<LimitWindow> =
                    s.windows.iter().filter(|w| fresh(w)).cloned().collect();
                let mut s = s.clone();
                if windows.len() != s.windows.len() && s.status == "rejected" {
                    s.status = String::new();
                }
                s.windows = windows;
                (!s.windows.is_empty()).then_some(s)
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(name: &str, pct: u32, resets: i64) -> LimitWindow {
        LimitWindow {
            name: name.into(),
            used_pct: Some(pct),
            resets_at: Some(resets),
            status: Some("allowed".into()),
        }
    }

    fn info(status: &str, windows: Vec<LimitWindow>) -> LimitInfo {
        LimitInfo {
            status: status.into(),
            windows,
        }
    }

    #[test]
    fn 창을_합치고_인증_종류를_나누고_지난_창은_뺀다() {
        let l = Limits::default();
        assert!(l.current(0).is_empty());
        l.record(
            "claude",
            AuthKind::Login,
            info("allowed", vec![w("seven_day", 71, 1000)]),
            10,
        );
        l.record(
            "claude",
            AuthKind::Login,
            info("allowed_warning", vec![w("five_hour", 85, 500)]),
            20,
        );
        l.record(
            "claude",
            AuthKind::ApiKey,
            info("allowed", vec![w("five_hour", 5, 500)]),
            30,
        );
        let c = l.current(100);
        assert_eq!(c.len(), 2);
        assert_eq!(c[0].auth, "login");
        assert_eq!(c[0].seen_at, 20);
        assert_eq!(c[0].status, "allowed_warning");
        let names: Vec<_> = c[0].windows.iter().map(|w| w.name.as_str()).collect();
        assert_eq!(names, ["five_hour", "seven_day"]);
        assert_eq!(c[1].auth, "api_key");
        assert_eq!(c[1].windows[0].used_pct, Some(5));
        l.record(
            "claude",
            AuthKind::Login,
            info("allowed", vec![w("five_hour", 90, 600)]),
            40,
        );
        assert_eq!(l.current(100)[0].windows[0].used_pct, Some(90));
        let c = l.current(700);
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].windows.len(), 1);
        assert_eq!(c[0].windows[0].name, "seven_day");
        assert!(l.current(1000).is_empty());
    }

    #[test]
    fn 로그인_정보를_읽거나_밖에_묻는_코드가_없다() {
        let core = include_str!("../../dendra-core/src/adapter/limit.rs");
        let here = include_str!("limits.rs");
        let here = here.split("#[cfg(test)]").next().unwrap();
        let core = core.split("#[cfg(test)]").next().unwrap();
        for (name, src) in [("limit.rs", core), ("limits.rs", here)] {
            for bad in [
                "std::fs",
                "File::",
                "read_to_string",
                "OpenOptions",
                "env::var",
                "var_os",
                "credentials",
                "auth.json",
                "oauth",
                "token",
                "TcpStream",
                "UdpSocket",
                "http",
                "anthropic.com",
                "openai.com",
                "Command",
            ] {
                assert!(
                    !src.to_lowercase().contains(&bad.to_lowercase()),
                    "{name}에 {bad}"
                );
            }
        }
    }
}

use crate::t;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const HIGH_PCT: u32 = 80;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LimitInfo {
    pub status: String,
    pub windows: Vec<LimitWindow>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LimitWindow {
    pub name: String,
    pub used_pct: Option<u32>,
    pub resets_at: Option<i64>,
    pub status: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Ok,
    High,
    Full,
}

impl LimitWindow {
    pub fn level(&self, overall: &str) -> Level {
        let st = self.status.as_deref().unwrap_or(overall);
        if st == "rejected" || self.used_pct.is_some_and(|p| p >= 100) {
            Level::Full
        } else if st == "allowed_warning" || self.used_pct.is_some_and(|p| p >= HIGH_PCT) {
            Level::High
        } else {
            Level::Ok
        }
    }

    pub fn label(&self) -> String {
        match self.name.as_str() {
            "five_hour" => t!("5시간").into(),
            "seven_day" => t!("7일").into(),
            "seven_day_opus" => t!("7일 Opus").into(),
            "seven_day_sonnet" => t!("7일 Sonnet").into(),
            "" => t!("한도").into(),
            other => other.into(),
        }
    }
}

fn pct(v: Option<&Value>) -> Option<u32> {
    let u = v?.as_f64()?;
    if !u.is_finite() {
        return None;
    }
    Some((u.max(0.0) * 100.0 + 1e-9).floor().min(f64::from(u32::MAX)) as u32)
}

fn secs(v: Option<&Value>) -> Option<i64> {
    let v = v?;
    v.as_i64()
        .or_else(|| v.as_f64().filter(|f| f.is_finite()).map(|f| f as i64))
}

pub fn claude_info(info: &Value) -> LimitInfo {
    let s = |v: &Value, k: &str| v.get(k).and_then(Value::as_str).map(str::to_string);
    let status = s(info, "status").unwrap_or_default();
    let mut windows: Vec<LimitWindow> = info
        .get("unifiedWindows")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter(|(_, w)| w.is_object())
        .map(|(name, w)| LimitWindow {
            name: name.clone(),
            used_pct: pct(w.get("utilization")),
            resets_at: secs(w.get("resetsAt")),
            status: s(w, "status"),
        })
        .collect();
    if windows.is_empty() {
        let w = LimitWindow {
            name: s(info, "rateLimitType").unwrap_or_default(),
            used_pct: pct(info.get("utilization")),
            resets_at: secs(info.get("resetsAt")),
            status: (!status.is_empty()).then(|| status.clone()),
        };
        if w.used_pct.is_some() || (w.resets_at.is_some() && status != "allowed") {
            windows.push(w);
        }
    }
    windows.sort_by(|a, b| a.name.cmp(&b.name));
    LimitInfo { status, windows }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn 실제로_받은_꼴을_읽는다() {
        let v = json!({"status":"allowed","resetsAt":1797541200,"rateLimitType":"seven_day",
            "overageStatus":"rejected","overageDisabledReason":"org_level_disabled","isUsingOverage":false,
            "unifiedWindows":{"seven_day":{"utilization":0.71,"resetsAt":1797541200,"status":"allowed"}},
            "usageScopes":{"others":{"x":{"utilization":0.03,"resets_at":1797541200,"at_limit":false}}}});
        let i = claude_info(&v);
        assert_eq!(
            i,
            LimitInfo {
                status: "allowed".into(),
                windows: vec![LimitWindow {
                    name: "seven_day".into(),
                    used_pct: Some(71),
                    resets_at: Some(1797541200),
                    status: Some("allowed".into()),
                }],
            }
        );
        assert_eq!(i.windows[0].level(&i.status), Level::Ok);
        assert_eq!(i.windows[0].label(), "7일");
    }

    #[test]
    fn 문서의_꼴과_높이() {
        let i =
            claude_info(&json!({"status":"allowed_warning","resetsAt":1.5e9,"utilization":0.8}));
        assert_eq!(i.windows.len(), 1);
        assert_eq!(i.windows[0].name, "");
        assert_eq!(i.windows[0].used_pct, Some(80));
        assert_eq!(i.windows[0].resets_at, Some(1_500_000_000));
        assert_eq!(i.windows[0].level(&i.status), Level::High);
        assert_eq!(i.windows[0].label(), "한도");
        let w = |p: Option<u32>, st: Option<&str>| LimitWindow {
            name: "five_hour".into(),
            used_pct: p,
            resets_at: None,
            status: st.map(str::to_string),
        };
        assert_eq!(w(Some(10), Some("rejected")).level(""), Level::Full);
        assert_eq!(w(Some(10), None).level("rejected"), Level::Full);
        assert_eq!(w(Some(42), Some("allowed")).level("rejected"), Level::Ok);
        assert_eq!(w(None, None).level("allowed_warning"), Level::High);
        assert_eq!(w(Some(100), None).level("allowed"), Level::Full);
        assert_eq!(w(Some(79), None).level("allowed"), Level::Ok);
        assert_eq!(w(None, Some("allowed_warning")).level(""), Level::High);
        assert!(claude_info(&json!({"status":"allowed"})).windows.is_empty());
        assert!(
            claude_info(&json!({"status":"allowed","resetsAt":1}))
                .windows
                .is_empty()
        );
        let i = claude_info(&json!({"status":"rejected","resetsAt":1}));
        assert_eq!(i.windows[0].level(&i.status), Level::Full);
        assert_eq!(pct(Some(&json!(-0.5))), Some(0));
        assert_eq!(pct(Some(&json!("0.5"))), None);
        assert_eq!(pct(Some(&json!(0.29))), Some(29));
    }
}

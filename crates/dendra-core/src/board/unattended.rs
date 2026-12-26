use std::path::Path;

pub const SETTING_PATH: &str = "company/rules/unattended.md";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TriggerLimits {
    pub per_run_cents: u64,
    pub per_day: u32,
    pub per_day_cents: u64,
}

impl Default for TriggerLimits {
    fn default() -> Self {
        TriggerLimits {
            per_run_cents: 50,
            per_day: 20,
            per_day_cents: 500,
        }
    }
}

pub type ScheduleLimits = TriggerLimits;

pub fn trigger_limits(repo: &Path) -> TriggerLimits {
    read_limits(repo, parse_trigger_limits)
}

pub fn schedule_limits(repo: &Path) -> ScheduleLimits {
    read_limits(repo, parse_schedule_limits)
}

fn read_limits(repo: &Path, parse: fn(&str) -> TriggerLimits) -> TriggerLimits {
    let path = repo.join(crate::paths::native(SETTING_PATH));
    std::fs::read_to_string(path)
        .map(|t| parse(&t))
        .unwrap_or_default()
}

type Names = [[&'static str; 2]; 3];

const TRIGGER_NAMES: Names = [
    ["트리거 한 번 비용(USD)", "Cost per trigger (USD)"],
    ["하루 트리거 횟수", "Triggers per day"],
    ["하루 트리거 비용(USD)", "Trigger cost per day (USD)"],
];

const SCHEDULE_NAMES: Names = [
    ["예약 한 번 비용(USD)", "Cost per scheduled run (USD)"],
    ["하루 예약 횟수", "Scheduled runs per day"],
    ["하루 예약 비용(USD)", "Scheduled cost per day (USD)"],
];

pub fn parse_trigger_limits(text: &str) -> TriggerLimits {
    parse_limits(text, TRIGGER_NAMES)
}

pub fn parse_schedule_limits(text: &str) -> ScheduleLimits {
    parse_limits(text, SCHEDULE_NAMES)
}

fn is(k: &str, names: [&str; 2]) -> bool {
    let key = super::doc::squash(k).to_lowercase();
    names
        .iter()
        .any(|n| super::doc::squash(n).to_lowercase() == key)
}

fn parse_limits(text: &str, names: Names) -> TriggerLimits {
    let mut out = TriggerLimits::default();
    let mut seen = [false; 3];
    fn pick<T: Ord + Copy>(seen: &mut bool, old: T, new: T) -> T {
        let v = if *seen { old.min(new) } else { new };
        *seen = true;
        v
    }
    for (k, v) in settings(text) {
        if is(&k, names[0]) {
            if let Some(c) = super::handoff::usd_cents(&v).filter(|c| *c > 0) {
                out.per_run_cents = pick(&mut seen[0], out.per_run_cents, c);
            }
        } else if is(&k, names[1]) {
            if let Ok(n) = v.parse() {
                out.per_day = pick(&mut seen[1], out.per_day, n);
            }
        } else if is(&k, names[2])
            && let Some(c) = super::handoff::usd_cents(&v)
        {
            out.per_day_cents = pick(&mut seen[2], out.per_day_cents, c);
        }
    }
    out
}

const ESTIMATED: [&str; 2] = ["(추정)", "(estimated)"];

fn settings(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut fenced = false;
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with("```") {
            fenced = !fenced;
            continue;
        }
        if fenced {
            continue;
        }
        let Some(rest) = t.strip_prefix("- ") else {
            continue;
        };
        let Some((k, v)) = rest.split_once(':') else {
            continue;
        };
        let v = v.trim();
        let lower = v.to_ascii_lowercase();
        let v = ESTIMATED
            .iter()
            .find(|m| lower.ends_with(*m))
            .map_or(v, |m| &v[..v.len() - m.len()])
            .trim();
        out.push((k.trim().to_string(), v.to_string()));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 트리거_상한() {
        let tpl = include_str!("../../../../template/ko/company/rules/unattended.md");
        assert_eq!(parse_trigger_limits(tpl), TriggerLimits::default());
        let t =
            "- 트리거 한 번 비용(USD): 0.2\n- 하루 트리거 횟수: 3\n- 하루 트리거 비용(USD): 1.5\n";
        assert_eq!(
            parse_trigger_limits(t),
            TriggerLimits {
                per_run_cents: 20,
                per_day: 3,
                per_day_cents: 150
            }
        );
        assert!(!tpl.contains("구독 로그인으로 사람 없이 돌리기:"));
        let t = "- 트리거 한 번 비용(USD): 많이\n- 하루 트리거 횟수: -1\n";
        assert_eq!(parse_trigger_limits(t), TriggerLimits::default());
        assert_eq!(
            trigger_limits(Path::new("없는 폴더 c030")),
            TriggerLimits::default()
        );
        assert_eq!(parse_schedule_limits(tpl), ScheduleLimits::default());
        let t = "- 예약 한 번 비용(USD): 0.1\n- 하루 예약 횟수: 4\n- 하루 예약 비용(USD): 2\n- 하루 트리거 횟수: 1\n";
        assert_eq!(
            parse_schedule_limits(t),
            ScheduleLimits {
                per_run_cents: 10,
                per_day: 4,
                per_day_cents: 200
            }
        );
        assert_eq!(parse_trigger_limits(t).per_day, 1);
        assert!(tpl.contains("- 예약 한 번 비용(USD): 0.5"));
    }

    #[test]
    fn 영어_줄_이름과_두_번_적은_상한() {
        let t = "- Cost per trigger (USD): 0.3 (estimated)\n- triggers per day: 4\n\
                 - Trigger cost per day (USD): 2 (Estimated)\n- 하루 트리거 횟수: 2\n";
        assert_eq!(
            parse_trigger_limits(t),
            TriggerLimits {
                per_run_cents: 30,
                per_day: 2,
                per_day_cents: 200
            }
        );
        let t = "- Cost per scheduled run (USD): 0.4\n- Scheduled runs per day: 6\n\
                 - Scheduled cost per day (USD): 1 (추정)\n";
        assert_eq!(
            parse_schedule_limits(t),
            ScheduleLimits {
                per_run_cents: 40,
                per_day: 6,
                per_day_cents: 100
            }
        );
        assert_eq!(parse_trigger_limits(t), TriggerLimits::default());
    }
}

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use dendra_core::proto::ask::AskView;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::spec::{Spec, Trigger};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Progress {
    #[serde(default)]
    pub later: BTreeMap<String, Later>,
    #[serde(default)]
    pub seen: BTreeSet<String>,
    #[serde(default)]
    pub terms: BTreeSet<String>,
    #[serde(default)]
    pub visit_days: BTreeSet<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Later {
    pub times: u32,
    pub day: String,
    pub cards_done: u64,
}

pub fn progress_path(data: &Path) -> PathBuf {
    data.join("onboarding").join("progress.json")
}

pub fn load(data: &Path) -> Progress {
    std::fs::read_to_string(progress_path(data))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

pub fn store(data: &Path, p: &Progress) -> Result<(), String> {
    let path = progress_path(data);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let mut t = serde_json::to_string_pretty(p).map_err(|e| e.to_string())?;
    t.push('\n');
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, t).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, &path).map_err(|e| format!("{}: {e}", path.display()))
}

pub fn visit(p: &mut Progress, today: &str) -> bool {
    if p.visit_days.contains(today) {
        return false;
    }
    p.visit_days.insert(today.to_string());
    while p.visit_days.len() > 30 {
        let first = p.visit_days.iter().next().cloned().unwrap_or_default();
        p.visit_days.remove(&first);
    }
    true
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Facts(pub BTreeMap<String, u64>);

impl Facts {
    pub fn get(&self, name: &str) -> u64 {
        self.0.get(name).copied().unwrap_or(0)
    }
}

pub fn holds(t: &Option<Trigger>, f: &Facts) -> bool {
    t.as_ref().is_none_or(|t| trig(t, f))
}

fn trig(t: &Trigger, f: &Facts) -> bool {
    match t {
        Trigger::Count((name, n)) => f.get(name) >= *n,
        Trigger::Any(v) => v.iter().any(|x| trig(x, f)),
        Trigger::All(v) => v.iter().all(|x| trig(x, f)),
    }
}

pub fn current<'a>(
    spec: &'a Spec,
    view: &AskView,
    facts: &Facts,
    p: &Progress,
    today: &str,
) -> Option<(&'a super::spec::ChainStep, Vec<String>)> {
    for s in &spec.steps {
        if !holds(&s.on, facts) {
            continue;
        }
        if let Some(l) = p.later.get(&s.id)
            && (l.times >= 2 || (l.day == today && l.cards_done >= facts.get("cards_done")))
        {
            continue;
        }
        let open: Vec<String> = view
            .open
            .iter()
            .filter(|x| {
                s.ask
                    .iter()
                    .any(|a| x.id == *a || x.id.starts_with(&format!("{a}.")))
            })
            .map(|x| x.id.clone())
            .collect();
        if !open.is_empty() {
            return Some((s, open));
        }
    }
    None
}

pub fn howto<'a>(spec: &'a Spec, facts: &Facts, p: &Progress) -> Option<&'a super::spec::Howto> {
    spec.howto.iter().find(|h| {
        holds(&h.on, facts)
            && !p.seen.contains(&h.id)
            && !h.done_on.as_ref().is_some_and(|d| trig(d, facts))
    })
}

pub fn render(spec: &Spec, view: &AskView, facts: &Facts, p: &Progress, today: &str) -> Value {
    let step = current(spec, view, facts, p, today).map(|(s, open)| {
        let first = view.open.iter().find(|x| x.id == open[0]);
        json!({
            "id": s.id,
            "title": s.title,
            "why": s.why,
            "left": open.len(),
            "question": first,
        })
    });
    let how = howto(spec, facts, p).map(|h| {
        json!({
            "id": h.id, "title": h.title, "body": h.body, "action": h.action,
            "terms": h.terms.iter().filter_map(|t| spec.terms.iter().find(|x| x.id == *t)).map(|t| json!({
                "id": t.id, "word": t.word, "say": t.say, "seen": p.terms.contains(&t.id),
            })).collect::<Vec<_>>(),
        })
    });
    json!({
        "type": "chain",
        "step": step,
        "howto": how,
        "open": view.open.len(),
        "pending": view.pending.len(),
    })
}

pub fn defer(p: &mut Progress, step: &str, today: &str, facts: &Facts) {
    let l = p.later.entry(step.to_string()).or_default();
    l.times += 1;
    l.day = today.to_string();
    l.cards_done = facts.get("cards_done");
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(v: &[(&str, u64)]) -> Facts {
        Facts(v.iter().map(|(k, n)| (k.to_string(), *n)).collect())
    }

    #[test]
    fn 계기가_오면_한_묶음씩_나오고_나중에는_다음_방문이나_다음_완료까지_숨긴다() {
        let spec = crate::onboard::spec_static().unwrap();
        let item = |id: &str| dendra_core::proto::ask::AskItem {
            id: id.into(),
            title: id.into(),
            ask: String::new(),
            value: None,
            estimated: false,
            sensitive: None,
            form: "text".into(),
            options: Vec::new(),
            custom: None,
            undecided_ok: true,
            by: None,
            at: None,
        };
        let view = AskView {
            open: vec![
                item("tone"),
                item("people.0.contact"),
                item("services_mode"),
            ],
            ..Default::default()
        };
        let mut p = Progress::default();
        assert!(current(spec, &view, &facts(&[]), &p, "2026-12-15").is_none());
        let f1 = facts(&[("agent_turns", 1)]);
        let (s, open) = current(spec, &view, &f1, &p, "2026-12-15").unwrap();
        assert_eq!((s.id.as_str(), open), ("about", vec!["tone".to_string()]));
        defer(&mut p, "about", "2026-12-15", &f1);
        assert!(current(spec, &view, &f1, &p, "2026-12-15").is_none());
        assert_eq!(
            current(spec, &view, &f1, &p, "2026-12-16").unwrap().0.id,
            "about"
        );
        let f2 = facts(&[("agent_turns", 1), ("cards_done", 1)]);
        assert_eq!(
            current(spec, &view, &f2, &p, "2026-12-15").unwrap().0.id,
            "about"
        );
        defer(&mut p, "about", "2026-12-16", &f1);
        let (s, open) = current(spec, &view, &f2, &p, "2026-12-17").unwrap();
        assert_eq!(
            (s.id.as_str(), open),
            ("people", vec!["people.0.contact".to_string()])
        );
    }

    #[test]
    fn 쓰는_법은_한_일이면_건너뛰고_본_것은_다시_보이지_않는다() {
        let spec = crate::onboard::spec_static().unwrap();
        let mut p = Progress::default();
        assert_eq!(howto(spec, &facts(&[]), &p).unwrap().id, "first_card");
        let f = facts(&[("cards", 1)]);
        assert_eq!(howto(spec, &f, &p).unwrap().id, "work_on_card");
        p.seen.insert("work_on_card".into());
        assert!(howto(spec, &f, &p).is_none());
        assert!(visit(&mut p, "2026-12-15"));
        assert!(!visit(&mut p, "2026-12-15"));
    }

    #[test]
    fn 진행_기록은_데이터_폴더에_사람마다_둔다() {
        let base = std::env::temp_dir().join(format!("dndr 진행 기록 {}", std::process::id()));
        let dir = base.join(dendra_core::paths::native(r"데이터 폴더\한글"));
        let mut p = Progress::default();
        p.terms.insert("card".into());
        store(&dir, &p).unwrap();
        assert_eq!(load(&dir), p);
        assert!(progress_path(&dir).ends_with(Path::new("onboarding").join("progress.json")));
        let _ = std::fs::remove_dir_all(&base);
    }
}

use std::path::{Path, PathBuf};

pub(crate) fn person_name(dir: &Path) -> Option<String> {
    if !dir.is_dir() {
        return None;
    }
    let git = |args: &[&str]| {
        dendra_core::git::text_in(dir, args)
            .ok()
            .and_then(|s| clean_name(&s))
    };
    git(&["config", "--local", "user.name"])
        .or_else(|| onboard_name(dir).and_then(|s| clean_name(&s)))
        .or_else(|| git(&["config", "user.name"]))
}

pub(crate) fn clean_name(s: &str) -> Option<String> {
    let name: String = s.lines().next()?.trim().chars().take(100).collect();
    (!name.is_empty() && !name.chars().any(char::is_control)).then_some(name)
}

pub(crate) fn onboard_name(dir: &Path) -> Option<String> {
    let text = std::fs::read_to_string(dir.join(".dendra").join("onboarding.json")).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    let made = PathBuf::from(v.get("repo_path")?.as_str()?);
    let same = match (std::fs::canonicalize(&made), std::fs::canonicalize(dir)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    };
    if !same {
        return None;
    }
    v.pointer("/answers/approver/val/text")?
        .as_str()
        .map(str::to_string)
}

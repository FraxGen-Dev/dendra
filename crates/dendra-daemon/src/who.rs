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
    let all = ["config", "-z", "--show-scope", "--get-all", "user.name"];
    if let Ok(s) = dendra_core::git::text_in(dir, &all) {
        let (local, last) = scoped(&s);
        return local
            .and_then(clean_name)
            .or_else(|| onboard_name(dir).and_then(|s| clean_name(&s)))
            .or_else(|| last.and_then(clean_name));
    }
    git(&["config", "--local", "user.name"])
        .or_else(|| onboard_name(dir).and_then(|s| clean_name(&s)))
        .or_else(|| git(&["config", "user.name"]))
}

fn scoped(s: &str) -> (Option<&str>, Option<&str>) {
    let v: Vec<&str> = s.split('\0').collect();
    let pairs = || v.as_chunks::<2>().0.iter();
    (
        pairs().rfind(|p| p[0] == "local").map(|p| p[1]),
        pairs().next_back().map(|p| p[1]),
    )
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

#[cfg(test)]
mod tests {
    use super::scoped;

    #[test]
    fn 이름을_한_번에_물어_지역과_전역을_가린다() {
        for (out, want) in [
            ("global\0가온\0", (None, Some("가온"))),
            ("global\0가온\0local\0나래\0", (Some("나래"), Some("나래"))),
            (
                "local\0가\0local\0나\0worktree\0다\0",
                (Some("나"), Some("다")),
            ),
            ("", (None, None)),
        ] {
            assert_eq!(scoped(out), want, "{out:?}");
        }
    }
}

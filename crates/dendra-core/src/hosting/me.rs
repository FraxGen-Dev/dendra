use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PersonRole {
    Staff,
    #[default]
    Approver,
}

impl PersonRole {
    pub fn parse(s: &str) -> Option<PersonRole> {
        match s.trim() {
            "staff" | "직원" => Some(PersonRole::Staff),
            "approver" | "승인권자" => Some(PersonRole::Approver),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            PersonRole::Staff => crate::t!("직원"),
            PersonRole::Approver => crate::t!("승인권자"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Source {
    #[default]
    Default,
    Clone,
    Person,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Me {
    #[serde(default)]
    pub role: PersonRole,
    #[serde(default)]
    pub source: Source,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub at: String,
}

pub fn path(data: &Path) -> PathBuf {
    data.join("hosting").join("me.json")
}

pub fn load(data: &Path) -> Me {
    std::fs::read_to_string(path(data))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

pub fn save(data: &Path, me: &Me) -> Result<(), String> {
    let p = path(data);
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    let text = serde_json::to_string_pretty(me).map_err(|e| e.to_string())?;
    crate::personal::store::write_atomic(&p, text.as_bytes())
}

pub fn is_staff(data: &Path) -> bool {
    load(data).role == PersonRole::Staff
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 없으면_승인권자이고_적은_대로_읽는다() {
        let s = crate::scratch::Scratch::new("me");
        let d = s.path().to_path_buf();
        assert_eq!(load(&d).role, PersonRole::Approver);
        assert!(!is_staff(&d));
        save(
            &d,
            &Me {
                role: PersonRole::Staff,
                source: Source::Clone,
                at: "2026-12-16T00:00:00Z".into(),
            },
        )
        .unwrap();
        assert!(is_staff(&d));
        assert_eq!(PersonRole::parse("승인권자"), Some(PersonRole::Approver));
        assert_eq!(PersonRole::parse("admin"), None);
    }
}

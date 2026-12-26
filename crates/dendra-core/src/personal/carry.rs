use std::path::Path;

use super::company::{self, CompanyPlugin, Snapshot};
use super::facts;
use crate::lang::Lang;
use crate::t_in;

const OWN_SKILL: &str = "setup-review";
const LOOK_MAX: usize = 4000;
const SKIP: [&str; 6] = [
    ".git",
    "node_modules",
    "target",
    ".venv",
    "venv",
    "__pycache__",
];

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Found {
    pub(super) notebook: bool,
    pub(super) skill: bool,
}

pub(super) fn look(dir: &Path) -> Found {
    let all = Found {
        notebook: true,
        skill: true,
    };
    let mut found = Found::default();
    let mut left = LOOK_MAX;
    let mut dirs = vec![dir.to_path_buf()];
    while let Some(d) = dirs.pop() {
        let Ok(read) = std::fs::read_dir(&d) else {
            return all;
        };
        for e in read {
            let Ok(e) = e else { return all };
            if left == 0 {
                return all;
            }
            left -= 1;
            let name = e.file_name().to_string_lossy().to_lowercase();
            let Ok(kind) = e.file_type() else { return all };
            if name == ".claude" {
                found.skill |= project_skills(&e.path());
            } else if kind.is_dir() && !SKIP.contains(&name.as_str()) {
                dirs.push(e.path());
            } else if name.ends_with(".ipynb") {
                found.notebook = true;
            }
        }
        if found == all {
            break;
        }
    }
    found
}

fn project_skills(claude: &Path) -> bool {
    if std::fs::symlink_metadata(claude).is_ok_and(|m| m.file_type().is_symlink()) {
        return true;
    }
    let other = |d: &str, mine: &str| match std::fs::read_dir(claude.join(d)) {
        Ok(read) => read
            .into_iter()
            .any(|e| e.is_ok_and(|e| !e.file_name().eq_ignore_ascii_case(mine))),
        Err(e) => e.kind() != std::io::ErrorKind::NotFound,
    };
    other("skills", OWN_SKILL) || other("commands", "") || claude.join("settings.json").exists()
}

pub(super) fn plugin_skills(p: &CompanyPlugin) -> bool {
    p.files.iter().any(|(path, _)| {
        let path = path.to_lowercase();
        let name = path.rsplit('/').next().unwrap_or(&path);
        name != "readme.md" && !path.starts_with(".claude-plugin/") && !path.starts_with("hooks/")
    })
}

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Needs {
    pub(super) skill: bool,
    pub(super) notebook: bool,
    pub(super) servers: bool,
}

pub(super) fn tools(allowed: Vec<String>, n: Needs) -> Vec<String> {
    allowed
        .into_iter()
        .filter(|t| match t.as_str() {
            "Skill" => n.skill,
            "NotebookEdit" => n.notebook,
            "ToolSearch" => n.servers,
            _ => true,
        })
        .collect()
}

pub(super) const GUIDE_FILE: &str = "CLAUDE.md";
const MAP_FILE: &str = "company/index.md";
#[rustfmt::skip]
const GUIDES: [u64; 9] = [
    0x334db74c56ea00d4, 0xc05ce2464b8641f2, 0x8e656b283b1e2569, 0xed817f4d5e7c968a,
    0x5e1af91b20906a68, 0x97bcf9155d51d356, 0x9d00b5c1203080c5, 0x51d6493fcb4acf1a,
    0x4ac50c93cc21091f,
];

const EDITOR_NOTES: [&str; 2] = [
    "이 파일만 항상 읽힌다. 한 쪽을 넘기지 않는다. 경로는 지식 저장소 최상위 기준이다.",
    "Only this file is always read. Keep it to one page. Paths are from the top of the knowledge repo.",
];

fn untouched(text: &str) -> bool {
    let text = text.replace("\r\n", "\n");
    let name = text.lines().next().and_then(|l| {
        let l = l.strip_prefix("# ")?;
        l.strip_suffix(" 회사 지식 저장소")
            .or_else(|| l.strip_suffix(" company knowledge repo"))
    });
    let Some(name) = name.filter(|n| !n.trim().is_empty()) else {
        return false;
    };
    let plain = text.replacen(name, "{company_name}", 2);
    u64::from_str_radix(&facts::version(&plain), 16).is_ok_and(|h| GUIDES.contains(&h))
}

pub(super) fn guide(l: Lang, repo: &Path, snap: &Snapshot) -> Option<String> {
    if snap.source != company::Source::Head {
        return None;
    }
    let find = |p: &str| snap.entries.iter().find(|e| e.path == p);
    let (claude, map) = (find(GUIDE_FILE)?, find(MAP_FILE)?);
    let head = snap.read(repo, &[claude, map]).ok()?;
    let lf = |b: &[u8]| Some(std::str::from_utf8(b).ok()?.replace("\r\n", "\n"));
    let (claude, map) = (lf(&head[0])?, lf(&head[1])?);
    let same = |path: &str, text: &str| {
        std::fs::read(path.split('/').fold(repo.to_path_buf(), |p, s| p.join(s)))
            .ok()
            .and_then(|b| lf(&b))
            .is_some_and(|t| t == text)
    };
    if !untouched(&claude) || !same(GUIDE_FILE, &claude) || !same(MAP_FILE, &map) {
        return None;
    }
    let body = company::front(&map).map_or(map.as_str(), |(_, b)| b).trim();
    let body = body
        .strip_prefix("# ")
        .map_or(body, |b| b.split_once('\n').map_or("", |(_, rest)| rest))
        .trim();
    let body = EDITOR_NOTES
        .iter()
        .find_map(|n| body.strip_prefix(n))
        .unwrap_or(body)
        .trim();
    Some(format!(
        "{}\n\n{body}\n",
        t_in!(
            l,
            "# 회사 지식 지도\n\n작업 폴더가 회사 지식이다. 필요한 파일은 아래 지도(`company/index.md`)를 따라 찾아 읽는다. `미정`인 \
             칸은 그 칸에 기대는 일만 멈춘다(칸에 적는 값의 뜻은 `README.md`). 사람에게 물을 때는 선택지로 묻고 추천하는 보기를 \
             첫째로 둔다. 사람이 세팅 전체를 한 번에 보자고 하면 `.claude/skills/setup-review/SKILL.md`를 읽고 그대로 한다."
        )
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const KO: &str = include_str!("../../../../template/ko/onboarding/CLAUDE.md");
    const EN: &str = include_str!("../../../../template/en/onboarding/CLAUDE.md");

    #[test]
    fn 뼈대_그대로인_안내_파일만_뺀다() {
        for t in [KO, EN] {
            let t = t.replace("\r\n", "\n");
            for name in ["모래시계", "A & B (주)", "회사"] {
                assert!(
                    untouched(&t.replace("{company_name}", name)) || name == "회사",
                    "뼈대를 고쳤으면 GUIDES에 해시를 더한다: {name}"
                );
            }
            let mine = t.replace("{company_name}", "모래시계");
            assert!(untouched(&mine.replace('\n', "\r\n")));
            assert!(!untouched(&format!("{mine}- 금요일에는 배포하지 않는다\n")));
            assert!(!untouched(&mine.replacen("- ", "- 꼭 ", 1)));
        }
        assert!(!untouched(""));
        assert!(!untouched("# 우리 저장소\n"));
    }

    #[test]
    fn 쓸_것이_있는_도구만_남기고_넓히지_않는다() {
        let all = || {
            ["Read", "Skill", "NotebookEdit", "ToolSearch", "Edit"]
                .map(String::from)
                .to_vec()
        };
        assert_eq!(tools(all(), Needs::default()), ["Read", "Edit"]);
        let n = Needs {
            skill: true,
            notebook: true,
            servers: true,
        };
        assert_eq!(tools(all(), n), all());
        assert_eq!(tools(vec!["Read".into()], n), ["Read"]);
    }

    #[test]
    fn 작업_폴더의_노트북과_스킬을_이름으로_찾는다() {
        let d = std::env::temp_dir().join(format!("dendra carry 시험 {}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let put = |p: &str| {
            let p = p.split('/').fold(d.clone(), |a, s| a.join(s));
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, "x").unwrap();
        };
        put("src/가 나.rs");
        put(".claude/skills/setup-review/SKILL.md");
        put("node_modules/x/a.ipynb");
        assert_eq!(look(&d), Found::default());
        put("분석 자료/8월.ipynb");
        assert_eq!(
            look(&d),
            Found {
                notebook: true,
                skill: false
            }
        );
        put("앱/.claude/commands/배포.md");
        assert!(look(&d).skill);
        std::fs::remove_dir_all(d.join("앱")).unwrap();
        put(".claude/settings.json");
        assert!(look(&d).skill);
        std::fs::remove_dir_all(&d).unwrap();
        assert!(look(&d).skill && look(&d).notebook);
        std::fs::create_dir_all(&d).unwrap();
        for i in 0..=LOOK_MAX {
            std::fs::write(d.join(format!("{i}")), "").unwrap();
        }
        assert!(look(&d).skill && look(&d).notebook);
        std::fs::remove_dir_all(&d).unwrap();
    }
}

use dendra_core::law::{self, View};
use dendra_core::personal::company;
use dendra_core::proto::{Response, ReviewNow};
use dendra_core::t;

use crate::session::Sessions;

pub fn handle(
    sessions: &Sessions,
    node: Option<i64>,
    role: Option<&str>,
    card: Option<u32>,
) -> Response {
    let r = match card {
        Some(n) => reviews(sessions, n),
        None => run(sessions, node, role),
    };
    match r {
        Ok(r) => r,
        Err(message) => Response::Error { message },
    }
}

fn reviews(sessions: &Sessions, number: u32) -> Result<Response, String> {
    let card = crate::cards::card(sessions, number)?;
    let repo = sessions.knowledge_repo()?;
    let mut seen: Vec<Option<String>> = Vec::new();
    let mut out: Vec<ReviewNow> = Vec::new();
    for &node in card.reviewers.iter().rev() {
        let dir = crate::cards::review_role_dir(sessions, node);
        let role = match (&dir, &repo) {
            (None, _) => t!("맡은 역할 없음").to_string(),
            (Some(d), Some(r)) => match law::role_in_dir(r, d) {
                r if r.file.is_some() => {
                    t!("{role}({rank})", role = r.shown(), rank = r.rank_text())
                }
                _ => t!("{d}(역할 파일 없음)", d = d),
            },
            (Some(d), None) => t!("{d}(역할 파일 없음)", d = d),
        };
        let latest = !seen.contains(&dir);
        if latest {
            seen.push(dir.clone());
        }
        let (check, why) = crate::in_turn::review_now(sessions, number, node);
        out.push(ReviewNow {
            node,
            role,
            latest,
            check,
            why,
            dir,
        });
    }
    out.reverse();
    Ok(Response::Roles {
        roles: Vec::new(),
        node: None,
        gaps: Vec::new(),
        reviews: out,
    })
}

fn run(sessions: &Sessions, node: Option<i64>, role: Option<&str>) -> Result<Response, String> {
    let repo = sessions.knowledge_repo()?;
    let company = match &repo {
        Some(r) => company::session_json(r, company::CLAUDE_SETTINGS)?,
        None => None,
    };
    let company = company.as_ref();
    let version = claude_version();
    let mut gaps: Vec<String> = law::version_gap(version.as_deref()).into_iter().collect();
    if cfg!(windows) && !cfg!(test) {
        gaps.extend(law::setting_sources_gap(version.as_deref()));
    }
    gaps.extend(
        law::CLAUDE_GAPS
            .iter()
            .map(|g| dendra_core::lang::text(dendra_core::lang::ui(), g).to_string()),
    );
    if let Some(n) = node {
        if sessions.store().get_node(n)?.is_none() {
            return Err(t!("노드 {n}이 없습니다.", n = n));
        }
        let law = sessions.role_law(n, repo.as_deref());
        let mut view = View::of_node(&law, company);
        if let Some((wall, off)) = sessions.os_wall_of(n, view.effective) {
            view.os_wall = Some(wall);
            if off {
                view.effective.run = false;
            }
        }
        return Ok(Response::Roles {
            roles: law
                .roles
                .iter()
                .map(|r| View::of_role(r, company))
                .collect(),
            node: Some(Box::new(view)),
            gaps,
            reviews: Vec::new(),
        });
    }
    let repo = repo.ok_or(t!(
        "연결한 회사 지식 저장소가 없어 역할을 읽지 못했습니다. `dndr connect <경로>`로 연결하십시오."
    ))?;
    let names: Vec<String> = match role {
        Some(r) => vec![r.to_string()],
        None => law::role_dirs(&repo),
    };
    Ok(Response::Roles {
        roles: names
            .iter()
            .map(|n| View::of_role(&law::role(&repo, n), company))
            .collect(),
        node: None,
        gaps,
        reviews: Vec::new(),
    })
}

fn claude_version() -> Option<String> {
    static V: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    V.get_or_init(|| {
        if cfg!(test) {
            return None;
        }
        let exe = dendra_core::adapter::claude::resolve_exe().ok()?;
        match crate::ready::Runner::run(&crate::ready::System, &exe, &["--version"], true) {
            crate::ready::Ran::Exit(0, line) => line,
            _ => None,
        }
    })
    .clone()
}

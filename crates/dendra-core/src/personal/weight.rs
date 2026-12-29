use std::path::Path;

use super::done::{self, Finished};
use super::rules_note::{self, SERVICES_INDEX, Scope};
use super::{company, compose, facts, shorter, slim};
use crate::proto::curator::{Weight, WeightService};

fn tokens(text: &str) -> u32 {
    u32::try_from(text.len().div_ceil(3)).unwrap_or(u32::MAX)
}

pub fn bullets(text: &str) -> impl Iterator<Item = &str> {
    text.lines().map(str::trim_end).filter(|l| {
        l.starts_with("- ") && !l.starts_with("- <") && !(l.contains(": <") && l.ends_with('>'))
    })
}

pub fn from_template(line: &str) -> bool {
    static KEPT: std::sync::OnceLock<std::collections::HashSet<String>> =
        std::sync::OnceLock::new();
    let plain = |l: &str| {
        let l = l.trim();
        super::links::squeeze(l.strip_prefix("- ").unwrap_or(l))
    };
    let kept = KEPT.get_or_init(|| {
        TEMPLATES
            .iter()
            .chain(&PAPERS)
            .flat_map(|t| t.lines())
            .map(plain)
            .collect()
    });
    let me = plain(line);
    kept.contains(&me)
        || (line.ends_with('…') && kept.iter().any(|k| k.starts_with(&me)))
        || super::shorter::shipped_line(line)
        || super::shorter::shipped_line(&format!("- {line}"))
}

fn lines(text: &str) -> u32 {
    bullets(text).count() as u32
}

fn own(rules: &[&company::Rule]) -> (u32, u32) {
    let mine: Vec<&str> = rules
        .iter()
        .filter(|r| r.path != crate::agent::COMPANY_FILE)
        .flat_map(|r| bullets(&r.body))
        .filter(|l| !shorter::shipped_line(l))
        .collect();
    (mine.len() as u32, tokens(&mine.join("\n")))
}

fn rules(data: &Path, repo: &Path, scope: Scope) -> Result<(String, Vec<company::Rule>), String> {
    let (mut rules, _) = rules_note::session_rules(data, repo, &scope, false)?;
    let line = rules
        .iter()
        .position(|r| r.path == SERVICES_INDEX)
        .map(|k| rules.remove(k).body);
    let later = if cfg!(windows) {
        compose::card_later(data, repo, &company::Snapshot::of(repo)?, &rules)
    } else {
        compose::Later::default()
    };
    let text = compose::rules_section(
        crate::lang::repo(repo),
        rules.clone(),
        line.as_deref(),
        &later,
    );
    rules.retain(|r| !later.files.contains_key(&r.path));
    for r in &mut rules {
        let read = later.slim.contains_key(&r.path);
        r.body = slim::body(crate::lang::repo(repo), &r.path, &r.body, read, &[]).0;
    }
    Ok((text, rules))
}

pub fn weigh(
    data: &Path,
    repo: &Path,
    services: &[String],
    finished: &[Finished],
) -> Result<Weight, String> {
    let l = crate::lang::repo(repo);
    let (base, base_rules) = rules(data, repo, Scope::Cards(Vec::new()))?;
    let book = facts::committed(repo);
    let tried = facts::committed_at(repo, facts::TRIED_PATH);
    let book_note = facts::note(l, &book);
    let tried_note = facts::tried_note(l, &tried);
    let done_note = done::note(l, finished);
    let all_lines: u32 = base_rules.iter().map(|r| lines(&r.body)).sum();
    let (rule_lines, rule_tokens) = own(&base_rules.iter().collect::<Vec<_>>());
    let mut extra = Vec::new();
    for name in services {
        let (_, with) = rules(data, repo, Scope::Cards(vec![name.clone()]))?;
        let theirs: Vec<&company::Rule> = with
            .iter()
            .filter(|r| rules_note::service_of(&r.path) == Some(name.as_str()))
            .collect();
        let (own_lines, own_tokens) = own(&theirs);
        if own_lines > 0
            && !base_rules
                .iter()
                .any(|r| rules_note::service_of(&r.path) == Some(name))
        {
            extra.push(WeightService {
                name: name.clone(),
                lines: own_lines,
                tokens: own_tokens,
            });
        }
    }
    let mut w = Weight {
        tokens: 0,
        rules: rule_lines,
        rules_tokens: rule_tokens,
        basic: all_lines.saturating_sub(rule_lines),
        basic_tokens: tokens(&base).saturating_sub(rule_tokens),
        facts: lines(&book_note),
        facts_tokens: tokens(&book_note),
        tried: lines(&tried_note),
        tried_tokens: tokens(&tried_note),
        done: lines(&done_note),
        done_tokens: tokens(&done_note),
        services: extra,
    };
    w.tokens = w.rules_tokens + w.facts_tokens + w.tried_tokens + w.done_tokens;
    Ok(w)
}

macro_rules! templates {
    ($($f:literal),*) => {
        [$(
            include_str!(concat!("../../../../template/ko/", $f)),
            include_str!(concat!("../../../../template/en/", $f)),
        )*]
    };
}

pub(super) const TEMPLATES: [&str; 24] = templates!(
    "board/flow.md",
    "board/handoff.md",
    "company/rules/approvals.md",
    "company/rules/budget.md",
    "company/rules/external.md",
    "company/rules/no-ask.md",
    "company/rules/security.md",
    "company/rules/unattended.md",
    "company/session/README.md",
    "company/style/README.md",
    "services/README.md",
    "services/_template/done.md"
);

const PAPERS: [&str; 12] = templates!(
    "company/people.md",
    "company/glossary.md",
    "company/systems.md",
    "company/calendar.md",
    "company/profile.md",
    "roles/_template/role.md"
);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 뼈대_줄은_회사_것이_아니다() {
        let basic = bullets(TEMPLATES[4]).next().expect("뼈대 줄").to_string();
        let rule = |path: &str, body: String| company::Rule {
            path: path.into(),
            title: path.into(),
            required: false,
            body,
            when: None,
        };
        let a = rule(
            "company/rules/approvals.md",
            format!("{basic}\n- 견적 할인은 홍길동만 정한다\n- <예: 빈 자리>"),
        );
        let b = rule(
            "company/rules/work.md",
            "- 장애 공지는 15분 안에 낸다".into(),
        );
        let c = rule(crate::agent::COMPANY_FILE, "- 기본 에이전트: claude".into());
        assert_eq!(own(&[&a, &b, &c]).0, 2);
    }
}

use std::collections::HashSet;
use std::path::Path;

use dendra_core::board::Card;
use dendra_core::lang;
use dendra_core::law::Role;
use dendra_core::personal::index::{self, Index, Kind};
use dendra_core::personal::pick::Query;
use dendra_core::personal::{company, rules_note, weight};

use crate::session::Sessions;

const KNOWN_MAX: usize = 3000;
const NEAR_MAX: usize = 600;

#[derive(Debug, Default)]
pub(super) struct Known {
    pub standing: String,
    pub near: String,
}

const TITLES: [&str; 8] = [
    "담당",
    "담당자",
    "팀",
    "팀장",
    "실장",
    "직원",
    "lead",
    "manager",
];

const WHO_KO: [&str; 8] = [
    "담당",
    "맡",
    "나눠",
    "나누",
    "혼자",
    "사람이",
    "확인",
    "검토",
];
const WHO_EN: [&str; 16] = [
    "handled",
    "handles",
    "owner",
    "owns",
    "responsible",
    "assign",
    "assigned",
    "alone",
    "whoever",
    "person",
    "review",
    "reviews",
    "reviewed",
    "check",
    "checks",
    "look",
];

pub(super) fn known(
    sessions: &Sessions,
    repo: &Path,
    card: &Card,
    team: &[(String, Role)],
) -> Option<Known> {
    let service = card.service.clone().filter(|s| !s.trim().is_empty());
    let which = rules_note::Scope::Cards(service.iter().cloned().collect());
    let (rules, _) = rules_note::session_rules(sessions.data_dir()?, repo, &which, false).ok()?;
    let kb = index::of(repo).ok()?;
    let scope = index::Scope {
        service,
        rules: Some(rules.into_iter().map(|r| r.path).collect()),
        mine: HashSet::from([card.number]),
    };
    let mut ask = Query::default();
    ask.add(&card.title, 1.0);
    ask.add_message(&card.todo);
    Some(lines(lang::repo(repo), &kb, &scope, &ask, &names(team)))
}

fn names(team: &[(String, Role)]) -> Vec<String> {
    let mut out: Vec<String> = team
        .iter()
        .flat_map(|(dir, r)| {
            let title = r.shown().to_lowercase();
            let short = title
                .rsplit_once(' ')
                .filter(|(_, last)| TITLES.contains(last))
                .map_or_else(String::new, |(head, _)| head.trim().to_string());
            [dir.to_lowercase(), title, short]
        })
        .filter(|n| n.chars().count() >= 2)
        .collect();
    out.sort();
    out.dedup();
    out
}

fn names_role(low: &str, names: &[String]) -> bool {
    names.iter().any(|n| {
        if n.is_ascii() {
            low.match_indices(n.as_str()).any(|(i, _)| {
                let edge = |c: Option<char>| !c.is_some_and(|c| c.is_ascii_alphanumeric());
                edge(low[..i].chars().next_back()) && edge(low[i + n.len()..].chars().next())
            })
        } else {
            low.contains(n.as_str())
        }
    })
}

fn lines(l: lang::Lang, kb: &Index, scope: &index::Scope, ask: &Query, names: &[String]) -> Known {
    let all: Vec<(usize, u8)> = kb
        .usable(scope)
        .into_iter()
        .filter_map(|i| {
            let x = &kb.items[i];
            let low = x.text.to_lowercase();
            let role = names_role(&low, names);
            let fits = match x.kind {
                Kind::Rule if weight::from_template(&x.text.replace('‹', "<")) => false,
                Kind::Rule => role || !company::always_loaded(&x.path),
                Kind::Decision | Kind::Fact => true,
                _ => false,
            };
            let says = WHO_KO.iter().any(|w| low.contains(w))
                || low
                    .split(|c: char| !c.is_alphanumeric())
                    .any(|w| WHO_EN.contains(&w));
            let turn = match (role, says) {
                (true, _) => 0,
                (_, true) if x.kind != Kind::Fact => 1,
                (_, true) => 2,
                _ => 3,
            };
            fits.then_some((i, turn))
        })
        .collect();
    let shown = |i: usize| {
        let x = &kb.items[i];
        let owner = x
            .owner
            .as_ref()
            .map_or_else(String::new, |o| format!(" · {o}"));
        format!("- [{}{owner}] {}\n", x.kind.name(l), x.line())
    };
    let take = |order: Vec<usize>, max: usize| -> HashSet<usize> {
        let mut left = max;
        order
            .into_iter()
            .filter(|i| match left.checked_sub(shown(*i).chars().count()) {
                Some(rest) => {
                    left = rest;
                    true
                }
                None => false,
            })
            .collect()
    };
    let text = |kept: &HashSet<usize>| -> String {
        all.iter()
            .filter(|(i, _)| kept.contains(i))
            .map(|(i, _)| shown(*i))
            .collect()
    };
    let mut order = all.clone();
    order.sort_by_key(|(i, turn)| (*turn, *i));
    let whole: usize = all.iter().map(|(i, _)| shown(*i).chars().count()).sum();
    if whole > KNOWN_MAX {
        order.retain(|(_, turn)| *turn < 3);
    }
    let standing = take(order.into_iter().map(|x| x.0).collect(), KNOWN_MAX);
    let near = if whole > KNOWN_MAX {
        let rest = kb
            .rank(std::slice::from_ref(ask), scope)
            .into_iter()
            .filter(|i| !standing.contains(i) && all.iter().any(|x| x.0 == *i))
            .collect();
        take(rest, NEAR_MAX)
    } else {
        HashSet::new()
    };
    Known {
        standing: text(&standing),
        near: text(&near),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dendra_core::lang::Lang;

    fn kb(facts: &[String]) -> Index {
        let text = format!(
            "# 수첩\n\n{}",
            facts.iter().map(|f| format!("- {f}\n")).collect::<String>()
        );
        index::build(Lang::Ko, &[("company/facts.md".into(), text)], &[])
    }

    #[test]
    fn 짧으면_다_싣고_길면_누가_하는지_말하는_줄을_남긴다() {
        let names = vec!["dev".to_string(), "개발".to_string()];
        let who = "가게 표지판: 손님을 맞는 사람이 만든다".to_string();
        let few = kb(&["문 여는 때: 10시".into(), who.clone()]);
        let q = |s: &str| {
            let mut q = Query::default();
            q.add(s, 1.0);
            q
        };
        let scope = index::Scope::default();
        let out = lines(Lang::Ko, &few, &scope, &q("표지판"), &names);
        assert_eq!(out.standing.lines().count(), 2, "{out:?}");
        assert!(out.near.is_empty(), "{out:?}");
        let mut many: Vec<String> = (0..400)
            .map(|i| format!("품목{i} 값: {i}천 원, 상자 단위로 판다"))
            .collect();
        many.insert(200, who.clone());
        many.insert(300, "예약 문자 문구: 개발만 고친다".into());
        let kb = kb(&many);
        let out = lines(Lang::Ko, &kb, &scope, &q("품목250 값을 고쳐줘"), &names);
        assert!(
            out.standing.contains(&who) && out.standing.contains("개발만 고친다"),
            "{out:?}"
        );
        assert!(!out.standing.contains("품목"), "{out:?}");
        assert!(out.near.contains("품목250"), "{out:?}");
        assert!(out.near.chars().count() <= NEAR_MAX);
        let other = lines(Lang::Ko, &kb, &scope, &q("입구에 세울 것 하나"), &names);
        assert_eq!(out.standing, other.standing);
    }

    #[test]
    fn 담당_줄이_넘쳐도_역할을_부르는_줄이_남는다() {
        let mut many: Vec<String> = (0..300)
            .map(|i| format!("구역{i} 담당: 이름{i} 씨가 맡아서 확인한다"))
            .collect();
        many.push("견적: 부품 관리가 낸다".into());
        let out = lines(
            Lang::Ko,
            &kb(&many),
            &index::Scope::default(),
            &Query::default(),
            &["부품 관리".to_string()],
        );
        assert!(out.standing.contains("부품 관리가 낸다"), "{out:?}");
        assert!(out.standing.chars().count() <= KNOWN_MAX);
    }

    #[test]
    fn 뼈대_줄은_싣지_않고_회사가_더한_줄은_싣는다() {
        let flow = include_str!("../../../../template/ko/board/flow.md");
        let rule = |path: &str, body: String| company::Rule {
            path: path.into(),
            title: path.into(),
            required: false,
            body,
            when: None,
        };
        let rules = [
            rule(
                "board/flow.md",
                format!("{flow}\n- 배너 카드는 개발이 받는다"),
            ),
            rule(
                "company/rules/budget.md",
                "- 월 비용은 넉넉히 둔다\n- 돈 계산은 개발이 한다".into(),
            ),
        ];
        let kb = index::build(Lang::Ko, &[], &rules);
        let out = lines(
            Lang::Ko,
            &kb,
            &index::Scope::default(),
            &Query::default(),
            &["개발".to_string()],
        );
        assert_eq!(
            out.standing,
            "- [규칙] 배너 카드는 개발이 받는다\n- [규칙] 돈 계산은 개발이 한다\n"
        );
    }

    #[test]
    fn 영어_역할_이름은_낱말로만_본다() {
        let n = vec!["dev".to_string()];
        assert!(names_role("ask dev first", &n));
        assert!(!names_role("devices are kept here", &n));
    }
}

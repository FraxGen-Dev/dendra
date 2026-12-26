use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use super::company::Rule;
use super::pick::{runs, terms_of};
use crate::lang::Lang;
use crate::law;
use crate::t_in;

pub const BUILDS_ON: (&str, &str) = ("물려받는 곳", "Builds on");
pub const GOALS: &str = "company/goals.md";
pub const DEPTH: usize = 3;
pub const GOAL_LINES: usize = 3;
pub const GOAL_CHARS: usize = 200;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Problem {
    Missing,
    Loop,
    Deep,
}

impl Problem {
    pub fn name_in(self, l: Lang) -> &'static str {
        match self {
            Problem::Missing => t_in!(l, "적은 위 역할이 없어 회사 바로 아래로 봅니다"),
            Problem::Loop => t_in!(l, "위 역할이 서로를 가리켜 회사 바로 아래로 봅니다"),
            Problem::Deep => t_in!(l, "세 층보다 깊어 위의 것은 물려받지 않습니다"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    pub dir: String,
    pub title: String,
    pub duty: String,
    pub chain: Vec<String>,
    pub problem: Option<Problem>,
    pub base: bool,
}

impl Member {
    pub fn parent(&self) -> Option<&str> {
        self.chain
            .len()
            .checked_sub(2)
            .map(|k| self.chain[k].as_str())
    }
}

pub fn role_of(path: &str) -> Option<&str> {
    let mut p = path.split('/');
    match (p.next(), p.next(), p.next(), p.next()) {
        (Some(top), Some(r), Some(file), None)
            if top.eq_ignore_ascii_case(law::ROLES_DIR)
                && file.eq_ignore_ascii_case("rules.md")
                && !r.starts_with(['_', '.']) =>
        {
            Some(r)
        }
        _ => None,
    }
}

pub fn rules_path(dir: &str) -> String {
    format!("{}/{dir}/rules.md", law::ROLES_DIR)
}

pub fn rules_head(l: Lang, title: &str) -> String {
    format!(
        "---\nkind: rule\nrequired: false\n---\n# {}\n\n{}\n\n",
        t_in!(l, "{name}의 규칙", name = title),
        t_in!(
            l,
            "이 역할과 아래 역할의 일에 모두 따른다. 회사 규칙과 다르면 여기를 따른다. 승인, 권한, 돈, 보내기는 아니다."
        )
    )
}

pub fn members(repo: &Path) -> Vec<Member> {
    let l = crate::lang::repo(repo);
    let dirs = law::role_dirs(repo);
    let mut roles = BTreeMap::new();
    for d in &dirs {
        let r = law::role_in_dir(repo, d);
        if r.file.is_none() {
            continue;
        }
        let up = law::builds_on(repo, d, l);
        roles.insert(d.clone(), (r, up));
    }
    let squash = |s: &str| s.split_whitespace().collect::<String>().to_lowercase();
    let find = |name: &str| -> Option<&String> {
        let key = squash(name);
        roles.keys().find(|d| squash(d) == key).or_else(|| {
            let mut hit = roles
                .iter()
                .filter(|(_, (r, _))| r.title.as_deref().is_some_and(|t| squash(t) == key));
            let first = hit.next()?.0;
            hit.next().is_none().then_some(first)
        })
    };
    roles
        .iter()
        .map(|(dir, (r, _))| {
            let mut chain = vec![dir.clone()];
            let mut problem = None;
            let mut at = dir;
            while let Some(up) = roles[at].1.as_deref() {
                let Some(next) = find(up) else {
                    problem = Some(Problem::Missing);
                    break;
                };
                if chain.contains(next) {
                    problem = Some(Problem::Loop);
                    break;
                }
                chain.push(next.clone());
                at = next;
            }
            match problem {
                Some(Problem::Missing | Problem::Loop) => chain.truncate(1),
                _ if chain.len() > DEPTH => {
                    problem = Some(Problem::Deep);
                    chain.truncate(DEPTH);
                }
                _ => {}
            }
            chain.reverse();
            Member {
                dir: dir.clone(),
                title: r.shown().to_string(),
                duty: r.duty.clone().unwrap_or_default(),
                chain,
                problem,
                base: r.base,
            }
        })
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MoveError {
    Unknown(String),
    Loop(String),
    Deep(String),
    HasBelow(String),
}

pub fn check_moves(
    members: &[Member],
    moves: &[(String, Option<String>)],
    removed: &[String],
) -> Result<BTreeMap<String, Option<String>>, MoveError> {
    let known = |d: &str| members.iter().any(|m| !m.base && m.dir == d);
    let mut up: BTreeMap<String, Option<String>> = members
        .iter()
        .map(|m| (m.dir.clone(), m.parent().map(str::to_string)))
        .collect();
    for d in removed {
        if !known(d) {
            return Err(MoveError::Unknown(d.clone()));
        }
    }
    for (d, to) in moves {
        if !known(d) {
            return Err(MoveError::Unknown(d.clone()));
        }
        if let Some(t) = to
            && (!known(t) || removed.contains(t))
        {
            return Err(MoveError::Unknown(t.clone()));
        }
        up.insert(d.clone(), to.clone());
    }
    for d in removed {
        up.remove(d);
    }
    if let Some((_, gone)) = up
        .iter()
        .find_map(|(d, p)| p.as_ref().filter(|p| removed.contains(p)).map(|p| (d, p)))
    {
        return Err(MoveError::HasBelow(gone.clone()));
    }
    let moved: BTreeSet<&str> = moves.iter().map(|(d, _)| d.as_str()).collect();
    for start in up.keys() {
        let mut seen = vec![start.as_str()];
        let mut at = start.as_str();
        while let Some(Some(next)) = up.get(at) {
            if seen.contains(&next.as_str()) {
                if seen.iter().any(|d| moved.contains(d)) {
                    return Err(MoveError::Loop(start.clone()));
                }
                break;
            }
            seen.push(next);
            at = next;
        }
        if seen.len() > DEPTH && seen.iter().any(|d| moved.contains(d)) {
            return Err(MoveError::Deep(start.clone()));
        }
    }
    Ok(up)
}

pub fn path_of(repo: &Path, names: &[String]) -> Option<Vec<String>> {
    if names.is_empty() {
        return None;
    }
    let all = members(repo);
    let mut out: Vec<String> = Vec::new();
    for n in names {
        let r = law::role(repo, n);
        let m = all.iter().find(|m| Some(m.dir.as_str()) == r.dir())?;
        for d in &m.chain {
            if !out.contains(d) {
                out.push(d.clone());
            }
        }
    }
    Some(out)
}

pub fn on_path(rules: Vec<Rule>, path: &[String]) -> Vec<Rule> {
    let at = |r: &Rule| role_of(&r.path).and_then(|d| path.iter().position(|p| p == d));
    let mut out: Vec<Rule> = rules
        .into_iter()
        .filter(|r| role_of(&r.path).is_none() || at(r).is_some())
        .collect();
    if let Some(first) = out.iter().position(|r| role_of(&r.path).is_some()) {
        let last = out
            .iter()
            .rposition(|r| role_of(&r.path).is_some())
            .unwrap_or(first);
        out[first..=last].sort_by_key(|r| at(r));
    }
    out
}

pub fn goal_lines(body: &str) -> Vec<(Option<String>, String)> {
    body.lines()
        .filter_map(|l| l.trim().strip_prefix("- "))
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|l| {
            let service = ["서비스 ", "Service "]
                .iter()
                .find_map(|h| l.strip_prefix(h))
                .and_then(|r| r.split_once(": "));
            match service {
                Some((s, t)) => (Some(s.trim().to_string()), t.trim().to_string()),
                None => (None, l.to_string()),
            }
        })
        .collect()
}

pub fn goals_for(mut rules: Vec<Rule>, services: Option<&[String]>) -> Vec<Rule> {
    rules.retain_mut(|r| {
        if !r.path.eq_ignore_ascii_case(GOALS) {
            return true;
        }
        let mut chars = 0;
        let mut own = 0;
        let mut seen: Vec<String> = Vec::new();
        let mut keep = Vec::new();
        for (service, text) in goal_lines(&r.body) {
            match service {
                None => {
                    chars += text.chars().count();
                    own += 1;
                    if own <= GOAL_LINES && chars <= GOAL_CHARS {
                        keep.push(format!("- {text}"));
                    }
                }
                Some(s) => {
                    if services.is_none_or(|v| v.contains(&s))
                        && !seen.contains(&s)
                        && text.chars().count() <= GOAL_CHARS
                    {
                        keep.push(format!("- {s}: {text}"));
                        seen.push(s);
                    }
                }
            }
        }
        if keep.is_empty() {
            return false;
        }
        let title = r
            .body
            .lines()
            .find(|l| l.starts_with("# "))
            .unwrap_or_default();
        r.body = format!("{title}\n\n{}", keep.join("\n")).trim().to_string();
        true
    });
    rules
}

pub fn goals_text(l: Lang, company: &[String], services: &[(String, String)]) -> String {
    let mut s = format!(
        "---\nkind: rule\nrequired: false\n---\n# {}\n\n",
        t_in!(l, "우리의 목표")
    );
    for line in company {
        s.push_str(&format!("- {line}\n"));
    }
    for (name, text) in services {
        s.push_str(&t_in!(
            l,
            "- 서비스 {name}: {text}\n",
            name = name,
            text = text
        ));
    }
    s
}

#[derive(Debug, Clone, Default)]
pub struct Work {
    pub dir: String,
    pub name: String,
    pub duty: String,
    pub done: String,
}

const FOR_ALL: [&str; 15] = [
    "모든",
    "모두가",
    "모두는",
    "회사 모두",
    "우리 회사",
    "회사 전체",
    "전부",
    "누구나",
    "어느 일이든",
    "everyone",
    "everything",
    "all of us",
    "our company",
    "company-wide",
    "every ",
];

pub fn says_for_all(text: &str) -> bool {
    let t = text.to_lowercase();
    FOR_ALL.iter().any(|w| t.contains(w))
}

const PLAIN: [&str; 22] = [
    "담당",
    "팀",
    "팀장",
    "팀원",
    "역할",
    "lead",
    "role",
    "team",
    "개발",
    "검토",
    "develop",
    "developer",
    "review",
    "reviewer",
    "고객",
    "게임",
    "제품",
    "서비스",
    "customer",
    "game",
    "product",
    "service",
];

fn terms(text: &str) -> BTreeSet<String> {
    runs(text).flat_map(|w| terms_of(&w)).collect()
}

pub fn named<'a>(text: &str, work: &'a [Work]) -> Option<&'a str> {
    let said: Vec<String> = runs(text).collect();
    let calls = |w: &Work| {
        runs(&w.name)
            .filter(|n| n.chars().count() >= 2 && !PLAIN.contains(&n.as_str()))
            .any(|n| {
                said.iter()
                    .any(|s| s.starts_with(n.as_str()) && !s.starts_with("영업일"))
            })
    };
    let mut hit = work.iter().filter(|w| calls(w));
    let first = hit.next()?;
    hit.next().is_none().then_some(first.dir.as_str())
}

pub fn fits<'a>(line: &str, work: &'a [Work]) -> Option<&'a str> {
    let own: Vec<(BTreeSet<String>, BTreeSet<String>)> = work
        .iter()
        .map(|w| (terms(&format!("{} {}", w.name, w.duty)), terms(&w.done)))
        .collect();
    let said: BTreeSet<String> = runs(line).collect();
    let mut scores: Vec<(u32, usize)> = (0..work.len())
        .map(|k| {
            let theirs = |t: &String| {
                own.iter()
                    .enumerate()
                    .any(|(j, (a, b))| j != k && (a.contains(t) || b.contains(t)))
            };
            let score = said
                .iter()
                .map(|w| {
                    let t: Vec<String> = terms_of(w).into_iter().filter(|t| !theirs(t)).collect();
                    if t.iter().any(|t| own[k].0.contains(t)) {
                        2
                    } else {
                        u32::from(t.iter().any(|t| own[k].1.contains(t)))
                    }
                })
                .sum();
            (score, k)
        })
        .collect();
    scores.sort_by_key(|s| std::cmp::Reverse(s.0));
    let (top, k) = *scores.first()?;
    let second = scores.get(1).map_or(0, |s| s.0);
    (top >= 3 && top > second * 2).then(|| work[k].dir.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(repo: &Path, dir: &str, text: &str) {
        std::fs::create_dir_all(repo.join("roles").join(dir)).unwrap();
        std::fs::write(repo.join("roles").join(dir).join("role.md"), text).unwrap();
    }

    fn role(title: &str, up: Option<&str>) -> String {
        let up = up.map_or(String::new(), |u| format!("- 물려받는 곳: {u}\n"));
        format!("# {title}\n\n- 담당: 일\n{up}- 권한: 파일 읽기\n\n## 기억\n")
    }

    fn rule(path: &str, body: &str) -> Rule {
        Rule {
            path: path.into(),
            title: path.into(),
            required: false,
            body: body.into(),
            when: None,
        }
    }

    fn tmp(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("dendra-team-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn 위_역할을_따라가고_돌거나_없으면_회사_바로_아래다() {
        let d = tmp("chain");
        put(&d, "개발 팀", &role("개발 팀", None));
        put(&d, "backend dev", &role("백엔드 담당", Some("개발 팀")));
        put(&d, "junior", &role("신입", Some("백엔드 담당")));
        put(&d, "deeper", &role("더 아래", Some("junior")));
        put(&d, "a", &role("가", Some("b")));
        put(&d, "b", &role("나", Some("a")));
        put(&d, "lost", &role("길 잃은", Some("없는 팀")));
        put(&d, "me", &role("혼자", Some("me")));
        put(
            &d,
            "late",
            "# 뒤\n\n- 권한: 파일 읽기\n\n## 기억\n- 물려받는 곳: 개발 팀\n",
        );
        let all = members(&d);
        let of = |n: &str| all.iter().find(|m| m.dir == n).unwrap();
        assert_eq!(of("junior").chain, ["개발 팀", "backend dev", "junior"]);
        assert_eq!(of("junior").parent(), Some("backend dev"));
        assert_eq!(of("deeper").problem, Some(Problem::Deep));
        assert_eq!(of("deeper").chain.len(), DEPTH);
        for n in ["a", "b", "me"] {
            assert_eq!(of(n).problem, Some(Problem::Loop), "{n}");
            assert_eq!(of(n).chain, [n]);
        }
        assert_eq!(of("lost").problem, Some(Problem::Missing));
        assert_eq!(of("late").chain, ["late"]);
        assert_eq!(
            path_of(&d, &["신입".into()]).unwrap(),
            ["개발 팀", "backend dev", "junior"]
        );
        assert_eq!(path_of(&d, &["모르는 역할".into()]), None);
        assert_eq!(path_of(&d, &[]), None);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn 팀_고치기는_돌거나_깊거나_없는_팀원을_막는다() {
        let m = |d: &str, chain: &[&str]| Member {
            dir: d.into(),
            title: d.into(),
            duty: String::new(),
            chain: chain.iter().map(|s| s.to_string()).collect(),
            problem: None,
            base: d == "hr",
        };
        let all = [
            m("a", &["a"]),
            m("b", &["a", "b"]),
            m("c", &["a", "b", "c"]),
            m("d", &["d"]),
            m("hr", &["hr"]),
        ];
        let to = |d: &str, p: Option<&str>| (d.to_string(), p.map(str::to_string));
        assert!(check_moves(&all, &[to("d", Some("b"))], &[]).is_ok());
        assert_eq!(
            check_moves(&all, &[to("a", Some("c"))], &[]),
            Err(MoveError::Loop("a".into()))
        );
        assert!(matches!(
            check_moves(&all, &[to("d", Some("c"))], &[]),
            Err(MoveError::Deep(_))
        ));
        assert!(matches!(
            check_moves(&all, &[to("a", Some("d"))], &[]),
            Err(MoveError::Deep(_))
        ));
        for bad in ["z", "hr"] {
            assert_eq!(
                check_moves(&all, &[to("d", Some(bad))], &[]),
                Err(MoveError::Unknown(bad.into()))
            );
        }
        assert_eq!(
            check_moves(&all, &[], &["b".into()]),
            Err(MoveError::HasBelow("b".into()))
        );
        assert!(check_moves(&all, &[to("c", None)], &["b".into()]).is_ok());
    }

    #[test]
    fn 길에_있는_역할_규칙만_위부터_싣는다() {
        let rules = vec![
            rule("company/rules/work.md", "회사"),
            rule("roles/a/rules.md", "아래"),
            rule("roles/b/rules.md", "남"),
            rule("roles/z/rules.md", "위"),
            rule("services/s/done.md", "서비스"),
        ];
        let out = on_path(rules, &["z".into(), "a".into()]);
        let body: Vec<&str> = out.iter().map(|r| r.body.as_str()).collect();
        assert_eq!(body, ["회사", "위", "아래", "서비스"]);
        assert_eq!(role_of("roles/_template/rules.md"), None);
        assert_eq!(role_of("roles/a/role.md"), None);
    }

    #[test]
    fn 목표는_회사_셋과_그_서비스_하나만_실린다() {
        let text = goals_text(
            Lang::Ko,
            &["하나".into(), "둘".into(), "셋".into(), "넷".into()],
            &[
                ("블록 밀기".into(), "D7 14%".into()),
                ("다라".into(), "비밀".into()),
            ],
        );
        let body = text.split("---\n").nth(2).unwrap().to_string();
        let got = goals_for(vec![rule(GOALS, &body)], Some(&["블록 밀기".into()]));
        assert!(got[0].body.contains("- 셋") && !got[0].body.contains("넷"));
        assert!(got[0].body.contains("블록 밀기: D7 14%") && !got[0].body.contains("비밀"));
        assert!(goals_for(vec![rule(GOALS, "# 우리의 목표")], None).is_empty());
    }

    #[test]
    fn 대상이_전부라는_모두와_남의_회사는_회사_모두에게라는_말이_아니다() {
        for line in [
            "지분은 항상 옵션풀까지 모두 넣은 기준으로 계산한다",
            "투자하는 회사는 고정비 24개월치를 버틸 수 있어야 한다",
        ] {
            assert!(!says_for_all(line), "{line}");
        }
        for line in [
            "모든 결과는 짧게 적는다",
            "모두가 존댓말을 쓴다",
            "우리 회사는 존댓말을 쓴다",
        ] {
            assert!(says_for_all(line), "{line}");
        }
    }

    #[test]
    fn 뚜렷할_때만_역할을_고른다() {
        let w = |d: &str, name: &str, duty: &str| Work {
            dir: d.into(),
            name: name.into(),
            duty: duty.into(),
            done: String::new(),
        };
        let work = [
            w("dev", "개발 담당", "앱 개발, 코드 작성"),
            w("plan", "기획 담당", "게임 기획, 기획 문서 작성"),
            w("mkt", "마케팅 담당", "마케팅 콘텐츠 초안 작성"),
        ];
        assert_eq!(named("게임 기획서 다시 써줘", &work), Some("plan"));
        assert_eq!(named("마케팅이랑 기획 같이 봐줘", &work), None);
        assert_eq!(named("업데이트 노트 써줘", &work), None);
        let shop = [
            w("sales", "영업 담당", "견적"),
            w("care", "고객 응대", "문의 답"),
        ];
        assert_eq!(named("영업일 기준 3일 안에 답해 줘", &shop), None);
        assert_eq!(named("고객에게 보낼 글 써 줘", &shop), None);
        assert_eq!(named("영업에서 쓸 견적서 만들어 줘", &shop), Some("sales"));
        assert_eq!(fits("문서 작성은 짧게", &work), None);
    }
}

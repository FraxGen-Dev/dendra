use super::{facts, shipped, weight};
use crate::lang::Lang;
use crate::law::NodeLaw;
use crate::t_in;

pub(super) const FILES: [&str; 5] = [
    "board/handoff.md",
    "company/rules/unattended.md",
    "company/session/README.md",
    "company/rules/budget.md",
    crate::agent::COMPANY_FILE,
];
pub(super) const APPROVALS: &str = "company/rules/approvals.md";
const NO_ASK: &str = "company/rules/no-ask.md";
const UNTOUCHED: [&str; 2] = ["company/rules/security.md", "company/rules/external.md"];

const DELEGATION: [&str; 4] = [
    "## 역할 구성의 위임 수준 (두리)",
    "## 역할 구성의 위임 수준 (HR팀장)",
    "## Delegation level for roles (Tuft)",
    "## Delegation level for roles (HR Lead)",
];
const HOW_TO_ADD: [&str; 2] = ["## 더하는 법", "## How to add"];

pub(super) fn whole(law: Option<&NodeLaw>) -> Vec<&'static str> {
    law.into_iter()
        .flat_map(|l| &l.roles)
        .filter(|r| r.base)
        .flat_map(|r| match r.dir() {
            Some("hr") => &[APPROVALS][..],
            Some("curator") => &[NO_ASK][..],
            Some("secretary") => &[
                "board/handoff.md",
                "company/rules/unattended.md",
                "company/rules/budget.md",
            ][..],
            _ => &[][..],
        })
        .copied()
        .collect()
}

pub(super) fn about(l: Lang, path: &str) -> &'static str {
    match path {
        "board/handoff.md" => t_in!(
            l,
            "카드가 끝난 뒤 다음 역할에 넘기기, 맡기는 횟수와 비용의 상한"
        ),
        "company/rules/unattended.md" => {
            t_in!(l, "사람 없이 도는 예약과 트리거의 상한, 구독 로그인일 때")
        }
        "company/session/README.md" => t_in!(l, "세션 설정(훅, 권한, MCP)과 규칙 파일을 두는 자리"),
        "company/rules/budget.md" => t_in!(l, "토큰과 비용의 한도, 함께 도는 세션 수"),
        APPROVALS => t_in!(l, "역할을 만들고 바꾸는 일을 두리에게 맡긴 정도"),
        _ => t_in!(l, "Claude와 Codex 가운데 누가 일하고 검토하는지"),
    }
}

pub(super) fn body(l: Lang, path: &str, text: &str, read: bool, whole: &[&str]) -> (String, bool) {
    if UNTOUCHED.iter().any(|p| path.eq_ignore_ascii_case(p)) {
        return (text.to_string(), false);
    }
    let text = if path == APPROVALS {
        no_blanks(&whose_money(l, &no_approver(l, text)))
    } else {
        no_blanks(text)
    };
    if whole.contains(&path) {
        return (text, false);
    }
    if path == APPROVALS {
        let (kept, cut) = section(&text, &DELEGATION, &own);
        return (kept, cut && read);
    }
    if path == NO_ASK {
        let how = |part: &str| {
            let line = t_in!(
                l,
                "사람이 \"앞으로 X는 묻지 말고 해\"라고 하면 이 파일을 고치지 않고 `dndr curator allow \"<X>\"`를 부른다. \
                 사람이 화면에서 한 번 눌러야 목록에 적힌다."
            );
            format!("{line}\n\n{}", own(part)).trim_end().to_string()
        };
        return (section(&text, &HOW_TO_ADD, &how).0, false);
    }
    if read && FILES.contains(&path) && !removed(path, &text) {
        return (own(&text), true);
    }
    (text, false)
}

fn removed(path: &str, text: &str) -> bool {
    let mut code = false;
    let mut have = std::collections::HashSet::new();
    for line in text.lines() {
        if fence(line) {
            code = !code;
        } else if let Some(item) = line.trim().strip_prefix("- ").filter(|_| !code) {
            let name = item.split_once(": ").map_or(item, |(n, _)| n);
            let name = name.strip_suffix(':').unwrap_or(name);
            have.extend(u64::from_str_radix(
                &facts::version(&format!("- {name}")),
                16,
            ));
        }
    }
    let all = || {
        shipped::ITEMS
            .iter()
            .filter(|(p, _)| *p == path)
            .flat_map(|(_, all)| *all)
    };
    have.retain(|h| all().any(|items| items.contains(h)));
    !all().any(|items| items.len() == have.len() && items.iter().all(|h| have.contains(h)))
}

fn known(line: &str) -> bool {
    let line = line.trim();
    line.is_empty()
        || u64::from_str_radix(&facts::version(line), 16)
            .is_ok_and(|h| shipped::TEXTS.binary_search(&h).is_ok())
}

pub fn shipped_text(text: &str) -> bool {
    known(text) || known(&format!("- {text}")) || super::shorter::shipped_line(&format!("- {text}"))
}

fn blank(line: &str) -> bool {
    let t = line.trim();
    let hole = |s: &str| s.starts_with('<') && s.ends_with('>');
    let empty = if let Some(row) = t.strip_prefix('|').and_then(|r| r.strip_suffix('|')) {
        row.contains('<')
            && row
                .split('|')
                .map(str::trim)
                .all(|c| c.is_empty() || hole(c))
    } else {
        t.strip_prefix("- ")
            .is_some_and(|r| hole(r) || r.split_once(": ").is_some_and(|(_, v)| hole(v.trim())))
    };
    empty && (known(t) || weight::from_template(t))
}

fn no_approver(l: Lang, text: &str) -> String {
    let empty = |line: &&str| {
        blank(line)
            && ["- 기본 승인자:", "- Default approver:"]
                .iter()
                .any(|n| line.trim_start().starts_with(n))
    };
    match text.lines().find(empty) {
        Some(line) => text.replacen(line, t_in!(l, "- 기본 승인자: 아직 정하지 않았다"), 1),
        None => text.to_string(),
    }
}

fn whose_money(l: Lang, text: &str) -> String {
    let line = ["- 비용이 발생하는 일", "- Anything that costs money"]
        .into_iter()
        .find(|n| text.lines().any(|x| x.trim_end() == *n));
    match line {
        Some(line) => text.replacen(
            line,
            t_in!(
                l,
                "- 비용이 발생하는 일(에이전트가 스스로 쓰는 돈이다. 직원의 결재는 회사가 적은 금액 기준을 따르고, 적힌 것이 \
                 없으면 없다고 한다)"
            ),
            1,
        ),
        None => text.to_string(),
    }
}

fn no_blanks(text: &str) -> String {
    if !text.lines().any(blank) {
        return text.to_string();
    }
    let kept: Vec<&str> = text.lines().filter(|l| !blank(l)).collect();
    kept.join("\n").trim_matches('\n').trim_end().to_string()
}

fn fence(line: &str) -> bool {
    let t = line.trim_start();
    t.starts_with("```") || t.starts_with("~~~")
}

fn levels(lines: &[&str]) -> Vec<Option<usize>> {
    let mut code = false;
    lines
        .iter()
        .map(|l| {
            if fence(l) {
                code = !code;
                return None;
            }
            let n = l.bytes().take_while(|b| *b == b'#').count();
            (!code && (1..=6).contains(&n) && l[n..].starts_with(' ')).then_some(n)
        })
        .collect()
}

fn section(text: &str, heads: &[&str], f: &dyn Fn(&str) -> String) -> (String, bool) {
    let lines: Vec<&str> = text.lines().collect();
    let levels = levels(&lines);
    let mut out = String::new();
    let (mut i, mut cut) = (0, false);
    while i < lines.len() {
        if levels[i].is_none() || !heads.contains(&lines[i].trim_end()) {
            out.push_str(lines[i]);
            out.push('\n');
            i += 1;
            continue;
        }
        let end = (i + 1..lines.len())
            .find(|k| levels[*k].is_some_and(|n| Some(n) <= levels[i]))
            .unwrap_or(lines.len());
        let part = lines[i..end].join("\n");
        let new = f(&part);
        cut |= new.trim() != part.trim();
        if !new.is_empty() {
            out.push_str(&new);
            out.push_str("\n\n");
        }
        i = end;
    }
    (out.trim_matches('\n').trim_end().to_string(), cut)
}

fn own(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let levels = levels(&lines);
    let mut out: Vec<String> = Vec::new();
    let mut path: Vec<(usize, usize, bool, bool)> = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        if let Some(n) = levels[i] {
            path.retain(|p| p.0 < n);
            path.push((n, i, !known(lines[i]), false));
            i += 1;
        }
        let end = (i..lines.len())
            .find(|k| levels[*k].is_some())
            .unwrap_or(lines.len());
        let kept = part(&lines[i..end], path.iter().any(|p| p.2));
        i = end;
        let named = path.last().is_some_and(|p| p.2);
        if kept.is_empty() && !named {
            continue;
        }
        let mut block: Vec<&str> = Vec::new();
        for p in path.iter_mut().filter(|p| !p.3 && (p.0 > 1 || p.2)) {
            p.3 = true;
            block.push(lines[p.1]);
        }
        block.extend(kept);
        out.push(block.join("\n").trim_end().to_string());
    }
    out.join("\n\n")
}

fn part<'a>(lines: &[&'a str], all: bool) -> Vec<&'a str> {
    let trim = |lines: &[&'a str]| -> Vec<&'a str> {
        let from = lines.iter().position(|l| !l.trim().is_empty());
        let to = lines.iter().rposition(|l| !l.trim().is_empty());
        from.zip(to)
            .map_or_else(Vec::new, |(a, b)| lines[a..=b].to_vec())
    };
    if all {
        return trim(lines);
    }
    let marker = |l: &str| {
        let digits = l.bytes().take_while(u8::is_ascii_digit).count();
        ["- ", "* ", "+ "].iter().any(|m| l.starts_with(m))
            || digits > 0 && (l[digits..].starts_with(". ") || l[digits..].starts_with(") "))
    };
    let mut kept = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let end = if marker(lines[i]) {
            (i + 1..lines.len())
                .find(|k| !lines[*k].trim().is_empty() && !lines[*k].starts_with([' ', '\t']))
                .unwrap_or(lines.len())
        } else {
            i + 1
        };
        let item = &lines[i..end];
        if item.iter().any(|l| !known(l)) {
            if !marker(lines[i]) || item.iter().any(|l| fence(l)) {
                return trim(lines);
            }
            kept.extend(trim(item));
        }
        i = end;
    }
    kept
}

#[cfg(test)]
mod tests {
    use super::*;

    const KO: Lang = Lang::Ko;

    fn templates() -> Vec<(&'static str, &'static str)> {
        macro_rules! both {
            ($($f:literal),*) => {
                vec![$(
                    ($f, include_str!(concat!("../../../../template/ko/", $f))),
                    ($f, include_str!(concat!("../../../../template/en/", $f))),
                )*]
            };
        }
        both!(
            "board/handoff.md",
            "company/rules/unattended.md",
            "company/session/README.md",
            "company/rules/budget.md",
            "company/rules/approvals.md",
            "company/rules/no-ask.md"
        )
    }

    fn inner(t: &str) -> String {
        let t = t.replace("\r\n", "\n");
        super::super::company::front(&t)
            .unwrap()
            .1
            .trim()
            .to_string()
    }

    #[test]
    fn 뼈대의_모든_줄을_안다() {
        for (path, t) in templates() {
            for line in inner(t).lines() {
                assert!(known(line), "{path}: {line}");
            }
        }
        for l in [Lang::Ko, Lang::En] {
            let t = crate::agent::company_text(l, None, &crate::agent::Company::default());
            assert_eq!(own(&inner(&t)), "", "{t}");
        }
        assert!(shipped::TEXTS.is_sorted());
    }

    #[test]
    fn 고치지_않은_설정_파일은_읽을_자리만_남는다() {
        for (path, t) in templates() {
            let t = inner(t);
            let (got, more) = body(KO, path, &t, true, &[]);
            if FILES.contains(&path) {
                assert_eq!((got.as_str(), more), ("", true), "{path}");
                let (got, more) = body(KO, path, &t, false, &[]);
                assert_eq!((got, more), (no_blanks(&t), false), "{path}");
            }
            if path != APPROVALS {
                assert_eq!(body(KO, path, &t, true, &[path]).0, no_blanks(&t));
            }
        }
    }

    #[test]
    fn 회사가_적은_줄은_어디에_있어도_빠지지_않는다() {
        let added = [
            "- 견적 할인은 홍길동만 정한다",
            "  - 딸린 줄도 회사 것이다",
            "\t이어 쓴 줄이다",
            "목록이 아닌 줄이다.",
            "1. 차례가 있는 줄이다",
            "| 개발 | 홍길동 | 없음 |",
            "## 우리 절",
            "# 우리 제목",
            "> 옮겨 적은 말",
            "<!-- 적어 둔 말 -->",
            "- 주소: <https://example.com>",
            "- <홍길동>",
        ];
        for (path, t) in templates() {
            let t = inner(t);
            let lines: Vec<&str> = t.lines().collect();
            for at in 0..=lines.len() {
                for new in added {
                    let mut v = lines.clone();
                    v.insert(at, new);
                    let (got, _) = body(KO, path, &v.join("\n"), true, &[]);
                    assert!(got.lines().any(|l| l == new), "{path} {at} {new}: {got}");
                }
                if let Some(old) = lines.get(at).filter(|l| !l.trim().is_empty() && !fence(l)) {
                    let new = format!("{old} 그리고 회사가 더한 말");
                    let mut v = lines.clone();
                    v[at] = &new;
                    let (got, _) = body(KO, path, &v.join("\n"), true, &[]);
                    assert!(got.lines().any(|l| l == new), "{path} {at} {new}: {got}");
                }
            }
        }
    }

    #[test]
    fn 기본_줄을_지운_파일은_본문을_싣는다() {
        let mut agents = vec![];
        for l in [Lang::Ko, Lang::En] {
            let t = crate::agent::company_text(l, None, &crate::agent::Company::default());
            agents.push((crate::agent::COMPANY_FILE, inner(&t)));
        }
        let all = templates().into_iter().map(|(p, t)| (p, inner(t)));
        for (path, t) in all.chain(agents).filter(|t| FILES.contains(&t.0)) {
            assert!(!removed(path, &no_blanks(&t)), "{path}: 고치지 않았다");
            let lines: Vec<&str> = t.lines().collect();
            let mut code = false;
            let mut tried = 0;
            for (k, line) in lines.iter().enumerate() {
                code ^= fence(line);
                if code || !line.trim_start().starts_with("- ") || blank(line) {
                    continue;
                }
                let mut v = lines.clone();
                v.remove(k);
                let cut = v.join("\n");
                let (got, more) = body(KO, path, &cut, true, &[]);
                assert_eq!((got, more), (no_blanks(&cut), false), "{path}: {line}");
                tried += 1;
            }
            assert!(tried > 0, "{path}");
        }
    }

    #[test]
    fn 값을_채운_줄은_제목과_함께_실린다() {
        let get = |path: &str, from: &str, to: &str| {
            let t = templates().iter().find(|t| t.0 == path).unwrap().1;
            let t = inner(t);
            assert!(t.contains(from), "{from}");
            body(KO, path, &t.replacen(from, to, 1), true, &[]).0
        };
        assert_eq!(
            get("company/rules/budget.md", "세션 수: 3", "세션 수: 5"),
            "- 동시에 실행하는 세션 수: 5"
        );
        assert_eq!(
            get("board/handoff.md", "- 비용(USD): 1", "- 비용(USD): 4"),
            "## 상한\n- 비용(USD): 4"
        );
        let t = get(
            "company/rules/approvals.md",
            "수준: 일부 위임",
            "수준: 제안만",
        );
        assert!(t.contains("- 위임 수준: 제안만\n"), "{t}");
        assert!(t.contains("## 하지 않는 일"), "{t}");
    }

    #[test]
    fn 승인과_묻지_않기는_두리와_더하는_법만_줄인다() {
        let find = |path: &str, k: usize| {
            inner(templates().iter().filter(|t| t.0 == path).nth(k).unwrap().1)
        };
        for (k, l) in [(0, Lang::Ko), (1, Lang::En)] {
            let t = find(APPROVALS, k);
            let (got, more) = body(l, APPROVALS, &t, true, &[]);
            assert!(more);
            let at = DELEGATION.iter().find_map(|h| t.find(h)).unwrap();
            let none = [
                "- 기본 승인자: 아직 정하지 않았다",
                "- Default approver: not decided yet",
            ][k];
            assert!(got.lines().any(|l| l == none), "{got}");
            let filled = no_blanks(&whose_money(l, &no_approver(l, &t)));
            let own_cost = [
                "(에이전트가 스스로 쓰는 돈이다.",
                "(money the agent itself would spend;",
            ][k];
            assert_eq!(filled.matches(own_cost).count(), 1, "{filled}");
            let mine = t
                .replace("- 비용이 발생하는 일\n", "- 비용이 10만 원을 넘는 일\n")
                .replace("- Anything that costs money\n", "- Anything over $100\n");
            assert!(!body(l, APPROVALS, &mine, true, &[]).0.contains(own_cost));
            let end = DELEGATION.iter().find_map(|h| filled.find(h)).unwrap();
            assert_eq!(got, filled[..end].trim(), "나머지는 그대로다");
            assert!(at > 0 && !filled.contains("<people.md"));
            assert_eq!(body(l, APPROVALS, &t, true, &[APPROVALS]).0, filled);
            let line = t
                .lines()
                .find(|l| l.contains("people.md의") || l.contains("from people.md"))
                .unwrap();
            let named = t.replace(line, "- 기본 승인자: 홍길동");
            let (got, _) = body(l, APPROVALS, &named, true, &[]);
            assert!(got.contains("홍길동") && !got.contains(none), "{got}");

            let t = find(NO_ASK, k);
            let list = format!("{t}\n- 세션 교체 (홍길동, 2026-12-01)");
            let (got, _) = body(l, NO_ASK, &list, true, &[]);
            let how = HOW_TO_ADD.iter().find_map(|h| t.find(h)).unwrap();
            assert!(got.starts_with(t[..how].trim()), "{got}");
            assert!(got.contains("dndr curator allow"), "{got}");
            assert!(got.ends_with("- 세션 교체 (홍길동, 2026-12-01)"), "{got}");
            assert!(got.len() + 200 < list.len(), "{got}");
        }
        let safe = inner(include_str!(
            "../../../../template/ko/company/rules/security.md"
        ));
        assert_eq!(
            body(KO, UNTOUCHED[0], &safe, true, &[]),
            (safe.clone(), false)
        );
    }
}

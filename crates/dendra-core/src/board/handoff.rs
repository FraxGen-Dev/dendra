use std::path::Path;

use super::doc::{heading, squash};
use crate::adapter::HANDOFF_MODES;
use crate::t;

pub const HANDOFF_PATH: &str = "board/handoff.md";

pub const DEFAULT_MAX_HANDOFFS: u32 = 3;
pub const DEFAULT_MAX_COST_CENTS: u64 = 100;
pub const DEFAULT_MODE: &str = "dontAsk";

pub const OUTWARD_WORDS: &[&str] = &[
    "배포",
    "출시",
    "릴리스",
    "메일",
    "발송",
    "전송",
    "게시",
    "공개",
    "외부",
    "결제",
    "구매",
    "푸시",
    "deploy",
    "deploys",
    "deployed",
    "deploying",
    "deployment",
    "release",
    "releases",
    "released",
    "publish",
    "publishes",
    "published",
    "mail",
    "mails",
    "mailed",
    "email",
    "emails",
    "emailed",
    "send",
    "sends",
    "sent",
    "sending",
    "push",
    "pushes",
    "pushed",
    "payment",
    "payments",
    "pay",
    "pays",
    "paid",
    "purchase",
    "purchases",
    "purchased",
    "buy",
    "external",
    "upload",
    "uploads",
    "uploaded",
];

pub const APPROVAL_MARKS: [&str; 2] = ["(승인)", "(approval)"];

const S_RULES: [&str; 2] = ["규칙", "rules"];
const S_LIMITS: [&str; 2] = ["상한", "limits"];

const L_HANDOFFS: &[&str] = &["넘기는횟수", "handoffs"];
const L_COST: &[&str] = &["비용(usd)", "비용", "cost(usd)", "cost"];
const L_DELEGATIONS: &[&str] = &["맡기기횟수", "delegations"];
const L_DELEGATION_COST: &[&str] = &[
    "맡기기비용(usd)",
    "맡기기비용",
    "delegationcost(usd)",
    "delegationcost",
];
const L_MODE: &[&str] = &["권한방식", "permissionmode"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    pub from: String,
    pub to: String,
    pub condition: Option<String>,
    pub approval: bool,
    pub auto: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rules {
    pub rules: Vec<Rule>,
    pub max_handoffs: u32,
    pub max_cost_cents: u64,
    pub permission: String,
    pub max_delegations: Option<u32>,
    pub max_delegation_cost_cents: Option<u64>,
    pub problems: Vec<String>,
    pub unread: Option<String>,
}

impl Rules {
    pub fn next_for(&self, role: &str) -> Option<&Rule> {
        let key = squash(role).to_lowercase();
        self.rules
            .iter()
            .find(|r| squash(&r.from).to_lowercase() == key)
    }
}

pub fn read(repo: &Path) -> Result<Option<Rules>, String> {
    let path = repo.join(HANDOFF_PATH);
    match std::fs::read(&path) {
        Ok(b) => String::from_utf8(b).map(|t| Some(parse(&t))).map_err(|_| {
            t!(
                "넘기기 규칙 파일이 UTF-8이 아닙니다: {path}",
                path = path.display()
            )
        }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(t!(
            "넘기기 규칙 파일을 읽을 수 없습니다: {path}: {e}",
            path = path.display(),
            e = e
        )),
    }
}

pub fn parse(text: &str) -> Rules {
    let mut out = Rules {
        rules: Vec::new(),
        max_handoffs: DEFAULT_MAX_HANDOFFS,
        max_cost_cents: DEFAULT_MAX_COST_CENTS,
        permission: DEFAULT_MODE.into(),
        max_delegations: None,
        max_delegation_cost_cents: None,
        problems: Vec::new(),
        unread: None,
    };
    let (mut stray, mut limits) = (None, false);
    let mut section = String::new();
    let mut fenced = false;
    let mut seen = Seen::default();
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with("```") {
            fenced = !fenced;
            continue;
        }
        if fenced {
            continue;
        }
        if let Some((level, title)) = heading(t) {
            if level == 2 {
                section = squash(&title).to_lowercase();
            }
            continue;
        }
        let Some(item) = t.strip_prefix("- ").map(str::trim) else {
            continue;
        };
        if item.is_empty() || item.starts_with('<') {
            continue;
        }
        if S_RULES.contains(&section.as_str()) {
            match rule(item) {
                Some(r) => out.rules.push(r),
                None => out.problems.push(t!(
                    "넘기기 규칙 줄을 읽지 못했습니다(`- 앞 역할 → 다음 역할: 완료 조건` 꼴): {item}",
                    item = item
                )),
            }
        } else if S_LIMITS.contains(&section.as_str()) {
            limits = true;
            let before = out.problems.len();
            limit(item, &mut out, &mut seen);
            let mode = item
                .split_once([':', '：'])
                .is_some_and(|(k, _)| L_MODE.contains(&squash(k).to_lowercase().as_str()));
            if out.problems.len() > before && !mode {
                out.unread.get_or_insert(item.to_string());
            }
        } else if !section.is_empty() && stray.is_none() && amount(item) {
            stray = Some(item.to_string());
        }
    }
    if let Some(item) = stray.filter(|_| !limits) {
        out.problems.push(t!(
            "상한으로 보이는 줄의 제목을 읽지 못했습니다(`## 상한`이나 `## Limits`): {item}",
            item = item
        ));
        out.unread = Some(item);
    }
    out
}

fn amount(item: &str) -> bool {
    item.split_once([':', '：']).is_some_and(|(_, v)| {
        v.trim()
            .trim_start_matches('$')
            .starts_with(|c: char| c.is_numeric())
    })
}

fn rule(item: &str) -> Option<Rule> {
    let (head, cond) = match item.split_once([':', '：']) {
        Some((h, c)) => (h, Some(c.trim()).filter(|c| !c.is_empty())),
        None => (item, None),
    };
    let arrow = |marks: [&str; 2]| marks.iter().find_map(|m| head.split_once(m));
    let (auto, (from, to)) = match arrow(["⇒", "=>"]) {
        Some(x) => (true, x),
        None => (false, arrow(["→", "->"])?),
    };
    let mut to = to.trim().to_string();
    let mut approval = false;
    for mark in APPROVAL_MARKS {
        while let Some(i) = to.to_ascii_lowercase().find(mark) {
            approval = true;
            to.replace_range(i..i + mark.len(), "");
        }
    }
    if approval {
        to = to.trim().to_string();
    }
    let from = from.trim().to_string();
    if from.is_empty() || to.is_empty() || to.contains(['\n', '\r']) {
        return None;
    }
    Some(Rule {
        from,
        to,
        condition: cond.map(str::to_string),
        approval,
        auto,
    })
}

#[derive(Default)]
struct Seen {
    handoffs: bool,
    cost: bool,
    mode: bool,
}

fn tighter<T: Ord + Copy>(seen: &mut bool, old: T, new: T) -> T {
    let v = if *seen { old.min(new) } else { new };
    *seen = true;
    v
}

fn limit(item: &str, out: &mut Rules, seen: &mut Seen) {
    let Some((k, v)) = item.split_once([':', '：']) else {
        out.problems.push(t!(
            "상한 줄을 읽지 못했습니다(`- 이름: 값` 꼴): {item}",
            item = item
        ));
        return;
    };
    let (k, v) = (squash(k).to_lowercase(), v.trim());
    if v.starts_with('<') {
        return;
    }
    let k = k.as_str();
    if L_HANDOFFS.contains(&k) {
        match v.parse::<u32>() {
            Ok(n) => out.max_handoffs = tighter(&mut seen.handoffs, out.max_handoffs, n),
            Err(_) => out.problems.push(t!(
                "넘기는 횟수는 0 이상의 정수입니다: {v}. 기본값을 씁니다.",
                v = v
            )),
        }
    } else if L_COST.contains(&k) {
        match usd_cents(v) {
            Some(c) => out.max_cost_cents = tighter(&mut seen.cost, out.max_cost_cents, c),
            None => out.problems.push(t!(
                "비용 상한은 `1.50`처럼 달러로 적습니다: {v}. 기본값을 씁니다.",
                v = v
            )),
        }
    } else if L_DELEGATIONS.contains(&k) {
        match v.parse::<u32>() {
            Ok(n) => out.max_delegations = Some(out.max_delegations.map_or(n, |o| o.min(n))),
            Err(_) => out.problems.push(t!(
                "맡기기 횟수는 0 이상의 정수입니다: {v}. 상한 없이 둡니다.",
                v = v
            )),
        }
    } else if L_DELEGATION_COST.contains(&k) {
        match usd_cents(v) {
            Some(c) => {
                out.max_delegation_cost_cents =
                    Some(out.max_delegation_cost_cents.map_or(c, |o| o.min(c)))
            }
            None => out.problems.push(t!(
                "맡기기 비용 상한은 `5.00`처럼 달러로 적습니다: {v}. 상한 없이 둡니다.",
                v = v
            )),
        }
    } else if L_MODE.contains(&k) {
        let wider = !HANDOFF_MODES.contains(&v);
        if !seen.mode || (wider && HANDOFF_MODES.contains(&out.permission.as_str())) {
            out.permission = v.to_string();
        }
        seen.mode = true;
        if !HANDOFF_MODES.contains(&v) {
            out.problems.push(t!(
                "권한 방식 {mode}은(는) 회사 설정보다 넓어 사람 없이 쓰지 않습니다. 넘기기는 멈추고 사람에게 묻습니다. \
                 쓸 수 있는 것: {modes}",
                mode = v,
                modes = HANDOFF_MODES.join(", ")
            ));
        }
    } else {
        out.problems
            .push(t!("모르는 상한입니다: {item}", item = item));
    }
}

pub fn usd_cents(v: &str) -> Option<u64> {
    let v = v.trim().trim_start_matches('$').trim();
    let (whole, frac) = match v.split_once('.') {
        Some((w, f)) => (w, f),
        None => (v, ""),
    };
    if whole.is_empty() && frac.is_empty() {
        return None;
    }
    if !whole.chars().all(|c| c.is_ascii_digit()) || !frac.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    if frac.len() > 2 {
        return None;
    }
    let w: u64 = if whole.is_empty() {
        0
    } else {
        whole.parse().ok()?
    };
    let f: u64 = match frac.len() {
        0 => 0,
        1 => frac.parse::<u64>().ok()? * 10,
        _ => frac.parse().ok()?,
    };
    w.checked_mul(100)?.checked_add(f)
}

pub fn outward(text: &str) -> Option<&'static str> {
    let lower = text.to_lowercase();
    OUTWARD_WORDS.iter().copied().find(|w| {
        if w.is_ascii() {
            lower
                .split(|c: char| !c.is_ascii_alphanumeric())
                .any(|part| part == *w)
        } else {
            lower.contains(w)
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "---
kind: rule
required: false
---
# 넘기기

설명 줄. - 이 줄은 목록이 아니다.

## 규칙
- <끝난 카드의 담당 역할> → <다음 역할>: <완료 조건>
- 기획 ⇒ 개발: 기획 카드의 결정대로 만든 코드가 시험을 통과한다
- 개발 -> 검증
- 검증 → 배포 담당 (승인): 배포 계획이 있다
- 잘못된 줄

```
- 기획 → 무시: 울타리 안
```

## 상한
- 넘기는 횟수: 2
- 비용(USD): 0.5
- 권한 방식: plan
";

    #[test]
    fn 규칙과_상한을_읽는다() {
        let r = parse(SAMPLE);
        assert_eq!(r.rules.len(), 3, "{r:?}");
        assert_eq!(
            r.rules[0],
            Rule {
                from: "기획".into(),
                to: "개발".into(),
                condition: Some("기획 카드의 결정대로 만든 코드가 시험을 통과한다".into()),
                approval: false,
                auto: true,
            }
        );
        assert!(!r.rules[1].auto);
        assert!(r.unread.is_none());
        assert_eq!(r.rules[1].to, "검증");
        assert_eq!(r.rules[1].condition, None);
        assert!(r.rules[2].approval);
        assert_eq!(r.rules[2].to, "배포 담당");
        assert_eq!(r.max_handoffs, 2);
        assert_eq!(r.max_cost_cents, 50);
        assert_eq!(r.permission, "plan");
        assert_eq!(r.problems.len(), 1, "{:?}", r.problems);
        assert_eq!(r.next_for(" 기획 ").unwrap().to, "개발");
        assert!(r.next_for("운영").is_none());
    }

    #[test]
    fn 상한이_없으면_기본값이고_넓은_권한은_표시한다() {
        let r = parse("## 규칙\n- 가 → 나\n");
        assert_eq!(r.max_handoffs, DEFAULT_MAX_HANDOFFS);
        assert_eq!(r.max_cost_cents, DEFAULT_MAX_COST_CENTS);
        assert_eq!(r.permission, "dontAsk");
        assert_eq!(
            (r.max_delegations, r.max_delegation_cost_cents),
            (None, None)
        );
        let r = parse("## 상한\n- 맡기기 횟수: 7\n- 맡기기 비용(USD): 12.5\n- 넘기는 횟수: 2\n");
        assert_eq!(
            (r.max_delegations, r.max_delegation_cost_cents),
            (Some(7), Some(1250))
        );
        assert_eq!(
            (r.max_handoffs, r.max_cost_cents),
            (2, DEFAULT_MAX_COST_CENTS)
        );
        let r = parse("## 상한\n- 맡기기 횟수: 많이\n");
        assert_eq!((r.max_delegations, r.problems.len()), (None, 1));
        assert!(r.unread.is_some());
        let r = parse("## 상한\n- 권한 방식: bypassPermissions\n");
        assert_eq!(r.permission, "bypassPermissions");
        assert!(!HANDOFF_MODES.contains(&r.permission.as_str()));
        assert_eq!(r.problems.len(), 1);
    }

    #[test]
    fn 뼈대의_규칙_파일은_넘기지_않고_기본_상한이다() {
        let r = parse(include_str!("../../../../template/ko/board/handoff.md"));
        assert!(r.rules.is_empty(), "{:?}", r.rules);
        assert!(r.problems.is_empty(), "{:?}", r.problems);
        assert_eq!(r.max_handoffs, DEFAULT_MAX_HANDOFFS);
        assert_eq!(r.max_cost_cents, DEFAULT_MAX_COST_CENTS);
        assert_eq!(r.permission, DEFAULT_MODE);
        assert_eq!(
            (r.max_delegations, r.max_delegation_cost_cents),
            (None, None)
        );
    }

    #[test]
    fn 읽지_못한_상한은_남는다() {
        for text in [
            "## 上限\n- 引き継ぎ回数: 1\n",
            "## Límites\n- Coste (USD): $0.10\n",
            "## 상한\n- 引き継ぎ回数: 1\n",
            "## 상한\n- 넘기는 횟수: 한 번\n",
        ] {
            let r = parse(text);
            assert!(r.unread.is_some(), "{text}");
            assert!(!r.problems.is_empty(), "{text}");
        }
        for text in [
            "",
            "## 규칙\n- 가 → 나\n",
            "설명: 3\n- 목록: 3\n",
            "## 상한\n- 넘기는 횟수: 2\n\n## 기록\n- 바꾼 날: 2026-12-01\n",
            "## 상한\n- 권한 방식: bypassPermissions\n",
        ] {
            assert!(parse(text).unread.is_none(), "{text}");
        }
    }

    #[test]
    fn 달러를_센트로() {
        assert_eq!(usd_cents("1"), Some(100));
        assert_eq!(usd_cents("1.5"), Some(150));
        assert_eq!(usd_cents("$0.05"), Some(5));
        assert_eq!(usd_cents(".5"), Some(50));
        assert_eq!(usd_cents("1.555"), None);
        assert_eq!(usd_cents("-1"), None);
        assert_eq!(usd_cents("일"), None);
        assert_eq!(usd_cents(""), None);
    }

    #[test]
    fn 밖으로_내보내는_낱말() {
        assert_eq!(outward("운영 서버에 배포한다"), Some("배포"));
        assert_eq!(outward("Release notes"), Some("release"));
        assert_eq!(outward("고객에게 메일을 보낸다"), Some("메일"));
        assert_eq!(outward("pushover 설정 읽기"), None);
        assert_eq!(outward("시험을 통과한다"), None);
    }

    #[test]
    fn 영어_규칙_파일과_두_말_상한() {
        let r = parse(
            "## Rules\n- plan → dev: tests pass\n- dev → release (Approval): plan exists\n\
             - qa → ops (승인)\n\n## Limits\n- Handoffs: 5\n- Cost (USD): 2\n- Permission mode: plan\n\
             - Delegations: 4\n- Delegation cost (USD): 3\n- 넘기는 횟수: 2\n- 비용(USD): 9\n",
        );
        assert_eq!(r.rules.len(), 3, "{r:?}");
        assert!(!r.rules[0].approval);
        assert!(r.rules[1].approval);
        assert_eq!(r.rules[1].to, "release");
        assert_eq!(r.rules[1].condition.as_deref(), Some("plan exists"));
        assert!(r.rules[2].approval);
        assert_eq!(r.rules[2].to, "ops");
        assert_eq!(r.max_handoffs, 2);
        assert_eq!(r.max_cost_cents, 200);
        assert_eq!(r.permission, "plan");
        assert_eq!(r.max_delegations, Some(4));
        assert_eq!(r.max_delegation_cost_cents, Some(300));
        assert!(r.problems.is_empty(), "{:?}", r.problems);
        let r = parse("## Limits\n- Permission mode: plan\n- 권한 방식: bypassPermissions\n");
        assert_eq!(r.permission, "bypassPermissions");
        let r = parse("## 상한\n- 권한 방식: bypassPermissions\n- Permission mode: plan\n");
        assert_eq!(r.permission, "bypassPermissions");
    }

    #[test]
    fn 밖으로_내보내는_영어_낱말() {
        assert_eq!(outward("Email the customer"), Some("email"));
        assert_eq!(outward("upload the build"), Some("upload"));
        assert_eq!(outward("make the payment"), Some("payment"));
        assert_eq!(outward("call an external API"), Some("external"));
        assert_eq!(outward("Deployed to prod"), Some("deployed"));
        assert_eq!(outward("tests pass"), None);
        assert_eq!(outward("paypal sandbox notes"), None);
    }
}

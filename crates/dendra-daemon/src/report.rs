use std::collections::HashMap;

use dendra_core::proto::Response;
use dendra_core::report::{self, Inputs};
use dendra_core::t;

use crate::cards;
use crate::session::Sessions;

pub fn handle(
    sessions: &Sessions,
    since: Option<&str>,
    until: Option<&str>,
    service: Option<&str>,
) -> Response {
    match build(sessions, since, until, service) {
        Ok(r) => Response::Report {
            report: Box::new(r),
        },
        Err(message) => Response::Error { message },
    }
}

fn build(
    sessions: &Sessions,
    since: Option<&str>,
    until: Option<&str>,
    service: Option<&str>,
) -> Result<report::Report, String> {
    let service = match service.map(str::trim) {
        Some("") => return Err(t!("--service 뒤의 서비스 이름이 비어 있습니다.").into()),
        s => s.map(str::to_string),
    };
    let (board, today) = cards::open(sessions)?;
    let (since, until) = report::period(since, until, &today)?;
    let (cards, problems) = board.list_with_log()?;
    let (worktrees, parents, ledger) = {
        let st = sessions.store();
        if let Some(want) = &service {
            check_service(want, &cards, &st.services()?)?;
        }
        let parents: HashMap<i64, Option<i64>> = st
            .list_nodes()?
            .into_iter()
            .map(|n| (n.id, n.parent_id))
            .collect();
        (st.worktrees()?, parents, st.ledger_between(&since, &until)?)
    };
    Ok(report::build(Inputs {
        since,
        until,
        service,
        cards,
        problems,
        worktrees,
        parents,
        ledger,
    }))
}

fn check_service(
    want: &str,
    cards: &[dendra_core::board::Card],
    repos: &[dendra_core::store::ServiceRepo],
) -> Result<(), String> {
    let mut known: Vec<&str> = cards
        .iter()
        .filter_map(|c| c.service.as_deref())
        .chain(repos.iter().map(|r| r.name.as_str()))
        .collect();
    if known.contains(&want) {
        return Ok(());
    }
    known.sort_unstable();
    known.dedup();
    Err(t!(
        "서비스 '{want}'은(는) 카드에도 이어진 서비스(`dndr svc list`)에도 없습니다. 있는 서비스: {known}",
        want = want,
        known = if known.is_empty() {
            t!("(없음)").to_string()
        } else {
            known.join(", ")
        }
    ))
}

#[cfg(test)]
mod tests {

    use super::*;
    use std::collections::BTreeMap;
    use std::io;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use dendra_core::adapter::{
        Adapter, Control, Event, EventStream, OpenRequest, Opened, TurnEnd, TurnOptions, Usage,
    };
    use dendra_core::proto::Request;
    use dendra_core::report::Report;
    use dendra_core::store::{NewLedgerEntry, NewNode, Store};

    use crate::transcript::Backup;

    struct CountingAgent {
        opens: Arc<AtomicUsize>,
    }
    struct NoopControl;
    struct Script {
        k: i64,
        session_id: String,
        step: u8,
    }

    impl Adapter for CountingAgent {
        fn provider(&self) -> &'static str {
            "claude"
        }
        fn fixes_session_id(&self) -> bool {
            false
        }
        fn open(&self, req: &OpenRequest<'_>) -> Result<Opened, String> {
            let k = self.opens.fetch_add(1, Ordering::SeqCst) as i64 + 1;
            Ok(Opened {
                control: Arc::new(NoopControl),
                events: Box::new(Script {
                    k,
                    session_id: req.open.session_id().to_string(),
                    step: 0,
                }),
            })
        }
    }

    impl Control for NoopControl {
        fn pid(&self) -> u32 {
            1
        }
        fn send(&self, _text: &str) -> io::Result<()> {
            Ok(())
        }
        fn interrupt(&self) -> io::Result<()> {
            Ok(())
        }
        fn close_input(&self) {}
        fn wait_exit(&self, _timeout: Duration) -> bool {
            true
        }
        fn kill_tree(&self) -> io::Result<()> {
            Ok(())
        }
        fn stderr_tail(&self) -> String {
            String::new()
        }
    }

    impl EventStream for Script {
        fn next_event(&mut self) -> io::Result<Option<Event>> {
            self.step += 1;
            let k = self.k;
            Ok(match self.step {
                1 => Some(Event::Init {
                    session_id: self.session_id.clone(),
                }),
                2 => Some(Event::Assistant {
                    uuid: format!("U{k}"),
                    text: "응답".into(),
                    edits: Vec::new(),
                    parts: Vec::new(),
                    model: None,
                }),
                3 => Some(Event::TurnEnd(TurnEnd {
                    outcome: "completed".into(),
                    subtype: "success".into(),
                    is_error: false,
                    text: "끝".into(),
                    cost_usd: Some(0.001 * k as f64),
                    duration_ms: Some(100),
                    usage: Some(Usage {
                        input_tokens: 10 * k,
                        output_tokens: k,
                        cache_creation_input_tokens: 100,
                        cache_read_input_tokens: 1000 + k,
                    }),
                    denied: Vec::new(),
                })),
                _ => None,
            })
        }
    }

    fn git(dir: &Path, args: &[&str]) -> String {
        let out = std::process::Command::new("git")
            .args(["-c", "core.quotepath=false", "-c", "commit.gpgsign=false"])
            .args(args)
            .current_dir(dir)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    }

    fn copy_dir(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for e in std::fs::read_dir(from).unwrap() {
            let e = e.unwrap();
            if e.file_type().unwrap().is_dir() {
                copy_dir(&e.path(), &to.join(e.file_name()));
            } else {
                std::fs::copy(e.path(), to.join(e.file_name())).unwrap();
            }
        }
    }

    fn init_repo(dir: &Path) {
        crate::scratch::git_repo(
            dir,
            Some("main"),
            &[
                ("user.name", "시험 사용자"),
                ("user.email", "test@example.invalid"),
            ],
            &[],
            "처음",
        );
    }

    fn call(s: &Sessions, req: Request) -> Response {
        let r = cards::handle(&req, s);
        if let Response::Error { message } = &r {
            panic!("{req:?}: {message}");
        }
        r
    }

    fn report(s: &Sessions, since: Option<&str>, until: Option<&str>, svc: Option<&str>) -> Report {
        match handle(s, since, until, svc) {
            Response::Report { report } => *report,
            other => panic!("{other:?}"),
        }
    }

    fn new_card(s: &Sessions, title: &str, service: Option<&str>, conds: usize) -> u32 {
        let r = call(
            s,
            Request::CardNew {
                title: title.into(),
                service: service.map(str::to_string),
                feature: None,
                role: None,
                conditions: (1..=conds).map(|i| format!("조건 {i}")).collect(),
                body: None,
                requester: Some("요청한 사람".into()),
            },
        );
        match r {
            Response::CardChange { change } => change.cards[0].number,
            other => panic!("{other:?}"),
        }
    }

    fn mv(s: &Sessions, n: u32, to: &str, by: Option<&str>, reason: Option<&str>, w: Option<&str>) {
        call(
            s,
            Request::CardMove {
                number: n,
                to: to.into(),
                by: by.map(str::to_string),
                reason: reason.map(str::to_string),
                waiting: w.map(str::to_string),
            },
        );
    }

    fn check_all(s: &Sessions, n: u32, conds: usize) {
        for i in 1..=conds {
            call(
                s,
                Request::CardCheck {
                    number: n,
                    index: i,
                    undo: false,
                    seen: None,
                    by: None,
                },
            );
        }
    }

    fn session(s: &Sessions, n: u32) -> i64 {
        match call(
            s,
            Request::CardSession {
                number: n,
                cwd: None,
            },
        ) {
            Response::CardSession { node, .. } => node.id,
            other => panic!("{other:?}"),
        }
    }

    fn send(s: &Sessions, node: i64) -> i64 {
        s.send(node, "일해 줘", &TurnOptions::default())
            .unwrap()
            .ledger_id
            .unwrap()
    }

    #[derive(Debug, Default, Clone, PartialEq)]
    struct Group {
        cards: u32,
        states: BTreeMap<String, u32>,
        passed: u32,
        passed_closed: u32,
        moved_cards: u32,
        events: u32,
    }

    #[derive(Debug, Default)]
    struct Counted {
        groups: BTreeMap<Option<String>, Group>,
        unreadable: u32,
        node_service: BTreeMap<i64, Option<String>>,
        blocked: Vec<(u32, String)>,
        review: Vec<u32>,
        closed_nodes: Vec<(u32, i64)>,
    }

    fn field<'a>(header: &[&'a str], keys: &[&str]) -> Option<&'a str> {
        header.iter().find_map(|l| {
            let t = l.trim().strip_prefix(['-', '*', '+'])?.trim();
            let i = t.find([':', '：'])?;
            let k: String = t[..i].chars().filter(|c| !c.is_whitespace()).collect();
            keys.contains(&k.as_str())
                .then(|| t[i..].trim_start_matches([':', '：']).trim())
        })
    }

    fn state_ko(s: &str) -> &str {
        const EN: [(&str, &str); 7] = [
            ("waiting", "대기"),
            ("doing", "진행"),
            ("review", "검토"),
            ("blocked", "막힘"),
            ("done", "완료"),
            ("canceled", "취소"),
            ("ended", "종료"),
        ];
        EN.iter().find(|(e, _)| *e == s).map_or(s, |(_, k)| *k)
    }

    fn count_files(repo: &Path, since: &str, until: &str, only: Option<&str>) -> Counted {
        let mut out = Counted::default();
        let dir = repo.join(dendra_core::paths::native(r"board\cards"));
        let mut names: Vec<PathBuf> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.extension().is_some_and(|x| x == "md"))
            .collect();
        names.sort();
        for p in names {
            let Ok(text) = String::from_utf8(std::fs::read(&p).unwrap()) else {
                out.unreadable += 1;
                continue;
            };
            let number: u32 = p.file_name().unwrap().to_str().unwrap()[..3]
                .parse()
                .unwrap();
            let text = text.trim_start_matches('\u{feff}');
            let lines: Vec<&str> = text.split('\n').map(|l| l.trim_end_matches('\r')).collect();
            let first_section = lines
                .iter()
                .position(|l| l.starts_with("## "))
                .unwrap_or(lines.len());
            let header = &lines[..first_section];
            let service = field(header, &["서비스/기능", "Service/feature"])
                .filter(|v| !v.is_empty() && !v.starts_with('<'))
                .map(|v| v.split('/').next().unwrap().trim().to_string());
            if only.is_some_and(|o| service.as_deref() != Some(o)) {
                continue;
            }
            let state = state_ko(
                field(header, &["상태", "Status"])
                    .and_then(|v| v.split([' ', '(']).next())
                    .unwrap_or(""),
            )
            .to_string();
            let known = ["대기", "진행", "검토", "막힘", "완료", "취소", "종료"];
            let state = if known.contains(&state.as_str()) {
                state
            } else {
                "모름".to_string()
            };
            let node = field(header, &["노드", "Node"])
                .and_then(|v| v.split('@').next().unwrap_or(v).parse::<i64>().ok());
            let section = |names: &[&str]| -> Vec<&str> {
                let Some(i) = lines
                    .iter()
                    .position(|l| names.iter().any(|n| l.trim() == format!("## {n}")))
                else {
                    return Vec::new();
                };
                lines[i + 1..]
                    .iter()
                    .take_while(|l| !l.starts_with("## "))
                    .copied()
                    .collect()
            };
            let conds: Vec<bool> = section(&["완료 조건", "Done when"])
                .iter()
                .filter_map(|l| {
                    let t = l.trim().strip_prefix("- [")?;
                    let text = t.get(3..)?.trim();
                    (!text.starts_with('<')).then(|| t.starts_with(['x', 'X']))
                })
                .collect();
            let log = section(&["기록", "Log"]);
            let events = log
                .iter()
                .filter(|l| {
                    let Some(d) = l.strip_prefix("- ").and_then(|t| t.get(..10)) else {
                        return false;
                    };
                    let rest = &l[12..];
                    d >= since
                        && d <= until
                        && [": 상태 ", ": 만들었다", ": Status ", ": Created"]
                            .iter()
                            .any(|p| rest.starts_with(p))
                })
                .count() as u32;
            let g = out.groups.entry(service.clone()).or_default();
            g.cards += 1;
            *g.states.entry(state.clone()).or_default() += 1;
            if !conds.is_empty() && conds.iter().all(|c| *c) {
                match state.as_str() {
                    "취소" | "종료" => g.passed_closed += 1,
                    "모름" => {}
                    _ => g.passed += 1,
                }
            }
            if events > 0 {
                g.moved_cards += 1;
            }
            g.events += events;
            if let Some(n) = node {
                out.node_service.entry(n).or_insert(service.clone());
                if ["완료", "취소", "종료"].contains(&state.as_str()) {
                    out.closed_nodes.push((number, n));
                }
            }
            match state.as_str() {
                "막힘" => {
                    let w = log
                        .iter()
                        .rev()
                        .find_map(|l| {
                            l.split_once("기다림: ")
                                .or_else(|| l.split_once("Waiting for: "))
                                .map(|(_, w)| w)
                        })
                        .map(|w| w.trim_end().strip_suffix('.').unwrap_or(w))
                        .unwrap_or("(기록 없음)");
                    out.blocked.push((number, w.to_string()));
                }
                "검토" => out.review.push(number),
                _ => {}
            }
        }
        out
    }

    #[derive(Debug, Default, Clone, Copy, PartialEq)]
    struct Sum {
        requests: u32,
        no_usage: u32,
        tokens: i64,
        input: i64,
        output: i64,
        cw: i64,
        cr: i64,
        cost: f64,
    }

    type LedgerCount = (Sum, BTreeMap<String, Sum>, BTreeMap<String, Sum>);

    fn count_ledger(
        s: &Sessions,
        node_service: &BTreeMap<i64, Option<String>>,
        keep: &dyn Fn(&str) -> bool,
        only: Option<&str>,
    ) -> LedgerCount {
        let st = s.store();
        let (rows, _) = st.ledger_list(None, None).unwrap();
        let mut total = Sum::default();
        let mut by_type: BTreeMap<String, Sum> = BTreeMap::new();
        let mut by_svc: BTreeMap<String, Sum> = BTreeMap::new();
        for row in rows {
            let e = st.ledger_entry(row.id).unwrap().unwrap();
            if !keep(&e.requested_at) {
                continue;
            }
            let mut cur = Some(e.node_id);
            let mut group = "(카드에 잇지 못한 요청)".to_string();
            let mut svc: Option<String> = None;
            while let Some(id) = cur {
                if let Some(sv) = node_service.get(&id) {
                    svc = sv.clone();
                    group = sv.clone().unwrap_or_else(|| "(서비스 없는 카드)".into());
                    break;
                }
                cur = st.get_node(id).unwrap().unwrap().parent_id;
            }
            if only.is_some_and(|o| svc.as_deref() != Some(o)) {
                continue;
            }
            let t = e.request_type.clone().unwrap_or_else(|| "미분류".into());
            for sum in [
                &mut total,
                by_type.entry(t).or_default(),
                by_svc.entry(group).or_default(),
            ] {
                sum.requests += 1;
                match e.usage {
                    Some(u) => {
                        sum.tokens += u.total();
                        sum.input += u.input_tokens;
                        sum.output += u.output_tokens;
                        sum.cw += u.cache_creation_input_tokens;
                        sum.cr += u.cache_read_input_tokens;
                    }
                    None => sum.no_usage += 1,
                }
                sum.cost += e.cost_usd.unwrap_or(0.0);
            }
        }
        (total, by_type, by_svc)
    }

    fn block<'a>(text: &'a str, name: &str) -> Vec<&'a str> {
        let lines: Vec<&str> = text.lines().collect();
        let i = lines
            .iter()
            .position(|l| *l == format!("## {name}"))
            .unwrap_or_else(|| panic!("묶음 {name}이 없다:\n{text}"));
        lines[i + 1..]
            .iter()
            .take_while(|l| !l.starts_with("## ") && !l.starts_with("- 기능 단계"))
            .copied()
            .collect()
    }

    fn assert_matches(r: &Report, files: &Counted, ledger: &LedgerCount) {
        let text = r.to_text();
        assert_eq!(r.services.len(), files.groups.len(), "{text}");
        for (svc, g) in &files.groups {
            let p = r
                .services
                .iter()
                .find(|p| &p.service == svc)
                .unwrap_or_else(|| panic!("{svc:?} 묶음이 없다"));
            let st = |k: &str| g.states.get(k).copied().unwrap_or(0);
            let c = &p.counts;
            assert_eq!(
                (p.cards, c.waiting, c.doing, c.review, c.blocked),
                (g.cards, st("대기"), st("진행"), st("검토"), st("막힘")),
                "{svc:?}"
            );
            assert_eq!(
                (c.done, c.cancelled, c.ended, c.unknown),
                (st("완료"), st("취소"), st("종료"), st("모름")),
                "{svc:?}"
            );
            assert_eq!(
                (p.conditions_passed, p.conditions_passed_cancelled_ended),
                (g.passed, g.passed_closed),
                "{svc:?}"
            );
            assert_eq!(
                (p.moved_cards, p.moves.len() as u32),
                (g.moved_cards, g.events),
                "{svc:?}"
            );
            let lines = block(&text, svc.as_deref().unwrap_or("(서비스 없음)"));
            let mut want = format!(
                "- 카드 {}개: 대기 {}, 진행 {}, 검토 {}, 막힘 {}, 완료 {}, 취소 {}, 종료 {}",
                g.cards,
                st("대기"),
                st("진행"),
                st("검토"),
                st("막힘"),
                st("완료"),
                st("취소"),
                st("종료")
            );
            if st("모름") > 0 {
                want.push_str(&format!(", 상태 모름 {}", st("모름")));
            }
            assert_eq!(lines[0], want, "{text}");
            assert_eq!(
                lines[1],
                format!(
                    "- 완료 조건을 모두 통과한 카드 {}개 (열린 카드와 완료 카드)",
                    g.passed
                )
            );
            let lines: Vec<&str> = if g.passed_closed > 0 {
                assert_eq!(
                    lines[2],
                    format!(
                        "- 취소·종료 카드 중 완료 조건을 모두 통과한 카드 {}개 (위에 세지 않았다)",
                        g.passed_closed
                    )
                );
                [&lines[..2], &lines[3..]].concat()
            } else {
                lines
            };
            assert_eq!(
                lines[2],
                format!(
                    "- 기간 안에 만들었거나 상태가 바뀐 카드 {}개 (일 {}건)",
                    g.moved_cards, g.events
                )
            );
        }
        let blocked: Vec<(u32, String)> = r
            .decisions
            .blocked
            .iter()
            .map(|b| {
                (
                    b.card.number,
                    b.waiting.clone().unwrap_or_else(|| "(기록 없음)".into()),
                )
            })
            .collect();
        assert_eq!(blocked, files.blocked);
        assert!(text.contains(&format!("- 막힌 카드 {}개", files.blocked.len())));
        for (n, w) in &files.blocked {
            assert!(
                text.lines().any(|l| l.starts_with(&format!("  - {n:03} "))
                    && l.contains(&format!("기다림 {w}"))),
                "{n} {w}\n{text}"
            );
        }
        let review: Vec<u32> = r.decisions.review.iter().map(|c| c.card.number).collect();
        assert_eq!(review, files.review);
        assert!(text.contains(&format!(
            "- 확인을 기다리는 검토 카드 {}개",
            files.review.len()
        )));
        let (total, by_type, by_svc) = ledger;
        let t = &r.cost.total;
        assert_eq!(
            (t.requests, t.no_usage, t.tokens),
            (total.requests, total.no_usage, total.tokens)
        );
        assert_eq!(
            (
                t.input_tokens,
                t.output_tokens,
                t.cache_creation_tokens,
                t.cache_read_tokens
            ),
            (total.input, total.output, total.cw, total.cr)
        );
        assert!((t.cost_usd - total.cost).abs() < 1e-9);
        assert!(text.contains(&format!(
            "- 요청 {}건 (토큰 기록 없는 요청 {}건)",
            total.requests, total.no_usage
        )));
        assert!(text.contains(&format!(
            "- 토큰 {}: 입력 {}, 출력 {}, 캐시 쓰기 {}, 캐시 읽기 {}",
            total.tokens, total.input, total.output, total.cw, total.cr
        )));
        assert!(text.contains(&format!("- 비용 ${:.4}", total.cost)));
        assert_eq!(r.cost.by_type.len(), by_type.len());
        for (label, sum) in by_type {
            let u = r.cost.by_type.iter().find(|u| &u.label == label).unwrap();
            assert_eq!(
                (u.usage.requests, u.usage.tokens),
                (sum.requests, sum.tokens)
            );
            assert!(text.contains(&format!(
                "  - {label}: 요청 {}건, 토큰 {}, 비용 ${:.4}",
                sum.requests, sum.tokens, sum.cost
            )));
        }
        assert_eq!(r.cost.by_service.len(), by_svc.len());
        for (label, sum) in by_svc {
            let u = r
                .cost
                .by_service
                .iter()
                .find(|u| &u.label == label)
                .unwrap();
            assert_eq!(
                (u.usage.requests, u.usage.tokens),
                (sum.requests, sum.tokens),
                "{label}"
            );
            assert!((u.usage.cost_usd - sum.cost).abs() < 1e-9);
            assert!(text.contains(&format!(
                "  - {label}: 요청 {}건, 토큰 {}, 비용 ${:.4}",
                sum.requests, sum.tokens, sum.cost
            )));
        }
        assert_no_ratio(r);
    }

    fn assert_no_ratio(r: &Report) {
        let text = r.to_text();
        let mut buf = Vec::new();
        dendra_core::proto::write_line(&mut buf, r).unwrap();
        let json = String::from_utf8(buf).unwrap();
        for s in [&text, &json] {
            assert!(!s.contains('%'), "{s}");
            assert!(!s.contains("퍼센트") && !s.contains("비율"), "{s}");
        }
        let lower = json.to_lowercase();
        for k in ["ratio", "percent", "rate", "pct", "share"] {
            assert!(!lower.contains(k), "{k}: {json}");
        }
    }

    #[test]
    fn 보고의_숫자는_파일과_대장을_직접_센_값과_같고_모델을_부르지_않는다() {
        let n = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        struct TempRoot(PathBuf);
        impl Drop for TempRoot {
            fn drop(&mut self) {
                crate::scratch::clean(&self.0);
            }
        }
        let guard = TempRoot(
            std::env::temp_dir().join(format!("dendra 시험 진척 {}-{n}", std::process::id())),
        );
        let root = guard.0.clone();
        let know = root.join(dendra_core::paths::native(r"회사 자료\지식 저장소"));
        copy_dir(
            &Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("..")
                .join("..")
                .join("template")
                .join("ko"),
            &know,
        );
        init_repo(&know);
        let code = root.join(dendra_core::paths::native(r"코드 저장소\결제 서비스"));
        std::fs::create_dir_all(&code).unwrap();
        std::fs::write(code.join("README.md"), "결제\n").unwrap();
        init_repo(&code);
        let data = root.join(dendra_core::paths::native(r"데몬 데이터\노드 저장소"));
        std::fs::create_dir_all(&data).unwrap();

        let opens = Arc::new(AtomicUsize::new(0));
        let s = Sessions::new(
            Store::open(&data.join("dendra.db")).unwrap(),
            Box::new(CountingAgent {
                opens: Arc::clone(&opens),
            }),
            Backup::new(data.join("transcripts")),
        )
        .with_worktrees(data.join("worktrees"));
        call(
            &s,
            Request::KnowledgeConnect {
                path: know.to_str().unwrap().into(),
                hr_plan: None,
                anyway: false,
            },
        );
        call(
            &s,
            Request::ServiceAdd {
                name: "결제".into(),
                repo: code.to_str().unwrap().into(),
            },
        );

        let c1 = new_card(&s, "환불 두 번", Some("결제"), 2);
        mv(&s, c1, "진행", None, None, None);
        let n1 = session(&s, c1);
        send(&s, n1);
        send(&s, n1);
        check_all(&s, c1, 2);
        mv(&s, c1, "검토", None, None, None);
        mv(&s, c1, "완료", Some("검토한 사람"), None, None);

        let c2 = new_card(&s, "영수증 메일", Some("결제"), 1);
        let n2 = session(&s, c2);
        send(&s, n2);
        let wt2 = PathBuf::from(s.store().worktree(n2).unwrap().unwrap().path);
        std::fs::write(wt2.join("영수증.txt"), "일\n").unwrap();
        git(&wt2, &["add", "-A"]);
        git(&wt2, &["commit", "-q", "-m", "영수증 일"]);
        mv(&s, c2, "취소", Some("대표"), Some("고객이 철회"), None);
        assert!(s.store().worktree(n2).unwrap().is_some(), "남겼어야 한다");

        let c3 = new_card(&s, "카드사 API", Some("결제"), 1);
        mv(&s, c3, "진행", None, None, None);
        mv(&s, c3, "막힘", None, None, Some("카드사의 API 키"));

        let c4 = new_card(&s, "검토 기다림", Some("결제"), 1);
        mv(&s, c4, "진행", None, None, None);
        let n4 = session(&s, c4);
        send(&s, n4);
        check_all(&s, c4, 1);
        mv(&s, c4, "검토", None, None, None);

        let c5 = new_card(&s, "주소 검증", Some("배송"), 1);
        mv(&s, c5, "진행", Some("김 개발"), None, None);
        new_card(&s, "배송 추적", Some("배송"), 1);
        let c7 = new_card(&s, "배송 완료 알림", Some("배송"), 1);
        mv(&s, c7, "막힘", None, None, Some("택배사 계약"));
        call(
            &s,
            Request::ServiceEnd {
                service: "배송".into(),
                feature: None,
                by: "대표".into(),
                yes: true,
            },
        );

        let c8 = new_card(&s, "회사 소개서", None, 2);
        mv(&s, c8, "진행", None, None, None);
        let n8 = session(&s, c8);
        send(&s, n8);
        let fork = s.fork(n8, "소개서 갈래", None, None).unwrap();
        let fork_row = send(&s, fork.id);
        let c9 = new_card(&s, "그만둘 일", None, 0);
        mv(&s, c9, "취소", Some("대표"), Some("필요 없어짐"), None);
        new_card(&s, "아직 대기", None, 1);

        let free = s
            .store()
            .add_node(&NewNode {
                parent_id: None,
                kind: "request".into(),
                title: "카드 없는 요청".into(),
            })
            .unwrap();
        s.start(free.id, root.to_str().unwrap()).unwrap();
        let free_row = send(&s, free.id);
        s.store().set_ledger_type(fork_row, "문서").unwrap();
        s.store().set_ledger_type(free_row, "문의").unwrap();
        s.store()
            .add_ledger(&NewLedgerEntry {
                requested_at: "2020-01-01T12:00:00.000Z".into(),
                request: "옛 요청".into(),
                requester: "옛 사람".into(),
                node_id: n1,
                turn_id: None,
                session_id: None,
                duration_ms: None,
                wall_ms: 5,
                usage: Some(Usage {
                    input_tokens: 7,
                    output_tokens: 7,
                    cache_creation_input_tokens: 7,
                    cache_read_input_tokens: 7,
                }),
                cost_usd: Some(9.0),
                cost_base_usd: None,
                cost_base_unread: false,
                files: Vec::new(),
                git_checked: false,
                outcome: "completed".into(),
                is_error: false,
                result_text: "옛".into(),
                run: Default::default(),
                card_actions: Vec::new(),
            })
            .unwrap();

        let cards_dir = know.join(dendra_core::paths::native(r"board\cards"));
        std::fs::write(
            cards_dir.join("020-손으로 쓴 카드.md"),
            "\u{feff}# 020 손으로 쓴 카드\r\n\r\n- 서비스/기능: 결제 / 환불\r\n- 상태: 진행\r\n\r\n\
             ## 완료 조건\r\n- [X] 하나\r\n- [x] 둘\r\n\r\n## 기록\r\n- 2020-01-01: 만들었다. 요청자 손.\r\n",
        )
        .unwrap();
        std::fs::write(
            cards_dir.join("021-보류.md"),
            "# 021 보류\n\n- 서비스 / 기능: 배송\n- 상태: 보류\n\n## 완료 조건\n- [ ] 하나\n",
        )
        .unwrap();
        std::fs::write(
            cards_dir.join(format!("{c3:03}-겹친 번호.md")),
            "# 003 겹친 번호\n\n- 상태: 막힘\n\n## 완료 조건\n- [ ] 하나\n",
        )
        .unwrap();
        std::fs::write(cards_dir.join("022-깨진.md"), [0xff, 0xfe, 0x41]).unwrap();

        let opens_before = opens.load(Ordering::SeqCst);
        let ledger_before = s.store().ledger_list(None, None).unwrap();
        let commits_before = git(&know, &["rev-list", "--count", "HEAD"]);
        let status_before = git(&know, &["status", "--porcelain"]);

        let r = report(&s, None, None, None);
        let today = s.store().today().unwrap();
        assert_eq!(r.until, today);
        let files = count_files(&know, &r.since, &r.until, None);
        let ledger = count_ledger(&s, &files.node_service, &|t| !t.starts_with("2020-"), None);
        assert_matches(&r, &files, &ledger);
        assert_eq!(files.unreadable, 1);
        assert_eq!(files.groups.len(), 3);
        let pay = &files.groups[&Some("결제".to_string())];
        assert!(pay.states.len() >= 5, "{pay:?}");
        assert_eq!(files.groups[&Some("배송".to_string())].states["종료"], 3);
        assert_eq!(ledger.0.requests, 7);
        assert_eq!(ledger.2.len(), 3);
        assert_eq!(files.blocked.len(), 2);
        assert_eq!(
            r.decisions.file_problems.len(),
            4,
            "{:?}",
            r.decisions.file_problems
        );
        let kept: Vec<u32> = files
            .closed_nodes
            .iter()
            .filter(|(_, node)| s.store().worktree(*node).unwrap().is_some())
            .map(|(n, _)| *n)
            .collect();
        assert_eq!(kept, [c2]);
        let got: Vec<u32> = r
            .decisions
            .kept_worktrees
            .iter()
            .map(|k| k.card.number)
            .collect();
        assert_eq!(got, kept);
        assert!(
            r.decisions.kept_worktrees[0]
                .note
                .as_deref()
                .unwrap()
                .contains("남겼다")
        );
        let unlogged: Vec<u32> = r
            .services
            .iter()
            .flat_map(|g| g.unlogged.iter().map(|u| u.number))
            .collect();
        assert_eq!(unlogged, [20]);
        let text = r.to_text();
        assert!(!text.contains("스킬 후보"), "{text}");
        assert!(
            text.contains("기능 단계는 기계가 읽는 기록이 없어"),
            "{text}"
        );
        assert!(r.skill_candidates.is_empty());
        let order: Vec<usize> = ["1. 사람의", "2. 서비스별", "3. 비용"]
            .iter()
            .map(|h| text.find(h).unwrap())
            .collect();
        assert!(order.windows(2).all(|w| w[0] < w[1]), "{text}");

        let r = report(&s, Some("2020-01-01"), Some("2020-01-01"), None);
        let files = count_files(&know, "2020-01-01", "2020-01-01", None);
        let ledger = count_ledger(&s, &files.node_service, &|t| t.starts_with("2020-"), None);
        assert_matches(&r, &files, &ledger);
        assert_eq!((ledger.0.requests, ledger.0.tokens), (1, 28));

        let r = report(&s, None, None, Some("결제"));
        let files_all = count_files(&know, &r.since, &r.until, None);
        let files = count_files(&know, &r.since, &r.until, Some("결제"));
        let ledger = count_ledger(
            &s,
            &files_all.node_service,
            &|t| !t.starts_with("2020-"),
            Some("결제"),
        );
        assert_matches(&r, &files, &ledger);
        assert_eq!(r.services.len(), 1);
        assert_eq!(ledger.0.requests, 4);

        assert_eq!(opens.load(Ordering::SeqCst), opens_before);
        assert_eq!(s.store().ledger_list(None, None).unwrap(), ledger_before);
        assert_eq!(git(&know, &["rev-list", "--count", "HEAD"]), commits_before);
        assert_eq!(git(&know, &["status", "--porcelain"]), status_before);

        for (a, b, svc) in [
            (Some("2026-02-30"), None, None),
            (Some("2026-12-14"), Some("2026-12-13"), None),
            (None, None, Some(" ")),
        ] {
            assert!(
                matches!(handle(&s, a, b, svc), Response::Error { .. }),
                "{a:?} {b:?} {svc:?}"
            );
        }
        drop(s);
    }

    #[test]
    fn 영어_화면_말에서_없는_서비스_안내는_영어다() {
        let e = dendra_core::lang::with(dendra_core::lang::Lang::En, || {
            check_service("x", &[], &[]).unwrap_err()
        });
        assert_eq!(
            e,
            "Service 'x' is not in any card or connected service (`dndr svc list`). Services: (none)"
        );
    }
}

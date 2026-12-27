use std::cell::RefCell;

use super::*;
use crate::hr::again;
use dendra_core::proto::team::TeamOp;

fn team(name: &str) -> Env {
    let e = env(name);
    set_level(&e.repo, "전부 위임");
    let role = |title: &str, perm: &str, up: Option<&str>| {
        let t = role_file(title, "맡은 일", perm, "company/profile.md");
        match up {
            Some(up) => t.replace("- 보고 대상", &format!("- 물려받는 곳: {up}\n- 보고 대상")),
            None => t,
        }
    };
    let write_role = |dir: &str, text: &str| write(&e.repo, &format!("roles/{dir}/role.md"), text);
    let code = "작업 폴더 안의 코드 수정과 시험";
    write_role("예약 개발", &role("예약 개발", code, None));
    write_role("화면", &role("화면", code, Some("예약 개발")));
    write_role("아이콘", &role("아이콘", "파일 읽기", Some("화면")));
    write_role("홍보", &role("홍보", "파일 읽기", None));
    git(&e.repo, &["add", "-A"]);
    git(&e.repo, &["commit", "-q", "-m", "시험: 팀"]);
    connect(&e, None);
    e
}

fn role_text(e: &Env, dir: &str) -> String {
    std::fs::read_to_string(e.repo.join(format!("roles/{dir}/role.md"))).unwrap()
}

fn change(dir: &str, good: &str) -> serde_json::Value {
    serde_json::json!({"kind": "재편", "role": dir, "reason": "바뀐 방침", "widens": false,
        "fields": {"좋은 결과": good}})
}

fn run(e: &Env, answer: &dyn Fn(&str, usize) -> serde_json::Value) -> Vec<String> {
    let _turn = PLAN_TURN.lock().unwrap_or_else(|p| p.into_inner());
    let asked = RefCell::new(Vec::new());
    again::run(&e.s, 50, &|n, m, o| {
        let who = ["예약 개발", "화면", "아이콘", "홍보"]
            .into_iter()
            .find(|r| m.contains(&format!("「{r}」 팀장입니다")))
            .map_or_else(|| "두리".to_string(), str::to_string);
        let k = asked.borrow().len();
        asked.borrow_mut().push(who.clone());
        *e.seen.reply.lock().unwrap() = reply_with(answer(&who, k));
        e.s.send(n, m, o)
    })
    .unwrap();
    asked.into_inner()
}

fn policy(e: &Env, line: &str) {
    again::collect(&e.s, &e.repo).unwrap();
    append(&e.repo, "company/rules/work.md", &format!("- {line}"));
    again::collect(&e.s, &e.repo).unwrap();
}

#[test]
fn 방침_하나가_두리와_팀장_둘을_차례로_지나_세_번에_멈춘다() {
    let e = team("끝이 있음");
    policy(&e, "화면 글은 모두 존댓말로 쓴다");
    let notes = again::notes(&e.s, &e.repo);
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(notes[0].about.starts_with("company/rules/work.md#"));
    assert!(
        !notes[0].about.contains("존댓말"),
        "쪽지는 글을 담지 않는다"
    );
    let asked = run(&e, &|who, k| {
        let good = format!("존댓말인지 {k}번째로 확인");
        match who {
            "두리" => serde_json::json!([change("예약 개발", &good)]),
            "예약 개발" => {
                serde_json::json!([change("화면", &good), change("예약 개발", &good)])
            }
            "화면" => serde_json::json!([change("아이콘", &good), change("예약 개발", &good)]),
            _ => serde_json::json!([change("예약 개발", &good)]),
        }
    });
    assert_eq!(asked, ["두리", "예약 개발", "화면"]);
    assert!(again::notes(&e.s, &e.repo).is_empty());
    assert!(
        role_text(&e, "아이콘").contains("2번째"),
        "{}",
        role_text(&e, "아이콘")
    );
    again::collect(&e.s, &e.repo).unwrap();
    assert!(run(&e, &|_, _| serde_json::json!([])).is_empty());
    let log = std::fs::read_to_string(e.repo.join("company/changes.md")).unwrap();
    let line = log.lines().find(|l| l.contains("팀 다시 보기")).unwrap();
    for part in ["존댓말", "두리", "예약 개발 팀장", "화면 팀장"] {
        assert!(line.contains(part), "{part}: {line}");
    }
    assert!(
        dendra_core::personal::links::past_changes(&log).is_empty(),
        "옛 값으로 읽히지 않는다"
    );
    let job = again::jobs(&e.s, &e.repo).pop().unwrap();
    assert!(job.closed && job.reviewed.len() == 3, "{job:?}");
}

#[test]
fn 팀장은_자기_아래만_자기_권한_안에서_세_층까지_바꾼다() {
    let e = team("팀장 범위");
    policy(&e, "방침 하나");
    let before = (role_text(&e, "홍보"), role_text(&e, "아이콘"));
    let asked = run(&e, &|who, _| match who {
        "두리" => serde_json::json!([change("예약 개발", "새 기준")]),
        "예약 개발" => {
            let new = |name: &str, up: Option<&str>, perm: &str| {
                let mut f = serde_json::json!({"담당": "확인한다", "권한": perm,
                    "구독 범위": "company/profile.md"});
                if let Some(up) = up {
                    f["물려받는 곳"] = up.into();
                }
                serde_json::json!({"kind": "신설", "role": name, "title": name, "reason": "필요",
                    "widens": false, "fields": f})
            };
            serde_json::json!([
                change("예약 개발", "내가 내 것을"),
                change("홍보", "남의 것을"),
                new("위 없음", None, "파일 읽기"),
                new("남의 밑", Some("홍보"), "파일 읽기"),
                new("넓은 권한", Some("예약 개발"), "대외 발신"),
                new("네 번째 층", Some("아이콘"), "파일 읽기"),
                {"kind": "폐지", "role": "아이콘", "reason": "안 씀"},
            ])
        }
        _ => serde_json::json!([]),
    });
    assert!(asked.len() >= 2, "{asked:?}");
    assert_eq!(
        (role_text(&e, "홍보"), role_text(&e, "아이콘")),
        before,
        "남의 것은 그대로"
    );
    assert!(role_text(&e, "예약 개발").contains("새 기준"));
    assert!(!role_text(&e, "예약 개발").contains("내가 내 것을"));
    for gone in ["위 없음", "남의 밑", "넓은 권한", "네 번째 층"] {
        assert!(!e.repo.join("roles").join(gone).exists(), "{gone}");
    }
    let pending = crate::hr::pending(&e.s).unwrap().unwrap();
    let waiting: Vec<(&str, bool)> = pending
        .items
        .iter()
        .map(|i| (i.role.as_str(), i.after.is_none()))
        .collect();
    assert_eq!(waiting, [("아이콘", true)], "없애기는 사람이 정한다");
}

#[test]
fn 두리의_다시_보기는_최상위_팀원만_고친다() {
    let e = team("두리 범위");
    policy(&e, "방침 하나");
    let was = role_text(&e, "화면");
    let asked = run(&e, &|who, _| match who {
        "두리" => serde_json::json!([change("화면", "건너뛰어"), change("홍보", "홍보 기준")]),
        _ => serde_json::json!([]),
    });
    assert_eq!(asked, ["두리"]);
    assert_eq!(role_text(&e, "화면"), was);
    assert!(role_text(&e, "홍보").contains("홍보 기준"));
}

#[test]
fn 몽글의_칸은_모아_보이고_에이전트의_턴에서는_부르지_못한다() {
    let e = team("몽글");
    policy(&e, "방침 하나");
    let desk = crate::desk::view(&e.s).unwrap();
    assert_eq!(desk.starts.len(), 1, "{desk:?}");
    assert_eq!(desk.starts[0].scope, "hr");
    assert!(
        desk.starts[0].lines[0].contains("「방침 하나」"),
        "{desk:?}"
    );
    assert_eq!(desk.jobs.len(), 1);
    assert!(!desk.jobs[0].closed);
    for req in [
        Request::Team { op: TeamOp::Desk },
        Request::Hr {
            op: dendra_core::proto::hr::HrOp::Plan {
                note: None,
                model: None,
                scope: Some("lead:예약 개발".into()),
            },
        },
    ] {
        assert!(
            matches!(crate::in_turn::rule(&req), crate::in_turn::Rule::Deny(_)),
            "{req:?}"
        );
    }
}

#[test]
fn 바뀐_것이_없으면_기록에도_몽글의_칸에도_남지_않는다() {
    let e = team("바뀐 것 없음");
    policy(&e, "방침 하나");
    let was = std::fs::read_to_string(e.repo.join("company/changes.md")).unwrap_or_default();
    assert_eq!(run(&e, &|_, _| serde_json::json!([])), ["두리"]);
    let log = std::fs::read_to_string(e.repo.join("company/changes.md")).unwrap_or_default();
    assert_eq!(log, was);
    assert!(again::jobs(&e.s, &e.repo).pop().unwrap().closed);
    let desk = crate::desk::view(&e.s).unwrap();
    assert!(desk.starts.is_empty() && desk.jobs.is_empty(), "{desk:?}");
}

#[test]
fn 저장소가_그대로면_다시_훑지_않고_바뀌면_바로_훑는다() {
    let e = team("덜 훑기");
    crate::desk::view(&e.s).unwrap();
    assert!(crate::desk::view(&e.s).unwrap().starts.is_empty());
    append(&e.repo, "company/rules/work.md", "- 새 방침");
    assert_eq!(crate::desk::view(&e.s).unwrap().starts.len(), 1);
}

#[test]
fn 때가_된_수첩의_값을_몽글이_알린다() {
    let e = team("때가 된 값");
    commit(
        &e.repo,
        "company/facts.md",
        "# 수첩\n\n- 마감일: 25일 (2020년 1월부터 20일)\n- 단가: 9만원 (2020년 3월부터 10만원)\n- 환불 기한: 7일 (2999년 1월부터 14일)\n",
    );
    let seen = || crate::desk::view(&e.s).unwrap().turned;
    let t = seen();
    assert_eq!(t.len(), 2, "{t:?}");
    assert_eq!(t[0].line, "마감일: 25일 (2020년 1월부터 20일)");
    assert_eq!((t[0].now.as_str(), t[0].value.as_str()), ("25일", "20일"));
    assert_eq!(t[0].when, "2020년 1월");
    assert!(matches!(
        crate::team::handle(
            &e.s,
            &TeamOp::KeepLine {
                line: t[0].line.clone()
            }
        ),
        Response::Team { .. }
    ));
    assert_eq!(seen().len(), 1);
    commit(
        &e.repo,
        "company/facts.md",
        "# 수첩\n\n- 마감일: 25일 (2020년 1월부터 22일)\n",
    );
    assert_eq!(seen()[0].value, "22일");
}

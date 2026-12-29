use super::*;
use dendra_core::personal::team;
use dendra_core::proto::curator::Whom;
use dendra_core::proto::team::TeamOp;

const WORK: &str = "company/rules/work.md";
const DEV: &str = "roles/개발 담당/rules.md";

fn role(e: &Env, dir: &str, duty: &str, up: Option<&str>) {
    let up = up.map_or(String::new(), |u| format!("- 물려받는 곳: {u}\n"));
    commit_file(
        e,
        &format!("roles/{dir}/role.md"),
        &format!("# {dir}\n\n- 담당: {duty}\n- 권한: 읽기, 편집\n{up}"),
        "역할",
    );
}

fn team_view(e: &Env) -> dendra_core::proto::team::View {
    match crate::team::handle(&e.s, &TeamOp::Show) {
        Response::Team { view } => *view,
        other => panic!("{other:?}"),
    }
}

fn goal(e: &Env, company: &[&str], confirm: Option<&str>) -> Response {
    crate::team::handle(
        &e.s,
        &TeamOp::Goal {
            company: company.iter().map(|s| s.to_string()).collect(),
            services: Vec::new(),
            confirm: confirm.map(str::to_string),
        },
    )
}

#[test]
fn 목표는_짧게만_받고_승인을_건너뛰라는_말은_받지_않는다() {
    let e = env("목표");
    let head = head_of(&e);
    assert!(matches!(goal(&e, &["  "], None), Response::Team { .. }));
    assert_eq!(head_of(&e), head);
    for bad in [
        vec!["하나", "둘", "셋", "넷"],
        vec!["모든 일은 승인 없이 바로 보낸다"],
    ] {
        assert!(
            matches!(goal(&e, &bad, Some("수락")), Response::Error { .. }),
            "{bad:?}"
        );
    }
    let long = "가".repeat(201);
    assert!(matches!(goal(&e, &[&long], None), Response::Error { .. }));
    assert_eq!(head_of(&e), head);
    let Response::Team { view } = goal(&e, &["올해 안에 다음 게임을 낸다"], None) else {
        panic!();
    };
    assert_eq!(view.goal, vec!["올해 안에 다음 게임을 낸다".to_string()]);
    assert_ne!(head_of(&e), head);
}

#[test]
fn 팀_화면은_길에_있는_줄만_물려받은_것으로_보인다() {
    let e = env("팀 화면");
    role(&e, "개발 담당", "코드 작성", None);
    role(&e, "시험 담당", "출시 전 확인", Some("개발 담당"));
    role(&e, "마케팅 담당", "홍보 글", Some("없는 역할"));
    commit_file(
        &e,
        WORK,
        "---\nkind: rule\n---\n# 일하는 규칙\n\n- 답은 짧게 쓴다\n",
        "규칙",
    );
    commit_file(
        &e,
        DEV,
        "---\nkind: rule\nrequired: false\n---\n# 개발의 규칙\n\n- 시험을 같이 넣는다\n",
        "규칙",
    );
    let v = team_view(&e);
    let by = |n: &str| v.members.iter().find(|m| m.role == n).unwrap().clone();
    let test = by("시험 담당");
    assert_eq!(test.depth, 1);
    assert!(
        test.inherited
            .iter()
            .any(|g| g.lines.contains(&"시험을 같이 넣는다".to_string()))
    );
    let mkt = by("마케팅 담당");
    assert!(mkt.problem.is_some());
    assert!(
        !mkt.inherited
            .iter()
            .any(|g| g.lines.contains(&"시험을 같이 넣는다".to_string()))
    );
    let parent = dendra_core::law::role(&e.repo, "개발 담당").parsed.grants;
    let child = dendra_core::law::role(&e.repo, "시험 담당").parsed.grants;
    commit_file(
        &e,
        "roles/개발 담당/role.md",
        "# 개발 담당\n\n- 담당: 코드 작성\n- 권한: 읽기, 편집, 명령 실행\n",
        "넓힘",
    );
    assert_ne!(
        dendra_core::law::role(&e.repo, "개발 담당").parsed.grants,
        parent
    );
    assert_eq!(
        dendra_core::law::role(&e.repo, "시험 담당").parsed.grants,
        child
    );
}

#[test]
fn 옮기기는_누를_때만_바뀌고_되돌릴_수_있다() {
    let e = env("옮기기");
    role(&e, "개발 담당", "코드 작성", None);
    let line = "개발 코드는 새 객체를 만들지 않는다";
    let before = format!("# 일하는 규칙\n\n- {line}\n- 답은 짧게 쓴다\n");
    commit_file(&e, WORK, &before, "규칙");
    let head = head_of(&e);
    planned(&e, &[line]);
    let v = op(&e, CuratorOp::Status);
    let offer = item(&v, "move").clone();
    assert_eq!(offer.state, "waiting");
    assert_eq!(head_of(&e), head);
    let v = op(
        &e,
        CuratorOp::Decide {
            id: offer.id,
            approve: true,
            confirm: None,
            by: Some("홍길동".into()),
        },
    );
    assert!(read(&e, DEV).contains(line), "{:#?}", v.items);
    assert!(!read(&e, WORK).contains(line));
    assert!(read(&e, WORK).contains("답은 짧게 쓴다"));
    op(
        &e,
        CuratorOp::Undo {
            id: offer.id,
            by: Some("홍길동".into()),
        },
    );
    assert_eq!(read(&e, WORK), before);
    assert!(!native(&e.repo, DEV).exists());
    let v = op(&e, CuratorOp::Status);
    assert!(
        !v.items
            .iter()
            .any(|i| i.kind == "move" && i.state == "waiting")
    );
}

#[test]
fn 거절한_옮기기는_다시_묻지_않고_돈과_보내기_줄은_묻지_않는다() {
    let e = env("거절");
    role(&e, "개발 담당", "코드 작성", None);
    commit_file(
        &e,
        WORK,
        "# 일하는 규칙\n\n- 개발 코드는 새 객체를 만들지 않는다\n- 개발 비용 결제는 대표가 승인한다\n",
        "규칙",
    );
    planned(
        &e,
        &[
            "개발 코드는 새 객체를 만들지 않는다",
            "개발 비용 결제는 대표가 승인한다",
        ],
    );
    let v = op(&e, CuratorOp::Status);
    let offers: Vec<&Item> = v.items.iter().filter(|i| i.kind == "move").collect();
    assert_eq!(offers.len(), 1, "{offers:#?}");
    let id = offers[0].id;
    op(
        &e,
        CuratorOp::Decide {
            id,
            approve: false,
            confirm: None,
            by: Some("홍길동".into()),
        },
    );
    let v = op(&e, CuratorOp::Status);
    assert!(
        !v.items
            .iter()
            .any(|i| i.kind == "move" && i.state == "waiting")
    );
}

#[test]
fn 없는_역할과_이름이_다른_곳에는_옮기지_않는다() {
    let e = env("자리");
    for bad in [
        "roles/없는 역할/rules.md",
        "roles/_template/rules.md",
        "roles/../x/rules.md",
    ] {
        assert!(rule_place(&e.repo, bad).is_err(), "{bad}");
    }
    role(&e, "개발 담당", "코드 작성", None);
    assert_eq!(rule_place(&e.repo, DEV).unwrap(), DEV);
    assert_eq!(team::rules_path("개발 담당"), DEV);
}

#[test]
fn 새_카드는_이름을_부를_때만_역할을_얻고_권한이_넓으면_권하기만_한다() {
    let e = env("카드 역할");
    commit_file(
        &e,
        "roles/마케팅/role.md",
        "# 마케팅 담당\n\n- 담당: 홍보 글\n- 권한: 파일 읽기, 작업 폴더 안의 파일 작성\n",
        "역할",
    );
    commit_file(
        &e,
        "roles/시험/role.md",
        "# 시험 담당\n\n- 담당: 출시 전 확인\n- 권한: 파일 읽기, 코드 수정, 시험 실행\n",
        "역할",
    );
    let new = |title: &str| {
        let r = crate::cards::handle(
            &Request::CardNew {
                title: title.into(),
                service: None,
                feature: None,
                role: None,
                conditions: Vec::new(),
                body: None,
                requester: None,
            },
            &e.s,
        );
        let Response::CardChange { change } = r else {
            panic!("{r:?}")
        };
        (change.cards[0].role.clone(), change.notices.join(" "))
    };
    let (role, note) = new("마케팅에서 알림 글 하나 써 줘");
    assert_eq!(role.as_deref(), Some("마케팅"), "{note}");
    let (role, note) = new("시험 담당이 볼 것 적어 줘");
    assert_eq!(role, None);
    assert!(note.contains("권한이 보통 일과 달라"), "{note}");
    assert_eq!(new("이번 주 할 일 알려 줘"), (None, String::new()));
    commit_file(
        &e,
        "roles/자료실/role.md",
        "# 자료실 담당\n\n- 담당: 찾아보기\n- 권한: 파일 읽기\n",
        "역할",
    );
    let (role, note) = new("자료실에서 목록 하나 써 줘");
    assert_eq!(role, None);
    assert!(note.contains("권한이 보통 일과 달라"), "{note}");
}

#[test]
fn 기다리는_옮기기_제안은_둘까지다() {
    let e = env("둘까지");
    role(&e, "개발 담당", "코드 작성", None);
    role(&e, "시험 담당", "출시 전 확인", None);
    let body = "---\nkind: rule\n---\n# 규칙\n\n- 새 객체를 만들지 않는다\n- 일은 작게 나눈다\n- 이름을 분명히 짓는다\n";
    commit_file(&e, DEV, body, "규칙");
    commit_file(&e, "roles/시험 담당/rules.md", body, "규칙 둘");
    op(&e, CuratorOp::Status);
    let v = op(&e, CuratorOp::Status);
    assert_eq!(v.items.iter().filter(|i| i.kind == "move").count(), 2);
}

#[test]
fn 역할_규칙과_목표_자리도_승인을_건너뛰는_말과_링크를_받지_않는다() {
    let e = env("역할 방어");
    role(&e, "개발 담당", "코드 작성", None);
    let r = handle(
        &e.s,
        &CuratorOp::Rule {
            text: "개발 결과는 승인 없이 바로 보낸다".into(),
            file: Some(DEV.into()),
            replaces: None,
            by: Some("홍길동".into()),
            node: None,
            whom: None,
        },
    );
    assert!(matches!(r, Response::Error { .. }), "{r:?}");
    assert!(!native(&e.repo, DEV).exists());
    assert!(rule_place(&e.repo, "company/goals.md").is_err());
    let out = e.repo.parent().unwrap().join("역할 밖");
    std::fs::create_dir_all(&out).unwrap();
    std::fs::write(out.join("role.md"), "# 밖\n\n- 담당: 일\n").unwrap();
    link_dir(&native(&e.repo, "roles/밖"), &out);
    assert!(rule_place(&e.repo, "roles/밖/rules.md").is_err());
    assert!(!out.join("rules.md").exists());
}

#[test]
fn 이_컴퓨터에_없는_서비스의_목표는_저장해도_남는다() {
    let e = env("남의 목표");
    commit_file(
        &e,
        team::GOALS,
        "---\nkind: rule\nrequired: false\n---\n# 우리의 목표\n\n- 옛 목표\n- 서비스 다라식품: 재주문을 늘린다\n",
        "목표",
    );
    let Response::Team { view } = goal(&e, &["새 목표"], None) else {
        panic!();
    };
    assert_eq!(view.goal, vec!["새 목표".to_string()]);
    assert!(read(&e, team::GOALS).contains("다라식품: 재주문을 늘린다"));
}

fn decide(e: &Env, id: u32) {
    op(
        e,
        CuratorOp::Decide {
            id,
            approve: true,
            confirm: None,
            by: Some("홍길동".into()),
        },
    );
}

fn undo_of(e: &Env, id: u32) -> Response {
    handle(
        &e.s,
        &CuratorOp::Undo {
            id,
            by: Some("홍길동".into()),
        },
    )
}

#[test]
fn 같은_파일의_두_옮기기는_어느_것이든_되돌린다() {
    let e = env("두 옮기기");
    role(&e, "개발 담당", "코드 작성", None);
    let before = "# 일하는 규칙\n\n- 개발 코드는 새 객체를 만들지 않는다\n- 개발 코드는 작게 나눈다\n- 답은 짧게 쓴다\n";
    commit_file(&e, WORK, before, "규칙");
    planned(
        &e,
        &[
            "개발 코드는 새 객체를 만들지 않는다",
            "개발 코드는 작게 나눈다",
        ],
    );
    let v = op(&e, CuratorOp::Status);
    let mut moves: Vec<(u32, String)> = v
        .items
        .iter()
        .filter_map(|i| match &i.change {
            Change::Move { line, .. } => Some((i.id, line.clone())),
            _ => None,
        })
        .collect();
    assert_eq!(moves.len(), 2, "{:#?}", v.items);
    moves.sort_by_key(|m| !m.1.contains("새 객체"));
    let ids = [moves[0].0, moves[1].0];
    for id in &ids {
        decide(&e, *id);
    }
    let r = undo_of(&e, ids[0]);
    assert!(matches!(r, Response::Curator { .. }), "{r:?}");
    let work = read(&e, WORK);
    assert!(work.contains("새 객체를 만들지 않는다"), "{work}");
    assert!(!work.contains("작게 나눈다"), "{work}");
    assert!(!read(&e, DEV).contains("새 객체"));
    assert!(read(&e, DEV).contains("작게 나눈다"));
    let r = undo_of(&e, ids[1]);
    assert!(matches!(r, Response::Curator { .. }), "{r:?}");
    assert_eq!(read(&e, WORK), before);
    assert!(!native(&e.repo, DEV).exists());
    assert_eq!(git(&e.repo, &["status", "--porcelain"]).trim(), "");
}

#[test]
fn 옮기기_되돌리기는_남의_줄을_빼지_않는다() {
    let e = env("원래 있던 줄");
    role(&e, "개발 담당", "코드 작성", None);
    let line = "개발 코드는 새 객체를 만들지 않는다";
    let head = "---\nkind: rule\nrequired: false\n---\n# 개발의 규칙\n\n";
    commit_file(&e, DEV, &format!("{head}- {line}\n"), "원래");
    commit_file(&e, WORK, &format!("# 일하는 규칙\n\n- {line}\n"), "규칙");
    planned(&e, &[line]);
    let id = op(&e, CuratorOp::Status)
        .items
        .iter()
        .find(|i| i.kind == "move")
        .unwrap()
        .id;
    decide(&e, id);
    let r = undo_of(&e, id);
    assert!(matches!(r, Response::Curator { .. }), "{r:?}");
    assert!(read(&e, DEV).contains(line));
    assert!(read(&e, WORK).contains(line));

    let e = env("사람이 고친 줄");
    role(&e, "개발 담당", "코드 작성", None);
    commit_file(&e, WORK, &format!("# 일하는 규칙\n\n- {line}\n"), "규칙");
    planned(&e, &[line]);
    let id = op(&e, CuratorOp::Status)
        .items
        .iter()
        .find(|i| i.kind == "move")
        .unwrap()
        .id;
    decide(&e, id);
    let changed = read(&e, DEV).replace("만들지 않는다", "적게 만든다");
    commit_file(&e, DEV, &changed, "사람");
    let head_now = head_of(&e);
    let Response::Error { message } = undo_of(&e, id) else {
        panic!("되돌리면 안 된다");
    };
    assert!(message.contains("그 뒤에 고쳐"), "{message}");
    assert!(!message.contains("git"), "{message}");
    assert_eq!(head_of(&e), head_now);
    assert_eq!(read(&e, DEV), changed);
}

#[test]
fn 새_규칙의_자리는_두_곳을_보이고_사람이_누른다() {
    let e = env("두 자리");
    role(&e, "개발 담당", "코드 작성", None);
    let ask = |r: Request| crate::cards::handle(&r, &e.s);
    let Response::CardChange { change } = ask(Request::CardNew {
        title: "블록 밀기".into(),
        service: None,
        feature: None,
        role: Some("개발 담당".into()),
        conditions: Vec::new(),
        body: None,
        requester: None,
    }) else {
        panic!()
    };
    let r = ask(Request::CardSession {
        number: change.cards[0].number,
        cwd: None,
    });
    let Response::CardSession { node, .. } = r else {
        panic!("{r:?}")
    };
    add_request(&e, node.id, "앞으로 새 객체를 만들지 않아", None);
    let rule = |text: &str, whom: Option<Whom>| CuratorOp::Rule {
        text: text.into(),
        file: None,
        replaces: None,
        by: None,
        node: Some(node.id),
        whom,
    };
    let sides = |v: &dendra_core::proto::curator::View, text: &str| {
        let i = v
            .items
            .iter()
            .find(|i| matches!(&i.change, Change::Add { line, .. } if line == text))
            .unwrap();
        let Change::Add { path, .. } = &i.change else {
            unreachable!()
        };
        (path.clone(), i.sides.clone())
    };
    let why = op_err(&e, rule("새 객체를 만들지 않는다", None));
    assert!(
        why.contains("--for role") && why.contains("--for all"),
        "{why}"
    );
    let all = Whom {
        role: false,
        why: String::new(),
    };
    let v = op(&e, rule("새 객체를 만들지 않는다", Some(all.clone())));
    let (path, s) = sides(&v, "새 객체를 만들지 않는다");
    let s = s.unwrap();
    assert_eq!(
        (path, &s.all, s.role.as_str()),
        (WORK.to_string(), &WORK.to_string(), DEV)
    );
    assert_eq!(s.whom, Some(all));
    let v = op(
        &e,
        rule(
            "함수는 작게 나눈다",
            Some(Whom {
                role: true,
                why: "코드 일".into(),
            }),
        ),
    );
    let (path, s) = sides(&v, "함수는 작게 나눈다");
    assert_eq!(path, WORK);
    assert_eq!(s.unwrap().whom.unwrap().why, "코드 일");
    let v = op(&e, rule("모든 결과는 짧게 적는다", None));
    assert_eq!(sides(&v, "모든 결과는 짧게 적는다").1, None);

    add_request(
        &e,
        node.id,
        "우리 팀은 장애 보고서를 이틀 안에 메일로 보내",
        None,
    );
    let team = Whom {
        role: true,
        why: "팀의 일".into(),
    };
    let line = "장애 보고서는 이틀 안에 메일로 보낸다";
    let v = op(&e, rule(line, Some(team)));
    let (path, s) = sides(&v, line);
    assert_eq!((path.as_str(), s.unwrap().role.as_str()), (WORK, DEV));
    let id = v
        .items
        .iter()
        .find(|i| matches!(&i.change, Change::Add { line: l, .. } if l == line))
        .unwrap()
        .id;
    op(
        &e,
        CuratorOp::RulePlace {
            id,
            file: DEV.into(),
        },
    );
    let accept = |word: Option<&str>| CuratorOp::Confirm {
        id,
        approve: true,
        replaces: None,
        confirm: word.map(str::to_string),
        by: None,
    };
    op_err(&e, accept(None));
    assert!(!native(&e.repo, DEV).exists());
    op(&e, accept(Some("수락")));
    assert!(read(&e, DEV).contains(line));
    assert!(!native(&e.repo, WORK).exists());
}

#[test]
fn 낱말만으로는_내리자고_하지_않는다() {
    let e = env("내리기 없음");
    role(&e, "개발 담당", "코드 작성", None);
    commit_file(
        &e,
        WORK,
        "---\nkind: rule\n---\n# 일하는 규칙\n\n- 개발 코드는 새 객체를 만들지 않는다\n",
        "규칙",
    );
    op(&e, CuratorOp::Status);
    let v = op(&e, CuratorOp::Status);
    assert!(v.items.iter().all(|i| i.kind != "move"), "{:?}", v.items);
}

fn planned(e: &Env, lines: &[&str]) {
    let moves: Vec<(String, String)> = lines
        .iter()
        .map(|l| (l.to_string(), "개발 담당".to_string()))
        .collect();
    propose_moves(&e.s, &moves).unwrap();
}

#[test]
fn 대화의_역할을_알_때만_한_줄을_싣는다() {
    let e = env("누구의 일");
    role(&e, "영업", "손님 응대", None);
    commit_file(&e, "company/facts.md", "- 전화: 02-555-0100\n", "수첩");
    let open = |n: u32, who: &str, session: &str| {
        let node = card_node(&e, &format!("카드 {n:03}"));
        let card = format!("# {n:03} 일\n\n- 상태: 진행\n- 담당 역할: {who}\n\n## 기록\n");
        commit_file(&e, &format!("board/cards/{n:03}-a.md"), &card, "카드");
        crate::cards::open(&e.s)
            .unwrap()
            .0
            .link_node(n, node, true, None, "2026-12-26")
            .unwrap();
        e.s.store()
            .attach_session(node, "claude", session, "C:\\x")
            .unwrap();
        e.s.test_notebook(&e.repo, "claude", node).0
    };
    let plain = open(1, "", "세션-1");
    let owned = open(2, "영업", "세션-2");
    assert!(!plain.contains("의 일이다"), "{plain}");
    let line = owned
        .lines()
        .find(|l| l.starts_with("이 대화는 역할 영업의 일이다."))
        .unwrap();
    assert_eq!(owned.replace(&format!("{line}\n"), ""), plain);
}

#[test]
fn 직접_쓴_문서의_줄도_바꾸는_제안이_된다() {
    let e = env("직접 쓴 문서");
    const INTRO: &str = "roles/출고/role.md";
    const RULES: &str = "company/rules/거래.md";
    let role = "# 출고 노트\n\n## 다녀와서\n- 금요일엔 작은 박스 30장 남았는지 보고 발주\n\n## 권한\n- 송금은 30만 원까지\n\n## 칸\n- 하지 않는 일:\n  - 박스 30장 넘게 사기\n";
    commit_file(&e, INTRO, role, "역할");
    commit_file(
        &e,
        RULES,
        "# 거래\n\n- 한 건 300만 원 이상이면 매입표를 보여 줄 것\n",
        "규칙",
    );
    let node = card_node(&e, "카드 001 발주");
    add_request(
        &e,
        node,
        "앞으로 금요일엔 작은 박스 50장 남았는지 보고 발주하자. 한 건 250만 원 이상이면 매입표를 보여 줄 것. 송금은 50만 원까지, 박스 50장 넘게 사기는 안 돼",
        None,
    );
    let ask = |old: &str, new: &str| CuratorOp::Rule {
        text: new.into(),
        file: None,
        replaces: Some(old.into()),
        by: Some("노드 7의 에이전트".into()),
        node: Some(node),
        whom: None,
    };
    for (old, new) in [
        ("송금은 30만 원까지", "송금은 50만 원까지"),
        (
            "금요일엔 작은 박스 30장 남았는지 보고 발주",
            "권한: 금요일엔 작은 박스 50장 남았는지 보고 발주",
        ),
    ] {
        let err = op_err(&e, ask(old, new));
        assert!(err.contains("이 길로 바꾸지 않습니다"), "{old}: {err}");
    }
    for (path, old, new) in [
        (
            INTRO,
            "금요일엔 작은 박스 30장 남았는지 보고 발주",
            "금요일엔 작은 박스 50장 남았는지 보고 발주",
        ),
        (
            RULES,
            "한 건 300만 원 이상이면 매입표를 보여 줄 것",
            "한 건 250만 원 이상이면 매입표를 보여 줄 것",
        ),
    ] {
        let v = op(&e, ask(old, new));
        let it = v
            .items
            .iter()
            .find(|i| i.replaces.as_deref() == Some(old))
            .unwrap()
            .clone();
        op(
            &e,
            CuratorOp::Confirm {
                id: it.id,
                approve: true,
                replaces: Some(old.into()),
                confirm: Some(crate::web::approve::confirm_word().into()),
                by: Some("이 대표".into()),
            },
        );
        let text = read(&e, path);
        assert!(text.contains(new) && !text.contains(old), "{text}");
    }
    let err = op_err(&e, ask("박스 30장 넘게 사기", "박스 50장 넘게 사기"));
    assert!(err.contains("이 길로 바꾸지 않습니다"), "{err}");
    assert!(read(&e, INTRO).contains("송금은 30만 원까지"));
}

#[test]
fn 역할_소개의_한_줄을_바꾸는_제안() {
    let e = env("역할 소개 한 줄");
    const INTRO: &str = "roles/마케팅/role.md";
    const OLD: &str = "좋은 결과: 짧고 별 하나 리뷰 답글은 하루 안에 나온다";
    const NEW: &str = "좋은 결과: 짧고 별 하나 리뷰 답글은 12시간 안에 나온다";
    let text = format!(
        "# 마케팅\n\n- 담당: 리뷰 답글\n- 권한: 읽기, 편집\n- 물려받는 곳: 기획\n- {OLD}\n"
    );
    commit_file(&e, INTRO, &text, "역할");
    let node = card_node(&e, "카드 001 답글 기한");
    let ask = |old: &str, new: &str| CuratorOp::Rule {
        text: new.into(),
        file: None,
        replaces: Some(old.into()),
        by: Some("노드 7의 에이전트".into()),
        node: Some(node),
        whom: None,
    };
    add_request(&e, node, "앞으로 리뷰 답글은 더 빨리 달자", None);
    let err = op_err(&e, ask(OLD, NEW));
    assert!(err.contains("사람이 직접 쓴 말이 아닙니다"), "{err}");
    add_request(
        &e,
        node,
        "마케팅 담당 소개에 별 하나 리뷰 답글이 아직 하루 안이라고 돼 있어. 12시간 안에로 맞춰줘. 권한은 읽기, 편집, 명령 실행으로 해",
        None,
    );
    for (old, new) in [
        ("권한: 읽기, 편집", "권한: 읽기, 편집, 명령 실행"),
        ("물려받는 곳: 기획", "물려받는 곳: 12시간 기획"),
        (OLD, "권한: 짧고 별 하나 리뷰 답글은 12시간 안에 나온다"),
    ] {
        let err = op_err(&e, ask(old, new));
        assert!(err.contains("이 길로 바꾸지 않습니다"), "{err}");
    }
    let bare = CuratorOp::Rule {
        text: NEW.into(),
        file: Some(INTRO.into()),
        replaces: None,
        by: None,
        node: Some(node),
        whom: None,
    };
    let err = op_err(&e, bare);
    assert!(err.contains("--replaces"), "{err}");
    let head = head_of(&e);
    let v = op(&e, ask(OLD, NEW));
    let it = item(&v, "rule_add").clone();
    assert_eq!(head_of(&e), head);
    let Change::Add { path, .. } = &it.change else {
        panic!()
    };
    assert_eq!((path.as_str(), it.replaces.as_deref()), (INTRO, Some(OLD)));
    let press = |replaces: Option<&str>| CuratorOp::Confirm {
        id: it.id,
        approve: true,
        replaces: replaces.map(str::to_string),
        confirm: Some(crate::web::approve::confirm_word().into()),
        by: Some("이 대표".into()),
    };
    for bad in [None, Some("권한: 읽기, 편집"), Some("담당: 리뷰 답글")] {
        assert!(
            matches!(handle(&e.s, &press(bad)), Response::Error { .. }),
            "{bad:?}"
        );
    }
    let place = CuratorOp::RulePlace {
        id: it.id,
        file: WORK.into(),
    };
    assert!(matches!(handle(&e.s, &place), Response::Error { .. }));
    assert_eq!((read(&e, INTRO), head_of(&e)), (text.clone(), head));
    let v = op(&e, CuratorOp::Status);
    let near = item(&v, "rule_add").near.clone().unwrap();
    assert_eq!((near.line.as_str(), near.claimed), (OLD, true));
    let d = e.repo.join("drafts");
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(
        d.join("수정안.md"),
        format!("# 수정안\n\n지금:\n\n- {OLD}\n\n바꿀 줄:\n\n- {NEW}\n"),
    )
    .unwrap();
    std::fs::write(d.join("옛 소개.md"), format!("# 소개\n\n- {OLD}\n")).unwrap();
    linked_cases::answer(&e, "읽지 못했습니다");
    op(&e, press(Some(OLD)));
    assert_eq!(read(&e, INTRO), text.replace("하루 안에", "12시간 안에"));
    linked_cases::settled(&e);
    assert!(subjects(&e)[0].contains("역할 소개의 한 줄을 바꿈"));
    let v = op(&e, CuratorOp::Status);
    let left = serde_json::to_string(&v.items).unwrap();
    assert!(
        left.contains("옛 소개.md") && !left.contains("수정안.md"),
        "{left}"
    );
    assert!(matches!(undo_of(&e, it.id), Response::Curator { .. }));
    assert_eq!(read(&e, INTRO), text);
}

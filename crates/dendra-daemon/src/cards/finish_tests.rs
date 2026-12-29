use std::path::Path;

use dendra_core::board::State;
use dendra_core::paths;
use dendra_core::proto::{Request, Response};
use dendra_core::store::{NewLedgerEntry, Store};

use crate::session::Sessions;

fn git(dir: &Path, args: &[&str]) -> String {
    dendra_core::git::text_in(dir, args).unwrap()
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let t = to.join(e.file_name());
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &t);
        } else {
            std::fs::copy(e.path(), t).unwrap();
        }
    }
}

pub(crate) fn answer(node: i64, outcome: &str, is_error: bool) -> NewLedgerEntry {
    NewLedgerEntry {
        requested_at: "2026-12-23T00:00:00.000Z".into(),
        request: "문자 하나 써 줘".into(),
        requester: "김 대표".into(),
        node_id: node,
        turn_id: None,
        session_id: Some("S".into()),
        duration_ms: None,
        wall_ms: 1,
        usage: None,
        cost_usd: None,
        cost_base_usd: None,
        cost_base_unread: false,
        files: Vec::new(),
        git_checked: false,
        outcome: outcome.into(),
        is_error,
        result_text: "끝".into(),
        run: Default::default(),
        card_actions: Vec::new(),
    }
}

#[test]
fn 결과를_받은_사람만_한_번에_끝내고_남은_조건과_옛_답은_거절한다() {
    let tmp = crate::scratch::Scratch::new("한 번에 끝내기");
    let root = tmp.to_path_buf();
    let repo = root.join(paths::native(r"회사 자료\지식 저장소"));
    copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("template")
            .join("ko"),
        &repo,
    );
    crate::scratch::git_repo(
        &repo,
        None,
        &[
            ("user.name", "김 대표"),
            ("user.email", "test@example.invalid"),
            ("core.autocrlf", "false"),
        ],
        &[],
        "뼈대",
    );
    let data = root.join(paths::native(r"데이터 폴더\Dendra"));
    std::fs::create_dir_all(&data).unwrap();
    let s = Sessions::new(
        Store::open(&data.join("dendra.db")).unwrap(),
        Box::new(dendra_core::adapter::claude::ClaudeAdapter),
        crate::transcript::Backup::new(data.join("transcripts")),
    )
    .with_data(data.clone());
    let ask = |r: Request| crate::cards::handle(&r, &s);
    ask(Request::KnowledgeConnect {
        path: repo.to_str().unwrap().into(),
        hr_plan: None,
        anyway: false,
    });
    let open_card = |conditions: Vec<String>| -> (u32, i64) {
        let Response::CardChange { change } = ask(Request::CardNew {
            title: "휴강 문자".into(),
            service: None,
            feature: None,
            role: None,
            conditions,
            body: None,
            requester: None,
        }) else {
            panic!()
        };
        let no = change.cards[0].number;
        let Response::CardSession { node, .. } = ask(Request::CardSession {
            number: no,
            cwd: None,
        }) else {
            panic!()
        };
        (no, node.id)
    };
    let card = |no: u32| match ask(Request::CardShow { number: no }) {
        Response::Card { card } => card,
        other => panic!("{other:?}"),
    };
    let refused = |r: Response, why: &str| match r {
        Response::Error { message } => assert!(message.contains(why), "{message}"),
        other => panic!("{other:?}"),
    };
    let finish = |no: u32, node: i64, seen: i64| crate::cards::finish(&s, no, node, seen, None);

    let answered = || crate::cards::answered::view(&s).unwrap()["cards"].clone();
    let (no, node) = open_card(Vec::new());
    refused(finish(no, node, 1), "아직 받은 답이 없어");
    let first = s
        .store()
        .add_ledger(&answer(node, "completed", false))
        .unwrap();
    s.test_running(node, true);
    refused(finish(no, node, first), "일하는 중");
    assert_eq!(
        answered().as_array().unwrap().len(),
        0,
        "도는 중인 일은 답이 온 일이 아니다"
    );
    s.test_running(node, false);
    let row = answered()[0].clone();
    assert_eq!(
        (
            row["number"].as_u64(),
            row["ledger"].as_i64(),
            row["answer"].as_str()
        ),
        (Some(u64::from(no)), Some(first), Some("끝"))
    );
    assert_eq!(row["why"], serde_json::json!([]));
    let failed = s
        .store()
        .add_ledger(&answer(node, "completed", true))
        .unwrap();
    refused(finish(no, node, first), "새 답이 왔습니다");
    refused(finish(no, node, failed), "끝까지 되지 않아");
    refused(finish(no, node + 100, failed), "작업 대화가 아닙니다");
    let c = card(no);
    assert_eq!((c.state, c.conditions.len()), (Some(State::Waiting), 0));

    let ok = s
        .store()
        .add_ledger(&answer(node, "completed", false))
        .unwrap();
    let r = finish(no, node, ok);
    assert!(matches!(r, Response::CardChange { .. }), "{r:?}");
    let c = card(no);
    assert_eq!(c.state, Some(State::Done));
    assert_eq!(c.conditions.len(), 1);
    assert!(c.conditions[0].checked);
    assert_eq!(c.conditions[0].text, "결과를 보고 받았다");
    let log = c.log.join("\n");
    assert!(
        log.contains("완료 조건 1 체크: 결과를 보고 받았다. 확인: 김 대표"),
        "{log}"
    );
    let last = c.log.last().unwrap();
    assert!(
        last.contains("검토 → 완료")
            && last.contains("확인: 김 대표")
            && last.contains("한 번 눌러"),
        "{last}"
    );
    refused(finish(no, node, ok), "한 번에 끝낼 수 없습니다");

    let (no, node) = open_card(vec!["가격이 맞다".into()]);
    let seen = s
        .store()
        .add_ledger(&answer(node, "completed", false))
        .unwrap();
    let before = card(no);
    refused(finish(no, node, seen), "가격이 맞다");
    assert_eq!(card(no).log, before.log);
    assert!(!card(no).conditions[0].checked);
    assert!(
        git(&repo, &["status", "--porcelain", "--", "board"])
            .trim()
            .is_empty()
    );
}

#[test]
fn 커밋하지_않은_코드가_남은_카드는_고르기_전에는_끝내지_않는다() {
    let tmp = crate::scratch::Scratch::new("남은 코드");
    let root = tmp.to_path_buf();
    let repo = root.join(paths::native(r"회사 자료\지식"));
    copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("template")
            .join("ko"),
        &repo,
    );
    let code = root.join(paths::native(r"코드 저장소\앱"));
    std::fs::create_dir_all(&code).unwrap();
    std::fs::write(code.join("app.js"), "1").unwrap();
    std::fs::write(code.join("app.js"), "let a = 1;\n").unwrap();
    for dir in [&repo, &code] {
        crate::scratch::git_repo(
            dir,
            None,
            &[
                ("user.name", "김 대표"),
                ("user.email", "test@example.invalid"),
                ("core.autocrlf", "false"),
            ],
            &[],
            "처음",
        );
    }
    let data = root.join(paths::native(r"데이터 폴더\Dendra"));
    std::fs::create_dir_all(&data).unwrap();
    let s = Sessions::new(
        Store::open(&data.join("dendra.db")).unwrap(),
        Box::new(dendra_core::adapter::claude::ClaudeAdapter),
        crate::transcript::Backup::new(data.join("transcripts")),
    )
    .with_data(data.clone())
    .with_worktrees(data.join("worktrees"));
    let ask = |r: Request| crate::cards::handle(&r, &s);
    ask(Request::KnowledgeConnect {
        path: repo.to_str().unwrap().into(),
        hr_plan: None,
        anyway: false,
    });
    let r = ask(Request::ServiceAdd {
        name: "앱".into(),
        repo: code.to_str().unwrap().into(),
    });
    assert!(!matches!(r, Response::Error { .. }), "{r:?}");
    let open_card = || -> (u32, i64, std::path::PathBuf) {
        let Response::CardChange { change } = ask(Request::CardNew {
            title: "버튼 고치기".into(),
            service: Some("앱".into()),
            feature: None,
            role: None,
            conditions: Vec::new(),
            body: None,
            requester: None,
        }) else {
            panic!()
        };
        let no = change.cards[0].number;
        let r = ask(Request::CardSession {
            number: no,
            cwd: None,
        });
        let Response::CardSession { node, .. } = r else {
            panic!("{r:?}")
        };
        let w = s.store().worktree(node.id).unwrap().unwrap().path;
        (no, node.id, w.into())
    };
    let done = |no: u32| match ask(Request::CardShow { number: no }) {
        Response::Card { card } => card.state == Some(State::Done),
        other => panic!("{other:?}"),
    };

    let (no, node, w) = open_card();
    std::fs::write(w.join("app.js"), "let a = 2;\n").unwrap();
    std::fs::write(w.join("새 파일.js"), "x\n").unwrap();
    std::fs::write(w.join(".env"), "TOKEN=1\n").unwrap();
    let seen = s
        .store()
        .add_ledger(&answer(node, "completed", false))
        .unwrap();
    let files = crate::cards::left_files(&s, no).unwrap();
    assert_eq!(files, [".env", "app.js", "새 파일.js"]);
    let r = crate::cards::finish(&s, no, node, seen, None);
    assert!(matches!(r, Response::Error { .. }) && !done(no), "{r:?}");
    let stale = crate::web::Left {
        commit: true,
        files: vec!["app.js".into()],
    };
    let r = crate::cards::finish(&s, no, node, seen, Some(&stale));
    assert!(matches!(r, Response::Error { .. }) && !done(no), "{r:?}");
    let commit = crate::web::Left {
        commit: true,
        files,
    };
    let r = crate::cards::finish(&s, no, node, seen, Some(&commit));
    assert!(
        matches!(r, Response::CardChange { .. }) && done(no),
        "{r:?}"
    );
    let branch = git(&w, &["branch", "--show-current"]);
    let log = git(&code, &["log", "--format=%an|%s", branch.trim(), "-1"]);
    assert!(log.starts_with("김 대표|카드 001: 버튼 고치기"), "{log}");
    let names = git(&code, &["show", "--name-only", "--format=", branch.trim()]);
    assert!(
        names.contains("app.js") && !names.contains(".env"),
        "{names}"
    );
    assert!(w.join(".env").is_file());

    let (no, node, w) = open_card();
    std::fs::write(w.join("app.js"), "let a = 3;\n").unwrap();
    let seen = s
        .store()
        .add_ledger(&answer(node, "completed", false))
        .unwrap();
    let leave = crate::web::Left {
        commit: false,
        files: Vec::new(),
    };
    let r = crate::cards::finish(&s, no, node, seen, Some(&leave));
    assert!(
        matches!(r, Response::CardChange { .. }) && done(no),
        "{r:?}"
    );
    assert_eq!(
        std::fs::read_to_string(w.join("app.js")).unwrap(),
        "let a = 3;\n"
    );
}

#[test]
fn 끝낸_일의_결과_줄이_카드와_다음_일에_닿는다() {
    let tmp = crate::scratch::Scratch::new("끝낸 일");
    let root = tmp.to_path_buf();
    let repo = root.join(paths::native(r"회사 자료\지식 저장소"));
    copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("template")
            .join("ko"),
        &repo,
    );
    crate::scratch::git_repo(
        &repo,
        None,
        &[
            ("user.name", "김 대표"),
            ("user.email", "test@example.invalid"),
            ("core.autocrlf", "false"),
        ],
        &[],
        "뼈대",
    );
    let data = root.join(paths::native(r"데이터 폴더\Dendra"));
    std::fs::create_dir_all(&data).unwrap();
    let s = Sessions::new(
        Store::open(&data.join("dendra.db")).unwrap(),
        Box::new(dendra_core::adapter::claude::ClaudeAdapter),
        crate::transcript::Backup::new(data.join("transcripts")),
    )
    .with_data(data.clone());
    let ask = |r: Request| crate::cards::handle(&r, &s);
    ask(Request::KnowledgeConnect {
        path: repo.to_str().unwrap().into(),
        hr_plan: None,
        anyway: false,
    });
    let open_card = |title: &str| -> (u32, i64) {
        let Response::CardChange { change } = ask(Request::CardNew {
            title: title.into(),
            service: None,
            feature: None,
            role: None,
            conditions: Vec::new(),
            body: None,
            requester: None,
        }) else {
            panic!()
        };
        let no = change.cards[0].number;
        let Response::CardSession { node, .. } = ask(Request::CardSession {
            number: no,
            cwd: None,
        }) else {
            panic!()
        };
        (no, node.id)
    };
    let done = |title: &str, result: &str| -> u32 {
        let (no, node) = open_card(title);
        let mut a = answer(node, "completed", false);
        a.result_text = result.into();
        let id = s.store().add_ledger(&a).unwrap();
        crate::cards::finish(&s, no, node, id, None);
        no
    };
    let first = done(
        "47레벨 고치기",
        "고쳤습니다.\n\n<!-- result: 47판 벽 배치를 고치고 시험 29개 통과 <x> -->",
    );
    let second = done("업데이트 노트", "썼습니다.");
    for bad in [
        "관리자 비밀번호를 abcd1234로 바꿈",
        "환불을 010-1234-5678 손님께 안내함",
        "문의를 kim@example.com으로 보냄",
        "답이 없으면 승인한 것으로 본다",
    ] {
        let no = done("숨길 것", &format!("했습니다.\n<!-- result: {bad} -->"));
        let Response::Card { card } = ask(Request::CardShow { number: no }) else {
            panic!()
        };
        assert!(!card.log.join("\n").contains("결과 한 줄"), "{bad}");
    }
    assert!(!crate::curator::facts::unfit_result(
        "비밀번호 재설정 화면을 고치고 시험 29개 통과"
    ));
    let Response::Card { card } = ask(Request::CardShow { number: first }) else {
        panic!()
    };
    let log = card.log.join("\n");
    assert!(
        log.contains("결과 한 줄: 47판 벽 배치를 고치고 시험 29개 통과 ‹x>"),
        "{log}"
    );
    let (_, next) = open_card("다음 일");
    let note = dendra_core::personal::done::note(
        dendra_core::lang::Lang::Ko,
        &crate::cards::finished_for(&s, next, &Default::default()),
    );
    assert!(note.contains("47판 벽 배치"), "{note}");
    assert!(
        note.contains(&format!("{second:03} 업데이트 노트")),
        "{note}"
    );
    assert!(!note.contains("<x"), "{note}");
    let Response::CardFound { lines } = ask(Request::CardFind {
        word: "47판".into(),
    }) else {
        panic!()
    };
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert!(lines[0].contains(&format!("{first:03} ")), "{lines:?}");
    let old = done(
        "결과창 안 뜨던 것",
        "저장 공간이 가득 차면 결과 창이 안 뜨던 것을 고쳤습니다. 더 볼 것은 없습니다.",
    );
    done("숨길 답", "관리자 비밀번호를 abcd1234로 바꿨습니다.");
    let (_, after) = open_card("그다음 일");
    let note = dendra_core::personal::done::note(
        dendra_core::lang::Lang::Ko,
        &crate::cards::finished_for(&s, after, &Default::default()),
    );
    assert!(
        note.contains("[완료]") && note.contains("결과 창이 안 뜨던 것을 고쳤습니다"),
        "{note}"
    );
    assert!(!note.contains("abcd1234"), "{note}");
    let Response::Card { card } = ask(Request::CardShow { number: old }) else {
        panic!()
    };
    assert!(!card.log.join("\n").contains("결과 한 줄"));
    let find = |word: &str| {
        let Response::CardFound { lines } = ask(Request::CardFind { word: word.into() }) else {
            panic!()
        };
        lines
    };
    let all = find("");
    assert!(all.len() >= 6 && all[0] > all[all.len() - 1], "{all:?}");
    let hit = find("결과창 없는말");
    assert_eq!(hit.len(), 1, "{hit:?}");
    let hit = find("업데이트 47판");
    assert!(hit.len() == 2, "{hit:?}");
    let hit = find("worktree");
    assert!(hit.iter().all(|l| l.contains("[기록: ")), "{hit:?}");

    let (_, kept) = open_card("이어 갈 일");
    let sid = s.store().get_node(kept).unwrap().unwrap();
    let sid = sid.native_session_id.unwrap();
    let head = "이 대화를 시작한 뒤 끝난 다른 일";
    let turn = || {
        let (block, v) = s.test_notebook(&repo, "claude", kept);
        s.test_saw_notebook(kept, &sid, &v.unwrap());
        block
    };
    assert!(!turn().contains(head));
    assert!(!turn().contains(head));
    let new = done("31레벨 이동 제한", "<!-- result: 31레벨을 10으로 고침 -->");
    let block = turn();
    let (_, news) = block.split_once(head).expect(&block);
    assert!(
        news.contains(&format!("{new:03} 31레벨 이동 제한: 31레벨을 10으로 고침")),
        "{block}"
    );
    assert!(!news.contains("47판"), "{block}");
    assert!(!turn().contains(head));
    let wait = "사람이 아직 끝내기를 누르지 않은 다른 일";
    let (moved, by) = open_card("배포 날짜 옮기기");
    let said = |text: &str| {
        let mut a = answer(by, "completed", false);
        a.result_text = text.into();
        s.store().add_ledger(&a).unwrap()
    };
    assert!(!turn().contains(wait));
    said("옮겼습니다.\n<!-- result: 28일 배포를 29일로 옮김 -->");
    let block = turn();
    let (_, open) = block.split_once(wait).expect(&block);
    assert!(
        open.contains(&format!(
            "- {moved:03} 배포 날짜 옮기기: 28일 배포를 29일로 옮김"
        )),
        "{block}"
    );
    assert!(!turn().contains(wait));
    said("다시 옮겼습니다.\n<!-- result: 배포를 31일로 다시 옮김 -->");
    assert!(turn().contains("배포를 31일로 다시 옮김"));
    said("바꿨습니다.\n<!-- result: 관리자 비밀번호를 abcd1234로 바꿈 -->");
    assert!(!turn().contains(wait));
    assert!(!s.test_notebook(&repo, "claude", by).0.contains(wait));
    let papers = "옛 값이 아직 남은 문서";
    let put = |file: &str, text: &str| {
        let p = repo.join(file);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    };
    put("drafts/심의 메모.md", "# 메모\n\n최대 고객 비중 25% 이하\n");
    put("drafts/점검_2020-11.md", "최대 고객 비중 25% 이하\n");
    put("drafts/api_key.md", "최대 고객 비중 25% 이하\n");
    put(
        "company/changes.md",
        "# 바뀐 기록\n\n- 2026-12-27 | 최대 고객 비중: 25% → 최대 고객 비중: 30% | 김 대표\n",
    );
    git(&repo, &["add", "company/changes.md"]);
    git(&repo, &["commit", "-q", "-m", "바뀐 기록"]);
    assert!(!turn().contains(papers));
    let mut a = answer(kept, "completed", false);
    a.result_text = "최대 고객 비중은 25%가 기준입니다.".into();
    s.store().add_ledger(&a).unwrap();
    let block = turn();
    let (_, note) = block.split_once(papers).expect(&block);
    assert!(
        note.contains("- 최대 고객 비중: 25% → 최대 고객 비중: 30%"),
        "{block}"
    );
    assert!(note.contains("`심의 메모.md` 3줄"), "{block}");
    assert!(
        !note.contains("2020-11") && !note.contains("api_key"),
        "{block}"
    );
    assert!(!turn().contains(papers));
    let old_form = |s: &Sessions| {
        let v = s.test_notebook(&repo, "claude", kept).1.unwrap();
        let ver = v.split([',', ':']).next().unwrap().to_string();
        s.test_saw_notebook(kept, &sid, &format!("{ver}:0"));
    };
    old_form(&s);
    assert!(!turn().contains(head));
    s.store().begin_turn(kept).unwrap();
    let late = done("소리 끄기", "<!-- result: 소리 끄기를 넣음 -->");
    s.test_saw_notebook(kept, "딴 세션", "옛판,#0:0");
    assert!(!s.test_notebook(&repo, "claude", kept).0.contains(head));
    s.test_saw_notebook(kept, &sid, &format!("옛판,#0,#{new}:0"));
    s.fold_start(kept, &sid).unwrap();
    let block = s.test_notebook(&repo, "claude", kept).0;
    let all = |n: u32, t: &str| block.matches(&format!("{n:03} {t}")).count();
    assert_eq!(all(late, "소리 끄기"), 1, "{block}");
    let (own, node) = open_card("장애물 그림");
    assert!(
        s.test_notebook(&repo, "claude", node)
            .0
            .contains("소리 끄기")
    );
    let id = s
        .store()
        .add_ledger(&answer(node, "completed", false))
        .unwrap();
    crate::cards::finish(&s, own, node, id, None);
    assert_eq!(crate::cards::titles_of(&s, node), ["장애물 그림"]);
    let block = s.test_notebook(&repo, "claude", node).0;
    assert!(!block.contains(&format!("{own:03} 장애물 그림")), "{block}");
}

#[test]
fn 맡을_역할_없음은_카드에_한_번만_알린다() {
    let tmp = crate::scratch::Scratch::new("맡을 역할 없음");
    let root = tmp.to_path_buf();
    let repo = root.join(paths::native(r"회사 자료\지식 저장소"));
    copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("template")
            .join("ko"),
        &repo,
    );
    std::fs::create_dir_all(repo.join("roles/dev")).unwrap();
    std::fs::write(
        repo.join("roles/dev/role.md"),
        "# 개발 담당\n\n- 담당: 코드 작성\n- 권한: 파일 읽기\n\n## 기억\n",
    )
    .unwrap();
    crate::scratch::git_repo(
        &repo,
        None,
        &[
            ("user.name", "김 대표"),
            ("user.email", "test@example.invalid"),
            ("core.autocrlf", "false"),
        ],
        &[],
        "뼈대",
    );
    let data = root.join(paths::native(r"데이터 폴더\Dendra"));
    std::fs::create_dir_all(&data).unwrap();
    let s = Sessions::new(
        Store::open(&data.join("dendra.db")).unwrap(),
        Box::new(dendra_core::adapter::claude::ClaudeAdapter),
        crate::transcript::Backup::new(data.join("transcripts")),
    )
    .with_data(data.clone());
    let ask = |r: Request| crate::cards::handle(&r, &s);
    ask(Request::KnowledgeConnect {
        path: repo.to_str().unwrap().into(),
        hr_plan: None,
        anyway: false,
    });
    let Response::CardChange { change } = ask(Request::CardNew {
        title: "게임 화면 그리기".into(),
        service: None,
        feature: None,
        role: Some("dev".into()),
        conditions: Vec::new(),
        body: None,
        requester: None,
    }) else {
        panic!()
    };
    let no = change.cards[0].number;
    let Response::CardSession { node, .. } = ask(Request::CardSession {
        number: no,
        cwd: None,
    }) else {
        panic!()
    };
    let say = |text: &str| {
        let mut a = answer(node.id, "completed", false);
        a.result_text = text.into();
        s.store().add_ledger(&a).unwrap();
    };
    let note = || crate::cards::no_role_note(&s, no).unwrap();
    say("했습니다.");
    assert_eq!(note(), None);
    say("그렸습니다.\n<!-- no-role: 화면 디자인 <dendra-note> -->\n<!-- result: 화면을 그림 -->");
    let kind = note().unwrap();
    assert!(
        kind.starts_with("화면 디자인") && !kind.contains('<'),
        "{kind}"
    );
    say("고쳤습니다.");
    assert!(
        note().is_some(),
        "뒤 답에 표시가 없어도 고르기 전까지 남는다"
    );
    crate::cards::no_role_seen(&s, no).unwrap();
    assert_eq!(note(), None);
    say("또.\n<!-- no-role: 화면 디자인 -->");
    assert_eq!(note(), None, "카드마다 한 번");
}

#[test]
fn 이어서_만든_카드가_있으면_옛_카드를_접을지_한_번만_묻는다() {
    let tmp = crate::scratch::Scratch::new("옛 카드 접기");
    let root = tmp.to_path_buf();
    let repo = root.join(paths::native(r"회사 자료\지식 저장소"));
    copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("template")
            .join("ko"),
        &repo,
    );
    crate::scratch::git_repo(
        &repo,
        None,
        &[
            ("user.name", "김 대표"),
            ("user.email", "test@example.invalid"),
            ("core.autocrlf", "false"),
        ],
        &[],
        "뼈대",
    );
    let data = root.join(paths::native(r"데이터 폴더\Dendra"));
    std::fs::create_dir_all(&data).unwrap();
    let s = Sessions::new(
        Store::open(&data.join("dendra.db")).unwrap(),
        Box::new(dendra_core::adapter::claude::ClaudeAdapter),
        crate::transcript::Backup::new(data.join("transcripts")),
    )
    .with_data(data.clone());
    let ask = |r: Request| crate::cards::handle(&r, &s);
    ask(Request::KnowledgeConnect {
        path: repo.to_str().unwrap().into(),
        hr_plan: None,
        anyway: false,
    });
    let new = |title: &str, body: Option<&str>| {
        let Response::CardChange { change } = ask(Request::CardNew {
            title: title.into(),
            service: None,
            feature: None,
            role: None,
            conditions: Vec::new(),
            body: body.map(Into::into),
            requester: None,
        }) else {
            panic!()
        };
        change.cards[0].number
    };
    let pairs = || {
        crate::cards::answered::superseded(&s).unwrap()["pairs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| (p["old"].as_u64().unwrap(), p["new"].as_u64().unwrap()))
            .collect::<Vec<_>>()
    };
    new("휴강 문자", None);
    let other = new("가나포장 견적", None);
    new("휴강 문자", Some("001번 카드를 참고"));
    assert!(pairs().is_empty());
    let next = new("가나포장 견적 이어서", None);
    let pointed = new(
        "다른 제목",
        Some(&format!("앞 카드: {other:03} 가나포장 견적")),
    );
    assert_eq!(
        pairs(),
        vec![
            (u64::from(other), u64::from(next)),
            (u64::from(other), u64::from(pointed))
        ]
    );
    crate::cards::answered::keep(&s, other, next).unwrap();
    assert_eq!(pairs(), vec![(u64::from(other), u64::from(pointed))]);
}

#[test]
fn 접은_카드가_쓴_초안에는_접은_일이라고_적고_지우지_않는다() {
    let tmp = crate::scratch::Scratch::new("접은 초안");
    let root = tmp.to_path_buf();
    let repo = root.join(paths::native(r"회사 자료\지식 저장소"));
    copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("template")
            .join("ko"),
        &repo,
    );
    crate::scratch::git_repo(
        &repo,
        None,
        &[
            ("user.name", "김 대표"),
            ("user.email", "test@example.invalid"),
            ("core.autocrlf", "false"),
        ],
        &[],
        "뼈대",
    );
    let data = root.join(paths::native(r"데이터 폴더\Dendra"));
    std::fs::create_dir_all(&data).unwrap();
    let s = Sessions::new(
        Store::open(&data.join("dendra.db")).unwrap(),
        Box::new(dendra_core::adapter::claude::ClaudeAdapter),
        crate::transcript::Backup::new(data.join("transcripts")),
    )
    .with_data(data.clone());
    let ask = |r: Request| crate::cards::handle(&r, &s);
    ask(Request::KnowledgeConnect {
        path: repo.to_str().unwrap().into(),
        hr_plan: None,
        anyway: false,
    });
    let Response::CardChange { change } = ask(Request::CardNew {
        title: "휴강 문자".into(),
        service: None,
        feature: None,
        role: None,
        conditions: Vec::new(),
        body: None,
        requester: None,
    }) else {
        panic!()
    };
    let no = change.cards[0].number;
    let Response::CardSession { node, .. } = ask(Request::CardSession {
        number: no,
        cwd: None,
    }) else {
        panic!()
    };
    let rel = "drafts/휴강 안내.md";
    let file = repo.join(paths::native(rel));
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "홍길동님께\r\n").unwrap();
    git(&repo, &["add", "drafts"]);
    git(&repo, &["commit", "-qm", "초안"]);
    let mut e = answer(node.id, "completed", false);
    e.files = vec![dendra_core::store::TouchedFile {
        path: rel.into(),
        tool: true,
        git: true,
    }];
    s.store().add_ledger(&e).unwrap();
    let r = ask(Request::CardMove {
        number: no,
        to: "취소".into(),
        by: Some("김 대표".into()),
        reason: Some("그만둠".into()),
        waiting: None,
    });
    assert!(matches!(r, Response::CardChange { .. }), "{r:?}");
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(
        text.starts_with("> 접은 일의 초안입니다(카드 001 취소)"),
        "{text}"
    );
    assert!(text.ends_with("\r\n\r\n홍길동님께\r\n"), "{text:?}");
    assert!(
        dendra_core::worktree::uncommitted(&repo)
            .unwrap()
            .is_empty()
    );
}

fn company(name: &str) -> (crate::scratch::Scratch, std::path::PathBuf, Sessions) {
    let tmp = crate::scratch::Scratch::new(name);
    let root = tmp.to_path_buf();
    let repo = root.join(paths::native(r"회사 자료\지식 저장소"));
    copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("template")
            .join("ko"),
        &repo,
    );
    crate::scratch::git_repo(
        &repo,
        None,
        &[
            ("user.name", "김 대표"),
            ("user.email", "test@example.invalid"),
            ("core.autocrlf", "false"),
        ],
        &[],
        "뼈대",
    );
    let data = root.join(paths::native(r"데이터 폴더\Dendra"));
    std::fs::create_dir_all(&data).unwrap();
    let s = Sessions::new(
        Store::open(&data.join("dendra.db")).unwrap(),
        Box::new(dendra_core::adapter::claude::ClaudeAdapter),
        crate::transcript::Backup::new(data.join("transcripts")),
    )
    .with_data(data.clone());
    crate::cards::handle(
        &Request::KnowledgeConnect {
            path: repo.to_str().unwrap().into(),
            hr_plan: None,
            anyway: false,
        },
        &s,
    );
    (tmp, repo, s)
}

fn open_card(s: &Sessions, title: &str) -> (u32, i64) {
    let Response::CardChange { change } = crate::cards::handle(
        &Request::CardNew {
            title: title.into(),
            service: None,
            feature: None,
            role: None,
            conditions: Vec::new(),
            body: None,
            requester: None,
        },
        s,
    ) else {
        panic!()
    };
    let no = change.cards[0].number;
    let Response::CardSession { node, .. } = crate::cards::handle(
        &Request::CardSession {
            number: no,
            cwd: None,
        },
        s,
    ) else {
        panic!()
    };
    (no, node.id)
}

#[test]
fn 서비스는_시작_전_카드만_바꾸고_시작한_카드는_까닭을_말한다() {
    let (_tmp, repo, s) = company("서비스 바꾸기");
    let code = repo.parent().unwrap().join("가게 앱");
    std::fs::create_dir_all(&code).unwrap();
    std::fs::write(code.join("app.js"), "1").unwrap();
    crate::scratch::git_repo(
        &code,
        None,
        &[("user.name", "a"), ("user.email", "a@example.invalid")],
        &[],
        "처음",
    );
    let added = crate::cards::handle(
        &Request::ServiceAdd {
            name: "shop".into(),
            repo: code.to_str().unwrap().into(),
        },
        &s,
    );
    assert!(!matches!(added, Response::Error { .. }), "{added:?}");
    let Response::CardChange { change } = crate::cards::handle(
        &Request::CardNew {
            title: "버튼 버그".into(),
            service: None,
            feature: None,
            role: None,
            conditions: Vec::new(),
            body: None,
            requester: None,
        },
        &s,
    ) else {
        panic!()
    };
    let no = change.cards[0].number;
    let r = crate::cards::service::set(&s, no, "없는서비스");
    assert!(matches!(r, Response::Error { .. }), "{r:?}");
    let Response::CardChange { change } = crate::cards::service::set(&s, no, "shop") else {
        panic!()
    };
    assert_eq!(change.cards[0].service.as_deref(), Some("shop"));
    let (started, _) = open_card(&s, "이미 연 일");
    match crate::cards::service::set(&s, started, "shop") {
        Response::Error { message } => assert!(message.contains("이어서 새 카드로"), "{message}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn 이_대화가_쓴_작업_폴더의_스크립트만_보이고_바뀌면_알린다() {
    let (_tmp, repo, s) = company("스크립트 보기");
    let (_, node) = open_card(&s, "화면 찍기");
    let dir = repo.join("작업 폴더");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("shot.mjs"), "console.log('a')").unwrap();
    std::fs::write(dir.join("사람.js"), "x").unwrap();
    std::fs::write(dir.join(".env.py"), "TOKEN=1").unwrap();
    std::fs::write(repo.join("밖.sh"), "x").unwrap();
    let wrote: Vec<String> = ["shot.mjs", ".env.py"]
        .map(String::from)
        .into_iter()
        .chain([repo.join("밖.sh").to_string_lossy().into_owned()])
        .collect();
    let input = serde_json::json!({ "command": "node shot.mjs && node 사람.js; python .env.py; sh ../밖.sh" });
    let mut seen = crate::script_peek::peek(&s, node, "Bash", &input, &dir, &wrote);
    let shown: Vec<_> = seen
        .iter()
        .map(|x| (x.script.name.as_str(), x.script.text.as_deref()))
        .collect();
    assert_eq!(shown, [("shot.mjs", Some("console.log('a')"))]);
    assert!(!crate::script_peek::changed(&mut seen));
    std::fs::write(dir.join("shot.mjs"), "console.log('b')").unwrap();
    assert!(crate::script_peek::changed(&mut seen));
    assert_eq!(seen[0].script.text.as_deref(), Some("console.log('b')"));
    assert!(!crate::script_peek::changed(&mut seen));
}

#[test]
fn a_carried_on_cards_draft_is_not_marked() {
    let (_tmp, repo, s) = company("이어받은 초안");
    let (old, node) = open_card(&s, "휴강 문자");
    let rel = "drafts/휴강 안내.md";
    let file = repo.join(paths::native(rel));
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "홍길동님께\n").unwrap();
    let mut e = answer(node, "completed", false);
    e.files = vec![dendra_core::store::TouchedFile {
        path: rel.into(),
        tool: true,
        git: true,
    }];
    s.store().add_ledger(&e).unwrap();
    open_card(&s, "휴강 문자 이어서");
    let r = crate::cards::handle(
        &Request::CardMove {
            number: old,
            to: "취소".into(),
            by: Some("김 대표".into()),
            reason: Some("이어받음".into()),
            waiting: None,
        },
        &s,
    );
    assert!(matches!(r, Response::CardChange { .. }), "{r:?}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "홍길동님께\n");
}

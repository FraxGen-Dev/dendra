use std::path::{Path, PathBuf};
use std::process::Command;

use super::*;

struct Temp(PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        crate::scratch::clean(&self.0);
    }
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        let p = e.path();
        if e.file_type().unwrap().is_dir() {
            copy_dir(&p, &to.join(e.file_name()));
        } else {
            std::fs::copy(&p, to.join(e.file_name())).unwrap();
        }
    }
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(["-c", "core.quotepath=false"])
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

fn fake_repo(name: &str) -> (Temp, PathBuf) {
    let n = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let top = std::env::temp_dir().join(format!(
        "dendra 시험 보드 {name} {}-{n}",
        std::process::id()
    ));
    let root = top.join(crate::paths::native(r"회사 자료\지식 저장소"));
    let template = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("template")
        .join("ko");
    copy_dir(&template, &root);
    git(&root, &["init", "-q"]);
    git(&root, &["config", "user.name", "시험 사용자"]);
    git(&root, &["config", "user.email", "test@example.invalid"]);
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-q", "-m", "뼈대"]);
    (Temp(top), root)
}

const TODAY: &str = "2026-12-13";

fn new_card(title: &str, conditions: &[&str]) -> NewCard {
    NewCard {
        title: title.into(),
        service: Some("결제".into()),
        feature: None,
        role: Some("개발".into()),
        conditions: conditions.iter().map(|c| c.to_string()).collect(),
        body: None,
        requester: "대표".into(),
    }
}

fn mv(to: &str) -> Move {
    Move {
        to: to.into(),
        by: None,
        reason: None,
        waiting: None,
    }
}

fn mv_by(to: &str, by: &str) -> Move {
    Move {
        by: Some(by.into()),
        ..mv(to)
    }
}

fn lineage(id: i64) -> Result<Vec<i64>, String> {
    match id {
        3 => Ok(vec![3]),
        7 => Ok(vec![7, 3]),
        9 => Ok(vec![9]),
        _ => Err(format!("노드 {id}이 없습니다.")),
    }
}

fn head_count(root: &Path) -> usize {
    git(root, &["rev-list", "--count", "HEAD"])
        .trim()
        .parse()
        .unwrap()
}

fn last_commit_files(root: &Path) -> Vec<String> {
    git(root, &["show", "--name-only", "--format=", "HEAD"])
        .lines()
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .collect()
}

fn last_message(root: &Path) -> String {
    git(root, &["log", "-1", "--format=%s"]).trim().to_string()
}

#[test]
fn 칸_밖에_적힌_글도_읽는다() {
    let text = [
        "# 146 새로고침",
        "",
        "- 상태: 진행",
        "- 담당 역할:",
        "전화로 받음",
        "",
        "## 할 일",
        "- 보기",
        "## 완료 조건",
        "- [ ] 된다",
        "12/28 나래: 켜 둔 쪽은 됨",
        "## 가격",
        "- 3만 원",
        "## 기록",
        "- 만들었다",
    ]
    .join("\n");
    let c = read_card(146, "x.md", &Doc::parse(&text), &Tags::default());
    assert!(
        c.notes
            .contains("전화로 받음\n12/28 나래: 켜 둔 쪽은 됨\n## 가격\n- 3만 원"),
        "{}",
        c.notes
    );
    assert!(
        !c.notes.contains("상태") && !c.notes.contains("된다") && !c.notes.contains("만들었다")
    );
    let c = read_card(
        1,
        "x.md",
        &Doc::parse(include_str!(
            "../../../../template/ko/board/card-template.md"
        )),
        &Tags::default(),
    );
    assert_eq!(c.notes, "");
}

#[test]
fn 파일_이름은_이_저장소의_카드와_같은_규칙이다() {
    assert_eq!(slug("보드: 카드"), "보드-카드");
    assert_eq!(slug("Claude 어댑터"), "Claude-어댑터");
    assert_eq!(slug("  a<b>c:d\"e/f\\g|h?i*j  "), "a-b-c-d-e-f-g-h-i-j");
    assert_eq!(slug("끝에 점..."), "끝에-점");
    assert_eq!(slug("::"), "");
    assert_eq!(slug(&"가".repeat(80)).chars().count(), 50);
    assert_eq!(file_name(13, "보드: 카드"), "013-보드-카드.md");
    assert_eq!(file_name(1234, "큰 번호"), "1234-큰-번호.md");
    assert_eq!(file_name(2, "???"), "002.md");
    assert_eq!(number_of("013-보드-카드.md"), Some(13));
    assert_eq!(number_of("013.MD"), Some(13));
    assert_eq!(number_of("013보드.md"), None);
    assert_eq!(number_of("README.md"), None);
    assert_eq!(number_of(".013-x.md.dendra-tmp"), None);
}

#[test]
fn 누구인지를_노드와_사람으로_가른다() {
    for s in ["노드 7", "노드7", "노드:7", "node 7", "Node:7", " 노드 #7 "] {
        assert_eq!(Who::parse(s).unwrap(), Who::Node(7), "{s}");
    }
    assert_eq!(
        Who::parse("  김  대표 ").unwrap(),
        Who::Person("김 대표".into())
    );
    assert_eq!(Who::parse("노드팀").unwrap(), Who::Person("노드팀".into()));
    assert_eq!(
        Who::parse("Nodejs 팀").unwrap(),
        Who::Person("Nodejs 팀".into())
    );
    for s in [
        "node:",
        "노드:",
        "노드",
        "node",
        "노드 #",
        " node : ",
        "node:x",
        "노드 7가",
        "노드:七",
    ] {
        let e = Who::parse(s).unwrap_err();
        assert!(e.contains("노드 번호가 없거나"), "{s}: {e}");
    }
    assert!(Who::parse("가, 나").is_err());
    assert!(Who::parse(" ").is_err());
    assert!(Who::parse("줄\n바꿈").is_err());
}

#[test]
fn 카드를_만들면_파일이_생기고_그_파일만_커밋된다() {
    let (_t, root) = fake_repo("만들기");
    std::fs::write(
        root.join(crate::paths::native(r"company\profile.md")),
        "고치는 중\n",
    )
    .unwrap();
    std::fs::write(root.join("스테이징한 메모.md"), "메모\n").unwrap();
    git(&root, &["add", "스테이징한 메모.md"]);
    let status_before = git(&root, &["status", "--porcelain"]);
    let commits = head_count(&root);

    let b = Board::new(&root);
    let ch = b
        .create(
            &new_card(
                "결제 오류: 환불 \"두 번\"",
                &["환불이 한 번만 된다", "시험이 있다"],
            ),
            TODAY,
        )
        .unwrap();
    assert_eq!(ch.commit_error, None);
    assert!(ch.commit.is_some());
    let c = &ch.cards[0];
    assert_eq!(c.number, 1);
    assert_eq!(c.file, "board/cards/001-결제-오류-환불-두-번.md");
    assert_eq!(head_count(&root), commits + 1);
    assert_eq!(last_message(&root), "카드 001: 만들기");
    assert_eq!(last_commit_files(&root), std::slice::from_ref(&c.file));
    assert_eq!(git(&root, &["status", "--porcelain"]), status_before);

    let text = std::fs::read_to_string(root.join(&c.file))
        .unwrap()
        .replace("\r\n", "\n");
    assert!(
        text.starts_with("# 001 결제 오류: 환불 \"두 번\"\n"),
        "{text}"
    );
    for want in [
        "- 서비스 / 기능: 결제\n",
        "- 요청자: 대표\n",
        "- 상태: 대기 (상태와 옮기는 조건은 `board/flow.md`)\n",
        "- 담당 역할: 개발\n",
        "## 완료 조건\n- [ ] 환불이 한 번만 된다\n- [ ] 시험이 있다\n\n## 기록\n- 2026-12-13: 만들었다. 요청자 대표.\n",
    ] {
        assert!(text.contains(want), "{want:?} 없음:\n{text}");
    }
    assert!(!text.contains("<진행하며"), "{text}");
    assert!(!text.contains("<확인할 수 있는"), "{text}");
    assert!(text.contains("## 할 일\n<>\n"), "{text}");

    let got = b.get(1).unwrap();
    assert_eq!(got.title, "결제 오류: 환불 \"두 번\"");
    assert_eq!(got.service.as_deref(), Some("결제"));
    assert_eq!(got.feature, None);
    assert_eq!(got.requester.as_deref(), Some("대표"));
    assert_eq!(got.role.as_deref(), Some("개발"));
    assert_eq!(got.state, Some(State::Waiting));
    assert_eq!(got.conditions.len(), 2);
    assert!(got.warnings.is_empty(), "{:?}", got.warnings);

    let mut n2 = new_card("두 번째", &[]);
    n2.feature = Some("환불".into());
    n2.role = None;
    let ch = b.create(&n2, TODAY).unwrap();
    let c2 = &ch.cards[0];
    assert_eq!(c2.number, 2);
    assert_eq!(c2.feature.as_deref(), Some("환불"));
    assert!(c2.conditions.is_empty());
    assert_eq!(c2.role, None);
    let text = std::fs::read_to_string(root.join(&c2.file))
        .unwrap()
        .replace("\r\n", "\n");
    assert!(text.contains("- 서비스 / 기능: 결제 / 환불\n"), "{text}");
    assert!(text.contains("- 담당 역할: <>\n"), "{text}");
    assert!(
        text.contains("- [ ] <확인할 수 있는 문장으로 적는다>"),
        "{text}"
    );

    std::fs::remove_file(root.join(TEMPLATE_PATH)).unwrap();
    std::fs::rename(
        root.join("board/cards/002-두-번째.md"),
        root.join("board/cards/010-두-번째.md"),
    )
    .unwrap();
    let ch = b.create(&new_card("틀 없음", &["하나"]), TODAY).unwrap();
    assert_eq!(ch.cards[0].number, 11);
    assert_eq!(ch.cards[0].conditions.len(), 1);

    for bad in [
        new_card(" ", &[]),
        new_card("줄\n바꿈", &[]),
        new_card("조건 줄바꿈", &["가\n나"]),
        NewCard {
            service: Some("가/나".into()),
            ..new_card("빗금", &[])
        },
        NewCard {
            service: None,
            feature: Some("기능만".into()),
            ..new_card("기능만", &[])
        },
    ] {
        b.create(&bad, TODAY).unwrap_err();
    }
    assert_eq!(b.list().unwrap().0.len(), 3);
}

#[test]
fn 흐름_규칙을_어기는_이동은_이유와_함께_거절하고_파일은_그대로다() {
    let (_t, root) = fake_repo("흐름");
    let b = Board::new(&root);
    b.create(&new_card("조건 없음", &[]), TODAY).unwrap();
    b.create(&new_card("조건 둘", &["가", "나"]), TODAY)
        .unwrap();
    let file2 = root.join(&b.get(2).unwrap().file);

    let refused = |n: u32, m: Move, want: &str| {
        let path = root.join(&b.get(n).unwrap().file);
        let before = std::fs::read(&path).unwrap();
        let commits = head_count(&root);
        let e = b.move_card(n, &m, TODAY, &lineage).unwrap_err();
        assert!(e.contains(want), "{want:?} 기대, 실제: {e}");
        assert_eq!(std::fs::read(&path).unwrap(), before);
        assert_eq!(head_count(&root), commits);
    };

    refused(1, mv("진행"), "완료 조건이 없어");
    refused(2, mv("종료"), "종료는 사람이 고르지 않습니다");
    refused(2, mv("검토"), "대기에서 검토로는 옮길 수 없습니다");
    refused(2, mv_by("완료", "대표"), "옮길 수 없습니다");
    refused(2, mv("엉뚱"), "알 수 없는 상태");
    refused(2, mv("대기"), "이미 대기");
    refused(
        2,
        Move {
            waiting: Some("x".into()),
            ..mv("진행")
        },
        "--waiting은 막힘으로",
    );
    refused(2, mv_by("진행", "노드 404"), "노드 404이 없습니다");

    let ch = b.move_card(2, &mv("진행"), TODAY, &lineage).unwrap();
    assert_eq!(ch.cards[0].state, Some(State::Doing));
    assert_eq!(last_message(&root), "카드 002: 대기 → 진행");

    refused(2, mv_by("검토", "노드 3"), "2개 중 2개가 체크되지 않아");
    b.check(2, 1, true, TODAY).unwrap();
    assert_eq!(last_message(&root), "카드 002: 완료 조건 1 체크");
    refused(2, mv_by("검토", "노드 3"), "2개 중 1개가 체크되지 않아");
    b.check(2, 2, true, TODAY).unwrap();
    assert!(b.check(2, 2, true, TODAY).unwrap_err().contains("이미"));
    assert!(
        b.check(2, 3, true, TODAY)
            .unwrap_err()
            .contains("1부터 2까지")
    );
    assert!(b.check(2, 0, true, TODAY).is_err());
    refused(2, mv("검토"), "누가 작업했는지 기록이 없습니다");
    let ch = b
        .move_card(2, &mv_by("검토", "노드 3"), TODAY, &lineage)
        .unwrap();
    assert_eq!(ch.cards[0].workers, ["노드 3"]);

    refused(2, mv("완료"), "확인한 쪽이 필요합니다");
    refused(
        2,
        mv_by("완료", "노드 3"),
        "작업한 쪽이라 완료를 확인할 수 없습니다",
    );
    refused(2, mv_by("완료", "node:3"), "작업한 쪽이라");
    refused(2, mv_by("완료", "노드 7"), "fork한 세션이라");
    let text = std::fs::read_to_string(&file2).unwrap();
    std::fs::write(&file2, text.replace("- [x] 나", "- [ ] 나")).unwrap();
    refused(2, mv_by("완료", "대표"), "체크되지 않은 것이 있어");
    b.check(2, 2, true, TODAY).unwrap();

    let ch = b
        .move_card(2, &mv_by("완료", "노드 9"), TODAY, &lineage)
        .unwrap();
    assert_eq!(ch.cards[0].state, Some(State::Done));
    assert_eq!(last_message(&root), "카드 002: 검토 → 완료");
    let text = std::fs::read_to_string(&file2)
        .unwrap()
        .replace("\r\n", "\n");
    assert!(
        text.contains("- 2026-12-13: 상태 검토 → 완료. 확인: 노드 9(작업한 쪽 노드 3).\n"),
        "{text}"
    );
    assert!(text.contains("- 작업한 쪽: 노드 3\n"), "{text}");

    refused(2, mv("진행"), "닫힌 카드는 다시 열지 않습니다");
    refused(
        2,
        Move {
            reason: Some("x".into()),
            ..mv_by("취소", "대표")
        },
        "닫힌",
    );
    assert!(b.check(2, 1, false, TODAY).unwrap_err().contains("닫힌"));

    b.create(&new_card("막힐 카드", &["가"]), TODAY).unwrap();
    refused(3, mv("막힘"), "기다리는지 적어야");
    refused(
        3,
        Move {
            waiting: Some("  ".into()),
            ..mv("막힘")
        },
        "비어 있습니다",
    );
    b.move_card(
        3,
        &Move {
            waiting: Some("대표의 결제 대행사 계약".into()),
            ..mv("막힘")
        },
        TODAY,
        &lineage,
    )
    .unwrap();
    let c3 = b.get(3).unwrap();
    assert_eq!(c3.state, Some(State::Blocked));
    assert!(
        c3.log
            .last()
            .unwrap()
            .ends_with("상태 대기 → 막힘. 기다림: 대표의 결제 대행사 계약."),
        "{:?}",
        c3.log
    );
    b.move_card(3, &mv_by("진행", "김개발"), TODAY, &lineage)
        .unwrap();
    assert_eq!(b.get(3).unwrap().workers, ["김개발"]);

    refused(3, mv_by("취소", "대표"), "사유가 필요합니다");
    refused(
        3,
        Move {
            reason: Some("필요 없어짐".into()),
            ..mv("취소")
        },
        "승인한 쪽이 필요합니다",
    );
    b.move_card(
        3,
        &Move {
            reason: Some("결제 대행사를 바꾸기로 함".into()),
            ..mv_by("취소", "대표")
        },
        TODAY,
        &lineage,
    )
    .unwrap();
    let c3 = b.get(3).unwrap();
    assert_eq!(c3.state, Some(State::Cancelled));
    assert!(
        c3.log
            .last()
            .unwrap()
            .ends_with("상태 진행 → 취소. 사유: 결제 대행사를 바꾸기로 함. 승인: 대표."),
        "{:?}",
        c3.log
    );
    b.move_card(
        1,
        &Move {
            reason: Some("중복".into()),
            ..mv_by("취소", "대표")
        },
        TODAY,
        &lineage,
    )
    .unwrap();
    assert_eq!(last_message(&root), "카드 001: 대기 → 취소");
}

const HAND: &str = "\u{feff}# 004 손으로 만든 카드\r\n\
\r\n\
사람이 적은 설명 줄. 상태: 이것은 칸이 아니다.\r\n\
- 상태 ：진행   (대표가 손으로 옮김)\r\n\
* 서비스/기능:  결제 / 환불  \r\n\
- 요청자: 김 대표\r\n\
- 단계: 2\r\n\
- 메모: 담당 역할 줄은 일부러 뺐다\r\n\
\r\n\
## 할 일\r\n\
- 상태: 이 줄은 칸이 아니다(첫 ## 뒤)\r\n\
\r\n\
## 완료 조건\r\n\
- [X] 첫 조건\r\n\
* [ ]   둘째 조건: 쌍점 포함  \r\n\
```\r\n\
- [ ] 코드 블록 안이라 조건이 아니다\r\n\
```\r\n\
\x20\x20- [ ] 들여 쓴 조건\r\n\
\r\n\
## 메모\r\n\
덧붙인 절.\r\n\
\r\n\
## 기록\r\n\
- 2026-12-01: 손으로 만들었다.\r\n\
\r\n";

#[test]
fn 손으로_고친_카드도_바르게_읽고_맡은_줄만_고친다() {
    let (_t, root) = fake_repo("손 편집");
    let dir = root.join(CARDS_DIR);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("004-손으로 만든 카드.md");
    std::fs::write(&path, HAND).unwrap();
    std::fs::write(dir.join("005-깨진 파일.md"), [0x31, 0xff, 0xfe, 0x0a]).unwrap();
    std::fs::write(dir.join("README.md"), "카드가 아니다").unwrap();
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-q", "-m", "손 카드"]);

    let b = Board::new(&root);
    let (cards, problems) = b.list().unwrap();
    assert_eq!(cards.len(), 1);
    assert_eq!(problems.len(), 1);
    assert!(problems[0].contains("UTF-8이 아닙니다"), "{problems:?}");
    let c = &cards[0];
    assert_eq!(c.number, 4);
    assert_eq!(c.title, "손으로 만든 카드");
    assert_eq!(c.state, Some(State::Doing));
    assert_eq!(c.state_text, "진행   (대표가 손으로 옮김)");
    assert_eq!(c.service.as_deref(), Some("결제"));
    assert_eq!(c.feature.as_deref(), Some("환불"));
    assert_eq!(c.requester.as_deref(), Some("김 대표"));
    assert_eq!(c.role, None);
    assert_eq!(c.node_id, None);
    assert_eq!(
        c.conditions,
        [
            Condition {
                text: "첫 조건".into(),
                checked: true
            },
            Condition {
                text: "둘째 조건: 쌍점 포함".into(),
                checked: false
            },
            Condition {
                text: "들여 쓴 조건".into(),
                checked: false
            },
        ]
    );
    assert!(c.warnings.is_empty(), "{:?}", c.warnings);
    let full = b.get(4).unwrap();
    assert_eq!(full.log, ["- 2026-12-01: 손으로 만들었다."]);

    b.check(4, 2, true, TODAY).unwrap();
    let want = HAND
        .replace("* [ ]   둘째 조건", "* [x]   둘째 조건")
        .replace(
            "- 2026-12-01: 손으로 만들었다.\r\n",
            "- 2026-12-01: 손으로 만들었다.\r\n- 2026-12-13: 완료 조건 2 체크: 둘째 조건: 쌍점 포함\r\n",
        );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), want);
    b.check(4, 3, true, TODAY).unwrap();

    b.move_card(4, &mv_by("검토", "김 개발"), TODAY, &lineage)
        .unwrap();
    let after = std::fs::read_to_string(&path).unwrap();
    assert!(after.starts_with('\u{feff}'));
    assert!(!after.replace("\r\n", "").contains('\n'), "LF가 섞였다");
    assert!(
        after.contains("- 상태 ：검토   (대표가 손으로 옮김)\r\n"),
        "{after}"
    );
    assert!(
        after
            .contains("- 메모: 담당 역할 줄은 일부러 뺐다\r\n- 작업한 쪽: 김 개발\r\n\r\n## 할 일"),
        "{after}"
    );
    assert!(after.contains("- 상태: 이 줄은 칸이 아니다(첫 ## 뒤)\r\n"));
    assert!(after.ends_with("- 2026-12-13: 상태 진행 → 검토. 작업한 쪽 김 개발.\r\n\r\n"));
    let old: Vec<&str> = HAND.split("\r\n").collect();
    let new: Vec<&str> = after.split("\r\n").collect();
    assert_eq!(new.len(), old.len() + 4);
    let changed: Vec<&&str> = old.iter().filter(|l| !new.contains(l)).collect();
    assert_eq!(
        changed,
        [
            &"- 상태 ：진행   (대표가 손으로 옮김)",
            &"* [ ]   둘째 조건: 쌍점 포함  ",
            &"  - [ ] 들여 쓴 조건"
        ]
    );
    assert_eq!(
        last_commit_files(&root),
        ["board/cards/004-손으로 만든 카드.md"]
    );

    let lf = "# 6 짧은 카드\n- 요청자: 나\n\n## 완료 조건\n- [ ] 가";
    let p6 = dir.join("006.md");
    std::fs::write(&p6, lf).unwrap();
    let c6 = b.get(6).unwrap();
    assert_eq!(c6.title, "짧은 카드");
    assert_eq!(c6.state, None);
    assert!(
        c6.warnings.iter().any(|w| w.contains("상태 줄")),
        "{:?}",
        c6.warnings
    );
    let e = b.move_card(6, &mv("진행"), TODAY, &lineage).unwrap_err();
    assert!(e.contains("상태를 읽을 수 없어"), "{e}");
    b.check(6, 1, true, TODAY).unwrap();
    assert_eq!(
        std::fs::read_to_string(&p6).unwrap(),
        "# 6 짧은 카드\n- 요청자: 나\n\n## 완료 조건\n- [x] 가\n\n## 기록\n- 2026-12-13: 완료 조건 1 체크: 가\n"
    );

    std::fs::write(dir.join("007-다름.md"), "# 070 번호 다름\n- 상태: 대기\n").unwrap();
    let c7 = b.get(7).unwrap();
    assert_eq!(c7.number, 7);
    assert!(
        c7.warnings.iter().any(|w| w.contains("070")),
        "{:?}",
        c7.warnings
    );
    std::fs::write(dir.join("007-둘째.md"), "# 007 둘째\n- 상태: 대기\n").unwrap();
    assert!(b.get(7).unwrap_err().contains("여럿"));
    let (cards, problems) = b.list().unwrap();
    assert_eq!(cards.iter().filter(|c| c.number == 7).count(), 2);
    assert!(problems.iter().any(|p| p.contains("여럿")), "{problems:?}");
}

#[test]
fn 서비스나_기능이_종료되면_열린_카드가_한_커밋에_종료된다() {
    let (_t, root) = fake_repo("종료");
    let b = Board::new(&root);
    let make = |title: &str, service: Option<&str>, feature: Option<&str>| {
        let n = NewCard {
            service: service.map(str::to_string),
            feature: feature.map(str::to_string),
            ..new_card(title, &["가"])
        };
        b.create(&n, TODAY).unwrap().cards[0].number
    };
    let a = make("결제 진행", Some("결제"), None);
    let r1 = make("환불 대기", Some("결제"), Some("환불"));
    let r2 = make("환불 막힘", Some("결제"), Some("환불"));
    let done = make("결제 완료", Some("결제"), None);
    let other = make("배송", Some("배송"), None);
    let lone = make("서비스 없음", None, None);
    b.move_card(a, &mv("진행"), TODAY, &lineage).unwrap();
    b.move_card(
        r2,
        &Move {
            waiting: Some("PG사 답".into()),
            ..mv("막힘")
        },
        TODAY,
        &lineage,
    )
    .unwrap();
    b.move_card(done, &mv("진행"), TODAY, &lineage).unwrap();
    b.check(done, 1, true, TODAY).unwrap();
    b.move_card(done, &mv_by("검토", "노드 3"), TODAY, &lineage)
        .unwrap();
    b.move_card(done, &mv_by("완료", "대표"), TODAY, &lineage)
        .unwrap();
    let commits = head_count(&root);

    let ch = b.end_scope("결제", Some("환불"), "대표", TODAY).unwrap();
    assert_eq!(ch.commit_error, None);
    let nums: Vec<u32> = ch.cards.iter().map(|c| c.number).collect();
    assert_eq!(nums, [r1, r2]);
    assert_eq!(head_count(&root), commits + 1);
    assert_eq!(
        last_message(&root),
        "카드 002, 003: 서비스 결제의 기능 환불 종료를 따라 종료"
    );
    let mut files = last_commit_files(&root);
    files.sort();
    assert_eq!(files, [ch.cards[0].file.clone(), ch.cards[1].file.clone()]);
    let c = b.get(r2).unwrap();
    assert_eq!(c.state, Some(State::Ended));
    assert!(
        c.log.last().unwrap().ends_with(
            "상태 막힘 → 종료. 서비스 결제의 기능 환불의 종료를 따랐다. 원래 상태 막힘. 승인: 대표."
        ),
        "{:?}",
        c.log
    );
    let e = b.move_card(r1, &mv("진행"), TODAY, &lineage).unwrap_err();
    assert!(e.contains("닫힌"), "{e}");

    let ch = b.end_scope("결제", None, "대표", TODAY).unwrap();
    let nums: Vec<u32> = ch.cards.iter().map(|c| c.number).collect();
    assert_eq!(nums, [a]);
    assert_eq!(b.get(a).unwrap().state, Some(State::Ended));
    assert_eq!(b.get(done).unwrap().state, Some(State::Done));
    assert_eq!(b.get(other).unwrap().state, Some(State::Waiting));
    assert_eq!(b.get(lone).unwrap().state, Some(State::Waiting));
    let commits = head_count(&root);
    let ch = b.end_scope("결제", None, "대표", TODAY).unwrap();
    assert!(ch.cards.is_empty() && ch.commit.is_none());
    assert_eq!(head_count(&root), commits);
}

#[test]
fn 커밋하지_못해도_카드_파일은_남고_이유를_알린다() {
    let (_t, root) = fake_repo("커밋 실패");
    let hook = root.join(crate::paths::native(r".git\hooks\pre-commit"));
    std::fs::write(&hook, "#!/bin/sh\necho 훅이 막음 >&2\nexit 1\n").unwrap();
    #[cfg(unix)]
    std::fs::set_permissions(&hook, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let b = Board::new(&root);
    let commits = head_count(&root);
    let ch = b.create(&new_card("막힌 커밋", &["가"]), TODAY).unwrap();
    let e = ch.commit_error.clone().expect("커밋 실패를 알려야 한다");
    assert!(
        e.contains("git commit 실패") && e.contains("훅이 막음"),
        "{e}"
    );
    assert_eq!(ch.commit, None);
    assert_eq!(head_count(&root), commits);
    let path = root.join(&ch.cards[0].file);
    assert!(path.is_file());
    assert_eq!(
        git(&root, &["status", "--porcelain", "--untracked-files=all"]).trim(),
        "?? board/cards/001-막힌-커밋.md"
    );
    let ch = b.move_card(1, &mv("진행"), TODAY, &lineage).unwrap();
    assert!(ch.commit_error.is_some());
    assert_eq!(b.get(1).unwrap().state, Some(State::Doing));
    assert_eq!(git(&root, &["diff", "--cached", "--name-only"]), "");

    std::fs::remove_file(&hook).unwrap();
    let ch = b.check(1, 1, true, TODAY).unwrap();
    assert_eq!(ch.commit_error, None);
    let shown = git(&root, &["show", "HEAD:board/cards/001-막힌-커밋.md"]);
    assert!(
        shown.contains("상태 대기 → 진행") && shown.contains("- [x] 가"),
        "{shown}"
    );
    assert_eq!(git(&root, &["status", "--porcelain"]), "");

    std::fs::write(&hook, "#!/bin/sh\necho 훅이 막음 >&2\nexit 1\n").unwrap();
    #[cfg(unix)]
    std::fs::set_permissions(&hook, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let card = root.join("board/cards/001-막힌-커밋.md");
    let committed = std::fs::read_to_string(&card).unwrap();
    std::fs::write(&card, format!("{committed}사람이 덧붙임\n")).unwrap();
    git(&root, &["add", "board/cards/001-막힌-커밋.md"]);
    let staged = git(
        &root,
        &["ls-files", "--stage", "board/cards/001-막힌-커밋.md"],
    );
    let ch = b.check(1, 1, false, TODAY).unwrap();
    assert!(ch.commit_error.is_some());
    assert_eq!(
        git(
            &root,
            &["ls-files", "--stage", "board/cards/001-막힌-커밋.md"]
        ),
        staged
    );
    assert!(
        std::fs::read_to_string(&card)
            .unwrap()
            .contains("완료 조건 1 체크 풂")
    );
    std::fs::remove_file(&hook).unwrap();
}

#[test]
fn detached_head에서는_커밋하지_않고_알린다() {
    let (_t, root) = fake_repo("detached");
    let b = Board::new(&root);
    b.create(&new_card("브랜치 위", &["가"]), TODAY).unwrap();
    git(&root, &["switch", "-q", "--detach", "HEAD"]);
    let head = git(&root, &["rev-parse", "HEAD"]);
    let ch = b.move_card(1, &mv("진행"), TODAY, &lineage).unwrap();
    let e = ch.commit_error.expect("detached HEAD를 알려야 한다");
    assert!(e.contains("작업 줄기에 있지 않아"), "{e}");
    assert_eq!(git(&root, &["rev-parse", "HEAD"]), head);
    assert_eq!(git(&root, &["diff", "--cached", "--name-only"]), "");
    assert_eq!(b.get(1).unwrap().state, Some(State::Doing));
    git(&root, &["switch", "-q", "-"]);
    let ch = b.check(1, 1, true, TODAY).unwrap();
    assert_eq!(ch.commit_error, None);
    assert_eq!(git(&root, &["status", "--porcelain"]), "");
}

#[test]
fn 종료할_카드를_미리_보여_주고_닫힌_카드에_기록을_더한다() {
    let (_t, root) = fake_repo("종료 미리 보기");
    let b = Board::new(&root);
    b.create(&new_card("열린 카드", &["가"]), TODAY).unwrap();
    b.create(&new_card("닫힐 카드", &["가"]), TODAY).unwrap();
    b.move_card(
        2,
        &Move {
            reason: Some("필요 없음".into()),
            ..mv_by("취소", "대표")
        },
        TODAY,
        &lineage,
    )
    .unwrap();
    let commits = head_count(&root);
    let (scope, cards) = b.end_preview("결제", None).unwrap();
    assert_eq!(scope, "서비스 결제");
    let nums: Vec<u32> = cards.iter().map(|c| c.number).collect();
    assert_eq!(nums, [1]);
    assert!(cards[0].log.is_empty());
    assert_eq!(head_count(&root), commits);
    assert_eq!(git(&root, &["status", "--porcelain"]), "");
    let ch = b.end_scope("결제", None, "대표", TODAY).unwrap();
    let ended: Vec<u32> = ch.cards.iter().map(|c| c.number).collect();
    assert_eq!(ended, nums);

    let ch = b
        .note(2, "worktree를 지웠다: 가.", "worktree 정리", TODAY)
        .unwrap();
    assert_eq!(ch.commit_error, None);
    assert_eq!(last_message(&root), "카드 002: worktree 정리");
    assert!(
        b.get(2)
            .unwrap()
            .log
            .last()
            .unwrap()
            .ends_with("worktree를 지웠다: 가.")
    );
    assert_eq!(b.get(2).unwrap().state, Some(State::Cancelled));
}

#[test]
fn 막힘_기록은_기다리는_것을_줄_끝에_두어_보고가_자르지_않는다() {
    let (_t, root) = fake_repo("막힘 끝");
    let b = Board::new(&root);
    b.create(&new_card("기다림 글", &["가"]), TODAY).unwrap();
    let waiting = "카드사 답. 옮긴 쪽 표시와. 사유: 같은 글이 든 것";
    b.move_card(
        1,
        &Move {
            waiting: Some(waiting.into()),
            reason: Some("급함".into()),
            ..mv_by("막힘", "김개발")
        },
        TODAY,
        &lineage,
    )
    .unwrap();
    let c = b.list_with_log().unwrap().0.remove(0);
    let last = c.log.last().unwrap();
    assert!(
        last.ends_with(&format!("옮긴 쪽 김개발. 사유: 급함. 기다림: {waiting}.")),
        "{last}"
    );
    assert_eq!(c.waiting.as_deref(), Some(waiting));
    b.move_card(1, &mv_by("대기", "김개발"), TODAY, &lineage)
        .unwrap();
    assert_eq!(b.get(1).unwrap().waiting, None);
    let e = crate::report::parse_log_line(last).unwrap();
    assert_eq!(e.waiting.as_deref(), Some(waiting));

    b.create(&new_card("거절", &["가"]), TODAY).unwrap();
    let path = root.join(&b.get(2).unwrap().file);
    let before = std::fs::read(&path).unwrap();
    for m in [
        Move {
            waiting: Some("답".into()),
            reason: Some("기다림: 가짜".into()),
            ..mv("막힘")
        },
        Move {
            waiting: Some("답".into()),
            ..mv_by("막힘", "기다림:사람")
        },
    ] {
        let e = b.move_card(2, &m, TODAY, &lineage).unwrap_err();
        assert!(e.contains("'기다림:'을 쓸 수 없습니다"), "{e}");
    }
    assert_eq!(std::fs::read(&path).unwrap(), before);
}

#[test]
fn 일부만_올리고_실패한_git_add도_색인을_되돌린다() {
    let (_t, root) = fake_repo("일부 add 실패");
    std::fs::write(root.join(".gitignore"), "막힌 폴더/\n").unwrap();
    git(&root, &["add", ".gitignore"]);
    git(&root, &["commit", "-q", "-m", "무시 규칙"]);
    let profile = "company/profile.md";
    let original = std::fs::read_to_string(root.join(profile)).unwrap();
    std::fs::write(
        root.join(profile),
        format!("{original}사람이 스테이징한 줄\n"),
    )
    .unwrap();
    git(&root, &["add", profile]);
    let staged_before = git(&root, &["ls-files", "--stage", "--", profile]);
    std::fs::write(root.join(profile), format!("{original}Dendra가 쓴 줄\n")).unwrap();
    std::fs::create_dir_all(root.join(crate::paths::native(r"roles\새 역할"))).unwrap();
    std::fs::write(
        root.join(crate::paths::native(r"roles\새 역할\role.md")),
        "새 역할\n",
    )
    .unwrap();
    std::fs::create_dir_all(root.join("막힌 폴더")).unwrap();
    std::fs::write(
        root.join(crate::paths::native(r"막힌 폴더\기록.md")),
        "무시됨\n",
    )
    .unwrap();
    let head = git(&root, &["rev-parse", "HEAD"]);

    let paths: Vec<String> = [profile, "roles/새 역할/role.md", "막힌 폴더/기록.md"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let e = git::commit_paths(&root, &paths, "시험: 일부 add 실패").unwrap_err();
    assert!(e.contains("ignored") || e.contains("무시"), "{e}");
    assert!(!e.contains(git::INDEX_NOT_RESTORED), "{e}");
    assert_eq!(git(&root, &["rev-parse", "HEAD"]), head);
    assert_eq!(
        git(&root, &["ls-files", "--stage", "--", profile]),
        staged_before
    );
    assert_eq!(
        git(
            &root,
            &["ls-files", "--stage", "--", "roles/새 역할/role.md"]
        ),
        ""
    );
    assert!(
        std::fs::read_to_string(root.join(profile))
            .unwrap()
            .ends_with("Dendra가 쓴 줄\n")
    );
}

#[test]
fn 지운_파일을_올리고_커밋이_실패해도_색인을_되돌린다() {
    let (_t, root) = fake_repo("지운 파일 커밋 실패");
    let gone = "company/profile.md";
    let staged_before = git(&root, &["ls-files", "--stage", "--", gone]);
    assert!(!staged_before.is_empty());
    std::fs::remove_file(root.join(gone)).unwrap();
    let hook = root.join(crate::paths::native(r".git\hooks\pre-commit"));
    std::fs::write(&hook, "#!/bin/sh\necho 훅이 막음 >&2\nexit 1\n").unwrap();
    #[cfg(unix)]
    std::fs::set_permissions(&hook, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let head = git(&root, &["rev-parse", "HEAD"]);
    let e = git::commit_paths(&root, &[gone.to_string()], "시험: 지움").unwrap_err();
    assert!(e.contains("훅이 막음"), "{e}");
    assert!(!e.contains(git::INDEX_NOT_RESTORED), "{e}");
    assert_eq!(git(&root, &["rev-parse", "HEAD"]), head);
    assert_eq!(
        git(&root, &["ls-files", "--stage", "--", gone]),
        staged_before
    );
}

#[test]
fn 검토_세션을_적고_에이전트의_기록을_남긴다() {
    let (_t, root) = fake_repo("검토 세션");
    let b = Board::new(&root);
    b.create(&new_card("검토 받을 카드", &["가", "나."]), TODAY)
        .unwrap();
    b.move_card(1, &mv("진행"), TODAY, &lineage).unwrap();
    b.link_node(1, 3, true, None, TODAY).unwrap();
    let ch = b.check_as(1, 1, true, TODAY, Some(3)).unwrap();
    assert_eq!(ch.action, "카드 001: 완료 조건 1 체크 (노드 3의 에이전트)");
    b.check_as(1, 2, true, TODAY, Some(3)).unwrap();
    let ch = b
        .move_card_as(1, &mv_by("검토", "노드 3"), TODAY, &lineage, Some(3))
        .unwrap();
    assert_eq!(ch.action, "카드 001: 진행 → 검토 (노드 3의 에이전트)");
    let c = b.get(1).unwrap();
    assert!(
        c.log
            .iter()
            .any(|l| l.ends_with("완료 조건 1 체크: 가. 노드 3의 에이전트가 턴 안에서 했다.")),
        "{:?}",
        c.log
    );
    assert!(
        c.log
            .iter()
            .any(|l| l.ends_with("완료 조건 2 체크: 나. 노드 3의 에이전트가 턴 안에서 했다.")),
        "{:?}",
        c.log
    );
    assert!(
        c.log
            .last()
            .unwrap()
            .ends_with("상태 진행 → 검토. 작업한 쪽 노드 3. 노드 3의 에이전트가 턴 안에서 했다."),
        "{:?}",
        c.log
    );
    assert!(
        b.link_review(1, 3, "x", TODAY)
            .unwrap_err()
            .contains("작업한 쪽")
    );
    let place = r"카드 worktree C:\데이터 폴더\worktrees\결제\001-검토-받을-카드";
    let ch = b.link_review(1, 9, place, TODAY).unwrap();
    assert_eq!(ch.action, "카드 001: 검토 세션 노드 9");
    assert!(ch.commit.is_some());
    let c = b.get(1).unwrap();
    assert_eq!(c.reviewers, [9]);
    assert_eq!(c.workers, ["노드 3"]);
    assert!(c.log.last().unwrap().ends_with(&format!(
        "검토 세션 노드 9을(를) 열었다. 작업 세션을 fork하지 않은 새 세션이다. 작업 폴더: {place}."
    )));
    let text = std::fs::read_to_string(root.join(&c.file)).unwrap();
    assert!(text.contains("- 검토 세션: 노드 9\n") || text.contains("- 검토 세션: 노드 9\r\n"));
    let commits = git(&root, &["rev-list", "--count", "HEAD"]);
    let ch = b.link_review(1, 9, place, TODAY).unwrap();
    assert_eq!(ch.commit, None);
    assert_eq!(git(&root, &["rev-list", "--count", "HEAD"]), commits);
    assert!(b.link_review(1, 12, "가\n나", TODAY).is_err());
    b.move_card(1, &mv_by("완료", "노드 9"), TODAY, &lineage)
        .unwrap();
    assert_eq!(b.get(1).unwrap().state, Some(State::Done));
    assert!(
        b.link_review(1, 12, place, TODAY)
            .unwrap_err()
            .contains("닫힌")
    );
}

#[test]
fn 검토자는_pc_표시와_함께_적는다() {
    let (_t, root) = fake_repo("검토자 PC 표시");
    let here = Board::new(&root).with_pc(Some("0a1b2c3d".into()));
    here.create(&new_card("한글 제목 검토 카드", &["가"]), TODAY)
        .unwrap();
    here.move_card(1, &mv("진행"), TODAY, &lineage).unwrap();
    here.link_node(1, 3, true, None, TODAY).unwrap();
    assert_eq!(
        Board::new(&root)
            .with_pc(Some("x".into()))
            .tags()
            .pc
            .as_deref(),
        None
    );
    here.link_review(1, 9, "x", TODAY).unwrap();
    let c = here.get(1).unwrap();
    assert_eq!(c.reviewers, [9]);
    let text = std::fs::read_to_string(root.join(&c.file)).unwrap();
    assert!(text.contains("- 검토 세션: 노드 9@0a1b2c3d"), "{text}");
    assert!(text.contains("- 노드: 3@0a1b2c3d"), "{text}");
    assert!(text.contains("- 작업한 쪽: 노드 3@0a1b2c3d"), "{text}");
    let there = Board::new(&root).with_pc(Some("ffff0000".into()));
    assert!(there.get(1).unwrap().reviewers.is_empty());
    assert!(Board::new(&root).get(1).unwrap().reviewers.is_empty());
    there.link_review(1, 12, "y", TODAY).unwrap();
    let text = std::fs::read_to_string(root.join(&c.file)).unwrap();
    assert!(
        text.contains("- 검토 세션: 노드 9@0a1b2c3d, 노드 12@ffff0000"),
        "{text}"
    );
    assert_eq!(here.get(1).unwrap().reviewers, [9]);
    assert_eq!(there.get(1).unwrap().reviewers, [12]);
    let old = text.replace("노드 9@0a1b2c3d", "노드 7");
    std::fs::write(root.join(&c.file), old).unwrap();
    git(&root, &["commit", "-qam", "옛 이름표"]);
    here.link_review(1, 20, "z", TODAY).unwrap();
    let text = std::fs::read_to_string(root.join(&c.file)).unwrap();
    assert!(
        text.contains("- 검토 세션: 노드 7, 노드 12@ffff0000, 노드 20@0a1b2c3d"),
        "{text}"
    );
    assert_eq!(here.get(1).unwrap().reviewers, [7, 20]);
}

mod lang_cases;

#[test]
fn 담당_역할을_바꾸면_기록하고_그_카드만_커밋한다() {
    let (_t, root) = fake_repo("역할");
    let b = Board::new(&root);
    let c = b
        .create(&new_card("역할 바꾸기", &["된다"]), TODAY)
        .unwrap();
    assert_eq!(c.cards[0].role.as_deref(), Some("개발"));
    let commits = head_count(&root);

    let ch = b.set_role(1, Some(" 운영 "), "박 대표", TODAY).unwrap();
    assert_eq!(ch.commit_error, None);
    assert_eq!(ch.cards[0].role.as_deref(), Some("운영"));
    assert_eq!(head_count(&root), commits + 1);
    assert_eq!(last_message(&root), "카드 001: 담당 역할 운영");
    assert_eq!(
        last_commit_files(&root),
        std::slice::from_ref(&ch.cards[0].file)
    );
    let log = ch.cards[0].log.join("\n");
    assert!(
        log.contains("담당 역할 바꿈: 개발 → 운영(박 대표)."),
        "{log}"
    );
    assert_eq!(b.get(1).unwrap().role.as_deref(), Some("운영"));

    let same = b.set_role(1, Some("운영"), "박 대표", TODAY).unwrap();
    assert_eq!(same.commit, None);
    assert_eq!(head_count(&root), commits + 1);

    let ch = b.set_role(1, None, "박 대표", TODAY).unwrap();
    assert_eq!(ch.cards[0].role, None);
    assert!(ch.cards[0].log.join("\n").contains("운영 → 없음(박 대표)"));

    assert!(
        b.set_role(1, Some("운영\n- 상태: 완료"), "박 대표", TODAY)
            .is_err()
    );

    b.move_card(
        1,
        &Move {
            reason: Some("필요 없어짐".into()),
            ..mv_by("취소", "박 대표")
        },
        TODAY,
        &lineage,
    )
    .unwrap();
    let err = b.set_role(1, Some("개발"), "박 대표", TODAY).unwrap_err();
    assert!(err.contains("닫힌 상태"), "{err}");
}

#[test]
fn 카드_글을_고치면_같은_조건의_체크는_두고_기록하고_커밋한다() {
    let (_t, root) = fake_repo("글 고치기");
    let b = Board::new(&root);
    b.create(&new_card("견적서 ㄱㄱ", &["가", "나"]), TODAY)
        .unwrap();
    b.check(1, 1, true, TODAY).unwrap();
    let commits = head_count(&root);

    let ch = b
        .edit(
            1,
            Some("손님 견적서 만들기"),
            Some(&["가".to_string(), "다".to_string()]),
            "박 대표",
            TODAY,
        )
        .unwrap();
    assert_eq!(ch.commit_error, None);
    let c = &ch.cards[0];
    assert_eq!(c.title, "손님 견적서 만들기");
    let got: Vec<(&str, bool)> = c
        .conditions
        .iter()
        .map(|x| (x.text.as_str(), x.checked))
        .collect();
    assert_eq!(got, [("가", true), ("다", false)]);
    assert_eq!(head_count(&root), commits + 1);
    assert_eq!(last_message(&root), "카드 001: 카드 글 고침");
    assert_eq!(last_commit_files(&root), std::slice::from_ref(&c.file));
    let log = c.log.join("\n");
    assert!(
        log.contains("제목 고침: 견적서 ㄱㄱ → 손님 견적서 만들기(박 대표)."),
        "{log}"
    );
    assert!(log.contains("완료 조건 고침: 2개(박 대표)."), "{log}");
    assert_eq!(b.get(1).unwrap().file, c.file);
    assert_eq!(b.get(1).unwrap().title, "손님 견적서 만들기");

    let same = b
        .edit(1, Some("손님 견적서 만들기"), None, "박 대표", TODAY)
        .unwrap();
    assert_eq!(same.commit, None);
    assert_eq!(head_count(&root), commits + 1);

    b.create(&new_card("제목만", &[]), TODAY).unwrap();
    assert!(b.get(2).unwrap().conditions.is_empty());
    let ch = b
        .edit(
            2,
            None,
            Some(&["견적서 파일이 있다".to_string()]),
            "수진",
            TODAY,
        )
        .unwrap();
    assert_eq!(ch.cards[0].conditions.len(), 1);
    assert!(!ch.cards[0].conditions[0].checked);
    assert!(
        b.edit(2, Some("가\n- 상태: 완료"), None, "수진", TODAY)
            .is_err()
    );
    assert!(
        b.edit(2, None, Some(&["가\n- [x] 나".to_string()]), "수진", TODAY)
            .is_err()
    );

    b.move_card(
        1,
        &Move {
            reason: Some("필요 없어짐".into()),
            ..mv_by("취소", "박 대표")
        },
        TODAY,
        &lineage,
    )
    .unwrap();
    let err = b
        .edit(1, Some("다른 제목"), None, "박 대표", TODAY)
        .unwrap_err();
    assert!(err.contains("닫힌 상태"), "{err}");
}

#[test]
fn 작업_트리_안의_훅_자리는_커밋에서_돌리지_않는다() {
    let (_t, root) = fake_repo("훅 자리");
    let write_hook = |dir: &Path, text: &str| {
        std::fs::create_dir_all(dir).unwrap();
        let hook = dir.join("pre-commit");
        std::fs::write(&hook, format!("#!/bin/sh\necho {text} >&2\nexit 1\n")).unwrap();
        #[cfg(unix)]
        std::fs::set_permissions(&hook, std::os::unix::fs::PermissionsExt::from_mode(0o755))
            .unwrap();
    };
    write_hook(&root.join("공용 훅"), "작업 트리 훅");
    git(&root, &["config", "core.hooksPath", "공용 훅"]);
    let profile = "company/profile.md";
    let p = root.join(crate::paths::native(r"company\profile.md"));
    std::fs::write(&p, "한 줄 더\n").unwrap();
    assert!(git::hooks_path_override(&root).unwrap().is_some());
    git::commit_paths(&root, &[profile.to_string()], "시험: 훅 자리").unwrap();
    write_hook(
        &root.join(crate::paths::native(r".git\hooks")),
        "기본 자리 훅",
    );
    std::fs::write(&p, "또 한 줄\n").unwrap();
    let e = git::commit_paths(&root, &[profile.to_string()], "시험: 기본 자리").unwrap_err();
    assert!(e.contains("기본 자리 훅"), "{e}");
    std::fs::remove_file(root.join(crate::paths::native(r".git\hooks\pre-commit"))).unwrap();
    let outside = root.parent().unwrap().join("회사 공용 훅");
    write_hook(&outside, "밖의 훅");
    git(
        &root,
        &["config", "core.hooksPath", &outside.to_string_lossy()],
    );
    assert_eq!(git::hooks_path_override(&root).unwrap(), None);
    let e = git::commit_paths(&root, &[profile.to_string()], "시험: 밖").unwrap_err();
    assert!(e.contains("밖의 훅"), "{e}");
    git(&root, &["config", "core.hooksPath", ":(optional)공용 훅"]);
    assert!(git::hooks_path_override(&root).unwrap().is_some());
    git(&root, &["config", "core.hooksPath", "~없는사람/훅"]);
    assert!(git::hooks_path_override(&root).unwrap().is_some());
    std::fs::write(&p, "또또 한 줄\n").unwrap();
    git::commit_paths(&root, &[profile.to_string()], "시험: 풀 수 없음").unwrap();
    let cfg = root.join(crate::paths::native(r".git\config"));
    let text: String = std::fs::read_to_string(&cfg)
        .unwrap()
        .lines()
        .filter(|l| !l.trim_start().to_ascii_lowercase().starts_with("hookspath"))
        .map(|l| format!("{l}\n"))
        .collect();
    std::fs::write(&cfg, text).unwrap();
    assert_eq!(git::hooks_path_override(&root).unwrap(), None);
}

#[test]
fn 훅_자리_값은_git이_푼_대로_본다() {
    let (_t, root) = fake_repo("훅 값 공백 폴더");
    let set = |v: &str| {
        let cfg = root.join(crate::paths::native(r".git\config"));
        let mut text: String = std::fs::read_to_string(&cfg)
            .unwrap()
            .lines()
            .filter(|l| !l.trim_start().to_ascii_lowercase().starts_with("hookspath"))
            .map(|l| format!("{l}\n"))
            .collect();
        text.push_str(&format!(
            "[core]\n\thooksPath = \"{}\"\n",
            v.replace('\\', "\\\\")
        ));
        std::fs::write(&cfg, text).unwrap();
    };
    let expands = |v: &str| {
        set(v);
        std::process::Command::new("git")
            .args(["config", "--type=path", "--get", "core.hooksPath"])
            .current_dir(&root)
            .output()
            .unwrap()
    };
    let out = expands("~/공용 훅");
    assert!(out.status.success());
    assert_eq!(git::hooks_path_override(&root).unwrap(), None);
    std::fs::create_dir_all(root.join("있는 훅")).unwrap();
    assert_eq!(expands(":(optional)없는 훅").status.code(), Some(1));
    assert!(git::hooks_path_override(&root).unwrap().is_some());
    let far = root.parent().unwrap().join("밖의 없는 훅");
    assert_eq!(
        expands(&format!(":(optional){}", far.display()))
            .status
            .code(),
        Some(1)
    );
    assert_eq!(git::hooks_path_override(&root).unwrap(), None);
    for v in ["없는 훅 자리", r".\하위\..\없는 훅", "Company/없는 훅"] {
        set(v);
        assert!(git::hooks_path_override(&root).unwrap().is_some(), "{v}");
    }
    for v in [r"company\..\..\밖의 자리", ".git/없는 훅"] {
        set(v);
        assert_eq!(git::hooks_path_override(&root).unwrap(), None, "{v}");
    }
    assert!(expands(":(optional)있는 훅").status.success());
    assert!(git::hooks_path_override(&root).unwrap().is_some());
    let p = root.join(crate::paths::native(r"company\profile.md"));
    for v in [r"~\공용 훅", "~없는사람/훅"] {
        if expands(v).status.success() {
            continue;
        }
        assert!(git::hooks_path_override(&root).unwrap().is_some(), "{v}");
        std::fs::write(&p, format!("{v}\n")).unwrap();
        git::commit_paths(
            &root,
            &["company/profile.md".to_string()],
            "시험: 풀 수 없는 값",
        )
        .unwrap();
    }
}

#[test]
fn 카드_번호는_상한을_넘지_않는다() {
    assert_eq!(number_of("999999-끝.md"), Some(999_999));
    assert_eq!(number_of("1000000-넘침.md"), None);
    assert_eq!(number_of("4294967296-넘침.md"), None);
    assert_eq!(next_number([1, 7, 3]).unwrap(), 8);
    assert_eq!(next_number([]).unwrap(), 1);
    assert_eq!(next_number([MAX_NUMBER]).unwrap(), 1);
    assert_eq!(next_number([u32::MAX]).unwrap(), 1);
    let chain: Vec<u32> = (0..=999u32)
        .map(|i| i * NUMBER_JUMP)
        .chain([MAX_NUMBER])
        .collect();
    assert!(next_number(chain).is_err());

    let (_t, root) = fake_repo("번호 상한");
    let b = Board::new(&root);
    let dir = root.join(crate::paths::native(CARDS_DIR));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("1000000-넘침.md"), "# 1000000 넘침\n").unwrap();
    assert_eq!(
        b.create(&new_card("첫 카드", &["하나"]), TODAY)
            .unwrap()
            .cards[0]
            .number,
        1
    );
    assert!(!b.numbers().unwrap().contains(&1_000_000));
    std::fs::write(dir.join("999999-끝.md"), "# 999999 끝\n").unwrap();
    assert_eq!(
        b.create(&new_card("이어 갈 카드", &["하나"]), TODAY)
            .unwrap()
            .cards[0]
            .number,
        2
    );
    assert!(
        b.create_at(
            &new_card("정한 번호", &["하나"]),
            TODAY,
            Some(MAX_NUMBER + 1)
        )
        .is_err()
    );
    assert!(
        b.import(MAX_NUMBER + 1, "옮김", "# 옮김\n", None, TODAY)
            .is_err()
    );
}

#[test]
fn 크게_건너뛴_번호는_세지_않는다() {
    assert_eq!(top_number([1, 2, 3, 2000]), 3);
    assert_eq!(next_number([1, 2, 3, 5000, 999_999]).unwrap(), 4);
    assert_eq!(
        next_number([1, 2, 2 + NUMBER_JUMP]).unwrap(),
        3 + NUMBER_JUMP
    );
    assert!(far_jump([1, 2, 3], 3 + NUMBER_JUMP + 1));
    assert!(!far_jump([1, 2, 3], 3 + NUMBER_JUMP));
    assert!(!far_jump([1, 2, 3], 4));
    assert!(far_jump([], 999_999));
    assert!(sync::jump_reason(&[1, 2, 3], 999_999).is_some_and(|r| r.contains("999999")));
    assert_eq!(sync::jump_reason(&[1, 2, 3], 4), None);
    let around: Vec<u32> = (1..=5).chain([1005, 1006]).collect();
    assert_eq!(next_number(around).unwrap(), 1007);
}

#[test]
fn 한_줄_값에서_제어_문자와_글_방향_문자를_뺀다() {
    for c in [
        '\u{202A}', '\u{202E}', '\u{2066}', '\u{2069}', '\u{200E}', '\u{200F}', '\u{061C}',
    ] {
        assert!(is_bidi_control(c), "{:04X}", c as u32);
    }
    assert!(!is_bidi_control('가') && !is_bidi_control('a'));
    assert_eq!(
        one_line("제목", " 결제\u{202E}321 오류\t고침\u{1b}[0m ").unwrap(),
        "결제321 오류 고침 [0m"
    );
    assert!(one_line("제목", "가\n나").is_err());
    assert!(one_line("제목", "가\u{2028}나").is_err());
    assert!(one_line("제목", "가\u{2029}나").is_err());
    assert_eq!(plain_line("가\u{2028}나\u{2029}다"), "가 나 다");
    assert_eq!(plain_name(" 김\u{2028}대표 "), "김 대표");
    assert!(one_line("제목", "\u{202E}\u{2066}").is_err());
    assert_eq!(plain_line("가\r\n나"), "가  나");
    let long = format!("김\u{202E}{}", "가".repeat(200));
    let n = plain_name(&long);
    assert_eq!(n.chars().count(), NAME_MAX);
    assert!(!n.contains('\u{202E}'));
    assert_eq!(plain_name("  이 대표\u{200F} "), "이 대표");

    let (_t, root) = fake_repo("제어 문자");
    let b = Board::new(&root);
    let mut new = new_card("결제\u{202E}오류", &["조건\u{2066}하나\t끝"]);
    new.requester = "김\u{202E} 대표".into();
    let c = b.create(&new, TODAY).unwrap().cards.remove(0);
    assert_eq!(c.title, "결제오류");
    assert_eq!(c.conditions[0].text, "조건하나 끝");
    assert_eq!(c.requester.as_deref(), Some("김 대표"));
    let text = std::fs::read_to_string(b.card_path(&c)).unwrap();
    assert!(
        !text
            .chars()
            .any(|ch| is_bidi_control(ch) || (ch.is_control() && ch != '\n')),
        "{text:?}"
    );
    let e = b
        .edit(
            c.number,
            Some("새\u{202E}제목"),
            Some(&["바뀐\u{1b}조건".to_string()][..]),
            "고친\u{202E}이",
            TODAY,
        )
        .unwrap()
        .cards
        .remove(0);
    assert_eq!(e.title, "새제목");
    assert_eq!(e.conditions[0].text, "바뀐 조건");
}

#[test]
fn 흉내_낸_이_피시_노드_이름표는_이_피시_노드로_읽지_않는다() {
    let (_t, root) = fake_repo("노드 이름표 위조");
    let pc = "3f9a0c12";
    let plain = Board::synced(&root, &root, pc);
    for title in ["진짜 카드", "남의 카드"] {
        plain.create(&new_card(title, &["하나"]), TODAY).unwrap();
    }
    let own = |m: &[(i64, u32)]| {
        let mut o = OwnNodes::new();
        for (id, n) in m {
            o.entry(*id).or_default().insert(*n);
        }
        o
    };
    let mine = Board::synced(&root, &root, pc).with_own_nodes(own(&[]));
    let c1 = mine
        .link_node(1, 7, true, None, TODAY)
        .unwrap()
        .cards
        .remove(0);
    assert_eq!(c1.node_id, Some(7));
    assert_eq!(c1.workers, ["노드 7"]);
    plain.link_node(2, 7, true, None, TODAY).unwrap();
    let text =
        std::fs::read_to_string(root.join("board").join("cards").join("002-남의-카드.md")).unwrap();
    assert!(text.contains(&format!("7@{pc}")), "{text}");
    let checked = Board::synced(&root, &root, pc).with_own_nodes(own(&[(7, 1)]));
    let c2 = checked.get(2).unwrap();
    assert_eq!(c2.node_id, None);
    assert_eq!(c2.node_label.as_deref(), Some("노드 7@?"));
    assert_eq!(c2.workers, ["노드 7@?"]);
    assert_eq!(narrow_node(&c2.workers[0]), Some(7));
    assert_eq!(checked.get(1).unwrap().node_id, Some(7));
    assert_eq!(plain.get(2).unwrap().node_id, Some(7));
    let mut m = mv("진행");
    m.by = Some("노드 9".into());
    let moved = checked
        .move_card(2, &m, TODAY, &|id| Ok(vec![id]))
        .unwrap()
        .cards
        .remove(0);
    assert!(
        moved.workers.contains(&"노드 9".to_string()),
        "{:?}",
        moved.workers
    );
    assert!(
        checked
            .get(2)
            .unwrap()
            .workers
            .contains(&"노드 9".to_string())
    );
}

#[test]
fn 지운_카드의_댓글이_남은_번호는_새_카드에_주지_않는다() {
    let (_t, root) = fake_repo("지운 카드 댓글 번호");
    let b = Board::new(&root);
    b.create(&new_card("하나", &["조건"]), "2026-12-20")
        .unwrap();
    let two = b.create(&new_card("둘", &["조건"]), "2026-12-20").unwrap();
    b.comment(2, "김 대표", "옛 댓글", "2026-12-20T01:02:03Z", "local")
        .unwrap();
    std::fs::remove_file(root.join(crate::paths::native(&two.cards[0].file))).unwrap();
    assert_eq!(b.numbers().unwrap(), [1]);
    std::fs::create_dir_all(root.join(crate::paths::native("board/comments/009"))).unwrap();
    assert_eq!(b.comment_numbers().into_iter().collect::<Vec<_>>(), [2]);
    let three = b.create(&new_card("셋", &["조건"]), "2026-12-20").unwrap();
    assert_eq!(three.cards[0].number, 3);
    assert!(b.comments(3).is_empty());
    for n in ["1000", "2000", "005"] {
        let dir = root.join(crate::paths::native(&format!("board/comments/{n}")));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("20261220T010203Z-aaaaaaaa.md"),
            "- 쓴 사람: 누구\n",
        )
        .unwrap();
    }
    let number = |title: &str| {
        b.create(&new_card(title, &["조건"]), "2026-12-20")
            .unwrap()
            .cards[0]
            .number
    };
    assert_eq!(number("넷"), 4);
    assert_eq!(number("여섯"), 6);
    let far = 6 + NUMBER_JUMP + 1;
    for n in 7..far {
        let dir = root.join(crate::paths::native(&format!("board/comments/{n:03}")));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("20261220T010203Z-aaaaaaaa.md"),
            "- 쓴 사람: 누구\n",
        )
        .unwrap();
    }
    let file = format!("{CARDS_DIR}/{far}-먼 카드.md");
    std::fs::write(
        root.join(crate::paths::native(&file)),
        format!("# {far} 먼 카드\n"),
    )
    .unwrap();
    assert_eq!(top_number(b.numbers().unwrap()), 6);
    assert_eq!(number("먼 카드 다음"), far + 1);
}

#[test]
fn 커밋_작성자는_보드에_준_이름이고_거절될_이름이면_설정의_이름이다() {
    let (_t, root) = fake_repo("커밋 작성자 이름");
    let commit = |name: &str, title: &str| {
        let name = name.to_string();
        let b = Board::new(&root).with_author(std::sync::Arc::new(move || name.clone()));
        let ch = b.create(&new_card(title, &["조건"]), TODAY).unwrap();
        assert!(ch.commit.is_some(), "{:?}", ch.commit_error);
        git(&root, &["log", "-1", "--format=%an|%cn"])
            .trim()
            .to_string()
    };
    assert_eq!(commit("박\u{202E} <팀장>", "하나"), "박 팀장|박 팀장");
    for (i, bad) in ["...", " ,;: ", "<>", "'\"\\", "", "\u{202E}"]
        .iter()
        .enumerate()
    {
        assert_eq!(
            commit(bad, &format!("거절 {i}")),
            "시험 사용자|시험 사용자",
            "{bad:?}"
        );
    }
    for n in ["김철수 Jr.", "\"이 대표\"", ".박, 팀장;"] {
        let got = commit(n, &format!("부호 {}", git_name(n)));
        assert_eq!(got, format!("{0}|{0}", git_name(n)));
    }
    assert_eq!(git(&root, &["config", "user.name"]).trim(), "시험 사용자");
}

#[test]
fn 새_카드의_할_일은_파일에_남고_제목_줄과_울타리는_절을_가르지_않는다() {
    let (_t, root) = fake_repo("할 일");
    let board = Board::new(&root);
    let body = "| 항목 | 값 |\r\n|---|---|\n\ta\tb\n## 완료 조건\n```\n- [x] 가짜";
    let new = NewCard {
        body: Some(body.into()),
        ..new_card("표 정리", &["진짜 조건"])
    };
    let card = board.create(&new, TODAY).unwrap().cards.remove(0);
    let text = std::fs::read_to_string(board.card_path(&card)).unwrap();
    let todo = &text[text.find("## 할 일").unwrap()..text.find("\n## 완료 조건").unwrap()];
    for line in [
        "| 항목 | 값 |",
        "|---|---|",
        "\ta\tb",
        "\\## 완료 조건",
        "\\```",
        "- [x] 가짜",
    ] {
        assert!(todo.contains(line), "{line}: {todo}");
    }
    assert!(!todo.contains("<>"), "{todo}");
    let read = board.get(card.number).unwrap();
    assert_eq!(read.conditions.len(), 1);
    assert_eq!(read.conditions[0].text, "진짜 조건");
    assert!(!read.log.is_empty() && read.warnings.is_empty(), "{read:?}");
}

#[test]
fn 작업한_쪽_이름은_대소문자와_전각과_자모_분해를_접어_견준다() {
    assert_eq!(fold_name("  ＭＩＮＡ\u{3000} Kim\u{200B} "), "mina kim");
    assert_eq!(fold_name("\u{1100}\u{1175}\u{11B7}"), "김");
    let (_t, root) = fake_repo("이름");
    let board = Board::new(&root);
    let n = board
        .create(&new_card("확인", &["한다"]), TODAY)
        .unwrap()
        .cards[0]
        .number;
    let line = |id: i64| lineage(id);
    board
        .move_card(n, &mv_by("진행", "Mina"), TODAY, &line)
        .unwrap();
    board.check(n, 1, true, TODAY).unwrap();
    board
        .move_card(n, &mv_by("검토", "Mina"), TODAY, &line)
        .unwrap();
    for same in ["mina", "MINA", "ｍｉｎａ", " Mina\u{200B}"] {
        let e = board
            .move_card(n, &mv_by("완료", same), TODAY, &line)
            .unwrap_err();
        assert!(e.contains("작업한 쪽"), "{same}: {e}");
    }
    board
        .move_card(n, &mv_by("완료", "Joon"), TODAY, &line)
        .unwrap();
}

#[test]
fn 빈칸과_부호만_다른_이름과_글자_없는_이름과_에이전트_이름은_확인한_사람이_될_수_없다() {
    assert_eq!(person_key("Kim  Mina."), "kimmina");
    assert_eq!(person_key("김 민아"), person_key("김민아"));
    let w = vec!["노드 7@3f9a0c12".to_string()];
    assert!(!is_worker(&w, "노드 7"));
    assert!(!is_worker(&["노드 1".to_string()], "노드 11"));
    let (_t, root) = fake_repo("확인 이름");
    let board = Board::new(&root);
    let n = board
        .create(&new_card("확인", &["한다"]), TODAY)
        .unwrap()
        .cards[0]
        .number;
    let line = |id: i64| lineage(id);
    board
        .move_card(n, &mv_by("진행", "Kim Mina"), TODAY, &line)
        .unwrap();
    for same in ["Kim Mina.", "kimmina", "Kim-Mina"] {
        let e = board
            .check_seen(
                n,
                1,
                true,
                TODAY,
                None,
                None,
                Some(&Who::parse(same).unwrap()),
            )
            .unwrap_err();
        assert!(e.contains("작업한 쪽"), "{same}: {e}");
    }
    board.check(n, 1, true, TODAY).unwrap();
    board
        .move_card(n, &mv_by("검토", "Kim Mina"), TODAY, &line)
        .unwrap();
    for (who, why) in [
        ("Kim Mina.", "작업한 쪽"),
        ("..", "글자가 있어야"),
        ("123", "글자가 있어야"),
        ("claude  CODE", "에이전트 이름"),
        ("Claude", "에이전트 이름"),
        ("Codex.", "에이전트 이름"),
    ] {
        let e = board
            .move_card(n, &mv_by("완료", who), TODAY, &line)
            .unwrap_err();
        assert!(e.contains(why), "{who}: {e}");
    }
    board
        .move_card(n, &mv_by("완료", "Joon"), TODAY, &line)
        .unwrap();
}

#[test]
fn 두_pc가_같은_상태로_옮기면_작업한_쪽이_둘_다_남는다() {
    let (_t, root) = fake_repo("같은 쪽");
    let board = Board::new(&root);
    let n = board
        .create(&new_card("같이", &["한다"]), TODAY)
        .unwrap()
        .cards[0]
        .number;
    let line = |id: i64| lineage(id);
    board
        .move_card(n, &mv_by("진행", "Mina"), TODAY, &line)
        .unwrap();
    let op = sync::Op::Move {
        mv: mv_by("진행", "Joon"),
        from: "대기".into(),
        agent: None,
        lineage: Vec::new(),
    };
    let author = |_: u32| String::new();
    let out = sync::apply(&board, n, &op, TODAY, &author);
    assert!(matches!(out, sync::Outcome::Applied(_)), "{out:?}");
    assert_eq!(board.get(n).unwrap().workers, ["Mina", "Joon"]);
    assert!(matches!(
        sync::apply(&board, n, &op, TODAY, &author),
        sync::Outcome::Same
    ));
    board.check(n, 1, true, TODAY).unwrap();
    board.move_card(n, &mv("검토"), TODAY, &line).unwrap();
    for who in ["Mina", "Joon"] {
        assert!(
            board
                .move_card(n, &mv_by("완료", who), TODAY, &line)
                .is_err(),
            "{who}"
        );
    }
}

#[test]
fn 커밋하지_못한_카드는_수에_남고_다음_쓰기가_다시_커밋한다() {
    let (_t, root) = fake_repo("밀린 기록");
    let board = Board::new(&root);
    let lock = root.join(".git").join("index.lock");
    std::fs::write(&lock, "").unwrap();
    let a = board.create(&new_card("하나", &[]), TODAY).unwrap();
    assert!(a.commit_error.is_some());
    let b = board.create(&new_card("둘", &[]), TODAY).unwrap();
    assert!(b.commit_error.is_some());
    assert_eq!(board.unrecorded(), 2);
    assert_eq!(board.retry_unrecorded(), 2, "잠겨 있는 동안은 남는다");
    std::fs::remove_file(&lock).unwrap();
    let edited = root.join(crate::paths::native(&b.cards[0].file));
    let mut text = std::fs::read_to_string(&edited).unwrap();
    text.push_str("사람이 덧붙인 줄\n");
    std::fs::write(&edited, text).unwrap();
    std::fs::write(root.join("내 메모.txt"), "x").unwrap();
    let c = board.create(&new_card("셋", &[]), TODAY).unwrap();
    assert!(c.commit.is_some(), "{:?}", c.commit_error);
    assert_eq!(board.unrecorded(), 1);
    let status = git(&root, &["status", "--porcelain", "--untracked-files=all"]);
    assert!(!status.contains(&a.cards[0].file), "{status}");
    assert!(status.contains(&b.cards[0].file), "{status}");
    assert!(status.contains("내 메모.txt"), "{status}");
    git(&root, &["add", "-A"]);
    git(&root, &["commit", "-q", "-m", "직접"]);
    assert_eq!(board.retry_unrecorded(), 0);
}

#[test]
fn 주기_작업의_다시_시도는_dendra가_쓴_것만_커밋한다() {
    let (_t, root) = fake_repo("다시 시도");
    let board = Board::new(&root);
    let lock = root.join(".git").join("index.lock");
    std::fs::write(&lock, "").unwrap();
    board.create(&new_card("하나", &[]), TODAY).unwrap();
    std::fs::remove_file(&lock).unwrap();
    std::fs::write(root.join("내 메모.txt"), "x").unwrap();
    let before = head_count(&root);
    assert_eq!(board.retry_unrecorded(), 0);
    assert_eq!(head_count(&root), before + 1);
    assert!(!last_commit_files(&root).iter().any(|f| f.contains("메모")));
}

#[test]
fn 할_일_글은_읽을_때_그대로_돌아온다() {
    let (_t, root) = fake_repo("할 일");
    let board = Board::new(&root);
    let new = NewCard {
        body: Some("둘째 줄\n# 셋째 줄\n\n  넷째".into()),
        ..new_card("첫 줄", &["한다"])
    };
    let n = board.create(&new, TODAY).unwrap().cards[0].number;
    assert_eq!(board.get(n).unwrap().todo, "둘째 줄\n# 셋째 줄\n\n  넷째");
    let n = board
        .create(&new_card("글 없음", &["한다"]), TODAY)
        .unwrap()
        .cards[0]
        .number;
    assert_eq!(board.get(n).unwrap().todo, "");
}

#[test]
fn 표시_없는_옛_노드는_증명될_때만_이_pc의_노드다() {
    let (_t, root) = fake_repo("옛 노드 증명");
    let plain = Board::new(&root);
    plain
        .create(&new_card("결제 화면", &["가"]), TODAY)
        .unwrap();
    plain.link_node(1, 7, true, None, TODAY).unwrap();
    let proof = NodeProof {
        number: 1,
        title: "결제 화면".into(),
        top: true,
        here: false,
        service: Some("결제".into()),
        elsewhere: false,
    };
    let read = |p: Option<NodeProof>| {
        Board::new(&root)
            .with_pc(Some("0a1b2c3d".into()))
            .with_proofs(p.into_iter().map(|p| (7, p)).collect())
            .get(1)
            .unwrap()
    };
    let ok = read(Some(proof.clone()));
    assert_eq!(
        (ok.node_id, &ok.workers[..]),
        (Some(7), &["노드 7".to_string()][..])
    );
    for bad in [
        None,
        Some(NodeProof {
            number: 2,
            here: true,
            ..proof.clone()
        }),
        Some(NodeProof {
            title: "다른 일".into(),
            ..proof.clone()
        }),
        Some(NodeProof {
            service: Some("다른 서비스".into()),
            ..proof.clone()
        }),
        Some(NodeProof {
            service: None,
            ..proof.clone()
        }),
    ] {
        let c = read(bad.clone());
        assert_eq!(c.node_id, None, "{bad:?}");
        assert_eq!(c.workers, ["노드 7@?"], "{bad:?}");
    }
    let outside = NodeProof {
        service: None,
        elsewhere: true,
        ..proof
    };
    assert_eq!(read(Some(outside)).node_id, Some(7));
}

#[test]
fn 본_값과_함께_고치면_남의_바꾸기와_체크가_남는다() {
    let (_t, root) = fake_repo("동시에 고치기");
    let board = Board::new(&root);
    let n = board
        .create(&new_card("주문 안내", &["금요일까지", "사진"]), TODAY)
        .unwrap()
        .cards[0]
        .number;
    let v = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let seen = merge::Seen {
        title: Some("주문 안내".into()),
        conditions: Some(v(&["금요일까지", "사진"])),
    };
    board
        .edit(n, None, Some(&v(&["월요일까지", "사진"])), "남", TODAY)
        .unwrap();
    board.check(n, 2, true, TODAY).unwrap();
    board
        .edit_seen(
            n,
            None,
            Some(&v(&["금요일까지", "사진", "가격"])),
            &seen,
            "나",
            TODAY,
        )
        .unwrap()
        .unwrap();
    let now = |b: &Board| {
        b.get(n)
            .unwrap()
            .conditions
            .iter()
            .map(|c| (c.text.clone(), c.checked))
            .collect::<Vec<_>>()
    };
    let want =
        [("월요일까지", false), ("사진", true), ("가격", false)].map(|(t, c)| (t.to_string(), c));
    assert_eq!(now(&board), want);
    board.edit(n, Some("남의 제목"), None, "남", TODAY).unwrap();
    let before =
        std::fs::read_to_string(root.join(crate::paths::native(&board.get(n).unwrap().file)))
            .unwrap();
    let clash = board
        .edit_seen(
            n,
            Some("내 제목"),
            Some(&v(&["수요일까지", "사진"])),
            &seen,
            "나",
            TODAY,
        )
        .unwrap()
        .unwrap_err();
    assert_eq!(clash.now_title, "남의 제목");
    assert_eq!(clash.now_conditions, v(&["월요일까지", "사진", "가격"]));
    assert_eq!(clash.title, "내 제목");
    assert_eq!(clash.conditions, v(&["수요일까지", "사진", "가격"]));
    let after =
        std::fs::read_to_string(root.join(crate::paths::native(&board.get(n).unwrap().file)))
            .unwrap();
    assert_eq!(before, after);
    let seen = merge::Seen {
        title: Some(clash.now_title),
        conditions: Some(clash.now_conditions),
    };
    board
        .edit_seen(
            n,
            Some(&clash.title),
            Some(&clash.conditions),
            &seen,
            "나",
            TODAY,
        )
        .unwrap()
        .unwrap();
    assert_eq!(board.get(n).unwrap().title, "내 제목");
    assert_eq!(
        now(&board)[..2],
        [
            ("수요일까지".to_string(), false),
            ("사진".to_string(), true)
        ]
    );
}

#[test]
fn 다시_적용할_때_겹치지_않는_것은_둘_다_남는다() {
    let (_t, root) = fake_repo("다시 적용 합치기");
    let board = Board::new(&root);
    let n = board
        .create(&new_card("처음", &["하나", "둘"]), TODAY)
        .unwrap()
        .cards[0]
        .number;
    let v = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let author = |_: u32| "남".to_string();
    let texts = |b: &Board| {
        b.get(n)
            .unwrap()
            .conditions
            .into_iter()
            .map(|c| c.text)
            .collect::<Vec<_>>()
    };
    let edit = |title: &str, conds: &[&str]| sync::Op::Edit {
        title_from: "처음".into(),
        title_to: Some(title.into()),
        conditions_from: v(&["하나", "둘"]),
        conditions_to: Some(v(conds)),
        by: "나".into(),
    };
    board
        .edit(n, None, Some(&v(&["하나-남", "둘"])), "남", TODAY)
        .unwrap();
    let out = sync::apply(
        &board,
        n,
        &edit("내 제목", &["하나", "둘-나"]),
        TODAY,
        &author,
    );
    assert!(matches!(out, sync::Outcome::Applied(_)), "{out:?}");
    assert_eq!(board.get(n).unwrap().title, "내 제목");
    assert_eq!(texts(&board), v(&["하나-남", "둘-나"]));
    let out = sync::apply(
        &board,
        n,
        &edit("또 다른 제목", &["하나-나", "둘"]),
        TODAY,
        &author,
    );
    let sync::Outcome::Dropped(msg) = out else {
        panic!("{out:?}");
    };
    assert!(
        msg.contains("'또 다른 제목'") && msg.contains("'하나-나'"),
        "{msg}"
    );
    assert_eq!(texts(&board), v(&["하나-남", "둘-나"]));
}

#[test]
fn 버려지거나_덮인_글은_남고_알린다() {
    let (_t, root) = fake_repo("잃지 않기");
    let board = Board::new(&root);
    let v = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let author = |_: u32| "남".to_string();
    let n = board
        .create(&new_card("처음", &["하나", "둘"]), TODAY)
        .unwrap()
        .cards[0]
        .number;
    let before = board.get(n).unwrap();
    board.check(n, 1, true, TODAY).unwrap();
    let ticked = board.get(n).unwrap();
    board
        .edit(n, None, Some(&v(&["하나 고침", "둘"])), "남", TODAY)
        .unwrap();
    let after = board.get(n).unwrap();
    let log = after.log.join("\n");
    assert!(log.contains("체크 풀림): '하나' → '하나 고침'"), "{log}");
    let mut mine = sync::Mine::default();
    assert!(sync::overwritten(&ticked, &after, &mine, "남").is_empty());
    mine.add(&sync::Op::Check {
        text: "하나".into(),
        checked: true,
        agent: None,
    });
    let told = sync::overwritten(&ticked, &after, &mine, "남");
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].contains("체크가 풀렸습니다"), "{told:?}");
    assert!(sync::overwritten(&before, &ticked, &mine, "남").is_empty());
    let op = sync::Op::Check {
        text: "하나".into(),
        checked: true,
        agent: None,
    };
    let out = sync::apply(&board, n, &op, TODAY, &author);
    assert!(matches!(out, sync::Outcome::Partial { .. }), "{out:?}");
    assert!(
        board
            .get(n)
            .unwrap()
            .log
            .last()
            .unwrap()
            .contains("체크는 넣지 않았습니다"),
    );
    board
        .move_card(
            n,
            &Move {
                to: "취소".into(),
                by: Some("남".into()),
                reason: Some("그만".into()),
                waiting: None,
            },
            TODAY,
            &|_| Ok(Vec::new()),
        )
        .unwrap();
    let op = sync::Op::Edit {
        title_from: "처음".into(),
        title_to: Some("내 제목".into()),
        conditions_from: v(&["하나", "둘"]),
        conditions_to: Some(v(&["하나", "둘", "셋을 더함"])),
        by: "나".into(),
    };
    let sync::Outcome::Dropped(msg) = sync::apply(&board, n, &op, TODAY, &author) else {
        panic!("버려야 한다");
    };
    for want in ["취소로", "내 제목", "- 하나", "- 둘", "- 셋을 더함"] {
        assert!(msg.contains(want), "{want}: {msg}");
    }
    let draft = op.draft().unwrap();
    assert_eq!(draft.title, "내 제목");
    assert_eq!(draft.conditions, v(&["하나", "둘", "셋을 더함"]));
}

#[test]
fn 겹친_줄마다_누가_바꿨는지_보인다() {
    let (_t, root) = fake_repo("누가 바꿨나");
    let board = Board::new(&root);
    let v = |l: &[&str]| l.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    let n = board
        .create(&new_card("처음", &["하나", "둘", "셋"]), TODAY)
        .unwrap()
        .cards[0]
        .number;
    let seen = merge::Seen {
        title: Some("처음".into()),
        conditions: Some(v(&["하나", "둘", "셋"])),
    };
    git(&root, &["config", "user.name", "민지"]);
    board
        .edit(
            n,
            Some("새 제목"),
            Some(&v(&["하나 민지", "둘", "셋", "넷"])),
            "민지",
            TODAY,
        )
        .unwrap();
    git(&root, &["config", "user.name", "준호"]);
    board
        .edit(n, None, Some(&v(&["하나 민지", "셋", "넷"])), "준호", TODAY)
        .unwrap();
    let clash = board
        .edit_seen(
            n,
            Some("내 제목"),
            Some(&v(&["하나 나", "둘", "셋"])),
            &seen,
            "나",
            TODAY,
        )
        .unwrap()
        .unwrap_err();
    let got: Vec<_> = clash
        .changes
        .iter()
        .map(|c| {
            (
                c.title,
                c.kind,
                c.before.clone().unwrap_or_default(),
                c.after.clone().unwrap_or_default(),
                c.who.clone().unwrap_or_default(),
            )
        })
        .collect();
    use merge::LineKind::{Added, Changed, Removed};
    let want = [
        (true, Changed, "처음", "새 제목", "민지"),
        (false, Changed, "하나", "하나 민지", "민지"),
        (false, Removed, "둘", "", "준호"),
        (false, Added, "", "넷", "민지"),
    ]
    .map(|(t, k, a, b, w)| (t, k, a.to_string(), b.to_string(), w.to_string()));
    assert_eq!(got, want);
}

#[test]
fn 한_번에_끝내기를_다시_적용해도_받는_쪽_검사에_걸리지_않는다() {
    let (_t, root) = fake_repo("한 번에 끝내기");
    let board = Board::new(&root);
    let n = board.create(&new_card("문자", &[]), TODAY).unwrap().cards[0].number;
    board.add_worker(n, "claude-code", TODAY, None).unwrap();
    let head = git(&root, &["rev-parse", "HEAD"]);
    let author = |_: u32| "Mina".to_string();
    let op = |conditions: Vec<String>| sync::Op::Finish {
        by: "Mina".into(),
        from: "대기".into(),
        conditions,
    };
    let out = sync::apply(&board, n, &op(vec!["다른 조건".into()]), TODAY, &author);
    assert!(matches!(out, sync::Outcome::Dropped(_)), "{out:?}");
    assert_eq!(board.get(n).unwrap().state, Some(State::Waiting));
    let out = sync::apply(&board, n, &op(Vec::new()), TODAY, &author);
    assert!(matches!(out, sync::Outcome::Applied(_)), "{out:?}");
    assert_eq!(board.get(n).unwrap().state, Some(State::Done));
    assert!(matches!(
        sync::apply(&board, n, &op(Vec::new()), TODAY, &author),
        sync::Outcome::Same
    ));
    let rel = board.get(n).unwrap().file;
    let path = root.join(&rel);
    let range = format!("{}..HEAD", head.trim());
    let revs = git(&root, &["rev-list", "--reverse", &range]);
    let last = std::fs::read(&path).unwrap();
    let mut before = None;
    for rev in std::iter::once(head.trim()).chain(revs.lines()) {
        let text = git(&root, &["show", &format!("{rev}:{rel}")]);
        std::fs::write(&path, text).unwrap();
        let after = board.get(n).unwrap();
        if before.is_some() {
            let found = sync::check_received(before.as_ref(), &after, "Mina");
            assert!(found.is_empty(), "{rev}: {found:?}");
        }
        before = Some(after);
    }
    std::fs::write(&path, last).unwrap();
}

#[test]
fn 영으로_찬_카드는_읽지_않고_다시_켤_때_커밋된_글로_되살린다() {
    let (_t, root) = fake_repo("영 카드 되살리기");
    let board = Board::new(&root);
    let made = board
        .create(&new_card("깨질 카드", &["본다"]), "2026-12-26")
        .unwrap();
    board
        .create(&new_card("멀쩡한 카드", &["본다"]), "2026-12-26")
        .unwrap();
    let n = made.cards[0].number;
    let path = root.join(&made.cards[0].file);
    let good = std::fs::read(&path).unwrap();
    let time = std::fs::metadata(&path).unwrap().modified().unwrap();
    std::fs::write(&path, vec![0u8; good.len()]).unwrap();
    std::fs::File::options()
        .write(true)
        .open(&path)
        .unwrap()
        .set_modified(time)
        .unwrap();
    let hand = root.join("company").join("손.md");
    std::fs::create_dir_all(hand.parent().unwrap()).unwrap();
    std::fs::write(&hand, "처음\n").unwrap();
    git(&root, &["add", "company"]);
    git(&root, &["commit", "-q", "-m", "손"]);
    std::fs::write(&hand, "고치는 중\n").unwrap();

    assert!(board.get(n).unwrap_err().contains("깨져"));
    let before = head_count(&root);
    assert!(board.note(n, "덧붙임", "기록", "2026-12-26").is_err());
    assert_eq!(head_count(&root), before, "0인 글을 커밋하지 않는다");

    let day = std::time::Duration::from_secs(24 * 3600);
    let later = std::time::SystemTime::now() + day;
    assert!(git::repair_zeroed(&root, later).unwrap().is_empty());
    let fixed = git::repair_zeroed(&root, time - day).unwrap();
    assert_eq!(fixed, [made.cards[0].file.clone()]);
    assert_eq!(board.get(n).unwrap().title, "깨질 카드");
    assert_eq!(std::fs::read_to_string(&hand).unwrap(), "고치는 중\n");
    assert!(git::repair_zeroed(&root, time - day).unwrap().is_empty());
}

#[test]
fn 영으로_찬_수첩도_색인에는_커밋된_글로_든다() {
    let (_t, root) = fake_repo("영 수첩 색인");
    let path = root.join("company").join("facts.md");
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let text = format!(
        "# 수첩\n\n- 환불 기한: 14일\n{}",
        "- 채움: 값\n".repeat(900)
    );
    std::fs::write(&path, &text).unwrap();
    git(&root, &["add", "company"]);
    git(&root, &["commit", "-q", "-m", "수첩"]);
    let time = std::fs::metadata(&path).unwrap().modified().unwrap();
    let day = std::time::Duration::from_secs(24 * 3600);
    let mut part = vec![0u8; 5000];
    part.extend("사람의 글".bytes());
    std::fs::write(&path, &part).unwrap();
    assert!(git::repair_zeroed(&root, time - day).unwrap().is_empty());
    std::fs::write(&path, vec![0u8; text.len()]).unwrap();

    let x = crate::personal::index::of(&root).unwrap();
    assert!(x.items.iter().any(|i| i.text.contains("환불 기한: 14일")));
    let fixed = git::repair_zeroed(&root, time - day).unwrap();
    assert_eq!(fixed, ["company/facts.md"]);
}

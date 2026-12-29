use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Mutex;

use super::*;
use crate::onboard::answers;

struct Temp(PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        crate::scratch::clean(&self.0);
    }
}

fn temp(tag: &str) -> Temp {
    test_git_config();
    let d = std::env::temp_dir().join(format!(
        "dendra 시험 웹 온보딩 {tag} {}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    Temp(d)
}

fn test_git_config() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(
            dendra_core::paths::native(r"src\onboard\web\test.gitconfig"),
        );
        assert!(file.is_file(), "{}", file.display());
        unsafe { std::env::set_var("GIT_CONFIG_GLOBAL", &file) };
    });
}

struct Daemon {
    path: Mutex<Option<String>>,
    seen: Mutex<Vec<String>>,
}

impl Daemon {
    fn new() -> Daemon {
        test_git_config();
        Daemon {
            path: Mutex::new(None),
            seen: Mutex::new(Vec::new()),
        }
    }

    fn call(&self, r: &Request) -> Response {
        self.seen.lock().unwrap().push(format!("{r:?}"));
        match r {
            Request::KnowledgeShow => Response::Knowledge {
                path: self.path.lock().unwrap().clone(),
                hr: None,
                stale: false,
            },
            Request::KnowledgeConnect { path, .. } => {
                *self.path.lock().unwrap() = Some(path.clone());
                Response::Knowledge {
                    path: Some(path.clone()),
                    hr: None,
                    stale: false,
                }
            }
            _ => Response::Error {
                message: "가짜 데몬이 받지 않는 요청".into(),
            },
        }
    }
}

fn sample() -> answers::AnswerFile {
    let p = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("sample-answers.json");
    answers::parse(&std::fs::read_to_string(p).unwrap()).unwrap()
}

fn rev(v: &Value) -> u64 {
    v["rev"].as_u64().expect("rev")
}

fn press(
    o: &WebOnboard,
    d: &Daemon,
    v: &Value,
    file: &answers::AnswerFile,
    used: &mut BTreeSet<String>,
) -> Value {
    let (step, flow_reply) = {
        let st = o.st.lock().unwrap();
        let step = st.step.clone().unwrap();
        let r = answers::reply_for(&st.flow, &step, file, used).unwrap();
        (step, r)
    };
    let entries = v["ask"]["entries"].as_array().unwrap().clone();
    let find = |pred: &dyn Fn(&Value) -> bool| entries.iter().position(pred);
    let (entry, text, picked) = match &flow_reply {
        Reply::Text(t) => (find(&|e| e["kind"] == "text"), Some(t.clone()), vec![]),
        Reply::Choice(id, t) => (
            find(&|e| e["kind"] == "opt" && e["id"] == id.as_str()),
            t.clone(),
            vec![],
        ),
        Reply::Multi(ids) => (None, None, ids.clone()),
        Reply::Name(n) => (
            find(&|e| e["kind"] == "name" && e["label"] == n.as_str()),
            None,
            vec![],
        ),
        Reply::Undecided => (find(&|e| e["kind"] == "undecided"), None, vec![]),
        Reply::Skip => (find(&|e| e["kind"] == "skip"), None, vec![]),
        Reply::More(b) => (
            find(&|e| e["kind"] == "more" && e["more"] == *b),
            None,
            vec![],
        ),
    };
    if !matches!(flow_reply, Reply::Multi(_)) {
        assert!(
            entry.is_some(),
            "보기를 못 찾음: {step:?} {flow_reply:?} {entries:?}"
        );
    }
    let next = o
        .act(
            OnboardOp::Answer {
                rev: rev(v),
                entry,
                text,
                picked,
            },
            &|r| d.call(r),
        )
        .unwrap();
    assert!(next["error"].is_null(), "{next}");
    next
}

#[test]
fn 웹의_누름으로_답하면_답_파일과_같은_답으로_같은_저장소를_만들고_연결한다() {
    let root = temp("같은 답");
    let d = Daemon::new();
    let o = WebOnboard::with(crate::onboard::spec_static().unwrap(), || true);
    let file = sample();

    let mut v = o.view(&|r| d.call(r));
    assert_eq!(v["stage"], "start");
    v = o
        .act(OnboardOp::Start { rev: rev(&v) }, &|r| d.call(r))
        .unwrap();
    let mut used = BTreeSet::new();
    let mut n = 0;
    while v["stage"] == "ask" {
        assert!(!v["ask"]["text"].as_str().unwrap().is_empty());
        v = press(&o, &d, &v, &file, &mut used);
        n += 1;
        assert!(n < 200);
    }
    assert_eq!(v["stage"], "location", "{v}");
    assert!(
        v["suggest"]
            .as_str()
            .unwrap()
            .ends_with("가나 상회 지식 저장소"),
        "{v}"
    );
    assert_eq!(v["need_identity"], false);

    let mut first = sample();
    first.answers.retain(|k, _| {
        crate::onboard::spec_static()
            .unwrap()
            .first
            .iter()
            .any(|f| f.split('.').next() == Some(k.as_str()))
    });
    for p in first
        .answers
        .get_mut("people")
        .and_then(|v| v.as_array_mut())
        .unwrap()
    {
        p.as_object_mut().unwrap().retain(|k, _| k == "name");
    }
    assert_eq!(first.answers.len(), 5);
    let mut expect = Flow::first(crate::onboard::spec_static().unwrap());
    answers::run(&mut expect, &first).unwrap();
    assert_eq!(o.st.lock().unwrap().flow.answers, expect.answers);

    let bad = o
        .act(
            OnboardOp::Location {
                rev: rev(&v),
                path: "회사 지식".into(),
                name: None,
                email: None,
            },
            &|r| d.call(r),
        )
        .unwrap();
    assert!(
        bad["error"].as_str().unwrap().contains("전체 경로"),
        "{bad}"
    );
    let target = root.0.join(dendra_core::paths::native(
        r"회사 자료\가나 상회 지식 저장소",
    ));
    v = o
        .act(
            OnboardOp::Location {
                rev: rev(&bad),
                path: target.display().to_string(),
                name: None,
                email: None,
            },
            &|r| d.call(r),
        )
        .unwrap();
    assert_eq!(v["stage"], "confirm", "{v}");
    assert_eq!(v["company"], "가나 상회");
    assert!(!v["undecided"].as_array().unwrap().is_empty());
    assert!(!target.exists());

    let done = o
        .act(OnboardOp::Create { rev: rev(&v) }, &|r| d.call(r))
        .unwrap();
    assert_eq!(done["stage"], "done", "{done}");
    assert_eq!(done["created"], true);
    let lines: Vec<&str> = done["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|l| l.as_str().unwrap())
        .collect();
    assert!(
        !lines.iter().any(|l| l.contains("연결했습니다")
            || l.contains("만들었습니다")
            || l.contains(target.to_str().unwrap())),
        "{lines:?}"
    );
    assert!(!lines.iter().any(|l| l.starts_with("다음:")), "{lines:?}");
    assert!(
        !lines
            .iter()
            .any(|l| l.contains("dndr ") || l.contains("커밋")),
        "{lines:?}"
    );
    assert!(
        !lines
            .iter()
            .any(|l| l.contains("첫 기록") || l.contains("뼈대") || l.contains("질문함")),
        "{lines:?}"
    );
    assert_eq!(done["path"], target.to_str().unwrap(), "{done}");
    assert!(
        done["personal"]
            .as_str()
            .unwrap()
            .contains("서두르지 않아도")
    );
    assert!(target.join("CLAUDE.md").is_file());
    assert!(target.join(".git").is_dir());
    let local = std::fs::read_to_string(target.join(".git").join("config")).unwrap();
    assert!(!local.contains("[user]"), "{local}");
    let author = dendra_core::git::text_in(&target, &["log", "-1", "--format=%an <%ae>"]).unwrap();
    assert_eq!(author.trim(), "시험 사용자 <test@example.invalid>");
    assert_eq!(d.path.lock().unwrap().as_deref(), target.to_str());

    assert_eq!(o.view(&|r| d.call(r))["stage"], "connected");
    let e = o
        .act(
            OnboardOp::Start {
                rev: rev(&done) + 1,
            },
            &|r| d.call(r),
        )
        .unwrap_err();
    assert!(e.contains("이미 연결"), "{e}");
    for s in d.seen.lock().unwrap().iter() {
        assert!(!s.contains("SessionSend") && !s.contains("Hr"), "{s}");
    }
}

#[test]
fn git이_이름을_모르면_물어_지식_저장소에만_적는다() {
    let root = temp("이름");
    let d = Daemon::new();
    let o = WebOnboard::with(crate::onboard::spec_static().unwrap(), || false);
    let file = sample();
    let mut v = o.view(&|r| d.call(r));
    v = o
        .act(OnboardOp::Start { rev: rev(&v) }, &|r| d.call(r))
        .unwrap();
    let mut used = BTreeSet::new();
    while v["stage"] == "ask" {
        v = press(&o, &d, &v, &file, &mut used);
    }
    assert_eq!(v["need_identity"], true);
    let target = root
        .0
        .join(dendra_core::paths::native(r"새 회사\지식 저장소"));
    let ask = |v: &Value, name: Option<&str>, email: Option<&str>| {
        o.act(
            OnboardOp::Location {
                rev: rev(v),
                path: target.display().to_string(),
                name: name.map(str::to_string),
                email: email.map(str::to_string),
            },
            &|r| d.call(r),
        )
        .unwrap()
    };
    let e = ask(&v, None, None);
    assert!(e["error"].as_str().unwrap().contains("이름"), "{e}");
    let e = ask(&e, Some("박 대표"), Some("메일 아님"));
    assert!(e["error"].as_str().unwrap().contains("@"), "{e}");
    v = ask(&e, Some("박 대표"), Some("boss@example.invalid"));
    assert_eq!(v["stage"], "confirm", "{v}");
    assert_eq!(v["who"]["name"], "박 대표");
    let done = o
        .act(OnboardOp::Create { rev: rev(&v) }, &|r| d.call(r))
        .unwrap();
    assert_eq!(done["stage"], "done", "{done}");
    let local = std::fs::read_to_string(target.join(".git").join("config")).unwrap();
    assert!(
        local.contains("name = 박 대표") && local.contains("boss@example.invalid"),
        "{local}"
    );
    let author = dendra_core::git::text_in(&target, &["log", "-1", "--format=%an <%ae>"]).unwrap();
    assert_eq!(author.trim(), "박 대표 <boss@example.invalid>");
}

#[test]
fn 다른_창의_옛_판과_없는_보기와_앞으로_가기() {
    let d = Daemon::new();
    let o = WebOnboard::with(crate::onboard::spec_static().unwrap(), || true);
    let v0 = o.view(&|r| d.call(r));
    let v1 = o
        .act(OnboardOp::Start { rev: rev(&v0) }, &|r| d.call(r))
        .unwrap();
    let e = o
        .act(OnboardOp::Start { rev: rev(&v0) }, &|r| d.call(r))
        .unwrap_err();
    assert!(e.contains("다른 창"), "{e}");
    assert_eq!(v1["ask"]["form"], "text");
    let blank = o
        .act(
            OnboardOp::Answer {
                rev: rev(&v1),
                entry: Some(0),
                text: Some("  ".into()),
                picked: vec![],
            },
            &|r| d.call(r),
        )
        .unwrap();
    assert!(blank["error"].as_str().unwrap().contains("비어"), "{blank}");
    assert_eq!(blank["stage"], "ask");
    let none = o
        .act(
            OnboardOp::Answer {
                rev: rev(&blank),
                entry: Some(99),
                text: None,
                picked: vec![],
            },
            &|r| d.call(r),
        )
        .unwrap_err();
    assert!(none.contains("없는 보기"), "{none}");
    let v2 = o
        .act(
            OnboardOp::Answer {
                rev: rev(&blank),
                entry: Some(0),
                text: Some("가나 상회".into()),
                picked: vec![],
            },
            &|r| d.call(r),
        )
        .unwrap();
    assert_eq!(v2["ask"]["form"], "text");
    let v2 = o
        .act(
            OnboardOp::Answer {
                rev: rev(&v2),
                entry: Some(0),
                text: Some("간판을 만든다.".into()),
                picked: vec![],
            },
            &|r| d.call(r),
        )
        .unwrap();
    assert_eq!(v2["ask"]["form"], "multi");
    assert_eq!(v2["answered"], 2);
    assert!(
        v2["ask"]["entries"]
            .as_array()
            .unwrap()
            .iter()
            .all(|e| e["kind"] != "opt" || e["exclusive"].is_boolean())
    );
    let back = o
        .act(OnboardOp::Back { rev: rev(&v2) }, &|r| d.call(r))
        .unwrap();
    assert_eq!(back["ask"]["form"], "text");
    assert_eq!(back["answered"], 1);
    let back = o
        .act(OnboardOp::Back { rev: rev(&back) }, &|r| d.call(r))
        .unwrap();
    assert_eq!(back["answered"], 0);
    let start = o
        .act(OnboardOp::Back { rev: rev(&back) }, &|r| d.call(r))
        .unwrap();
    assert_eq!(start["stage"], "start");
}

#[test]
fn 이미_있는_지식_저장소를_연결한다() {
    let root = temp("연결");
    let d = Daemon::new();
    let o = WebOnboard::with(crate::onboard::spec_static().unwrap(), || true);
    let v = o.view(&|r| d.call(r));
    let e = o
        .act(
            OnboardOp::Connect {
                rev: rev(&v),
                path: " ".into(),
                anyway: false,
            },
            &|r| d.call(r),
        )
        .unwrap();
    assert!(e["error"].as_str().unwrap().contains("경로"), "{e}");
    let mut e = e;
    for bad in [r"있던 저장소\회사", r"..\회사", r"C:회사", r"\회사"] {
        e = o
            .act(
                OnboardOp::Connect {
                    rev: rev(&e),
                    path: bad.into(),
                    anyway: false,
                },
                &|r| d.call(r),
            )
            .unwrap();
        assert!(
            e["error"].as_str().unwrap().contains("전체 경로"),
            "{bad}: {e}"
        );
    }
    assert!(d.path.lock().unwrap().is_none());
    let p = root.0.join(r"있던 저장소\회사");
    let done = o
        .act(
            OnboardOp::Connect {
                rev: rev(&e),
                path: p.display().to_string(),
                anyway: false,
            },
            &|r| d.call(r),
        )
        .unwrap();
    assert_eq!(done["stage"], "done");
    assert_eq!(done["created"], false);
    assert_eq!(d.path.lock().unwrap().as_deref(), p.to_str());
}

#[cfg(windows)]
#[test]
fn 웹의_폴더_경로는_드라이브부터_적은_전체_경로만_받는다() {
    let ok = full_path(r" C:\Users\박 대표\Documents\가나 상회 지식 저장소 ").unwrap();
    assert_eq!(
        ok,
        PathBuf::from(r"C:\Users\박 대표\Documents\가나 상회 지식 저장소")
    );
    for bad in [
        "회사 저장소",
        r".\회사",
        r"C:회사",
        r"\Users\회사",
        r"\\서버\공유\회사",
        r"//서버/공유/회사",
        r"\\?\C:\회사",
        r"\\?\UNC\서버\공유",
        r"\\.\C:\회사",
    ] {
        let e = full_path(bad).unwrap_err();
        assert!(
            e.contains("전체 경로") || e.contains("네트워크 폴더"),
            "{bad}: {e}"
        );
    }
    assert!(
        full_path(r"\\서버\공유\회사")
            .unwrap_err()
            .contains("네트워크 폴더")
    );
    assert!(
        location(r"\\서버\공유\회사")
            .unwrap_err()
            .contains("네트워크 폴더")
    );
    assert!(location("회사").unwrap_err().contains("전체 경로"));
    for dev in [
        r"C:\x\con",
        r"C:\x\CON.txt",
        r"C:\Users\x\nul",
        r"C:\x\com1 ",
        r"C:\x\LPT².y",
    ] {
        use std::path::{Component, Prefix};
        match full_path(dev) {
            Err(e) => assert!(e.contains("장치 이름"), "{dev}: {e}"),
            Ok(p) => assert!(
                matches!(p.components().next(), Some(Component::Prefix(x)) if matches!(x.kind(), Prefix::Disk(_))),
                "{dev}: {}",
                p.display()
            ),
        }
    }
}

#[cfg(unix)]
#[test]
fn 웹의_폴더_경로는_루트부터_적은_전체_경로만_받는다() {
    let ok = full_path(" /home/박 대표/Documents/가나 상회 지식 저장소 ").unwrap();
    assert_eq!(
        ok,
        PathBuf::from("/home/박 대표/Documents/가나 상회 지식 저장소")
    );
    for bad in [
        "회사 저장소",
        "./회사",
        "../회사",
        "~/회사",
        r"C:\Users\회사",
        r"\\서버\공유\회사",
    ] {
        let e = full_path(bad).unwrap_err();
        assert!(e.starts_with("/부터 적은 전체 경로"), "{bad}: {e}");
        assert!(!e.contains("드라이브"), "{bad}: {e}");
    }
    assert!(location("회사").unwrap_err().contains("전체 경로"));
}

#[test]
fn 회사_이름에_폴더에_못_쓰는_글자가_있어도_제안은_폴더_하나다() {
    use crate::ui::onboard::folder_name;
    let cases = [
        ("가나 상회", "가나 상회 지식 저장소"),
        ("가나 상회 <b>&amp;", "가나 상회 b &amp; 지식 저장소"),
        ("A/B 상사", "A B 상사 지식 저장소"),
        (r"C:\Windows", "C Windows 지식 저장소"),
        ("..", "회사 지식 저장소"),
        ("   ", "회사 지식 저장소"),
        ("?*|", "회사 지식 저장소"),
        ("상회...", "상회 지식 저장소"),
        ("줄\n바꿈\t탭\u{7}", "줄 바꿈 탭 지식 저장소"),
        ("CON", "CON 지식 저장소"),
        ("con.가나", "회사 con.가나 지식 저장소"),
        ("NUL.", "NUL 지식 저장소"),
        ("lpt1.회사", "회사 lpt1.회사 지식 저장소"),
        ("COM10.x", "COM10.x 지식 저장소"),
        ("COM¹.x", "회사 COM¹.x 지식 저장소"),
        ("lpt³.y", "회사 lpt³.y 지식 저장소"),
    ];
    for (name, want) in cases {
        assert_eq!(folder_name(name), want, "{name:?}");
    }
    let long = folder_name(&"가".repeat(300));
    assert_eq!(long.chars().count(), 60 + " 지식 저장소".chars().count());
    for (name, _) in cases {
        let f = folder_name(name);
        assert!(
            !f.contains(['<', '>', ':', '"', '/', '\\', '|', '?', '*']),
            "{f}"
        );
        assert!(!f.chars().any(char::is_control), "{f}");
        assert!(!f.ends_with(['.', ' ']), "{f}");
        assert_eq!(std::path::Path::new(&f).components().count(), 1, "{f}");
    }
}

fn git_log(repo: &std::path::Path) -> Vec<String> {
    let out = std::process::Command::new("git")
        .args(["log", "--format=%s"])
        .current_dir(repo)
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::to_string)
        .collect()
}

fn ids(items: &[dendra_core::proto::ask::AskItem]) -> Vec<&str> {
    items.iter().map(|x| x.id.as_str()).collect()
}

#[test]
fn 첫_묶음_한_화면으로_만들고_질문함의_답이_커밋으로_쌓인다() {
    let root = temp("첫 묶음");
    let d = Daemon::new();
    let data = root
        .0
        .join(dendra_core::paths::native(r"데이터 폴더\김 대표"));
    let o =
        WebOnboard::with(crate::onboard::spec_static().unwrap(), || true).with_data(data.clone());
    let call = |r: &Request| d.call(r);

    let v = o.view(&call);
    assert_eq!(v["stage"], "start");
    assert_eq!(
        v["first"]["people_mode"].as_array().unwrap().len(),
        2,
        "{v}"
    );
    let kinds = v["first"]["kinds"].as_array().unwrap();
    assert_eq!(kinds.len(), 20, "{v}");
    let mut heads: Vec<&str> = kinds.iter().filter_map(|k| k["group"].as_str()).collect();
    heads.dedup();
    assert_eq!(heads, ["개발", "만들기", "사업", "가게·서비스", ""], "{v}");
    assert_eq!(kinds[19]["custom"], true, "{v}");
    assert!(
        v["first"]["suggest_dir"]
            .as_str()
            .is_some_and(|d| !d.is_empty()),
        "{v}"
    );
    let target = root.0.join(dendra_core::paths::native(
        r"회사 자료\가나 상회 지식 저장소",
    ));
    let first = |rev, company: &str, kinds: Vec<&str>| OnboardOp::First {
        rev,
        company: company.into(),
        people_mode: "solo".into(),
        person: "김 대표".into(),
        work: String::new(),
        line: "간판과 전단을 디자인한다.".into(),
        kinds: kinds.into_iter().map(str::to_string).collect(),
        path: target.display().to_string(),
        name: None,
        email: None,
    };
    let bad = o.act(first(rev(&v), "  ", vec!["uiux"]), &call).unwrap();
    assert!(
        bad["error"].as_str().unwrap().contains("회사 이름"),
        "{bad}"
    );
    assert!(!target.exists());
    let done = o
        .act(
            first(
                rev(&bad),
                "가나 상회",
                vec!["uiux", "marketing", "전시 기획"],
            ),
            &call,
        )
        .unwrap();
    assert_eq!(done["stage"], "done", "{done}");
    let titles: Vec<&str> = done["first_cards"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["title"].as_str().unwrap())
        .collect();
    assert_eq!(
        titles,
        [
            "가입 화면에서 자꾸 나간대. 문구 고칠 안 좀",
            "랜딩 페이지 첫 화면 문구 세 가지 써 줘",
            "디자인 맡길 때 보낼 요청 메일 써 줘",
            "단골한테 보낼 이번 달 소식 문자 써 줘"
        ]
    );
    assert!(target.join(".git").is_dir());
    let profile = std::fs::read_to_string(target.join("company/profile.md")).unwrap();
    assert!(
        profile.contains("- 직군: UI·UX 디자인, 마케팅·콘텐츠, 전시 기획\n"),
        "{profile}"
    );
    assert!(
        profile.contains(
            "- 하는 일 (두 문장): 간판과 전단을 디자인한다. 직군은 UI·UX 디자인, 마케팅·콘텐츠, 전시 기획이다.\n"
        ),
        "{profile}"
    );
    assert_eq!(git_log(&target).len(), 1);

    let list = o.ask(&AskOp::List, &call).unwrap();
    let open = ids(&list.open);
    assert!(!open.contains(&"business_text"), "{open:?}");
    assert!(ids(&list.answered).contains(&"business_text"));
    for want in [
        "customers",
        "doc_language",
        "tone",
        "people.0.contact",
        "services_mode",
        "read_folders",
        "delegation",
    ] {
        assert!(open.contains(&want), "{want}: {open:?}");
    }
    let approver = list.answered.iter().find(|x| x.id == "approver").unwrap();
    assert_eq!(approver.value.as_deref(), Some("김 대표"));
    assert!(!approver.estimated);
    assert_eq!(approver.sensitive.as_deref(), Some("approver"));
    let lang = list.open.iter().find(|x| x.id == "doc_language").unwrap();
    assert_eq!(lang.value.as_deref(), Some("한국어 (추정)"));
    assert!(!open.contains(&"sys_code_admin"), "{open:?}");
    let approvals = std::fs::read_to_string(target.join("company/rules/approvals.md")).unwrap();
    assert!(
        approvals.contains("- 기본 승인자: 김 대표\n"),
        "{approvals}"
    );

    let v = o
        .ask(
            &AskOp::Answer {
                id: "tone".into(),
                value: "formal".into(),
                by: Some("노드 3의 에이전트".into()),
                agent: false,
            },
            &call,
        )
        .unwrap();
    assert!(v.commit.as_deref().is_some_and(|c| !c.is_empty()), "{v:?}");
    assert!(!v.done.as_deref().unwrap().contains("커밋"), "{v:?}");
    let unchanged = dendra_core::proto::ask::AskView {
        done: Some("문서 말투에 답을 적었습니다".into()),
        ..Default::default()
    };
    assert_eq!(
        crate::onboard::qbox::done_lines(&unchanged),
        [
            "문서 말투에 답을 적었습니다",
            "바뀐 것이 없어 커밋하지 않았습니다."
        ]
    );
    let shown = crate::onboard::qbox::done_lines(&v);
    assert!(
        shown.len() == 1 && shown[0].contains(&format!("(커밋 {})", v.commit.as_deref().unwrap())),
        "{shown:?}"
    );
    assert!(
        v.done
            .as_deref()
            .unwrap()
            .starts_with("문서 말투에 답을 적었습니다"),
        "{v:?}"
    );
    let tone = v.answered.iter().find(|x| x.id == "tone").unwrap();
    assert_eq!(tone.by.as_deref(), Some("노드 3의 에이전트"));
    assert!(tone.at.as_deref().unwrap().ends_with('Z'));
    let profile = std::fs::read_to_string(target.join("company/profile.md")).unwrap();
    assert!(profile.contains("문서는 존댓말(-습니다)"), "{profile}");
    let log = git_log(&target);
    assert_eq!(log.len(), 2);
    assert!(log[0].starts_with("질문함: 문서 말투에 답했다"), "{log:?}");

    assert!(
        o.ask(
            &AskOp::Answer {
                id: "services_mode".into(),
                value: "모름".into(),
                by: None,
                agent: false,
            },
            &call,
        )
        .is_err()
    );
    assert!(
        o.ask(
            &AskOp::Answer {
                id: "없는 질문".into(),
                value: "x".into(),
                by: None,
                agent: false,
            },
            &call
        )
        .is_err()
    );
    assert_eq!(git_log(&target).len(), 2);

    let role = || std::fs::read_to_string(target.join("roles/hr/role.md")).unwrap();
    let role0 = role();
    assert!(role0.contains("김 대표"), "{role0}");
    o.ask(
        &AskOp::Answer {
            id: "people.0.name".into(),
            value: "김 사장".into(),
            by: Some("노드 3의 에이전트".into()),
            agent: true,
        },
        &call,
    )
    .unwrap();
    let approvals = std::fs::read_to_string(target.join("company/rules/approvals.md")).unwrap();
    assert!(
        approvals.contains("- 기본 승인자: 김 대표\n"),
        "{approvals}"
    );
    assert_eq!(role(), role0);
    let rec_path = target.join(".dendra").join("onboarding.json");
    let rec0 = std::fs::read_to_string(&rec_path).unwrap();
    let mut old: Value = serde_json::from_str(&rec0).unwrap();
    old["answers"]["approver"]["derived"] = Value::Bool(true);
    std::fs::write(&rec_path, serde_json::to_string_pretty(&old).unwrap()).unwrap();
    let agent_name = |value: &str| AskOp::Answer {
        id: "people.0.name".into(),
        value: value.into(),
        by: Some("노드 3의 에이전트".into()),
        agent: true,
    };
    let e = o.ask(&agent_name("이 사장"), &call).unwrap_err();
    assert!(e.contains("dndr ask propose people.0.name"), "{e}");
    assert!(e.contains("approver") && e.contains("hr_report_to"), "{e}");
    assert!(approvals_now(&target).contains("- 기본 승인자: 김 대표\n"));
    std::fs::write(&rec_path, &rec0).unwrap();
    assert_eq!(git_log(&target).len(), 3);

    let v = o
        .ask(
            &AskOp::Propose {
                id: "external_exception".into(),
                value: "push".into(),
                by: Some("노드 3의 에이전트".into()),
            },
            &call,
        )
        .unwrap();
    assert_eq!(v.pending.len(), 1);
    assert_eq!(v.pending[0].sensitive.as_deref(), Some("outbound"));
    assert_eq!(
        v.pending[0].value,
        "비공개 저장소의 작업 브랜치 push는 승인 없이"
    );
    let ext = || std::fs::read_to_string(target.join("company/rules/external.md")).unwrap();
    assert!(!ext().contains("작업 브랜치에 push"));
    let v = o
        .ask(
            &AskOp::Confirm {
                no: v.pending[0].no,
                by: Some("김 대표".into()),
            },
            &call,
        )
        .unwrap();
    assert!(v.pending.is_empty());
    assert!(ext().contains("작업 브랜치에 push"), "{}", ext());
    let x = v
        .answered
        .iter()
        .find(|x| x.id == "external_exception")
        .unwrap();
    assert!(x.by.as_deref().unwrap().starts_with("김 대표"), "{x:?}");
    let v = o
        .ask(
            &AskOp::Propose {
                id: "delegation".into(),
                value: "full".into(),
                by: None,
            },
            &call,
        )
        .unwrap();
    let no = v.pending[0].no;
    let v = o.ask(&AskOp::Reject { no, by: None }, &call).unwrap();
    assert!(v.pending.is_empty());
    assert!(ids(&v.open).contains(&"delegation"));

    let v = o
        .ask(
            &AskOp::Answer {
                id: "services_mode".into(),
                value: "some".into(),
                by: None,
                agent: false,
            },
            &call,
        )
        .unwrap();
    assert!(ids(&v.open).contains(&"services"), "{:?}", ids(&v.open));
    let v = o
        .ask(
            &AskOp::Answer {
                id: "services".into(),
                value: "예약 웹".into(),
                by: None,
                agent: false,
            },
            &call,
        )
        .unwrap();
    assert!(
        target
            .join("services")
            .join("예약 웹")
            .join("overview.md")
            .is_file()
    );
    assert!(
        ids(&v.open).contains(&"services.0.stage"),
        "{:?}",
        ids(&v.open)
    );
    let log = git_log(&target);
    assert_eq!(log.len(), 9, "{log:?}");

    let c = o.chain(&call);
    assert!(c["step"].is_null(), "{c}");
    assert_eq!(c["howto"]["id"], "first_card", "{c}");
    let c = o
        .chain_act(
            ChainOp::Seen {
                id: "first_card".into(),
            },
            &call,
        )
        .unwrap();
    assert!(c["howto"].is_null(), "{c}");
    assert!(super::super::chain::load(&data).seen.contains("first_card"));
    assert!(
        o.chain_act(
            ChainOp::Later {
                id: "없는 묶음".into()
            },
            &call
        )
        .is_err()
    );
}

fn approvals_now(repo: &std::path::Path) -> String {
    std::fs::read_to_string(repo.join("company/rules/approvals.md")).unwrap()
}

#[test]
fn 첫_화면이_받지_않으면_어느_칸인지_알린다() {
    let root = temp("칸 알림");
    std::fs::write(root.0.join("이미 있는 파일.txt"), "x").unwrap();
    let d = Daemon::new();
    let o = WebOnboard::with(crate::onboard::spec_static().unwrap(), || true);
    let mut v = o.view(&|r| d.call(r));
    let ok_path = root.0.join("새 저장소").to_str().unwrap().to_string();
    let used_path = root.0.to_str().unwrap().to_string();
    for (company, person, path, field) in [
        ("", "김", ok_path.as_str(), "company"),
        ("가나", "", ok_path.as_str(), "person"),
        ("가나", "김", used_path.as_str(), "path"),
        ("가나", "김", "relative", "path"),
    ] {
        v = o
            .act(
                OnboardOp::First {
                    rev: rev(&v),
                    company: company.into(),
                    people_mode: "solo".into(),
                    person: person.into(),
                    work: String::new(),
                    line: "가구".into(),
                    kinds: Vec::new(),
                    path: path.into(),
                    name: None,
                    email: None,
                },
                &|r| d.call(r),
            )
            .unwrap();
        assert!(v["error"].is_string(), "{v}");
        assert_eq!(v["error_field"], field, "{v}");
    }
}

#[test]
fn 처음_설정의_하는_일은_내_담당_칸에_적힌다() {
    let root = temp("하는 일");
    for (work, folder, row) in [
        ("백엔드 개발", "적은 곳", "| 김 대표 | 백엔드 개발 |"),
        ("", "비운 곳", "| 김 대표 | 모든 일 (추정) |"),
    ] {
        let d = Daemon::new();
        let o = WebOnboard::with(crate::onboard::spec_static().unwrap(), || true);
        let mut v = o.view(&|r| d.call(r));
        let target = root.0.join(folder);
        let first = |rev, work: &str| OnboardOp::First {
            rev,
            company: "가나".into(),
            people_mode: "solo".into(),
            person: "김 대표".into(),
            work: work.into(),
            line: "가구".into(),
            kinds: Vec::new(),
            path: target.to_str().unwrap().into(),
            name: None,
            email: None,
        };
        v = o
            .act(first(rev(&v), "승인 없이 바로"), &|r| d.call(r))
            .unwrap();
        assert_eq!(v["error_field"], "work", "{v}");
        assert!(!target.exists());
        v = o.act(first(rev(&v), work), &|r| d.call(r)).unwrap();
        assert_eq!(v["stage"], "done", "{v}");
        let people = std::fs::read_to_string(target.join("company/people.md")).unwrap();
        assert!(people.contains(row), "{people}");
    }
}

#[test]
fn git_이름이_없어도_내_이름으로_기록하고_메일은_비워_둘_수_있다() {
    let d = Daemon::new();
    let root = temp("기록 이름 없이");
    let o = WebOnboard::with(crate::onboard::spec_static().unwrap(), || false);
    let v = o.view(&|r| d.call(r));
    let target = root.0.join("새 회사");
    let first = |rev, email: Option<&str>| OnboardOp::First {
        rev,
        company: "가나".into(),
        people_mode: "solo".into(),
        person: "김 대표".into(),
        work: String::new(),
        line: "가구를 만든다".into(),
        kinds: Vec::new(),
        path: target.to_str().unwrap().into(),
        name: None,
        email: email.map(str::to_string),
    };
    let v = o
        .act(first(rev(&v), Some("메일 아님")), &|r| d.call(r))
        .unwrap();
    assert_eq!(v["error_field"], "email", "{v}");
    assert!(!target.exists());
    let v = o.act(first(rev(&v), Some(" ")), &|r| d.call(r)).unwrap();
    assert_eq!(v["stage"], "done", "{v}");
    let author = dendra_core::git::text_in(&target, &["log", "-1", "--format=%an <%ae>"]).unwrap();
    assert_eq!(author.trim(), "김 대표 <dendra@localhost>");
}

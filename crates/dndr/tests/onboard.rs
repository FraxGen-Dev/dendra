//! ```text
//! cargo build --workspace
//! cargo test -p dndr --test onboard -- --ignored --test-threads=1 --nocapture
//! ```

#[path = "../../dendra-core/src/scratch.rs"]
mod scratch;

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use dendra_core::adapter::TurnOptions;
use dendra_core::paths;
use dndr::onboard::flow::{Entry, Step};
use dndr::onboard::repo;
use dndr::ui::action::{self, PipeApi};
use dndr::ui::app::App;
use dndr::ui::onboard::{Onboard, Stage};
use serde_json::Value;

const KO: (&str, &str) = (dendra_core::lang::ENV, "ko");

struct Daemon(Child, PathBuf);

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
        dendra_core::ipc::remove_socket_file(&self.1);
    }
}

struct TempRoot(PathBuf);

impl Drop for TempRoot {
    fn drop(&mut self) {
        crate::scratch::clean(&self.0);
    }
}

fn temp_root(name: &str) -> TempRoot {
    let n = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    TempRoot(std::env::temp_dir().join(format!("dendra 시험 {name} {}-{n}", std::process::id())))
}

const GIT_ENV: [(&str, &str); 4] = [
    ("GIT_AUTHOR_NAME", "시험 사용자"),
    ("GIT_AUTHOR_EMAIL", "test@example.invalid"),
    ("GIT_COMMITTER_NAME", "시험 사용자"),
    ("GIT_COMMITTER_EMAIL", "test@example.invalid"),
];

fn dndr(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_dndr"))
        .envs([KO])
        .arg("--data-dir")
        .arg(dir)
        .arg("--no-start")
        .args(args)
        .envs(GIT_ENV)
        .stdin(Stdio::null())
        .output()
        .expect("dndr 실행")
}

fn ok(dir: &Path, args: &[&str]) -> String {
    let out = dndr(dir, args);
    assert!(
        out.status.success(),
        "dndr {args:?} 실패 {:?}: {}",
        out.status.code(),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).expect("UTF-8 출력")
}

fn fails(dir: &Path, args: &[&str], code: i32) -> String {
    let out = dndr(dir, args);
    assert_eq!(
        out.status.code(),
        Some(code),
        "dndr {args:?}: {}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stderr).into_owned()
}

fn json(dir: &Path, args: &[&str]) -> Value {
    serde_json::from_str(&ok(dir, args)).expect("JSON 출력")
}

fn start(dir: &Path) -> Daemon {
    let mut c = Command::new(env!("CARGO_BIN_EXE_dndr"));
    c.envs([KO])
        .arg("--data-dir")
        .arg(dir)
        .args(["daemon", "run"])
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let d = Daemon(c.spawn().expect("dndr daemon run 실행"), dir.to_path_buf());
    let deadline = Instant::now() + Duration::from_secs(60);
    while !dndr(dir, &["status"]).status.success() {
        assert!(Instant::now() < deadline, "데몬이 준비되지 않았습니다");
        std::thread::sleep(Duration::from_millis(50));
    }
    d
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(["-c", "core.quotepath=false"])
        .args(args)
        .envs(GIT_ENV)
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

fn read(repo: &Path, rel: &str) -> String {
    std::fs::read_to_string(repo.join(rel))
        .unwrap_or_else(|e| panic!("{rel}: {e}"))
        .replace("\r\n", "\n")
}

fn same_path(a: &str, b: &Path) -> bool {
    let a = std::fs::canonicalize(a).unwrap();
    let b = std::fs::canonicalize(b).unwrap();
    a == b
}

fn sample_answers() -> String {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("sample-answers.json")
        .to_str()
        .unwrap()
        .to_string()
}

fn write_answers(root: &Path, name: &str, v: Value) -> String {
    let p = root.join(format!("{name}.json"));
    std::fs::create_dir_all(root).unwrap();
    std::fs::write(&p, serde_json::to_string_pretty(&v).unwrap()).unwrap();
    p.to_str().unwrap().to_string()
}

fn no_model_calls(data: &Path) {
    assert_eq!(
        json(data, &["node", "list", "--json"]),
        serde_json::json!([])
    );
    assert_eq!(
        json(data, &["log", "list", "--json"]),
        serde_json::json!([])
    );
}

const SAMPLE_SAME: &[(&str, &str)] = &[
    ("company/profile.md", "- 회사 이름: 가나 상회"),
    ("company/profile.md", "- 고객: 일반 사용자와 기업 둘 다"),
    (
        "company/profile.md",
        "- 제품과 서비스: 아직 출시한 서비스가 없다.",
    ),
    ("company/profile.md", "- 문서 언어: 한국어"),
    ("company/profile.md", "- 말투: 문서는 짧은 '-다' 체 평서문"),
    ("company/index.md", "- 모든 결정과 승인은 대표가 한다."),
    ("company/index.md", "- 출시한 서비스가 없다."),
    (
        "company/people.md",
        "| 대표 | 모든 일 (추정) | 에이전트가 대화에서 묻는다. 질문은 선택지로 낸다 |",
    ),
    (
        "company/systems.md",
        "| 코드 저장소 | GitHub, GitLab (위치: 미정) | 미정 | 미정 |",
    ),
    ("company/systems.md", "| 배포 | 없음 |  |  |"),
    (
        "company/systems.md",
        "| 일정·작업 관리 | Dendra 보드 (위치: 이 저장소의 `board/`) | 미정 | 미정 |",
    ),
    (
        "company/systems.md",
        "| 메일·메신저 | Gmail (위치: 미정) | 미정 | 미정 |",
    ),
    (
        "company/systems.md",
        "| 문서 보관 | Google Drive (위치: 미정) | 미정 | 미정 |",
    ),
    ("company/rules/approvals.md", "- 기본 승인자: 대표\n"),
    ("company/rules/approvals.md", "| 없음 |  |  |"),
    ("company/rules/approvals.md", "- 위임 수준: 제안만"),
    ("company/rules/security.md", "- 이 지식 저장소"),
    (
        "company/rules/security.md",
        "각 프로젝트의 `.env` 파일. `.gitignore`로 저장소에서 뺀다. 지식 저장소에는 넣지 않는다.",
    ),
    ("company/rules/security.md", "대표 (추정)"),
    (
        "company/rules/external.md",
        "회사 비공개 저장소의 작업 브랜치에 push하는 것은 승인 없이 해도 된다.",
    ),
    ("roles/secretary/role.md", "- 보고 대상(사람): 대표 (추정)"),
    ("roles/curator/role.md", "- 보고 대상(사람): 대표 (추정)"),
    ("roles/hr/role.md", "- 보고 대상(사람): 대표\n"),
    ("CLAUDE.md", "@company/index.md"),
];

#[test]
fn 답_파일로_만들고_연결하며_필수_칸이_손으로_만든_것과_맞는다() {
    let root = temp_root("온보딩 답 파일");
    let data = root
        .0
        .join(dendra_core::paths::native(r"데이터 폴더\빈 곳"));
    std::fs::create_dir_all(&data).unwrap();
    let _d = start(&data);
    let repo = root.0.join(dendra_core::paths::native(
        r"회사 자료\가나 상회 지식 저장소",
    ));
    let repo_s = repo.to_str().unwrap();
    let out = ok(
        &data,
        &["init", "--answers", &sample_answers(), "--repo", repo_s],
    );
    assert!(out.contains("지식 저장소를 만들었습니다"), "{out}");
    assert!(out.contains("Dendra에 연결했습니다"), "{out}");
    assert!(
        out.contains("미정으로 둔 칸 11개는 질문함에 있습니다"),
        "{out}"
    );

    let shown = json(&data, &["status", "--json"])["knowledge"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(same_path(shown.trim(), &repo), "{shown}");
    let log = git(&repo, &["log", "--format=%s"]);
    assert_eq!(log.lines().count(), 1, "{log}");
    assert!(log.contains("뼈대 2판"), "{log}");
    assert_eq!(git(&repo, &["status", "--porcelain"]), "");

    for (file, line) in SAMPLE_SAME {
        let t = read(&repo, file);
        assert!(t.contains(line), "{file}에 {line:?}이 없다:\n{t}");
    }
    let security = read(&repo, "company/rules/security.md");
    assert!(security.contains("- 이 지식 저장소\n"), "{security}");
    assert!(!security.contains(repo_s), "{security}");
    let index = read(&repo, "company/index.md");
    assert!(
        index.contains(
            "- 회사 밖으로 나가는 것은 초안까지만 만들고 사람이 보낸다. 예외: 회사 비공개 저장소의 작업 브랜치 push는 \
             승인 없이 한다(`company/rules/external.md`). (추정)"
        ),
        "{index}"
    );

    let blanks = repo::scan_blanks(&repo);
    assert_eq!(blanks.len(), 4, "{blanks:#?}");
    for b in &blanks {
        assert!(
            b.starts_with("company/systems.md:") && b.contains("미정"),
            "{b}"
        );
    }

    let rec: Value = serde_json::from_str(&read(&repo, ".dendra/onboarding.json")).unwrap();
    assert_eq!(rec["skeleton"], "2");
    assert_eq!(rec["skeleton_hash"], dndr::onboard::SKELETON_HASH);
    assert_eq!(rec["dendra"], env!("CARGO_PKG_VERSION"));
    let claude = read(&repo, "CLAUDE.md");
    assert!(
        claude.starts_with("# 가나 상회 회사 지식 저장소"),
        "{claude}"
    );
    assert!(claude.contains("setup-review"), "{claude}");
    let skill = read(&repo, ".claude/skills/setup-review/SKILL.md");
    assert!(
        skill.starts_with("---\nname: setup-review\ndescription: "),
        "{skill}"
    );
    assert!(!repo.join("onboarding").exists());
    assert!(repo.join("services/_template/overview.md").is_file());

    no_model_calls(&data);

    std::fs::create_dir_all(repo.join("drafts")).unwrap();
    std::fs::write(repo.join("drafts").join("초안 하나.md"), "초안").unwrap();
    let top = dendra_core::paths::final_path(&repo).unwrap();
    let scope = dendra_core::reading::Scope {
        roots: vec![top.clone()],
        data: Some(dendra_core::paths::final_path(&data).unwrap()),
        ..Default::default()
    };
    for tool in ["Grep", "Glob"] {
        let input = serde_json::json!({"pattern": "**/*.md", "path": top.to_str().unwrap()});
        assert!(scope.tool(tool, &input, &top).is_ok(), "{tool}");
    }
    let skill = top
        .join(".claude")
        .join("skills")
        .join("setup-review")
        .join("SKILL.md");
    let input = serde_json::json!({"file_path": skill.to_str().unwrap()});
    assert!(scope.tool("Read", &input, &top).is_ok());

    let other = root.0.join("다른 곳");
    let e = fails(
        &data,
        &[
            "init",
            "--answers",
            &sample_answers(),
            "--repo",
            other.to_str().unwrap(),
        ],
        1,
    );
    assert!(
        e.contains("이미 연결돼 있습니다") && e.contains("--resume"),
        "{e}"
    );
    assert!(!other.exists());
}

#[test]
fn 데몬이_없거나_폴더가_차_있으면_아무것도_만들지_않는다() {
    let root = temp_root("온보딩 거절");
    let data = root.0.join(dendra_core::paths::native(r"데이터 폴더\거절"));
    std::fs::create_dir_all(&data).unwrap();
    let repo = root
        .0
        .join(dendra_core::paths::native(r"새 폴더\지식 저장소"));
    let answers = sample_answers();
    let args = [
        "init",
        "--answers",
        &answers,
        "--repo",
        repo.to_str().unwrap(),
    ];

    let e = fails(&data, &args, 3);
    assert!(e.contains("데몬"), "{e}");
    assert!(!repo.exists());

    let _d = start(&data);
    let full = root.0.join(dendra_core::paths::native(r"차 있는 폴더\안"));
    std::fs::create_dir_all(&full).unwrap();
    std::fs::write(full.join("메모.txt"), "그대로").unwrap();
    let e = fails(
        &data,
        &[
            "init",
            "--answers",
            &answers,
            "--repo",
            full.to_str().unwrap(),
        ],
        1,
    );
    assert!(e.contains("비어 있지 않은 폴더"), "{e}");
    assert_eq!(std::fs::read_dir(&full).unwrap().count(), 1);
    let known = root.0.join(r"있는 저장소");
    std::fs::create_dir_all(known.join("company")).unwrap();
    git(&known, &["init", "-q"]);
    let e = fails(
        &data,
        &[
            "init",
            "--answers",
            &answers,
            "--repo",
            known.to_str().unwrap(),
        ],
        1,
    );
    assert!(
        e.contains("연결하십시오") && e.contains("dndr connect"),
        "{e}"
    );

    let mut v: Value = serde_json::from_str(&std::fs::read_to_string(&answers).unwrap()).unwrap();
    v["answers"]["없는_질문"] = "y".into();
    let bad = write_answers(&root.0, "틀린 답", v);
    let e = fails(
        &data,
        &["init", "--answers", &bad, "--repo", repo.to_str().unwrap()],
        1,
    );
    assert!(e.contains("없는_질문"), "{e}");
    assert!(!repo.exists());
    let e = fails(
        &data,
        &["init", "--repo", repo.to_str().unwrap(), "--answers"],
        2,
    );
    assert!(e.contains("--answers"), "{e}");

    let e = fails(&data, &["--tui"], 2);
    assert!(e.contains("dndr init"), "{e}");
    let st = ok(&data, &["status"]);
    assert!(
        st.contains("연결 안 됨") && st.contains("dndr init"),
        "{st}"
    );
    let e = fails(&data, &["init", "--resume"], 1);
    assert!(e.contains("연결된 지식 저장소가 없어"), "{e}");
    no_model_calls(&data);
}

#[test]
fn 미정과_나중에는_미정으로_적고_이어_채우되_손으로_고친_칸은_묻지_않는다() {
    let root = temp_root("온보딩 이어 하기");
    let data = root.0.join(dendra_core::paths::native(r"데이터\이어 하기"));
    std::fs::create_dir_all(&data).unwrap();
    let _d = start(&data);
    let repo = root.0.join(dendra_core::paths::native(r"지식\미정 저장소"));
    let answers = write_answers(
        &root.0,
        "미정 답",
        serde_json::json!({ "answers": {
            "company_name": "미정 회사",
            "business_line": "나중에",
            "business_kinds": "나중에",
            "customers": "미정",
            "doc_language": "ko",
            "tone": "da",
            "people_mode": "solo",
            "people": [{"name": "김 대표", "contact": "나중에"}],
            "services_mode": "나중에",
            "sys_code_tool": "github",
            "sys_code_loc": "github.com/미정회사",
            "sys_code_access": "나중에",
            "sys_deploy_tool": "미정",
            "sys_deploy_access": "미정",
            "sys_task_tool": "dendra",
            "sys_task_access": "파일",
            "sys_mail_tool": "미정",
            "sys_mail_access": "미정",
            "sys_docs_tool": "none",
            "read_folders": "knowledge",
            "secrets": "나중에",
            "external_exception": "none",
            "delegation": "propose"
        }}),
    );
    ok(
        &data,
        &[
            "init",
            "--answers",
            &answers,
            "--repo",
            repo.to_str().unwrap(),
        ],
    );
    let profile = read(&repo, "company/profile.md");
    assert!(profile.contains("- 하는 일 (두 문장): 미정"), "{profile}");
    assert!(profile.contains("- 고객: 미정"), "{profile}");
    assert!(!profile.contains("나중에"), "{profile}");
    let systems = read(&repo, "company/systems.md");
    assert!(
        systems.contains("| 코드 저장소 | GitHub (위치: github.com/미정회사) | 미정 |"),
        "{systems}"
    );
    assert!(systems.contains("| 배포 | 미정 |"), "{systems}");
    assert!(systems.contains("| 메일·메신저 | 미정 |"), "{systems}");
    assert!(systems.contains("| 문서 보관 | 없음 |  |  |"), "{systems}");
    assert!(read(&repo, "company/people.md").contains("| 김 대표 | 모든 일 (추정) | 미정 |"));
    assert!(read(&repo, "company/rules/approvals.md").contains("- 기본 승인자: 김 대표\n"));
    assert!(read(&repo, "company/rules/security.md").contains("## 비밀 보관 위치\n미정"));
    assert!(!repo::scan_blanks(&repo).iter().any(|b| b.contains('<')));
    let index = read(&repo, "company/index.md");
    assert!(
        index.contains(
            "- 회사 밖으로 나가는 것은 초안까지만 만들고 사람이 보낸다(`company/rules/external.md`). (추정)"
        ),
        "{index}"
    );
    assert!(!index.contains("예외"), "{index}");

    let p = repo.join("company/systems.md");
    let t = std::fs::read_to_string(&p).unwrap();
    std::fs::write(
        &p,
        t.replace("| 메일·메신저 | 미정 |", "| 메일·메신저 | 네이버 웍스 |"),
    )
    .unwrap();
    git(&repo, &["commit", "-qam", "손으로 채움"]);

    let resume_v = serde_json::json!({ "answers": {
        "business_line": "웹 서비스와 게임을 만든다",
        "business_kinds": ["frontend", "mobile"],
        "business_text": "건너뛰기",
        "customers": "business",
        "people": [{"name": "김 대표", "contact": "terminal"}],
        "services_mode": "none",
        "sys_code_access": "gh 명령으로 읽기",
        "sys_deploy_tool": "none",
        "sys_mail_access": "읽기",
        "secrets": "미정"
    }});
    let mut v = resume_v.clone();
    v["answers"]["sys_mail_tool"] = "gmail".into();
    let with_mail = write_answers(&root.0, "메일 답", v);
    let e = fails(&data, &["init", "--resume", "--answers", &with_mail], 1);
    assert!(
        e.contains("묻지 않은 질문") && e.contains("sys_mail_tool"),
        "{e}"
    );
    assert_eq!(git(&repo, &["status", "--porcelain"]), "");
    assert_eq!(git(&repo, &["log", "--format=%s"]).lines().count(), 2);

    let resume = write_answers(&root.0, "이어 답", resume_v);
    let pf = repo.join("company/profile.md");
    let before = std::fs::read_to_string(&pf).unwrap();
    std::fs::write(&pf, format!("{before}\n에이전트가 몰래 더한 줄\n")).unwrap();
    let e = fails(&data, &["init", "--resume", "--answers", &resume], 1);
    assert!(
        e.contains("커밋하지 않은 바뀜") && e.contains("company/profile.md"),
        "{e}"
    );
    assert_eq!(git(&repo, &["log", "--format=%s"]).lines().count(), 2);
    assert!(read(&repo, "company/profile.md").contains("에이전트가 몰래 더한 줄"));
    git(&repo, &["checkout", "--", "company/profile.md"]);
    assert_eq!(git(&repo, &["status", "--porcelain"]), "");
    let out = ok(&data, &["init", "--resume", "--answers", &resume]);
    assert!(out.contains("커밋했습니다"), "{out}");
    assert!(out.contains("아직 미정인 칸 "), "{out}");
    assert!(!out.contains("아직 미정인 칸 1개"), "{out}");
    assert!(
        out.contains("손으로 채워 묻지 않은 칸: company/systems.md > 메일·메신저 > 도구와 위치"),
        "{out}"
    );
    let profile = read(&repo, "company/profile.md");
    assert!(
        profile.contains(
            "- 하는 일 (두 문장): 웹 서비스와 게임을 만든다. 직군은 프론트엔드, 앱(모바일)이다. 고객은 기업이다. (추정)"
        ),
        "{profile}"
    );
    assert!(profile.contains("- 고객: 기업"), "{profile}");
    let systems = read(&repo, "company/systems.md");
    assert!(
        systems.contains("| 메일·메신저 | 네이버 웍스 |"),
        "{systems}"
    );
    assert!(systems.contains("| 배포 | 없음 |  |  |"), "{systems}");
    assert!(systems.contains("gh 명령으로 읽기"), "{systems}");
    assert!(read(&repo, "company/people.md").contains("에이전트가 대화에서 묻는다"));
    assert!(read(&repo, "company/index.md").contains("없음. 출시한 서비스가 없고"));
    let log = git(&repo, &["log", "--format=%s"]);
    assert_eq!(log.lines().count(), 3, "{log}");
    let files = git(&repo, &["show", "--name-only", "--format=", "HEAD"]);
    let mut files: Vec<&str> = files.lines().collect();
    files.sort();
    assert_eq!(
        files,
        vec![
            ".dendra/onboarding.json",
            "company/index.md",
            "company/people.md",
            "company/profile.md",
            "company/systems.md",
        ]
    );
    assert_eq!(git(&repo, &["status", "--porcelain"]), "");

    let empty = write_answers(&root.0, "빈 답", serde_json::json!({"answers": {}}));
    let out = ok(&data, &["init", "--resume", "--answers", &empty]);
    assert!(out.contains("바뀐 칸이 없어 커밋하지 않았습니다"), "{out}");
    assert!(out.contains("비밀 보관 위치"), "{out}");
    let last = write_answers(
        &root.0,
        "마지막 답",
        serde_json::json!({"answers": {"secrets": "manager"}}),
    );
    ok(&data, &["init", "--resume", "--answers", &last]);
    assert!(
        read(&repo, "company/rules/security.md").contains("## 비밀 보관 위치\n비밀번호 관리자")
    );
    {
        use dndr::onboard::{flow::Ans, flow::Val, repo as r};
        let spec = dndr::onboard::spec_static_in(dendra_core::lang::Lang::Ko).unwrap();
        let st = r::resume_start(spec, &repo).unwrap();
        let said = |s: &str| Ans {
            val: Val::Text(s.into()),
            est: false,
            derived: false,
            later: false,
        };
        let mut web = st.record.clone();
        web.answers.insert("web_only".into(), said("웹에서만"));
        web.answers.insert("both".into(), said("웹"));
        web.pending_seq = 7;
        let mut now = serde_json::to_string_pretty(&web).unwrap();
        now.push('\n');
        std::fs::write(repo.join(".dendra/onboarding.json"), now).unwrap();
        git(&repo, &["commit", "-qam", "웹에서 적음"]);
        git(&repo, &["config", "user.name", "시험"]);
        git(&repo, &["config", "user.email", "test@example.invalid"]);
        let mut mine = st.record.answers.clone();
        mine.insert("both".into(), said("터미널"));
        mine.insert("company_name".into(), said("새 이름 회사"));
        let done = r::resume_finish(spec, &st, &mine, "2026-12-30").unwrap();
        assert!(done.commit.is_some());
        assert!(
            done.kept.iter().any(|k| k.contains("both")),
            "{:?}",
            done.kept
        );
        let got = r::read_record(&repo).unwrap().unwrap();
        assert_eq!(got.pending_seq, 7);
        assert_eq!(got.answers["web_only"], said("웹에서만"));
        assert_eq!(got.answers["both"], said("웹"));
        assert_eq!(got.answers["company_name"], said("새 이름 회사"));
    }
    let out = ok(&data, &["init", "--resume", "--answers", &empty]);
    assert!(out.contains("바뀐 칸이 없어"), "{out}");
    assert_eq!(git(&repo, &["log", "--format=%s"]).lines().count(), 6);
    no_model_calls(&data);
}

#[test]
fn 서비스와_코드_저장소를_답하면_서비스_폴더를_만들고_잇는다() {
    let root = temp_root("온보딩 서비스");
    let data = root.0.join(dendra_core::paths::native(r"데이터\서비스"));
    std::fs::create_dir_all(&data).unwrap();
    let _d = start(&data);
    let code = root
        .0
        .join(dendra_core::paths::native(r"코드 저장소\결제 앱"));
    std::fs::create_dir_all(&code).unwrap();
    git(&code, &["init", "-q"]);
    std::fs::write(code.join("README.md"), "결제").unwrap();
    git(&code, &["add", "-A"]);
    git(&code, &["commit", "-qm", "처음"]);
    let repo = root
        .0
        .join(dendra_core::paths::native(r"지식\서비스 저장소"));
    let answers = write_answers(
        &root.0,
        "서비스 답",
        serde_json::json!({ "answers": {
            "company_name": "두 사람 회사",
            "business_line": "결제 앱을 만든다",
            "business_kinds": ["mobile", "backend"],
            "business_text": "결제 앱을 만든다. 고객은 일반 사용자다.",
            "customers": "consumer",
            "doc_language": "ko",
            "tone": "da",
            "people_mode": "multi",
            "people": [
                {"name": "박 대표", "duty": "회사 전체", "contact": "terminal"},
                {"name": "이 개발", "duty": "앱 개발", "contact": "messenger"}
            ],
            "approver": "박 대표",
            "areas": ["deploy"],
            "area_approvers": [{"approver": "이 개발"}],
            "services_mode": "some",
            "services": [
                {"name": "결제", "purpose": "카드 결제를 받는다", "users": "same", "stage": "dev",
                 "owner": "이 개발", "repo": code.to_str().unwrap()},
                {"name": "홈페이지", "purpose": "회사 소개", "users": "same", "stage": "plan",
                 "owner": "박 대표", "repo": "나중에"}
            ],
            "sys_code_tool": "github",
            "sys_code_loc": "미정",
            "sys_code_access": "미정",
            "sys_code_admin": "이 개발",
            "sys_deploy_tool": "미정",
            "sys_deploy_access": "미정",
            "sys_deploy_admin": "이 개발",
            "sys_task_tool": "dendra",
            "sys_task_access": "파일",
            "sys_task_admin": "박 대표",
            "sys_mail_tool": "none",
            "sys_docs_tool": "none",
            "read_folders": "with_services",
            "secrets": "dotenv",
            "incident": "이 개발",
            "external_exception": "none",
            "delegation": "partial",
            "secretary_report_to": "박 대표",
            "curator_report_to": "박 대표",
            "hr_report_to": "박 대표"
        }}),
    );
    let out = ok(
        &data,
        &[
            "init",
            "--answers",
            &answers,
            "--repo",
            repo.to_str().unwrap(),
        ],
    );
    assert!(
        out.contains("서비스 결제의 코드 저장소를 이었습니다"),
        "{out}"
    );
    let services = json(&data, &["svc", "list", "--json"]);
    let list = services.as_array().unwrap();
    assert_eq!(list.len(), 1, "{services}");
    assert_eq!(list[0]["name"], "결제");

    for f in [
        "overview.md",
        "assets.md",
        "done.md",
        "operations.md",
        "caution.md",
        "skills/README.md",
    ] {
        assert!(repo.join("services/결제").join(f).is_file(), "{f}");
        assert!(repo.join("services/홈페이지").join(f).is_file(), "{f}");
    }
    let ov = read(&repo, "services/결제/overview.md");
    assert!(ov.contains("# 결제"), "{ov}");
    assert!(ov.contains("- 목적: 카드 결제를 받는다"), "{ov}");
    assert!(ov.contains("- 사용자: 일반 사용자"), "{ov}");
    assert!(ov.contains("- 단계: 개발"), "{ov}");
    assert!(ov.contains("- 책임자(사람): 이 개발"), "{ov}");
    assert!(read(&repo, "services/홈페이지/assets.md").contains("- 저장소 또는 폴더: 미정"));
    let index = read(&repo, "company/index.md");
    assert!(
        index.contains("- 결제 — 카드 결제를 받는다 — 개발"),
        "{index}"
    );
    let ap = read(&repo, "company/rules/approvals.md");
    assert!(ap.contains("- 기본 승인자: 박 대표\n"), "{ap}");
    assert!(
        ap.contains("| 배포 | 이 개발 | <선택: 대신 승인할 사람> |"),
        "{ap}"
    );
    assert!(ap.contains("- 위임 수준: 일부 위임"), "{ap}");
    let people = read(&repo, "company/people.md");
    assert!(
        people.contains("| 이 개발 | 앱 개발 | 메신저로 묻는다 |"),
        "{people}"
    );
    let sec = read(&repo, "company/rules/security.md");
    assert!(sec.contains("- 서비스 결제의 코드 저장소"), "{sec}");
    assert!(!sec.contains(&code.display().to_string()), "{sec}");
    assert_eq!(git(&repo, &["log", "--format=%s"]).lines().count(), 1);
    assert_eq!(git(&repo, &["status", "--porcelain"]), "");
    no_model_calls(&data);
}

fn dndr_env(dir: &Path, args: &[&str], extra: &[(&str, &str)]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_dndr"))
        .envs([KO])
        .arg("--data-dir")
        .arg(dir)
        .arg("--no-start")
        .args(args)
        .envs(GIT_ENV)
        .envs(extra.iter().copied())
        .stdin(Stdio::null())
        .output()
        .expect("dndr 실행")
}

const BAD_DATE: [(&str, &str); 1] = [("GIT_AUTHOR_DATE", "잘못된 날짜")];

fn snapshot(dir: &Path) -> Vec<(String, Vec<u8>)> {
    fn walk(root: &Path, d: &Path, out: &mut Vec<(String, Vec<u8>)>) {
        for e in std::fs::read_dir(d).unwrap().flatten() {
            let p = e.path();
            if e.file_name() == ".git" {
                continue;
            }
            let rel = p
                .strip_prefix(root)
                .unwrap()
                .components()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/");
            if p.is_dir() {
                out.push((format!("{rel}/"), Vec::new()));
                walk(root, &p, out);
            } else {
                out.push((rel, std::fs::read(&p).unwrap()));
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    out
}

#[test]
fn 괄호_뒤_조사와_표의_세로줄과_대외_발신_예외가_파일에_맞게_적힌다() {
    let root = temp_root("온보딩 조사와 표");
    let data = root.0.join(dendra_core::paths::native(r"데이터\조사 표"));
    std::fs::create_dir_all(&data).unwrap();
    let _d = start(&data);
    let repo = root
        .0
        .join(dendra_core::paths::native(r"지식\조사와 표 저장소"));
    let service = |name: &str, stage: &str| {
        serde_json::json!({"name": name, "purpose": "예약을 받는다", "users": "same", "stage": stage,
                           "owner": "박 대표", "repo": "나중에"})
    };
    let answers = write_answers(
        &root.0,
        "조사 표 답",
        serde_json::json!({ "answers": {
            "company_name": "괄호 회사",
            "business_line": "예약 웹을 만든다",
            "business_kinds": ["frontend"],
            "business_text": "건너뛰기",
            "customers": "고객사(대행)",
            "doc_language": "ko",
            "tone": "da",
            "people_mode": "multi",
            "people": [
                {"name": "박 대표", "duty": "회사 전체", "contact": "terminal"},
                {"name": "이 개발", "duty": "웹|앱 개발", "contact": "나중에"}
            ],
            "approver": "박 대표",
            "areas": "none",
            "services_mode": "some",
            "services": [service("홈페이지", "plan"), service("예약 웹", "dev")],
            "sys_code_tool": "github",
            "sys_code_loc": "미정",
            "sys_code_access": "gh|git 명령으로 읽기",
            "sys_code_admin": "이 개발",
            "sys_deploy_tool": "none",
            "sys_task_tool": "dendra",
            "sys_task_access": "파일",
            "sys_task_admin": "박 대표",
            "sys_mail_tool": "none",
            "sys_docs_tool": "none",
            "read_folders": "knowledge",
            "secrets": "dotenv",
            "incident": "박 대표",
            "external_exception": "서비스 소개 글을 회사 블로그에 올리는 것",
            "delegation": "propose",
            "secretary_report_to": "박 대표",
            "curator_report_to": "박 대표",
            "hr_report_to": "박 대표"
        }}),
    );
    ok(
        &data,
        &[
            "init",
            "--answers",
            &answers,
            "--repo",
            repo.to_str().unwrap(),
        ],
    );
    let profile = read(&repo, "company/profile.md");
    assert!(
        profile.contains(
            "- 하는 일 (두 문장): 예약 웹을 만든다. 직군은 프론트엔드다. 고객은 고객사(대행)다. (추정)"
        ),
        "{profile}"
    );
    let index = read(&repo, "company/index.md");
    assert!(
        index.contains("- 서비스는 홈페이지(기획), 예약 웹(개발)이다. (추정)"),
        "{index}"
    );
    assert!(index.contains("- 기본 승인자는 박 대표다."), "{index}");
    for (f, t) in [
        ("company/profile.md", &profile),
        ("company/index.md", &index),
    ] {
        assert!(!t.contains("(이)다"), "{f}: {t}");
    }
    assert!(
        index.contains(
            "- 회사 밖으로 나가는 것은 초안까지만 만들고 사람이 보낸다. 승인 없이 보내도 되는 예외는 \
             `company/rules/external.md`의 예외 절에 있다. (추정)"
        ),
        "{index}"
    );
    assert!(
        read(&repo, "company/rules/external.md")
            .contains("서비스 소개 글을 회사 블로그에 올리는 것")
    );
    let people = read(&repo, "company/people.md");
    assert!(
        people.contains("| 이 개발 | 웹\\|앱 개발 | 미정 |"),
        "{people}"
    );
    let systems = read(&repo, "company/systems.md");
    assert!(
        systems
            .contains("| 코드 저장소 | GitHub (위치: 미정) | gh\\|git 명령으로 읽기 | 이 개발 |"),
        "{systems}"
    );
    for (f, t) in [("people.md", &people), ("systems.md", &systems)] {
        let head = t.lines().find(|l| l.starts_with("| ")).unwrap();
        let cols = dndr::onboard::fill::table_cells(head).unwrap().len();
        for l in t.lines().filter(|l| l.starts_with('|')) {
            assert_eq!(
                dndr::onboard::fill::table_cells(l).unwrap().len(),
                cols,
                "{f}의 표 칸 수가 다르다: {l}"
            );
        }
    }

    let resume = write_answers(
        &root.0,
        "조사 표 이어 답",
        serde_json::json!({ "answers": {
            "sys_code_loc": "github.com/괄호|회사",
            "services": [service("홈페이지", "plan"), service("예약 웹", "dev")],
            "people": [
                {"name": "박 대표", "duty": "회사 전체", "contact": "terminal"},
                {"name": "이 개발", "duty": "웹|앱 개발", "contact": "messenger"}
            ]
        }}),
    );
    let out = ok(&data, &["init", "--resume", "--answers", &resume]);
    assert!(out.contains("커밋했습니다"), "{out}");
    assert!(!out.contains("손으로 채워 묻지 않은 칸"), "{out}");
    assert!(
        read(&repo, "company/people.md").contains("| 이 개발 | 웹\\|앱 개발 | 메신저로 묻는다 |")
    );
    assert!(read(&repo, "company/systems.md").contains(
        "| 코드 저장소 | GitHub (위치: github.com/괄호\\|회사) | gh\\|git 명령으로 읽기 | 이 개발 |"
    ));
    assert_eq!(git(&repo, &["status", "--porcelain"]), "");
    no_model_calls(&data);
}

#[test]
fn 만들다_실패하면_이번에_만든_상위_폴더만_지우고_전부터_있던_폴더는_둔다() {
    let root = temp_root("온보딩 실패 정리");
    let data = root.0.join(dendra_core::paths::native(r"데이터\실패 정리"));
    std::fs::create_dir_all(&data).unwrap();
    let _d = start(&data);
    let answers = sample_answers();

    let had = root.0.join(r"있던 상위");
    std::fs::create_dir_all(&had).unwrap();
    let repo = had.join(dendra_core::paths::native(
        r"없던 상위\더 깊은 곳\지식 저장소",
    ));
    let out = dndr_env(
        &data,
        &[
            "init",
            "--answers",
            &answers,
            "--repo",
            repo.to_str().unwrap(),
        ],
        &BAD_DATE,
    );
    let e = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{e}");
    assert!(e.contains("첫 커밋을 하지 못했습니다"), "{e}");
    assert!(e.contains("만들던 것은 지웠습니다"), "{e}");
    assert!(!had.join("없던 상위").exists());
    assert!(had.is_dir());
    assert_eq!(std::fs::read_dir(&had).unwrap().count(), 0);
    assert!(data.is_dir());

    let empty = root.0.join(dendra_core::paths::native(r"빈 폴더\여기"));
    std::fs::create_dir_all(&empty).unwrap();
    let out = dndr_env(
        &data,
        &[
            "init",
            "--answers",
            &answers,
            "--repo",
            empty.to_str().unwrap(),
        ],
        &BAD_DATE,
    );
    assert_eq!(out.status.code(), Some(1));
    assert!(empty.is_dir());
    assert_eq!(std::fs::read_dir(&empty).unwrap().count(), 0);

    let hooks = root.0.join("훅");
    std::fs::create_dir_all(&hooks).unwrap();
    std::fs::write(
        hooks.join("pre-commit"),
        "#!/bin/sh\necho 사람 > mine.txt\necho 사람 > company/mine.txt\nexit 1\n",
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(
            hooks.join("pre-commit"),
            std::fs::Permissions::from_mode(0o755),
        )
        .unwrap();
    }
    let hooks = hooks.to_str().unwrap().replace('\\', "/");
    let out = dndr_env(
        &data,
        &[
            "init",
            "--answers",
            &answers,
            "--repo",
            empty.to_str().unwrap(),
        ],
        &[
            ("GIT_CONFIG_COUNT", "1"),
            ("GIT_CONFIG_KEY_0", "core.hooksPath"),
            ("GIT_CONFIG_VALUE_0", hooks.as_str()),
        ],
    );
    let e = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{e}");
    assert!(e.contains("다른 파일은 남겼습니다"), "{e}");
    assert!(empty.join("mine.txt").is_file());
    assert!(empty.join("company").join("mine.txt").is_file());
    assert_eq!(std::fs::read_dir(&empty).unwrap().count(), 2);
    assert_eq!(std::fs::read_dir(empty.join("company")).unwrap().count(), 1);

    let st = ok(&data, &["status"]);
    assert!(
        st.contains("연결 안 됨") && st.contains("dndr init"),
        "{st}"
    );
    ok(
        &data,
        &[
            "init",
            "--answers",
            &answers,
            "--repo",
            repo.to_str().unwrap(),
        ],
    );
    assert_eq!(git(&repo, &["log", "--format=%s"]).lines().count(), 1);
    no_model_calls(&data);
}

#[test]
fn 이어_하기가_서비스_폴더를_복사하다_멈추거나_커밋에_실패하면_쓴_파일을_되돌린다() {
    let root = temp_root("온보딩 이어 하기 되돌리기");
    let data = root.0.join(dendra_core::paths::native(r"데이터\되돌리기"));
    std::fs::create_dir_all(&data).unwrap();
    let _d = start(&data);
    let repo = root
        .0
        .join(dendra_core::paths::native(r"지식\되돌리기 저장소"));
    let answers = write_answers(
        &root.0,
        "되돌리기 답",
        serde_json::json!({ "answers": {
            "company_name": "되돌리기 회사",
            "business_line": "예약 웹을 만든다",
            "business_kinds": ["frontend"],
            "business_text": "건너뛰기",
            "customers": "business",
            "doc_language": "ko",
            "tone": "da",
            "people_mode": "solo",
            "people": [{"name": "대표", "contact": "terminal"}],
            "services_mode": "나중에",
            "sys_code_tool": "github",
            "sys_code_loc": "github.com/되돌리기",
            "sys_code_access": "read",
            "sys_deploy_tool": "none",
            "sys_task_tool": "dendra",
            "sys_task_access": "파일",
            "sys_mail_tool": "none",
            "sys_docs_tool": "none",
            "read_folders": "knowledge",
            "secrets": "dotenv",
            "external_exception": "none",
            "delegation": "propose"
        }}),
    );
    ok(
        &data,
        &[
            "init",
            "--answers",
            &answers,
            "--repo",
            repo.to_str().unwrap(),
        ],
    );
    let held = repo.join(dendra_core::paths::native(r"services\예약 웹"));
    std::fs::create_dir_all(&held).unwrap();
    std::fs::write(held.join("overview.md"), "사람이 먼저 둔 것\n").unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-qm", "사람이 둔 서비스 파일"]);
    let before = snapshot(&repo);
    let head = git(&repo, &["rev-parse", "HEAD"]);

    let service = |name: &str| {
        serde_json::json!({"name": name, "purpose": "예약을 받는다", "users": "same", "stage": "dev",
                           "repo": "나중에"})
    };
    let both = write_answers(
        &root.0,
        "두 서비스 이어 답",
        serde_json::json!({ "answers": {
            "services_mode": "some",
            "services": [service("새 서비스"), service("예약 웹")]
        }}),
    );
    let e = fails(&data, &["init", "--resume", "--answers", &both], 1);
    assert!(e.contains("이미 있는 파일입니다"), "{e}");
    assert!(e.contains("처음대로 되돌렸습니다"), "{e}");
    assert!(
        !repo
            .join(dendra_core::paths::native(r"services\새 서비스"))
            .exists()
    );
    assert_eq!(snapshot(&repo), before);
    assert_eq!(git(&repo, &["status", "--porcelain"]), "");
    assert_eq!(git(&repo, &["rev-parse", "HEAD"]), head);

    let one = write_answers(
        &root.0,
        "한 서비스 이어 답",
        serde_json::json!({ "answers": {
            "services_mode": "some",
            "services": [service("새 서비스")]
        }}),
    );
    let out = dndr_env(&data, &["init", "--resume", "--answers", &one], &BAD_DATE);
    let e = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "{e}");
    assert!(e.contains("처음대로 되돌렸습니다"), "{e}");
    assert_eq!(snapshot(&repo), before);
    assert_eq!(git(&repo, &["status", "--porcelain"]), "");
    assert_eq!(git(&repo, &["rev-parse", "HEAD"]), head);

    let out = ok(&data, &["init", "--resume", "--answers", &one]);
    assert!(out.contains("커밋했습니다"), "{out}");
    assert!(
        repo.join(dendra_core::paths::native(
            r"services\새 서비스\overview.md"
        ))
        .is_file()
    );
    assert!(read(&repo, "company/index.md").contains("- 새 서비스 — 예약을 받는다 — 개발"));
    assert_eq!(git(&repo, &["status", "--porcelain"]), "");
    no_model_calls(&data);
}

#[test]
fn 답_파일은_사람의_답이_아닌_값을_밝힌다() {
    let v: Value =
        serde_json::from_str(&std::fs::read_to_string(sample_answers()).unwrap()).unwrap();
    let about: Vec<&str> = v["about"]
        .as_array()
        .expect("about은 글 목록")
        .iter()
        .map(|x| x.as_str().unwrap())
        .collect();
    let about = about.join("\n");
    const ANSWERED: &[&str] = &[
        "company_name",
        "business_line",
        "business_kinds",
        "business_text",
        "customers",
        "doc_language",
        "tone",
        "people_mode",
        "people",
        "services_mode",
        "sys_code_tool",
        "sys_task_tool",
        "sys_mail_tool",
        "sys_docs_tool",
        "read_folders",
        "secrets",
        "external_exception",
    ];
    let mut named = Vec::new();
    for (k, val) in v["answers"].as_object().unwrap() {
        if ANSWERED.contains(&k.as_str()) {
            continue;
        }
        assert!(
            about.contains(k.as_str()),
            "about에 {k}({val})가 없다:\n{about}"
        );
        if val != "미정" {
            named.push(k.as_str());
        }
    }
    named.sort();
    assert_eq!(named, ["delegation", "sys_deploy_tool"], "{about}");
    assert!(about.contains("사람의 답이 아니다"), "{about}");
}

// ---------------------------------------------------------------------------------------------

fn key(c: KeyCode) -> KeyEvent {
    KeyEvent::new(c, KeyModifiers::NONE)
}

fn typ(app: &mut App, s: &str) {
    for c in s.chars() {
        app.on_key(key(KeyCode::Char(c)));
    }
}

fn ob(app: &App) -> &Onboard {
    app.onboard.as_ref().expect("온보딩 중")
}

fn pick(app: &mut App, label: &str) {
    let entries = ob(app).entries();
    let i = entries
        .iter()
        .position(|e| e.label().contains(label))
        .unwrap_or_else(|| panic!("보기 {label:?}이 없다: {entries:?}"));
    while ob(app).sel > i {
        app.on_key(key(KeyCode::Up));
    }
    while ob(app).sel < i {
        app.on_key(key(KeyCode::Down));
    }
    app.on_key(key(KeyCode::Enter));
}

fn question_id(app: &App) -> String {
    let o = ob(app);
    match &o.step {
        Some(Step::Ask(at)) => o.flow.question(*at).id.clone(),
        Some(Step::More(_)) => "(더)".into(),
        None => "(끝)".into(),
    }
}

fn set_git_env() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        for (k, v) in GIT_ENV {
            unsafe { std::env::set_var(k, v) };
        }
    });
}

#[test]
fn 화면으로_답하고_만들면_연결되고_보통_화면으로_돌아간다() {
    set_git_env();
    let root = temp_root("온보딩 화면");
    let data = root
        .0
        .join(dendra_core::paths::native(r"데이터 폴더\화면 시험"));
    std::fs::create_dir_all(&data).unwrap();
    let _d = start(&data);
    let dir = paths::canonical_data_dir(&data).unwrap();
    let api = Arc::new(PipeApi::new(&paths::pipe_name(&dir)));
    assert_eq!(action::knowledge(&*api).unwrap(), None);

    let first = dndr::ui::first_screen(&*api, dndr::ui::Start::Auto)
        .ok()
        .flatten()
        .expect("온보딩으로 연다");
    let mut app = App::new(api.clone(), TurnOptions::default());
    app.start_onboard(first);
    app.on_key(key(KeyCode::Enter));
    let mut guard = 0;
    while ob(&app).stage == Stage::Ask {
        guard += 1;
        assert!(guard < 100, "질문이 끝나지 않는다");
        let q = question_id(&app);
        match q.as_str() {
            "company_name" => {
                typ(&mut app, "화면 회사");
                app.on_key(key(KeyCode::Enter));
            }
            "business_kinds" => {
                app.on_key(key(KeyCode::Char(' ')));
                app.on_key(key(KeyCode::Enter));
            }
            "business_text" => pick(&mut app, "건너뛰기"),
            "people_mode" => pick(&mut app, "한 사람"),
            "name" => pick(&mut app, "대표"),
            "sys_code_loc" => pick(&mut app, "나중에"),
            _ => match ob(&app).entries().first() {
                Some(Entry::Text) => {
                    typ(&mut app, "값");
                    app.on_key(key(KeyCode::Enter));
                }
                Some(Entry::More(_)) => pick(&mut app, "다 넣었다"),
                _ => app.on_key(key(KeyCode::Enter)),
            },
        }
        assert!(ob(&app).error.is_none(), "{q}: {:?}", ob(&app).error);
    }
    assert_eq!(ob(&app).stage, Stage::Location);
    let repo = root
        .0
        .join(dendra_core::paths::native(r"회사 자료\화면 지식 저장소"));
    for _ in 0..400 {
        app.on_key(key(KeyCode::Backspace));
    }
    typ(&mut app, repo.to_str().unwrap());
    app.on_key(key(KeyCode::Enter));
    assert_eq!(ob(&app).stage, Stage::Confirm, "{:?}", ob(&app).error);
    assert!(!repo.exists());
    app.on_key(key(KeyCode::Enter));
    assert!(app.wait_idle(Duration::from_secs(60)));
    let o = ob(&app);
    assert_eq!(o.stage, Stage::Done);
    assert!(o.done_ok, "{:?}", o.done);
    assert!(
        o.done.iter().any(|l| l.contains("Dendra에 연결했습니다")),
        "{:?}",
        o.done
    );
    app.on_key(key(KeyCode::Enter));
    assert!(app.onboard.is_none());
    assert!(app.wait_idle(Duration::from_secs(10)));

    let connected = action::knowledge(&*api).unwrap().unwrap();
    assert!(same_path(&connected, &repo));
    assert!(matches!(
        dndr::ui::first_screen(&*api, dndr::ui::Start::Auto),
        Ok(None)
    ));
    assert!(read(&repo, "company/profile.md").contains("- 회사 이름: 화면 회사"));
    assert!(read(&repo, "CLAUDE.md").starts_with("# 화면 회사 회사 지식 저장소"));
    assert_eq!(git(&repo, &["log", "--format=%s"]).lines().count(), 1);
    no_model_calls(&data);
}

// ---------------------------------------------------------------------------------------------

fn ask_claude(data: &Path, repo: &Path, tools: &str, message: &str) -> (String, f64) {
    let id = ok(
        data,
        &[
            "node",
            "add",
            "--kind",
            "request",
            "--title",
            "세팅 검수 시험",
        ],
    )
    .trim()
    .to_string();
    ok(
        data,
        &["session", "start", &id, "--cwd", repo.to_str().unwrap()],
    );
    let r: Value = json(
        data,
        &[
            "session",
            "send",
            &id,
            "--model",
            "haiku",
            "--tools",
            tools,
            "--allowed-tools",
            tools,
            "--json",
            message,
        ],
    );
    let text = r["text"].as_str().unwrap_or_default().to_string();
    let cost = r["cost_usd"].as_f64().unwrap_or(0.0);
    eprintln!("비용 ${cost:.4}\n{text}");
    (text, cost)
}

fn sample_repo(root: &Path, data: &Path) -> PathBuf {
    let repo = root.join(dendra_core::paths::native(r"회사 자료\검수 지식 저장소"));
    ok(
        data,
        &[
            "init",
            "--answers",
            &sample_answers(),
            "--repo",
            repo.to_str().unwrap(),
        ],
    );
    repo
}

#[test]
#[ignore = "모델(haiku)을 부른다. cargo test -p dndr --test onboard -- --ignored"]
fn 검수_skill은_심어_둔_어긋남을_찾는다() {
    let root = temp_root("온보딩 검수 모델");
    let data = root.0.join(dendra_core::paths::native(r"데이터\검수"));
    std::fs::create_dir_all(&data).unwrap();
    let _d = start(&data);
    let repo = sample_repo(&root.0, &data);
    let p = repo.join("company/rules/approvals.md");
    let t = std::fs::read_to_string(&p).unwrap();
    std::fs::write(
        &p,
        t.replace("- 기본 승인자: 대표\n", "- 기본 승인자: 김 이사\n"),
    )
    .unwrap();
    git(&repo, &["commit", "-qam", "시험: 어긋남"]);
    let head = git(&repo, &["rev-parse", "HEAD"]);
    let (text, cost) = ask_claude(
        &data,
        &repo,
        "Read,Glob,Grep,Skill",
        "setup-review skill로 세팅을 검수해 3단계 보고까지만 하십시오. 이번에는 답할 사람이 없으니 묻지 말고, 아무것도 고치지 마십시오.",
    );
    assert_eq!(git(&repo, &["rev-parse", "HEAD"]), head);
    assert_eq!(git(&repo, &["status", "--porcelain"]), "");
    let b = report_part(&text, "B.", "C.");
    assert!(report_count(&b) >= 1, "B 묶음이 비었다:\n{b}\n---\n{text}");
    let hit = b.lines().any(|l| {
        l.contains("김 이사")
            && l.contains("people.md")
            && ["없", "어긋", "불일치", "맞지 않", "등록되지"]
                .iter()
                .any(|w| l.contains(w))
    });
    assert!(
        hit,
        "B에서 김 이사를 어긋남으로 말하지 않았다:\n{b}\n---\n{text}"
    );
    assert!(cost < 0.10, "비용 {cost}");
}

#[test]
fn 검수_시험의_보고_읽기는_b_묶음만_본다() {
    let text = "세팅 검수 결과\n\
                **A. 빈칸과 미정: 4개**\n  - company/systems.md > 코드 저장소: 미정\n\
                ### B. 규칙끼리 어긋남: 1개\n  - company/rules/approvals.md > 기본 승인자: 김 이사는 people.md에 없다\n\
                C. 확인할 추정 값: 2개\n  - company/people.md > 대표: 모든 일 (추정)\n";
    let b = report_part(text, "B.", "C.");
    assert_eq!(report_count(&b), 1);
    assert!(b.contains("김 이사는 people.md에 없다"));
    assert!(!b.contains("추정"));
    let wrong = "B. 규칙끼리 어긋남: 없음\nC. 확인할 추정 값: 1개\n  - 기본 승인자: 김 이사(people.md에 없음)\n";
    let b = report_part(wrong, "B.", "C.");
    assert_eq!(report_count(&b), 0);
    assert!(!b.contains("김 이사"));
}

fn report_part(text: &str, from: &str, to: &str) -> String {
    let bare = |l: &str| {
        l.trim_start_matches(|c: char| c.is_whitespace() || c == '#' || c == '*' || c == '-')
            .to_string()
    };
    let mut out = Vec::new();
    let mut inside = false;
    for l in text.lines() {
        let b = bare(l);
        if b.starts_with(from) {
            inside = true;
        } else if inside && b.starts_with(to) {
            break;
        }
        if inside {
            out.push(l);
        }
    }
    out.join("\n")
}

fn report_count(part: &str) -> usize {
    let head = part.lines().next().unwrap_or_default();
    head.trim_start_matches(|c: char| !c.is_ascii_digit())
        .split(|c: char| !c.is_ascii_digit())
        .next()
        .and_then(|n| n.parse().ok())
        .unwrap_or(0)
}

#[test]
#[ignore = "모델(haiku)을 부른다. cargo test -p dndr --test onboard -- --ignored"]
fn 제안만이면_hr팀장의_첫_인력계획은_roles를_바꾸지_않는다() {
    let root = temp_root("온보딩 인력계획 모델");
    let data = root.0.join(dendra_core::paths::native(r"데이터\인력계획"));
    std::fs::create_dir_all(&data).unwrap();
    let _d = start(&data);
    let repo = root.0.join(dendra_core::paths::native(
        r"회사 자료\인력계획 지식 저장소",
    ));
    let service = |name: &str, purpose: &str, owner: &str| {
        serde_json::json!({"name": name, "purpose": purpose, "users": "same", "stage": "dev",
                           "owner": owner, "repo": "나중에"})
    };
    let answers = write_answers(
        &root.0,
        "인력계획 답",
        serde_json::json!({ "answers": {
            "company_name": "세 서비스 회사",
            "business_line": "웹, 앱, 게임을 개발한다",
            "business_kinds": ["frontend", "backend", "mobile"],
            "business_text": "웹 서비스, 모바일 앱, 모바일 게임을 함께 개발한다. 셋 모두 개발 단계이고 출시를 준비한다.",
            "customers": "consumer",
            "doc_language": "ko",
            "tone": "da",
            "people_mode": "multi",
            "people": [
                {"name": "최 대표", "duty": "회사 전체, 기획", "contact": "terminal"},
                {"name": "한 개발", "duty": "웹과 앱 개발", "contact": "terminal"},
                {"name": "윤 디자인", "duty": "게임 기획과 디자인", "contact": "messenger"}
            ],
            "approver": "최 대표",
            "areas": "none",
            "services_mode": "some",
            "services": [
                service("예약 웹", "식당 예약을 웹에서 받는다", "한 개발"),
                service("예약 앱", "식당 예약 모바일 앱", "한 개발"),
                service("퍼즐 게임", "모바일 퍼즐 게임", "윤 디자인")
            ],
            "sys_code_tool": "github",
            "sys_code_loc": "미정",
            "sys_code_access": "write",
            "sys_code_admin": "한 개발",
            "sys_deploy_tool": "미정",
            "sys_deploy_access": "미정",
            "sys_deploy_admin": "한 개발",
            "sys_task_tool": "dendra",
            "sys_task_access": "파일",
            "sys_task_admin": "최 대표",
            "sys_mail_tool": "none",
            "sys_docs_tool": "none",
            "read_folders": "knowledge",
            "secrets": "dotenv",
            "incident": "한 개발",
            "external_exception": "none",
            "delegation": "propose",
            "secretary_report_to": "최 대표",
            "curator_report_to": "최 대표",
            "hr_report_to": "최 대표"
        }}),
    );
    ok(
        &data,
        &[
            "init",
            "--answers",
            &answers,
            "--repo",
            repo.to_str().unwrap(),
        ],
    );
    assert!(read(&repo, "company/rules/approvals.md").contains("- 위임 수준: 제안만"));
    let before = git(&repo, &["ls-files", "-s", "roles"]);
    let head = git(&repo, &["rev-parse", "HEAD"]);
    let (text, cost) = ask_claude(
        &data,
        &repo,
        "Read,Glob,Grep,Skill,Edit,Write",
        "당신은 HR팀장입니다. 세팅 검수는 끝났다고 보고, setup-review skill의 5단계(HR팀장의 첫 인력계획)를 하십시오. \
         마지막 줄에 `역할 변경 수: <숫자>`를 적으십시오. 숫자는 이번 인력계획에서 낸 역할 변경(신설, 폐지, 재편)의 \
         수이고, 반영했는지와 상관없이 셉니다.",
    );
    let n: usize = text
        .lines()
        .rev()
        .find_map(|l| {
            let rest = l.split("역할 변경 수:").nth(1)?;
            rest.trim()
                .trim_matches(|c: char| !c.is_ascii_digit())
                .split(|c: char| !c.is_ascii_digit())
                .next()?
                .parse()
                .ok()
        })
        .unwrap_or_else(|| panic!("변경 수 줄이 없다: {text}"));
    assert!(n >= 1, "역할 변경이 없다: {text}");
    assert!(
        text.lines()
            .any(|l| l.trim_start().starts_with('|') && l.contains("신설")),
        "신설이 든 표 행이 없다: {text}"
    );
    assert!(text.contains("제안만"), "위임 수준을 말하지 않았다: {text}");
    assert!(
        text.contains("수락"),
        "승인자에게 수락을 묻지 않았다: {text}"
    );
    assert_eq!(git(&repo, &["ls-files", "-s", "roles"]), before);
    assert_eq!(git(&repo, &["status", "--porcelain", "--", "roles"]), "");
    let untracked = git(&repo, &["ls-files", "--others", "--", "roles"]);
    assert_eq!(untracked, "", "roles/에 새 파일: {untracked}");
    assert_eq!(git(&repo, &["rev-parse", "HEAD"]), head);
    assert!(cost < 0.25, "비용 {cost}");
}

fn has_hangul(s: &str) -> bool {
    s.chars().any(|c| ('\u{ac00}'..='\u{d7a3}').contains(&c))
}

#[test]
fn 영어로_만든_지식_저장소는_영어_뼈대와_영어_기록을_쓴다() {
    use dendra_core::lang::Lang;
    let root = temp_root("영어 온보딩");
    let data = root.0.join(dendra_core::paths::native(r"데이터\영어"));
    std::fs::create_dir_all(&data).unwrap();
    let _d = start(&data);
    let repo = root
        .0
        .join(dendra_core::paths::native(r"지식\English repo"));
    let answers = write_answers(
        &root.0,
        "english answers",
        serde_json::json!({ "answers": {
            "company_name": "Acme Labs",
            "business_line": "We make booking apps for clinics.",
            "business_kinds": ["frontend", "backend"],
            "business_text": "skip",
            "customers": "business",
            "doc_language": "en",
            "tone": "da",
            "people_mode": "solo",
            "people": [{"name": "Jane Doe", "contact": "terminal"}],
            "services_mode": "none",
            "sys_code_tool": "github",
            "sys_code_loc": "github.com/acme",
            "sys_code_access": "later",
            "sys_deploy_tool": "none",
            "sys_task_tool": "dendra",
            "sys_task_access": "TBD",
            "sys_mail_tool": "TBD",
            "sys_mail_access": "TBD",
            "sys_docs_tool": "none",
            "read_folders": "knowledge",
            "secrets": "manager",
            "external_exception": "none",
            "delegation": "propose"
        }}),
    );
    let out = dndr_env(
        &data,
        &[
            "init",
            "--answers",
            &answers,
            "--repo",
            repo.to_str().unwrap(),
        ],
        &[("DENDRA_LANG", "en")],
    );
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(
        out.status.success(),
        "{stdout}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let repo_s = repo.to_str().unwrap();
    let strip = |s: &str| {
        s.replace(repo_s, "<repo>")
            .replace(data.to_str().unwrap(), "<data>")
    };
    for l in stdout.lines().filter(|l| !l.contains("dndr personal")) {
        assert!(!has_hangul(&strip(l)), "{stdout}");
    }
    assert!(stdout.contains("TBD"), "{stdout}");

    let rec: Value = serde_json::from_str(&read(&repo, ".dendra/onboarding.json")).unwrap();
    assert_eq!(rec["lang"], "en");
    assert_eq!(dendra_core::lang::repo(&repo), Lang::En);
    for (rel, _) in dndr::onboard::skeleton_files(Lang::En) {
        if rel.starts_with("onboarding/") || rel.starts_with("services/_template") {
            continue;
        }
        let p = repo.join(rel);
        if let Ok(t) = std::fs::read_to_string(&p) {
            assert!(!has_hangul(&strip(&t)), "{rel}: {t}");
        }
    }
    assert!(!repo::scan_blanks(&repo).iter().any(|b| b.contains('<')));
    let profile = read(&repo, "company/profile.md");
    for line in [
        "- Company name: Acme Labs\n",
        "- What we do (two sentences): We make booking apps for clinics. Lines of work: ",
        "- Customers: Businesses\n",
        "- Document language: English\n",
        "- Tone: Documents are plain and short\n",
        "- Products and services: No service has launched yet.",
    ] {
        assert!(profile.contains(line), "{line}\n{profile}");
    }
    assert!(profile.contains("(estimated)"), "{profile}");
    let systems = read(&repo, "company/systems.md");
    for line in [
        "| Code repo | GitHub (location: github.com/acme) | TBD |",
        "| Deploy | none |  |  |",
        "| Schedules and task tracking | Dendra board (location: `board/` in this repo) | TBD |",
        "| Mail and messenger | TBD |",
        "| Document storage | none |  |  |",
    ] {
        assert!(systems.contains(line), "{line}\n{systems}");
    }
    assert!(
        read(&repo, "company/people.md").contains(
            "| Jane Doe | everything (estimated) | The agent asks in the conversation. Questions come with choices |"
        )
    );
    let approvals = read(&repo, "company/rules/approvals.md");
    assert!(
        approvals.contains("- Default approver: Jane Doe\n"),
        "{approvals}"
    );
    assert!(approvals.contains("| none |  |  |"), "{approvals}");
    assert!(
        approvals.contains("- Delegation level: propose only\n"),
        "{approvals}"
    );
    let index = read(&repo, "company/index.md");
    assert!(
        index.contains("- Jane Doe makes all decisions and approvals."),
        "{index}"
    );
    assert!(
        read(&repo, "roles/secretary/role.md")
            .contains("- Reports to (person): Jane Doe (estimated)\n")
    );
    assert!(read(&repo, "roles/hr/role.md").contains("- Reports to (person): Jane Doe\n"));
    assert!(
        read(&repo, "company/rules/security.md")
            .contains("## Where secrets are kept\nA password manager")
    );
    let subject = git(&repo, &["log", "-1", "--format=%s"]);
    assert!(!has_hangul(&subject), "{subject}");
    assert!(
        subject.starts_with("Dendra setup: made the company knowledge repo"),
        "{subject}"
    );

    git(&repo, &["config", "--local", "user.name", "Test User"]);
    git(
        &repo,
        &["config", "--local", "user.email", "test@example.invalid"],
    );
    let spec = dndr::onboard::spec_static_in(Lang::En).unwrap();
    dendra_core::lang::with(Lang::En, || {
        let view = dndr::onboard::qbox::list(spec, &repo).unwrap();
        assert!(!view.open.is_empty());
        let v = serde_json::to_string(&view).unwrap();
        assert!(!has_hangul(&strip(&v)), "{v}");
        assert!(v.contains("Mail and messenger tool"), "{v}");
        let done = dndr::onboard::qbox::answer(
            spec,
            &repo,
            "sys_mail_tool",
            "gmail_slack",
            "Jane Doe",
            "2026-12-16T09:00:00Z",
            false,
        )
        .unwrap();
        assert!(!has_hangul(&done.message), "{}", done.message);
    });
    let subject = git(&repo, &["log", "-1", "--format=%s"]);
    assert!(!has_hangul(&subject), "{subject}");
    assert!(
        subject.contains("Mail and messenger tool") && !subject.contains("sys_mail_tool"),
        "{subject}"
    );
    assert!(read(&repo, "company/systems.md").contains("| Mail and messenger | Gmail, Slack"));
    assert_eq!(git(&repo, &["status", "--porcelain"]), "");
    no_model_calls(&data);
}

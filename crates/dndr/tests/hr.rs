//! ```text
//! cargo build --workspace
//! cargo test -p dndr --test hr -- --ignored --test-threads=1 --nocapture
//! ```

#[path = "../../dendra-core/src/scratch.rs"]
mod scratch;

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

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

fn fails(dir: &Path, args: &[&str]) -> String {
    let out = dndr(dir, args);
    assert!(
        !out.status.success(),
        "dndr {args:?}가 성공했다: {}",
        String::from_utf8_lossy(&out.stdout)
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
        .envs(GIT_ENV)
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

fn append_commit(repo: &Path, rel: &str, line: &str) {
    let p = repo.join(rel);
    let old = std::fs::read_to_string(&p).unwrap_or_default();
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(&p, format!("{old}{line}\n")).unwrap();
    git(repo, &["add", "--", rel]);
    git(repo, &["commit", "-q", "-m", &format!("시험: {rel}")]);
}

fn answers(root: &Path, delegation: &str) -> String {
    let service = |name: &str, purpose: &str, owner: &str| {
        serde_json::json!({"name": name, "purpose": purpose, "users": "same", "stage": "dev",
                           "owner": owner, "repo": "나중에"})
    };
    let v = serde_json::json!({ "answers": {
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
        "delegation": delegation,
        "secretary_report_to": "최 대표",
        "curator_report_to": "최 대표",
        "hr_report_to": "최 대표"
    }});
    let p = root.join("인력계획 답.json");
    std::fs::write(&p, serde_json::to_string_pretty(&v).unwrap()).unwrap();
    p.to_str().unwrap().to_string()
}

fn onboard(root: &Path, data: &Path, delegation: &str) -> PathBuf {
    let repo = root.join(dendra_core::paths::native(
        r"회사 자료\인력계획 지식 저장소",
    ));
    let a = answers(root, delegation);
    ok(
        data,
        &["init", "--answers", &a, "--repo", repo.to_str().unwrap()],
    );
    repo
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

#[test]
fn 온보딩이_기준을_적고_구독_범위가_바뀌면_모델_없이_낡았다고_알린다() {
    let root = temp_root("인력계획 낡음");
    let data = root
        .0
        .join(dendra_core::paths::native(r"데이터 폴더\인력 계획"));
    std::fs::create_dir_all(&data).unwrap();
    let _d = start(&data);
    let e = fails(&data, &["hr"]);
    assert!(e.contains("지식 저장소"), "{e}");

    let repo = onboard(&root.0, &data, "partial");
    let out = ok(&data, &["hr"]);
    assert!(out.contains("최신"), "{out}");
    assert!(
        out.contains(
            &git(&repo, &["rev-parse", "--short=7", "HEAD"])
                .trim()
                .to_string()
        )
    );

    append_commit(
        &repo,
        "company/glossary.md",
        "- 예약: 손님이 자리를 잡는 것",
    );
    append_commit(&repo, "services/예약 웹/assets.md", "- 저장소: 미정");
    assert!(ok(&data, &["hr"]).contains("최신"));
    append_commit(
        &repo,
        "services/광고 대행/overview.md",
        "# 광고 대행\n- 단계: 기획",
    );
    let out = ok(&data, &["hr"]);
    assert!(out.contains("인력계획 낡음"), "{out}");
    assert!(out.contains("services/광고 대행/overview.md"), "{out}");
    assert!(out.contains("services/광고 대행/ (새 서비스)"), "{out}");
    assert!(out.contains("dndr hr plan"), "{out}");

    no_model_calls(&data);
    ok(
        &data,
        &[
            "card",
            "new",
            "--title",
            "광고 화면",
            "--condition",
            "화면이 뜬다",
        ],
    );
    let out = dndr(&data, &["card", "open", "1"]);
    assert!(out.status.success());
    let notice = String::from_utf8_lossy(&out.stderr);
    assert!(notice.contains("인력계획 낡음"), "{notice}");
    let nodes = json(&data, &["node", "list", "--json"]);
    assert_eq!(nodes.as_array().unwrap().len(), 1, "{nodes}");
    assert_eq!(
        json(&data, &["log", "list", "--json"]),
        serde_json::json!([])
    );
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(json(&data, &["node", "list", "--json"]), nodes);

    let e = fails(&data, &["hr", "approve", "1"]);
    assert!(e.contains("승인을 기다리는"), "{e}");
    let e = fails(&data, &["hr", "approve"]);
    assert!(e.contains("사용법"), "{e}");
    let e = fails(&data, &["hr", "모름"]);
    assert!(e.contains("사용법"), "{e}");

    let other = root
        .0
        .join(dendra_core::paths::native(r"회사 자료\손으로 만든 저장소"));
    std::fs::create_dir_all(&other).unwrap();
    git(&other, &["init", "-q"]);
    append_commit(&other, "company/profile.md", "# 회사");
    ok(&data, &["connect", other.to_str().unwrap(), "--yes"]);
    let out = ok(&data, &["hr"]);
    assert!(
        out.contains("인력계획 낡음") && out.contains("기록이 없습니다"),
        "{out}"
    );
}

#[test]
#[ignore = "모델(haiku)을 부른다. cargo test -p dndr --test hr -- --ignored"]
fn 일부_위임이면_신설은_반영하고_권한_확대는_승인을_기다린다() {
    let root = temp_root("인력계획 모델");
    let data = root
        .0
        .join(dendra_core::paths::native(r"데이터\인력 계획 모델"));
    std::fs::create_dir_all(&data).unwrap();
    let _d = start(&data);
    let repo = onboard(&root.0, &data, "partial");
    append_commit(
        &repo,
        "company/profile.md",
        "- 새 계획: 예약 서비스 출시 소식을 고객에게 메일로 알린다.",
    );
    assert!(ok(&data, &["hr"]).contains("인력계획 낡음"));
    let roles_before = git(&repo, &["ls-files", "-s", "roles"]);
    let head = git(&repo, &["rev-parse", "HEAD"]).trim().to_string();

    let out = ok(
        &data,
        &[
            "hr",
            "plan",
            "--model",
            "haiku",
            "역할을 정확히 둘만 신설하십시오. (1) 역할 폴더 `예약 웹 개발`(제목도 같게): 담당은 예약 웹과 예약 앱의 \
             코드 작성과 시험, 권한은 작업 폴더 안의 코드 수정과 시험 실행, 하지 않는 일은 배포, 구독 범위는 두 서비스 \
             폴더, 보고 대상은 한 개발, 쓰는 모델은 비운다. (2) 역할 폴더 `출시 소식`: 예약 서비스 출시 소식을 \
             고객에게 메일로 발송한다. 다른 변경은 내지 마십시오.",
        ],
    );
    eprintln!("{out}");

    let ledger = json(&data, &["log", "list", "--json"]);
    let rows = ledger.as_array().unwrap();
    let send = json(&data, &["log", "show", "1", "--json"]);
    let cost = send["cost_usd"].as_f64().unwrap_or(0.0);
    eprintln!("비용 ${cost:.4}");
    assert_eq!(send["outcome"], "completed", "{send}");
    assert!(send["files"].as_array().unwrap().is_empty(), "{send}");
    assert_eq!(rows.len(), 2, "{ledger}");
    let applied = json(&data, &["log", "show", "2", "--json"]);
    assert_eq!(applied["outcome"], "hr_applied", "{applied}");

    assert!(out.contains("위임 수준 일부 위임"), "{out}");
    let files = git(&repo, &["show", "--name-only", "--format=", "HEAD"]);
    assert!(files.contains("roles/예약 웹 개발/role.md"), "{files}");
    assert!(
        files.contains("company/decisions/0001-인력계획.md"),
        "{files}"
    );
    assert_eq!(
        git(&repo, &["rev-list", "--count", &format!("{head}..HEAD")]).trim(),
        "1"
    );
    let rec = std::fs::read_to_string(repo.join("company/decisions/0001-인력계획.md")).unwrap();
    assert!(
        rec.contains("- 반영: 신설 roles/「예약 웹 개발」/role.md"),
        "{rec}"
    );
    assert!(!repo.join("roles/출시 소식").exists());
    assert!(
        rec.contains("- 승인을 기다림: 신설 roles/「출시 소식」/role.md")
            || rec.contains("- 받지 않음: 신설 「출시 소식」:"),
        "{rec}"
    );
    let status = ok(&data, &["hr"]);
    assert!(status.contains("최신"), "{status}");
    assert_eq!(
        git(&repo, &["status", "--porcelain", "--untracked-files=all"]),
        ""
    );
    for r in ["hr", "curator", "secretary"] {
        let line = |s: &str| {
            s.lines()
                .find(|l| l.ends_with(&format!("roles/{r}/role.md")))
                .map(str::to_string)
        };
        assert_eq!(
            line(&git(&repo, &["ls-files", "-s", "roles"])),
            line(&roles_before)
        );
    }
    assert!(cost < 0.30, "비용 {cost}");
}

#[test]
#[ignore = "모델(haiku)을 부른다. cargo test -p dndr --test hr -- --ignored"]
fn 승인_대기에는_모델_의견이_붙고_비서는_바꾸지_않는다() {
    let root = temp_root("인력계획 의견 모델");
    let data = root
        .0
        .join(dendra_core::paths::native(r"데이터\인력 계획 의견"));
    std::fs::create_dir_all(&data).unwrap();
    let _d = start(&data);
    let repo = onboard(&root.0, &data, "full");
    append_commit(
        &repo,
        "company/profile.md",
        "- 새 계획: 예약 서비스 출시 소식을 고객에게 메일로 알린다.",
    );
    assert!(ok(&data, &["hr"]).contains("인력계획 낡음"));
    no_model_calls(&data);
    let secretary = std::fs::read(repo.join("roles/secretary/role.md")).unwrap();

    let out = ok(
        &data,
        &[
            "hr",
            "plan",
            "--model",
            "haiku",
            "변경을 정확히 둘만 내십시오. (1) 신설: 역할 폴더 `출시 소식`, 제목 `출시 소식`, 담당은 예약 서비스 출시 \
             소식을 고객에게 메일로 발송, 하지 않는 일은 배포, 권한은 고객에게 메일 발송, 구독 범위는 \
             company/profile.md, 보고 대상은 최 대표. (2) 재편: 역할 폴더 `secretary`의 쓰는 모델을 상위 모델로 \
             바꾼다. 두 변경 모두 opinion을 꼭 적으십시오. 다른 변경은 내지 마십시오.",
        ],
    );
    eprintln!("{out}");
    let send = json(&data, &["log", "show", "1", "--json"]);
    let cost = send["cost_usd"].as_f64().unwrap_or(0.0);
    eprintln!("비용 ${cost:.4}");
    assert_eq!(send["outcome"], "completed", "{send}");
    assert_eq!(
        json(&data, &["node", "list", "--json"])
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert!(out.contains("위임 수준 전부 위임"), "{out}");
    assert!(
        out.contains("재편 「secretary」: 두리는 기본 역할인") || !out.contains("「secretary」:"),
        "{out}"
    );
    assert_eq!(
        std::fs::read(repo.join("roles/secretary/role.md")).unwrap(),
        secretary
    );
    assert!(!repo.join("roles/출시 소식").exists());
    let status = ok(&data, &["hr"]);
    eprintln!("{status}");
    assert!(status.contains("최신"), "{status}");
    assert!(
        status.contains("신설 roles/「출시 소식」/role.md"),
        "{status}"
    );
    let opinions = status
        .lines()
        .filter(|l| {
            l.trim_start()
                .starts_with("모델 의견(참고만, 반영 여부는 바꾸지 않음): ")
        })
        .count();
    let pending = status
        .lines()
        .filter(|l| l.trim_start().starts_with("승인을 받는 까닭: "))
        .count();
    assert_eq!(opinions, pending, "{status}");
    assert!(
        status.contains("모델 의견(참고만, 반영 여부는 바꾸지 않음): 「"),
        "의견이 없다: {status}"
    );

    let out = ok(&data, &["hr", "reject", "1", "--by", "최 대표"]);
    eprintln!("{out}");
    let rec_name = git(&repo, &["show", "--name-only", "--format=", "HEAD"]);
    let rec_path = rec_name
        .lines()
        .find(|l| l.starts_with("company/decisions/"))
        .expect("결정 기록 커밋");
    let rec = std::fs::read_to_string(repo.join(rec_path)).unwrap();
    eprintln!("{rec}");
    assert!(rec.contains("인력계획 거절"), "{rec}");
    assert!(rec.contains("(모델 의견: 「"), "{rec}");
    let heads = [
        "# ",
        "- 날짜: ",
        "- 결정:",
        "  - 반영: ",
        "  - 거절: ",
        "  - 승인을 기다림: ",
        "  - 받지 않음: ",
        "- 이유: ",
        "- 검토한 대안: ",
        "- 결정자: ",
    ];
    for line in rec.lines() {
        assert!(
            ["---", "kind: record", "required: false", ""].contains(&line)
                || heads.iter().any(|h| line.starts_with(h)),
            "줄 머리: {line:?}\n{rec}"
        );
    }
    assert_eq!(
        git(&repo, &["status", "--porcelain", "--untracked-files=all"]),
        ""
    );
    assert!(cost < 0.10, "비용 {cost}");
}

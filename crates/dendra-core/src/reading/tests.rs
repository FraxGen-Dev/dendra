use std::path::{Path, PathBuf};

use serde_json::json;

use super::*;
use crate::paths::{final_path, native};
use crate::scratch::Scratch;

struct T {
    _tmp: Scratch,
    repo: PathBuf,
    outside: PathBuf,
    data: PathBuf,
    scope: Scope,
}

fn write(p: &Path, text: &str) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, text).unwrap();
}

fn link_dir(to: &Path, at: &Path) {
    #[cfg(windows)]
    {
        let made = std::process::Command::new("cmd.exe")
            .args(["/d", "/c", "mklink", "/J"])
            .arg(at)
            .arg(to)
            .output()
            .unwrap();
        assert!(made.status.success(), "{made:?}");
    }
    #[cfg(unix)]
    std::os::unix::fs::symlink(to, at).unwrap();
}

fn env() -> T {
    let tmp = Scratch::new("창 없이 읽기");
    let top = final_path(&tmp).unwrap();
    let repo = top.join(native(r"회사 자료\지식 저장소"));
    let outside = top.join("밖 폴더");
    let data = top.join(native(r"데이터 폴더\Dendra"));
    write(&repo.join(native(r"company\rules\보안.md")), "규칙");
    write(&repo.join(".git/config"), "[core]");
    write(&repo.join(".env"), "A=1");
    write(&repo.join("열쇠/server.pem"), "-");
    write(&repo.join("docs/service_k.txt"), "-");
    write(&repo.join("docs/team_account.txt"), "-");
    write(&outside.join("남의 것.txt"), "밖");
    write(&data.join("dendra.db"), "db");
    let scope = Scope {
        roots: vec![repo.clone()],
        work: None,
        cards: Vec::new(),
        data: Some(data.clone()),
        drafts: Vec::new(),
    };
    T {
        _tmp: tmp,
        repo,
        outside,
        data,
        scope,
    }
}

fn read(t: &T, path: &Path) -> bool {
    t.scope
        .tool(
            "Read",
            &json!({"file_path": path.to_str().unwrap()}),
            &t.repo,
        )
        .is_ok()
}

#[test]
fn 저장소_안의_파일만_읽는다() {
    let t = env();
    assert!(read(&t, &t.repo.join(native(r"company\rules\보안.md"))));
    for p in [
        t.outside.join("남의 것.txt"),
        t.repo
            .join("..")
            .join("..")
            .join("밖 폴더")
            .join("남의 것.txt"),
        t.repo.join(".git").join("config"),
        t.repo.join(".env"),
        t.repo.join("열쇠").join("server.pem"),
        t.repo.join("docs").join("service_k.txt"),
        t.repo.join("docs").join("team_account.txt"),
        t.data.join("dendra.db"),
        t.repo.clone(),
    ] {
        assert!(!read(&t, &p), "{p:?}");
    }
    assert!(
        t.scope
            .tool(
                "Read",
                &json!({"file_path": "company/rules/보안.md"}),
                &t.repo
            )
            .is_err()
    );
    assert!(
        t.scope
            .tool("Read", &json!({"file_path": 3}), &t.repo)
            .is_err()
    );
    assert!(t.scope.tool("Write", &json!({}), &t.repo).is_err());
}

#[cfg(windows)]
#[test]
fn 네트워크_장치_대체_스트림_꼴은_거절한다() {
    let t = env();
    let ok = t.repo.join(native(r"company\rules\보안.md"));
    let ok = ok.to_str().unwrap();
    for p in [
        format!(r"\\localhost\C$\{}", &ok[3..]),
        format!(r"\\?\{ok}"),
        format!(r"\\.\{ok}"),
        format!("{ok}:stream"),
        format!("{ok}::$DATA"),
        format!("{ok}."),
        r"\\서버\공유\a.txt".to_string(),
        t.repo.join("NUL").to_str().unwrap().to_string(),
    ] {
        assert!(!read(&t, Path::new(&p)), "{p}");
    }
}

#[test]
fn 정션과_하드_링크로는_밖을_읽지_못한다() {
    let t = env();
    link_dir(&t.outside, &t.repo.join("바로가기"));
    assert!(!read(&t, &t.repo.join("바로가기").join("남의 것.txt")));
    std::fs::hard_link(t.outside.join("남의 것.txt"), t.repo.join("같은 파일.txt")).unwrap();
    assert!(!read(&t, &t.repo.join("같은 파일.txt")));
}

#[test]
fn 찾기는_폴더_전체가_괜찮을_때만() {
    let t = env();
    let grep = |input: serde_json::Value| t.scope.tool("Grep", &input, &t.repo).is_ok();
    let glob = |input: serde_json::Value| t.scope.tool("Glob", &input, &t.repo).is_ok();
    let rules = t.repo.join("company");
    let rules = rules.to_str().unwrap();
    assert!(grep(json!({"pattern": "가격", "path": rules})));
    assert!(glob(json!({"pattern": "**/*.md", "path": rules})));
    assert!(!grep(
        json!({"pattern": "A", "path": t.repo.to_str().unwrap()})
    ));
    assert!(!grep(json!({"pattern": "A"})));
    assert!(!grep(
        json!({"pattern": "A", "path": t.repo.parent().unwrap().to_str().unwrap()})
    ));
    for bad in [
        "../*",
        "**/../x",
        "C:/Users/**",
        "/etc/*",
        r"\\a\b",
        "~/x",
        "{a,/b}",
    ] {
        assert!(!glob(json!({"pattern": bad, "path": rules})), "{bad}");
        assert!(
            !grep(json!({"pattern": "x", "glob": bad, "path": rules})),
            "{bad}"
        );
    }
    assert!(!glob(json!({"path": rules})));
    link_dir(&t.outside, &t.repo.join("company").join("바로가기"));
    assert!(!grep(json!({"pattern": "밖", "path": rules})));
}

#[test]
fn 작업_폴더는_데이터_폴더_안이어도_되고_데이터_폴더를_품으면_안_된다() {
    let t = env();
    let work = t.data.join(native(r"worktrees\서비스\001-일"));
    write(&work.join("표.csv"), "a\n1\n");
    write(&work.join(".env"), "A");
    let mut s = t.scope.clone();
    s.work = Scope::work_folder(&work, Some(&t.data), None);
    assert!(s.work.is_some());
    assert!(s.open("표.csv", &work).is_ok());
    assert!(s.open(".env", &work).is_err());
    assert!(s.open(r"..\..\..\dendra.db", &work).is_err());
    assert!(
        s.open(t.data.join("dendra.db").to_str().unwrap(), &work)
            .is_err()
    );
    assert_eq!(Scope::work_folder(&t.data, Some(&t.data), None), None);
    assert_eq!(
        Scope::work_folder(t.data.parent().unwrap(), Some(&t.data), None),
        None
    );
    let root = t.data.ancestors().last().unwrap().to_path_buf();
    assert_eq!(Scope::work_folder(&root, None, None), None);
}

#[test]
fn 회사가_읽기를_묻게_해_두었거나_설정을_읽지_못하면_대신_답하지_않는다() {
    let t = env();
    let set = t.repo.join(native(r"company\session\claude-settings.json"));
    assert!(!company_rule(&t.repo, true, read_rule));
    write(
        &set,
        r#"{"permissions": {"allow": ["Read"], "deny": ["Bash(git push *)"]}}"#,
    );
    assert!(!company_rule(&t.repo, true, read_rule));
    write(&set, r#"{"permissions": {"ask": ["Read(company/**)"]}}"#);
    assert!(company_rule(&t.repo, false, read_rule));
    write(&set, r#"{"permissions": {"deny": ["Grep"]}}"#);
    assert!(!company_rule(&t.repo, false, read_rule));
    assert!(company_rule(&t.repo, true, read_rule));
    write(&set, "{ 깨짐");
    assert!(company_rule(&t.repo, false, read_rule));
}

#[test]
fn 비서_폴더는_비밀이_아니고_비밀_이름은_그대로다() {
    for ok in ["secretary", "Secretary.md", "secretariat"] {
        assert!(!sensitive_name(ok), "{ok}");
    }
    for bad in [
        "secret",
        "secrets",
        "my-secret.txt",
        "secretary_secret.txt",
        "secretary.env",
    ] {
        assert!(sensitive_name(bad), "{bad}");
    }
}

#[test]
fn 뿌리_바로_아래의_claude는_도구_폴더뿐일_때만_읽는다() {
    let t = env();
    let repo = t._tmp.to_path_buf().join("회사 저장소");
    let repo = {
        write(&repo.join(".claude/skills/검토/SKILL.md"), "s");
        write(&repo.join("company/profile.md"), "p");
        write(&repo.join(".git"), "gitdir: C:/x");
        final_path(&repo).unwrap()
    };
    let s = Scope {
        roots: vec![repo.clone()],
        ..t.scope.clone()
    };
    let grep = |p: &Path| {
        s.tool(
            "Grep",
            &json!({"pattern": "a", "path": p.to_str().unwrap()}),
            &repo,
        )
        .is_ok()
    };
    let read = |p: &str| {
        s.tool(
            "Read",
            &json!({"file_path": repo.join(native(p)).to_str().unwrap()}),
            &repo,
        )
        .is_ok()
    };
    assert!(grep(&repo));
    assert!(grep(&repo.join(".claude").join("skills")));
    assert!(read(r".claude\skills\검토\SKILL.md"));
    assert!(!grep(&repo.join(".claude")));
    for bad in [
        "settings.json",
        "settings.local.json",
        "메모.md",
        "hooks/a.sh",
    ] {
        let at = repo.join(".claude").join(native(bad));
        write(&at, "{}");
        assert!(!grep(&repo), "{bad}");
        assert!(!read(&format!(".claude/{bad}")), "{bad}");
        assert!(read(r".claude\skills\검토\SKILL.md"), "{bad}");
        let first = repo.join(".claude").join(bad.split('/').next().unwrap());
        if first.is_dir() {
            std::fs::remove_dir_all(first).unwrap();
        } else {
            std::fs::remove_file(first).unwrap();
        }
    }
    assert!(grep(&repo));
    write(&repo.join(".claude/skills/검토/.env"), "A");
    assert!(!grep(&repo));
    std::fs::remove_file(repo.join(".claude/skills/검토/.env")).unwrap();
    write(&repo.join("company/.claude/skills/x.md"), "x");
    assert!(!grep(&repo));
    assert!(!read("company/.claude/skills/x.md"));
}

#[test]
fn 없는_파일_읽기는_윗폴더가_읽는_곳이면_둔다() {
    let t = env();
    let read = |p: &str| {
        t.scope
            .tool("Read", &json!({"file_path": p}), &t.repo)
            .is_ok()
    };
    let at = |p: &str| t.repo.join(native(p)).to_str().unwrap().to_string();
    assert!(read(&at("없는 파일.md")));
    assert!(read(&at("company/rules/work.md")));
    assert!(read(&at("없는 폴더/한글 이름.md")));
    for bad in [
        at(".env.local"),
        at("secrets/a.md"),
        at("docs/.git/x"),
        at("a.md:stream"),
        at("NUL"),
        at("company/../../밖 폴더/없음.md"),
        at("company/rules/보안.md/x"),
        t.outside.join("없음.md").to_str().unwrap().to_string(),
        t.data.join("없음.md").to_str().unwrap().to_string(),
        r"\\서버\공유\없음.md".to_string(),
        "없는.md".to_string(),
    ] {
        assert!(!read(&bad), "{bad}");
    }
    link_dir(&t.outside, &t.repo.join("바로가기"));
    assert!(!read(&at("바로가기/없음.md")));
}

#[test]
fn 같은_서비스의_다른_카드_폴더는_읽고_그_밖의_데이터는_묻는다() {
    let t = env();
    let top = t.data.join("worktrees");
    let one = top.join(native(r"투자자료\007-월보 점검"));
    let two = top.join(native(r"투자자료\008-지분"));
    let other = top.join(native(r"다른 서비스\001-일"));
    for d in [&one, &two, &other] {
        write(&d.join("drafts/초안.md"), "d");
        write(&d.join(".git"), "gitdir: C:/x");
    }
    let s = Scope {
        cards: vec![final_path(&one).unwrap(), final_path(&two).unwrap()],
        ..t.scope.clone()
    };
    let tool = |name: &str, key: &str, p: &Path| {
        s.tool(
            name,
            &json!({"pattern": "**/*.md", key: p.to_str().unwrap()}),
            &t.repo,
        )
        .is_ok()
    };
    assert!(tool(
        "Read",
        "file_path",
        &one.join("drafts").join("초안.md")
    ));
    assert!(tool("Glob", "path", &one));
    let parent = top.join("투자자료");
    assert!(tool("Glob", "path", &parent));
    assert!(tool("Grep", "path", &parent));
    assert!(
        s.open(
            two.join("drafts").join("초안.md").to_str().unwrap(),
            &t.repo
        )
        .is_ok()
    );
    for no in [&other, &top, &top.join("다른 서비스"), &t.data] {
        assert!(!tool("Glob", "path", no), "{no:?}");
    }
    assert!(!tool(
        "Read",
        "file_path",
        &other.join("drafts").join("초안.md")
    ));
    assert!(!tool("Read", "file_path", &one.join(".git")));
    write(&parent.join("몰래").join("a.md"), "a");
    assert!(!tool("Glob", "path", &parent));
    assert!(tool("Glob", "path", &one));
    write(&one.join(".env"), "A");
    assert!(!tool("Glob", "path", &one));
}

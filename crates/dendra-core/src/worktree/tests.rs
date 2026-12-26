use std::path::{Path, PathBuf};
use std::process::Command;

use super::*;

struct Temp(PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        crate::scratch::clean(&self.0);
    }
}

fn temp(name: &str) -> Temp {
    #[cfg(windows)]
    crate::proc::own_files_as_user().unwrap();
    let n = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let d = std::env::temp_dir().join(format!(
        "dendra 시험 worktree {name} {}-{n}",
        std::process::id()
    ));
    std::fs::create_dir_all(&d).unwrap();
    Temp(d)
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(["-c", "core.quotepath=false", "-c", "core.autocrlf=false"])
        .args([
            "-c",
            "user.name=시험 사용자",
            "-c",
            "user.email=t@example.invalid",
        ])
        .args(["-c", "commit.gpgsign=false"])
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

fn service_repo(root: &Path, name: &str) -> PathBuf {
    let repo = root.join(name);
    std::fs::create_dir_all(repo.join("소스")).unwrap();
    std::fs::write(repo.join(crate::paths::native(r"소스\결제.txt")), "처음\n").unwrap();
    std::fs::write(repo.join(".gitignore"), "빌드/\ntarget/\n.env\n").unwrap();
    crate::scratch::git_repo(
        &repo,
        Some("main"),
        &[],
        &[
            "core.autocrlf=false",
            "user.name=시험 사용자",
            "user.email=t@example.invalid",
        ],
        "처음",
    );
    std::fs::write(repo.join(crate::paths::native(r"소스\환불.txt")), "둘째\n").unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "둘째"]);
    paths::final_path(&repo).unwrap()
}

fn arc(worktree: &Path) -> PathBuf {
    let service = worktree.parent().unwrap();
    service
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("worktrees-보관")
        .join(service.file_name().unwrap())
        .join(worktree.file_name().unwrap())
}

fn loose_or_packed(git_dir: &Path, id: &str) -> bool {
    git_dir
        .join("objects")
        .join(&id[..2])
        .join(&id[2..])
        .is_file()
}

fn branches(repo: &Path) -> Vec<String> {
    git(repo, &["branch", "--format=%(refname:short)"])
        .lines()
        .map(str::to_string)
        .collect()
}

fn card_git(wt: &Path) -> PathBuf {
    crate::isolate::card_repo(wt).unwrap()
}

fn worktree_count(repo: &Path) -> usize {
    git(repo, &["worktree", "list", "--porcelain"])
        .lines()
        .filter(|l| l.starts_with("worktree "))
        .count()
}

#[test]
fn 폴더와_브랜치_이름은_짧고_안전하다() {
    assert_eq!(branch_name(1, "결제 오류: 환불이 두 번"), "dendra/001");
    assert_eq!(
        branch_name(12, "Fix 환불 API (v2) — 두 번 호출"),
        "dendra/012-fix-api-v2"
    );
    assert_eq!(
        branch_name(3, &"abcdefghi ".repeat(10)),
        format!("dendra/003-{}abcdefghi", "abcdefghi-".repeat(2))
    );
    assert_eq!(
        card_dir(1, "결제 오류: 환불이 두 번"),
        "001-결제-오류-환불이-두-번"
    );
    assert_eq!(card_dir(7, &"가".repeat(40)).chars().count(), 4 + 20);
    assert_eq!(card_dir(8, "???"), "008");
    assert_eq!(service_dir("결제 서비스"), "결제-서비스");
    assert_eq!(service_dir("CON"), "CON-");
    assert_eq!(service_dir("com1"), "com1-");
    assert_eq!(service_dir("::"), "service");
    let n = crate::paths::native;
    let f = folder(
        Path::new(&n(r"C:\데이터 폴더\worktrees")),
        "결제",
        5,
        "환불",
    );
    assert_eq!(f, Path::new(&n(r"C:\데이터 폴더\worktrees\결제\005-환불")));
}

#[test]
fn 관리_폴더가_git_길이를_넘으면_폴더_이름을_줄인다() {
    let n = crate::paths::native;
    let max = crate::paths::GIT_DIR_MAX - crate::paths::GIT_DIR_SPARE;
    let svc = "가".repeat(30);
    let title = "나".repeat(40);
    let short = Path::new(&n(r"C:\Users\abc\AppData\Local\Dendra\worktrees")).to_path_buf();
    let full = folder(&short, &svc, 1, &title);
    assert_eq!(admin_len(&full), Some(208));
    assert_eq!(folder_within(&short, &svc, 1, &title, max).unwrap(), full);
    let long =
        Path::new(&n(r"C:\Users\홍길동 대표님\AppData\Local\Dendra\worktrees")).to_path_buf();
    assert_eq!(admin_len(&folder(&long, &svc, 1, &title)), Some(224));
    let fit = folder_within(&long, &svc, 1, &title, max).unwrap();
    assert!(admin_len(&fit).unwrap() <= max);
    let name = fit.file_name().unwrap().to_string_lossy().to_string();
    assert!(
        name.starts_with("001-나") && name.chars().count() < 4 + 20,
        "{name}"
    );
    assert_eq!(
        fit.parent().unwrap().file_name().unwrap(),
        svc.chars().take(24).collect::<String>().as_str()
    );
    let longer = Path::new(&n(&format!(r"C:\{}\Dendra\worktrees", "데".repeat(37)))).to_path_buf();
    let fit = folder_within(&longer, &svc, 1, &title, max).unwrap();
    assert!(admin_len(&fit).unwrap() <= max);
    assert_eq!(fit.file_name().unwrap(), "001");
    assert!(
        fit.parent()
            .unwrap()
            .file_name()
            .unwrap()
            .to_string_lossy()
            .chars()
            .count()
            < 24
    );
    let huge = Path::new(&n(&format!(r"C:\{}\worktrees", "폴".repeat(70)))).to_path_buf();
    let e = folder_within(&huge, &svc, 1, &title, max).unwrap_err();
    assert!(
        e.contains("데이터 폴더 경로가 길어") && e.contains("DENDRA_HOME"),
        "{e}"
    );
    let other = Path::new(&n(r"C:\다른 곳")).to_path_buf();
    assert_eq!(
        folder_within(&other, &svc, 1, &title, 10).unwrap(),
        folder(&other, &svc, 1, &title)
    );
    let warn = crate::paths::long_warning(&huge);
    assert_eq!(warn.is_some(), cfg!(windows));
    assert!(crate::paths::long_warning(&short).is_none());
}

#[test]
fn 줄인_이름의_worktree는_데몬의_git이_받는다() {
    let t = temp("긴 데이터");
    let repo = service_repo(&t.0, "결제 저장소");
    let (svc, title) = ("결".repeat(24), "카드 제목 ".repeat(8));
    let root_of = |pad: usize| {
        t.0.join(format!("긴 데이터{}", "긴".repeat(pad)))
            .join("worktrees")
    };
    let pad = (0..80)
        .find(|p| {
            admin_len(&folder(&root_of(*p), &svc, 7, &title)).unwrap()
                > crate::paths::GIT_DIR_MAX + 3
        })
        .unwrap();
    let root = root_of(pad);
    let full = folder(&root, &svc, 7, &title);
    let fit = folder_within(
        &root,
        &svc,
        7,
        &title,
        crate::paths::GIT_DIR_MAX - crate::paths::GIT_DIR_SPARE,
    )
    .unwrap();
    let target = |path: &Path| Target {
        repo: repo.clone(),
        path: path.to_path_buf(),
        branch: branch_name(7, &title),
        base: "refs/heads/main".into(),
    };
    assert_eq!(ensure(&target(&fit), false).unwrap(), Ensured::Created);
    let admin = |wt: &Path| card_git(wt).join("worktrees").join(wt.file_name().unwrap());
    assert!(admin(&fit).is_dir());
    let run = |wt: &Path| {
        Command::new("git")
            .args(["rev-parse", "--git-dir"])
            .env("GIT_DIR", admin(wt))
            .env("GIT_WORK_TREE", wt)
            .current_dir(wt)
            .output()
            .unwrap()
    };
    let ok = run(&fit);
    assert!(
        ok.status.success(),
        "{}",
        String::from_utf8_lossy(&ok.stderr)
    );
    if cfg!(windows) {
        let bad = Command::new("git")
            .args(["rev-parse", "--git-dir"])
            .env("GIT_DIR", admin(&full))
            .current_dir(&fit)
            .output()
            .unwrap();
        assert!(String::from_utf8_lossy(&bad.stderr).contains("too big"));
    }
}

#[test]
fn 서비스_저장소는_원래_작업_트리여야_한다() {
    let t = temp("저장소 확인");
    let repo = service_repo(&t.0, r"코드 저장소\결제 서비스");
    assert_eq!(repo_top(&repo.join("소스")).unwrap(), repo);
    assert_eq!(repo_top(&repo).unwrap(), repo);
    let plain = t.0.join("깃 없는 폴더");
    std::fs::create_dir_all(&plain).unwrap();
    assert!(
        repo_top(&plain)
            .unwrap_err()
            .contains("git 작업 트리가 아닙니다")
    );
    assert!(
        repo_top(&t.0.join("없는 폴더"))
            .unwrap_err()
            .contains("없습니다")
    );
    assert!(
        repo_top(Path::new(r"상대\경로"))
            .unwrap_err()
            .contains("절대 경로")
    );
    let linked = t.0.join("남의 worktree");
    git(
        &repo,
        &[
            "worktree",
            "add",
            "-q",
            "--detach",
            linked.to_str().unwrap(),
        ],
    );
    let e = repo_top(&linked).unwrap_err();
    assert!(e.contains("worktree입니다"), "{e}");
}

#[test]
fn 기본_브랜치를_정하는_순서() {
    let t = temp("기본 브랜치");
    let repo = service_repo(&t.0, "결제 저장소");
    assert_eq!(default_base(&repo).unwrap(), "refs/heads/main");
    git(&repo, &["switch", "-q", "-c", "작업-중"]);
    assert_eq!(default_base(&repo).unwrap(), "refs/heads/작업-중");
    let main = git(&repo, &["rev-parse", "main"]);
    git(
        &repo,
        &["update-ref", "refs/remotes/origin/main", main.trim()],
    );
    git(
        &repo,
        &[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/main",
        ],
    );
    assert_eq!(default_base(&repo).unwrap(), "refs/heads/main");
    git(
        &repo,
        &["update-ref", "refs/remotes/origin/개발", main.trim()],
    );
    git(
        &repo,
        &[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/개발",
        ],
    );
    assert_eq!(default_base(&repo).unwrap(), "refs/remotes/origin/개발");
    git(&repo, &["symbolic-ref", "-d", "refs/remotes/origin/HEAD"]);
    git(&repo, &["switch", "-q", "--detach", "main"]);
    let e = default_base(&repo).unwrap_err();
    assert!(e.contains("detached"), "{e}");
    let empty = t.0.join("빈 저장소");
    std::fs::create_dir_all(&empty).unwrap();
    git(&empty, &["init", "-q", "-b", "main"]);
    let e = default_base(&empty).unwrap_err();
    assert!(e.contains("커밋이 없어"), "{e}");
}

#[test]
fn worktree를_만들고_고치고_정리한다() {
    let t = temp("수명");
    let repo = service_repo(&t.0, r"코드 저장소\결제 서비스");
    let root =
        t.0.join(crate::paths::native(r"데몬 데이터\노드 저장소\worktrees"));
    let target = |n: u32, title: &str| Target {
        repo: repo.clone(),
        path: folder(&root, "결제", n, title),
        branch: branch_name(n, title),
        base: "refs/heads/main".into(),
    };

    let a = target(1, "환불 두 번 Refund twice");
    assert_eq!(a.branch, "dendra/001-refund-twice");
    assert_eq!(ensure(&a, false).unwrap(), Ensured::Created);
    assert!(
        a.path
            .join(crate::paths::native(r"소스\결제.txt"))
            .is_file()
    );
    assert!(is_worktree_of(&a.path, &repo));
    assert_eq!(
        git(&a.path, &["symbolic-ref", "HEAD"]).trim(),
        "refs/heads/dendra/001-refund-twice"
    );
    let m = card_git(&a.path);
    assert!(m.join("config").is_file());
    assert!(m.starts_with(t.0.join(crate::paths::native(r"데몬 데이터\노드 저장소\card-git"))));
    assert_eq!(worktree_count(&repo), 1);
    assert!(branches(&repo).contains(&a.branch));
    assert_eq!(
        git(&a.path, &["rev-parse", "main"]),
        git(&repo, &["rev-parse", "main"])
    );
    if crate::isolate::ref_store(&m) {
        let store = m.join(crate::isolate::CARD_REFS_DIR);
        assert!(store.join("packed-refs").is_file() && m.join(card::COPIES).is_file());
        assert!(!m.join("packed-refs").exists());
    } else {
        assert!(m.join("packed-refs").is_file());
    }
    assert_eq!(crate::isolate::ref_store(&m), cfg!(windows));
    assert!(same_dir(
        Path::new(git(&a.path, &["rev-parse", "--git-common-dir"]).trim()),
        &m
    ));
    assert_eq!(
        git(&repo, &["rev-parse", "main"]),
        git(&a.path, &["rev-parse", "HEAD"])
    );
    assert!(
        git(&repo, &["config", "--list", "--local"])
            .lines()
            .all(|l| !l.starts_with("branch.dendra")),
        "추적 설정을 만들지 않는다"
    );
    assert_eq!(ensure(&a, true).unwrap(), Ensured::Existing);
    let e = ensure(&a, false).unwrap();
    assert_eq!(
        e,
        Ensured::Existing,
        "이미 이 저장소의 worktree면 그대로 쓴다"
    );
    let other = Target {
        branch: "dendra/001-other-card".into(),
        ..a.clone()
    };
    let e = ensure(&other, false).unwrap_err();
    assert!(
        e.contains("이어받지 않았습니다") && e.contains("dendra/001-refund-twice"),
        "{e}"
    );
    assert_eq!(ensure(&other, true).unwrap(), Ensured::Existing);
    let stray = target(9, "남의 폴더");
    std::fs::create_dir_all(&stray.path).unwrap();
    std::fs::write(stray.path.join("남의 파일.txt"), "x").unwrap();
    let e = ensure(&stray, false).unwrap_err();
    assert!(e.contains("폴더가 이미 있습니다"), "{e}");
    assert!(stray.path.join("남의 파일.txt").is_file());
    std::fs::remove_dir_all(&stray.path).unwrap();
    git(&repo, &["branch", "dendra/009", "main"]);
    let e = ensure(&target(9, "남의 폴더"), false).unwrap_err();
    assert!(e.contains("브랜치 dendra/009"), "{e}");
    git(&repo, &["branch", "-D", "dendra/009"]);

    std::fs::write(
        a.path.join(crate::paths::native(r"소스\환불.txt")),
        "고침\n",
    )
    .unwrap();
    git(&a.path, &["commit", "-q", "-am", "환불 고침"]);
    let fixed = git(&a.path, &["rev-parse", "HEAD"]).trim().to_string();
    assert!(loose_or_packed(&m, &fixed), "커밋은 카드 저장소에 쓰인다");
    assert_ne!(git(&repo, &["rev-parse", &a.branch]).trim(), fixed);
    std::fs::remove_dir_all(&a.path).unwrap();
    assert_eq!(ensure(&a, true).unwrap(), Ensured::Recreated);
    assert_eq!(
        std::fs::read_to_string(a.path.join(crate::paths::native(r"소스\환불.txt")))
            .unwrap()
            .trim_end(),
        "고침"
    );
    assert_eq!(worktree_count(&repo), 1);

    let moved = t.0.join(crate::paths::native(r"옮긴 곳\결제 서비스"));
    std::fs::create_dir_all(moved.parent().unwrap()).unwrap();
    std::fs::rename(&repo, &moved).unwrap();
    assert!(!is_worktree_of(&a.path, &moved));
    let a2 = Target {
        repo: moved.clone(),
        ..a.clone()
    };
    assert_eq!(ensure(&a2, true).unwrap(), Ensured::Repaired);
    assert!(is_worktree_of(&a.path, &moved));
    let repo = moved;
    let a = a2;

    std::fs::write(a.path.join("새 메모.txt"), "아직\n").unwrap();
    let c = cleanup(Some(&repo), &a.path, &a.branch, &a.base, &arc(&a.path));
    assert!(!c.gone, "{c:?}");
    assert!(
        c.message.contains("커밋하지 않은 변경 1개"),
        "{}",
        c.message
    );
    assert!(c.message.contains("새 메모.txt"), "{}", c.message);
    assert!(a.path.is_dir());
    std::fs::remove_file(a.path.join("새 메모.txt")).unwrap();
    std::fs::create_dir_all(a.path.join("빌드")).unwrap();
    std::fs::write(a.path.join(crate::paths::native(r"빌드\결과.bin")), "x").unwrap();
    let c = cleanup(Some(&repo), &a.path, &a.branch, &a.base, &arc(&a.path));
    assert!(!c.gone);
    assert!(c.message.contains("main에 없는 커밋 1개"), "{}", c.message);
    assert!(
        c.message.contains("아직 회사 원본 폴더에 넣지 않았다"),
        "{}",
        c.message
    );
    assert!(branches(&repo).contains(&a.branch));
    assert_eq!(
        git(&repo, &["rev-list", "--count", "main"]).trim(),
        "2",
        "기본 브랜치에 합치지 않는다"
    );
    git(&a.path, &["switch", "-q", "-c", "딴-브랜치"]);
    let c = cleanup(Some(&repo), &a.path, &a.branch, &a.base, &arc(&a.path));
    assert!(!c.gone);
    assert!(c.message.contains("딴-브랜치"), "{}", c.message);
    git(&a.path, &["switch", "-q", &a.branch]);
    git(&a.path, &["branch", "-D", "딴-브랜치"]);
    assert_eq!(git(&repo, &["rev-parse", &a.branch]).trim(), fixed);
    let c = cleanup(
        Some(&repo),
        &a.path,
        &a.branch,
        "refs/heads/없는 브랜치",
        &arc(&a.path),
    );
    assert!(!c.gone);
    assert!(c.message.contains("없어"), "{}", c.message);
    let c = cleanup(None, &a.path, &a.branch, &a.base, &arc(&a.path));
    assert!(!c.gone);
    assert!(c.message.contains("dndr svc add"), "{}", c.message);

    git(&repo, &["merge", "-q", "--ff-only", &a.branch]);
    let c = cleanup(Some(&repo), &a.path, &a.branch, &a.base, &arc(&a.path));
    assert!(c.gone && c.branch_deleted, "{c:?}");
    assert!(!a.path.exists());
    assert_eq!(c.archived.as_deref(), Some(arc(&a.path).as_path()));
    assert!(
        arc(&a.path)
            .join(crate::paths::native(r"빌드\결과.bin"))
            .is_file()
    );
    assert!(!branches(&repo).contains(&a.branch));
    assert_eq!(worktree_count(&repo), 1);
    assert!(!m.exists(), "카드 저장소도 지웠다");

    let b = Target {
        repo: repo.clone(),
        ..target(2, "빈 카드")
    };
    assert_eq!(ensure(&b, false).unwrap(), Ensured::Created);
    let c = cleanup(Some(&repo), &b.path, &b.branch, &b.base, &arc(&b.path));
    assert!(c.gone && c.branch_deleted, "{c:?}");
    assert!(!b.path.parent().unwrap().exists(), "빈 서비스 폴더");
    assert!(
        !card_git(&b.path).parent().unwrap().exists(),
        "빈 카드 저장소 서비스 폴더"
    );

    let d = Target {
        repo: repo.clone(),
        ..target(3, "손으로 지움")
    };
    ensure(&d, false).unwrap();
    std::fs::write(d.path.join("가.txt"), "가\n").unwrap();
    git(&d.path, &["add", "-A"]);
    git(&d.path, &["commit", "-q", "-m", "가"]);
    std::fs::remove_dir_all(&d.path).unwrap();
    let c = cleanup(Some(&repo), &d.path, &d.branch, &d.base, &arc(&d.path));
    assert!(c.gone && !c.branch_deleted, "{c:?}");
    assert!(c.message.contains("이미 없었다"), "{}", c.message);
    assert!(c.message.contains("커밋 1개"), "{}", c.message);
    assert!(branches(&repo).contains(&d.branch));
    assert_eq!(
        git(&repo, &["log", "-1", "--format=%s", &d.branch]).trim(),
        "가"
    );
    assert!(!card_git(&d.path).exists());
    assert_eq!(worktree_count(&repo), 1, "그 worktree의 기록만 지운다");
    let e = Target {
        repo: repo.clone(),
        ..target(4, "손으로 지운 빈 카드")
    };
    ensure(&e, false).unwrap();
    std::fs::remove_dir_all(&e.path).unwrap();
    let c = cleanup(Some(&repo), &e.path, &e.branch, &e.base, &arc(&e.path));
    assert!(c.gone && c.branch_deleted, "{c:?}");
}

#[test]
fn 기능_worktree의_브랜치를_부모로_쓴다() {
    let t = temp("기능 브랜치");
    let repo = service_repo(&t.0, "결제 저장소");
    let other = service_repo(&t.0, "다른 저장소");
    let root = t.0.join(crate::paths::native(r"데이터\worktrees"));
    let feature = Target {
        repo: repo.clone(),
        path: root.join(crate::paths::native(r"결제\기능 환불")),
        branch: "dendra/기능-환불".into(),
        base: "refs/heads/main".into(),
    };
    ensure(&feature, false).unwrap();
    std::fs::write(feature.path.join("기능.txt"), "기능\n").unwrap();
    git(&feature.path, &["add", "-A"]);
    git(&feature.path, &["commit", "-q", "-m", "기능"]);
    let rec = Some(feature.branch.as_str());
    assert_eq!(branch_of(&feature.path, &repo, None), None);
    let base = branch_of(&feature.path, &repo, rec).unwrap();
    assert_eq!(base, "refs/heads/dendra/기능-환불");
    assert_eq!(branch_of(&feature.path, &other, rec), None);
    let card = Target {
        repo: repo.clone(),
        path: folder(&root, "결제", 5, "환불 카드"),
        branch: branch_name(5, "환불 카드"),
        base: base.clone(),
    };
    ensure(&card, false).unwrap();
    assert!(
        card.path.join("기능.txt").is_file(),
        "기능 브랜치에서 갈라졌다"
    );
    std::fs::write(card.path.join("카드.txt"), "카드\n").unwrap();
    git(&card.path, &["add", "-A"]);
    git(&card.path, &["commit", "-q", "-m", "카드"]);
    let c = cleanup(
        Some(&repo),
        &card.path,
        &card.branch,
        &card.base,
        &arc(&card.path),
    );
    assert!(!c.gone);
    assert!(
        c.message.contains("dendra/기능-환불에 없는 커밋 1개"),
        "{}",
        c.message
    );
}

#[test]
fn 무시_파일은_보관_폴더로_옮긴_뒤_지운다() {
    let t = temp("무시 파일");
    let repo = service_repo(&t.0, r"코드 저장소\결제 서비스");
    let root = t.0.join(crate::paths::native(r"데몬 데이터\worktrees"));
    let card = |n: u32| Target {
        repo: repo.clone(),
        path: folder(&root, "결제", n, "비밀 파일"),
        branch: branch_name(n, "비밀 파일"),
        base: "refs/heads/main".into(),
    };
    let put = |w: &Path| {
        std::fs::write(w.join(".env"), "KEY=1\n").unwrap();
        std::fs::create_dir_all(w.join(crate::paths::native(r"target\debug 결과"))).unwrap();
        std::fs::write(
            w.join(crate::paths::native(r"target\debug 결과\앱.exe")),
            "bin",
        )
        .unwrap();
        std::fs::write(w.join(crate::paths::native(r"소스\.env")), "SUB=1\n").unwrap();
    };

    let a = card(1);
    ensure(&a, false).unwrap();
    put(&a.path);
    let c = cleanup(Some(&repo), &a.path, &a.branch, &a.base, &arc(&a.path));
    assert!(c.gone && c.branch_deleted, "{c:?}");
    assert!(!a.path.exists());
    let dest = arc(&a.path);
    assert_eq!(c.archived.as_deref(), Some(dest.as_path()));
    assert_eq!(
        std::fs::read_to_string(dest.join(".env")).unwrap(),
        "KEY=1\n"
    );
    assert!(
        dest.join(crate::paths::native(r"target\debug 결과\앱.exe"))
            .is_file()
    );
    assert!(dest.join(crate::paths::native(r"소스\.env")).is_file());
    for w in [".env", "target/", "소스/.env", "무시 파일 3개"] {
        assert!(c.message.contains(w), "{w}: {}", c.message);
    }
    assert!(
        c.message.contains(&dest.display().to_string()),
        "{}",
        c.message
    );

    let b = card(1);
    ensure(&b, false).unwrap();
    put(&b.path);
    let c = cleanup(Some(&repo), &b.path, &b.branch, &b.base, &arc(&b.path));
    assert!(c.gone, "{c:?}");
    let dest2 = dest.with_file_name(format!("{}-2", dest.file_name().unwrap().to_string_lossy()));
    assert_eq!(c.archived.as_deref(), Some(dest2.as_path()));
    assert!(dest2.join(".env").is_file());
    assert!(dest.join(".env").is_file(), "앞의 보관 폴더는 그대로");

    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        let d = card(2);
        ensure(&d, false).unwrap();
        put(&d.path);
        std::fs::create_dir_all(d.path.join(crate::paths::native(r"하위\깊은"))).unwrap();
        std::fs::write(
            d.path.join(crate::paths::native(r"하위\깊은\.env")),
            "DEEP=1\n",
        )
        .unwrap();
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(d.path.join(crate::paths::native(r"하위\깊은\.env")))
            .unwrap();
        let c = cleanup(Some(&repo), &d.path, &d.branch, &d.base, &arc(&d.path));
        assert!(!c.gone && c.archived.is_none(), "{c:?}");
        assert!(c.message.contains("하위를 옮기지 못했다"), "{}", c.message);
        assert!(c.message.contains("되돌렸다"), "{}", c.message);
        assert!(d.path.join(".env").is_file(), "옮긴 .env를 되돌렸다");
        assert!(
            d.path
                .join(crate::paths::native(r"target\debug 결과\앱.exe"))
                .is_file()
        );
        assert!(d.path.join(crate::paths::native(r"소스\.env")).is_file());
        assert!(!arc(&d.path).exists(), "빈 보관 폴더와 하위 폴더를 지웠다");
        assert!(is_worktree_of(&d.path, &repo));
        assert!(branches(&repo).contains(&d.branch));
        drop(held);
        let c = cleanup(Some(&repo), &d.path, &d.branch, &d.base, &arc(&d.path));
        assert!(c.gone, "{c:?}");
        assert!(
            arc(&d.path)
                .join(crate::paths::native(r"target\debug 결과\앱.exe"))
                .is_file()
        );
        assert!(
            arc(&d.path)
                .join(crate::paths::native(r"하위\깊은\.env"))
                .is_file()
        );
    }
}

#[test]
fn 되돌리지_못한_항목은_보관_폴더와_함께_알린다() {
    let t = temp("되돌리기");
    let wt = t.0.join(crate::paths::native(r"작업 폴더\카드"));
    let archive = t.0.join(crate::paths::native(r"보관 폴더\카드"));
    std::fs::create_dir_all(wt.join("소스")).unwrap();
    std::fs::create_dir_all(archive.join(crate::paths::native(r"소스\깊은"))).unwrap();
    std::fs::write(archive.join(".env"), "보관본\n").unwrap();
    std::fs::write(
        archive.join(crate::paths::native(r"소스\깊은\.env")),
        "깊은\n",
    )
    .unwrap();
    std::fs::write(wt.join(".env"), "사람이 새로 둠\n").unwrap();
    let items = vec![".env".to_string(), "소스/깊은/.env".to_string()];
    let left = move_back(&archive, &wt, &items);
    assert_eq!(left, [".env"]);
    assert_eq!(
        std::fs::read_to_string(wt.join(".env")).unwrap(),
        "사람이 새로 둠\n",
        "덮어쓰지 않는다"
    );
    assert_eq!(
        std::fs::read_to_string(archive.join(".env")).unwrap(),
        "보관본\n"
    );
    assert!(wt.join(crate::paths::native(r"소스\깊은\.env")).is_file());
    assert!(!archive.join("소스").exists(), "빈 하위 폴더는 지웠다");
    let mut msg = String::from("x");
    push_left(&mut msg, &archive, &left);
    assert!(msg.contains(&archive.display().to_string()), "{msg}");
    assert!(msg.contains("남은 것 1개: .env"), "{msg}");
}

#[cfg(windows)]
fn junction(link: &Path, target: &Path) {
    use std::os::windows::process::CommandExt;
    let out = Command::new("cmd")
        .raw_arg(format!(
            "/C mklink /J \"{}\" \"{}\"",
            link.display(),
            target.display()
        ))
        .output()
        .unwrap();
    assert!(out.status.success(), "mklink: {out:?}");
    assert!(std::fs::symlink_metadata(link).is_ok_and(|m| is_link(&m)));
}

#[cfg(windows)]
#[test]
fn junction_너머의_무시_파일은_옮기지_않는다() {
    let t = temp("junction");
    let repo = service_repo(&t.0, r"코드 저장소\결제 서비스");
    std::fs::write(
        repo.join(crate::paths::native(r".git\info\exclude")),
        "*.log\n",
    )
    .unwrap();
    let root = t.0.join(crate::paths::native(r"데몬 데이터\worktrees"));
    let card = |n: u32| Target {
        repo: repo.clone(),
        path: folder(&root, "결제", n, "링크 카드"),
        branch: branch_name(n, "링크 카드"),
        base: "refs/heads/main".into(),
    };
    let shared = t.0.join(r"밖 공유 폴더");
    std::fs::create_dir_all(shared.join("빈폴더")).unwrap();
    std::fs::write(shared.join("a.log"), "밖의 로그\n").unwrap();

    let a = card(1);
    ensure(&a, false).unwrap();
    std::fs::write(a.path.join(".env"), "KEY=1\n").unwrap();
    junction(&a.path.join("j1"), &shared);
    assert!(ignored(&a.path).unwrap().contains(&"j1/a.log".to_string()));
    let c = cleanup(Some(&repo), &a.path, &a.branch, &a.base, &arc(&a.path));
    assert!(
        !c.gone && !c.branch_deleted && c.archived.is_none(),
        "{c:?}"
    );
    assert!(
        c.message.contains("j1/a.log(링크 j1 너머)"),
        "{}",
        c.message
    );
    assert!(c.message.contains("아무것도 옮기지"), "{}", c.message);
    assert_eq!(
        std::fs::read_to_string(shared.join("a.log")).unwrap(),
        "밖의 로그\n"
    );
    assert!(shared.join("빈폴더").is_dir());
    assert!(a.path.join(".env").is_file());
    assert!(!arc(&a.path).exists());
    assert!(is_worktree_of(&a.path, &repo));
    std::fs::remove_dir(a.path.join("j1")).unwrap();
    let c = cleanup(Some(&repo), &a.path, &a.branch, &a.base, &arc(&a.path));
    assert!(c.gone && c.branch_deleted, "{c:?}");
    assert!(shared.join("a.log").is_file());

    let build = t.0.join(r"밖 빌드 폴더");
    std::fs::create_dir_all(&build).unwrap();
    std::fs::write(build.join("밖.bin"), "bin").unwrap();
    let b = card(2);
    ensure(&b, false).unwrap();
    junction(&b.path.join("target"), &build);
    let c = cleanup(Some(&repo), &b.path, &b.branch, &b.base, &arc(&b.path));
    assert!(c.gone && c.branch_deleted, "{c:?}");
    assert!(!b.path.exists());
    let moved = arc(&b.path).join("target");
    assert!(
        std::fs::symlink_metadata(&moved).is_ok_and(|m| is_link(&m)),
        "링크째 옮겼다"
    );
    assert_eq!(
        std::fs::read_to_string(build.join("밖.bin")).unwrap(),
        "bin"
    );

    let empty = t.0.join(r"밖 빈 폴더");
    std::fs::create_dir_all(&empty).unwrap();
    let d = card(3);
    ensure(&d, false).unwrap();
    junction(&d.path.join("j2"), &empty);
    let c = cleanup(Some(&repo), &d.path, &d.branch, &d.base, &arc(&d.path));
    assert!(!c.gone && !c.branch_deleted, "{c:?}");
    assert!(
        c.message.contains("worktree 폴더가 남았다"),
        "{}",
        c.message
    );
    assert!(c.message.contains("j2(링크)"), "{}", c.message);
    assert!(!c.message.contains("worktree를 지웠다"), "{}", c.message);
    assert!(d.path.join("j2").exists());
    assert!(empty.is_dir());
    assert!(branches(&repo).contains(&d.branch));
    std::fs::remove_dir(d.path.join("j2")).unwrap();
    std::fs::remove_dir(&d.path).unwrap();
    let c = cleanup(Some(&repo), &d.path, &d.branch, &d.base, &arc(&d.path));
    assert!(c.gone && c.branch_deleted, "{c:?}");
    assert!(empty.is_dir());
    assert_eq!(worktree_count(&repo), 1);
}

#[cfg(windows)]
#[test]
fn 짧은_이름으로_적힌_경로도_같은_worktree로_본다() {
    let t = temp("짧은 이름");
    let repo = service_repo(&t.0, r"코드 저장소\결제 서비스");
    let data = t.0.join("데몬 데이터 아주 긴 이름");
    let root = data.join("worktrees");
    let a = Target {
        repo: repo.clone(),
        path: folder(&root, "결제", 1, "카드"),
        branch: branch_name(1, "카드"),
        base: "refs/heads/main".into(),
    };
    ensure(&a, false).unwrap();
    let m = card_git(&a.path);
    let Some(short) = paths::short_path(&data) else {
        eprintln!("이 볼륨은 8.3 짧은 이름을 만들지 않아 건너뛴다");
        return;
    };
    let rel = a.path.strip_prefix(&data).unwrap();
    let b = Target {
        path: short.join(rel),
        ..a.clone()
    };
    assert_ne!(b.path, a.path);
    std::fs::remove_dir_all(&a.path).unwrap();
    assert_eq!(ensure(&b, true).unwrap(), Ensured::Recreated);
    assert_eq!(worktree_count(&repo), 1);
    assert_eq!(
        git(&m, &["worktree", "list", "--porcelain"])
            .lines()
            .filter(|l| l.starts_with("worktree "))
            .count(),
        2,
        "카드 저장소(맨 저장소)와 다시 만든 worktree 하나"
    );
}

#[test]
fn 확인한_뒤_움직인_브랜치는_지우지_않는다() {
    let t = temp("브랜치 경합");
    let repo = service_repo(&t.0, r"코드 저장소\결제 서비스");
    let a = Target {
        repo: repo.clone(),
        path: folder(
            &t.0.join(crate::paths::native(r"데이터\worktrees")),
            "결제",
            1,
            "경합",
        ),
        branch: branch_name(1, "경합"),
        base: "refs/heads/main".into(),
    };
    ensure(&a, false).unwrap();
    let seen = git(&repo, &["rev-parse", &a.branch]).trim().to_string();
    let human = t.0.join(crate::paths::native(r"사람 작업\같은 브랜치"));
    git(
        &repo,
        &["worktree", "add", "-q", human.to_str().unwrap(), &a.branch],
    );
    let e = delete_branch(&repo, &a.branch, &seen).unwrap_err();
    assert!(e.contains("worktree"), "{e}");
    git(
        &repo,
        &["worktree", "remove", "--", human.to_str().unwrap()],
    );
    std::fs::write(a.path.join("늦은 커밋.txt"), "늦음\n").unwrap();
    git(&a.path, &["add", "-A"]);
    git(&a.path, &["commit", "-q", "-m", "늦은 커밋"]);
    assert!(import(&repo, &a.path, &a.branch).unwrap());
    let e = delete_branch(&repo, &a.branch, &seen).unwrap_err();
    assert!(e.contains("expected") || e.contains(&seen), "{e}");
    assert!(branches(&repo).contains(&a.branch), "늦은 커밋이 남는다");
    let now = git(&repo, &["rev-parse", &a.branch]).trim().to_string();
    assert_eq!(now, git(&a.path, &["rev-parse", "HEAD"]).trim());
    delete_branch(&repo, &a.branch, &now).unwrap();
    assert!(!branches(&repo).contains(&a.branch));
}

#[test]
fn 카드_저장소_없는_옛_worktree도_정리한다() {
    let t = temp("옛 worktree");
    let repo = service_repo(&t.0, r"코드 저장소\결제 서비스");
    let root = t.0.join(crate::paths::native(r"데이터\worktrees"));
    let a = Target {
        repo: repo.clone(),
        path: folder(&root, "결제", 7, "옛 카드"),
        branch: branch_name(7, "옛 카드"),
        base: "refs/heads/main".into(),
    };
    std::fs::create_dir_all(a.path.parent().unwrap()).unwrap();
    git(
        &repo,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            &a.branch,
            a.path.to_str().unwrap(),
        ],
    );
    assert!(crate::isolate::own_repo(&a.path).is_none());
    assert_eq!(ensure(&a, true).unwrap(), Ensured::Existing);
    assert!(!import(&repo, &a.path, &a.branch).unwrap());
    assert_eq!(
        branch_of(&a.path, &repo, Some(&a.branch)).as_deref(),
        Some(format!("refs/heads/{}", a.branch).as_str())
    );
    assert_eq!(worktree_count(&repo), 2);
    let c = cleanup(Some(&repo), &a.path, &a.branch, &a.base, &arc(&a.path));
    assert!(c.gone && c.branch_deleted, "{c:?}");
    assert_eq!(worktree_count(&repo), 1);
    assert_eq!(ensure(&a, false).unwrap(), Ensured::Created);
    assert!(crate::isolate::own_repo(&a.path).is_some());
    assert_eq!(worktree_count(&repo), 1);
}

#[test]
fn 사람이_옮긴_worktree의_기록은_지우지_않는다() {
    let t = temp("사람 worktree");
    let repo = service_repo(&t.0, r"코드 저장소\결제 서비스");
    let human = t.0.join(crate::paths::native(r"사람 작업\기능 폴더"));
    git(
        &repo,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "human-feature",
            human.to_str().unwrap(),
            "main",
        ],
    );
    std::fs::write(human.join("스테이지.txt"), "사람\n").unwrap();
    git(&human, &["add", "스테이지.txt"]);
    let moved = t.0.join(crate::paths::native(r"옮긴 사람 작업\기능 폴더"));
    std::fs::create_dir_all(moved.parent().unwrap()).unwrap();
    std::fs::rename(&human, &moved).unwrap();
    let human_record = || {
        git(&repo, &["worktree", "list", "--porcelain"])
            .lines()
            .any(|l| l == "branch refs/heads/human-feature")
    };
    assert!(human_record());

    let root = t.0.join(crate::paths::native(r"데이터\worktrees"));
    let card = |n: u32| Target {
        repo: repo.clone(),
        path: folder(&root, "결제", n, "카드"),
        branch: branch_name(n, "카드"),
        base: "refs/heads/main".into(),
    };
    let a = card(1);
    assert_eq!(ensure(&a, false).unwrap(), Ensured::Created);
    std::fs::remove_dir_all(&a.path).unwrap();
    assert_eq!(ensure(&a, true).unwrap(), Ensured::Recreated);
    assert!(human_record());
    let c = cleanup(Some(&repo), &a.path, &a.branch, &a.base, &arc(&a.path));
    assert!(c.gone, "{c:?}");
    let b = card(2);
    ensure(&b, false).unwrap();
    std::fs::remove_dir_all(&b.path).unwrap();
    let c = cleanup(Some(&repo), &b.path, &b.branch, &b.base, &arc(&b.path));
    assert!(c.gone && c.branch_deleted, "{c:?}");
    repair(&repo, &[human.clone(), a.path.clone()]).unwrap();
    assert!(human_record(), "사람의 worktree 기록이 남는다");

    git(&repo, &["worktree", "repair", moved.to_str().unwrap()]);
    assert!(is_worktree_of(&moved, &repo));
    assert_eq!(
        git(&moved, &["diff", "--cached", "--name-only"]).trim(),
        "스테이지.txt",
        "스테이지한 변경이 남는다"
    );
    assert_eq!(
        git(&moved, &["symbolic-ref", "HEAD"]).trim(),
        "refs/heads/human-feature"
    );
}

#[cfg(windows)]
#[test]
fn 빠진_드라이브의_worktree는_없는_것으로_보지_않는다() {
    struct Subst(String);
    impl Drop for Subst {
        fn drop(&mut self) {
            let _ = Command::new("subst").args([&self.0, "/d"]).output();
        }
    }
    let t = temp("빠진 드라이브");
    let repo = service_repo(&t.0, r"코드 저장소\결제 서비스");
    let disk = t.0.join("떼는 드라이브");
    std::fs::create_dir_all(&disk).unwrap();
    let Some(letter) = ('P'..='Y').rev().find_map(|l| {
        let d = format!("{l}:");
        if Path::new(&format!("{d}\\")).exists() {
            return None;
        }
        let ok = Command::new("subst")
            .args([d.as_str(), disk.to_str().unwrap()])
            .output()
            .is_ok_and(|o| o.status.success());
        ok.then_some(d)
    }) else {
        eprintln!("subst로 드라이브를 만들 수 없어 건너뛴다");
        return;
    };
    let guard = Subst(letter.clone());
    let a = Target {
        repo: repo.clone(),
        path: PathBuf::from(format!(r"{letter}\worktrees\결제\001-카드")),
        branch: branch_name(1, "카드"),
        base: "refs/heads/main".into(),
    };
    assert_eq!(ensure(&a, false).unwrap(), Ensured::Created);
    let count = worktree_count(&repo);
    let _ = Command::new("subst").args([&letter, "/d"]).output();
    assert!(!Path::new(&format!("{letter}\\")).exists());
    let e = ensure(&a, true).unwrap_err();
    assert!(e.contains("읽을 수 없습니다"), "{e}");
    let c = cleanup(Some(&repo), &a.path, &a.branch, &a.base, &arc(&a.path));
    assert!(!c.gone && !c.branch_deleted, "{c:?}");
    assert!(c.message.contains("읽을 수 없다"), "{}", c.message);
    assert_eq!(worktree_count(&repo), count, "기록이 남는다");
    assert!(branches(&repo).contains(&a.branch));
    let back = Command::new("subst")
        .args([letter.as_str(), disk.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(back.status.success());
    assert_eq!(ensure(&a, true).unwrap(), Ensured::Existing);
    drop(guard);
}

#[test]
fn head를_돌려도_다른_가지를_가져오지_않는다() {
    let t = temp("가지 고르기");
    let repo = service_repo(&t.0, r"코드 저장소\결제 서비스");
    let root = t.0.join(crate::paths::native(r"데이터\worktrees"));
    let a = Target {
        repo: repo.clone(),
        path: folder(&root, "결제", 1, "카드"),
        branch: branch_name(1, "카드"),
        base: "refs/heads/main".into(),
    };
    ensure(&a, false).unwrap();
    git(&repo, &["branch", "release", "main"]);
    git(&repo, &["branch", "dendra/002-other", "main"]);
    let main = git(&repo, &["rev-parse", "main"]);
    std::fs::write(a.path.join("악.txt"), "EVIL\n").unwrap();
    git(&a.path, &["add", "-A"]);
    git(&a.path, &["commit", "-q", "-m", "evil"]);
    for b in ["release", "dendra/002-other", "main"] {
        git(&a.path, &["branch", "-f", b, "HEAD"]);
    }
    git(&a.path, &["symbolic-ref", "HEAD", "refs/heads/release"]);
    assert_eq!(branch_of(&a.path, &repo, Some(&a.branch)), None);
    for b in ["release", "dendra/002-other", "main", "dendra/../main"] {
        let e = import(&repo, &a.path, b).unwrap_err();
        assert!(e.contains("카드 브랜치가 아니라"), "{b}: {e}");
    }
    for b in ["release", "dendra/002-other", "main"] {
        assert_eq!(git(&repo, &["rev-parse", b]), main, "{b}");
    }
    git(
        &a.path,
        &["symbolic-ref", "HEAD", &format!("refs/heads/{}", a.branch)],
    );
    assert!(import(&repo, &a.path, &a.branch).unwrap());
    assert_eq!(
        branch_of(&a.path, &repo, Some(&a.branch)).as_deref(),
        Some(format!("refs/heads/{}", a.branch).as_str())
    );
}

#[test]
fn 바뀐_alternates면_가져오지_않는다() {
    let t = temp("alternates");
    let repo = service_repo(&t.0, r"코드 저장소\결제 서비스");
    let root = t.0.join(crate::paths::native(r"데이터\worktrees"));
    let a = Target {
        repo: repo.clone(),
        path: folder(&root, "결제", 1, "카드"),
        branch: branch_name(1, "카드"),
        base: "refs/heads/main".into(),
    };
    ensure(&a, false).unwrap();
    std::fs::write(a.path.join("일.txt"), "일\n").unwrap();
    git(&a.path, &["add", "-A"]);
    git(&a.path, &["commit", "-q", "-m", "일"]);
    let alt = card_git(&a.path).join(crate::paths::native(r"objects\info\alternates"));
    let good = std::fs::read_to_string(&alt).unwrap();
    for bad in [
        format!("{good}//server/share/objects\n"),
        "//server/share/objects\n".to_string(),
        String::new(),
    ] {
        std::fs::write(&alt, &bad).unwrap();
        let e = import(&repo, &a.path, &a.branch).unwrap_err();
        assert!(e.contains("alternates"), "{e}");
    }
    assert_eq!(
        git(&repo, &["rev-parse", &a.branch]),
        git(&repo, &["rev-parse", "main"])
    );
    repair(&repo, std::slice::from_ref(&a.path)).unwrap();
    assert_eq!(std::fs::read_to_string(&alt).unwrap(), good);
    assert!(import(&repo, &a.path, &a.branch).unwrap());
    assert_eq!(
        git(&repo, &["rev-parse", &a.branch]),
        git(&a.path, &["rev-parse", "HEAD"])
    );
}

#[cfg(not(windows))]
#[test]
fn 리눅스_경로의_역슬래시_따옴표_줄바꿈() {
    let t = temp("특수 글자");
    let repo = service_repo(&t.0, "코드 저장소\\결제 \"서비스\"\n둘째 줄");
    git(&repo, &["config", "dendra.test", "서비스 설정"]);
    let root = t.0.join("데이터").join("worktrees");
    let a = Target {
        repo: repo.clone(),
        path: folder(&root, "결제", 1, "카드"),
        branch: branch_name(1, "카드"),
        base: "refs/heads/main".into(),
    };
    ensure(&a, false).unwrap();
    let m = card_git(&a.path);
    assert_eq!(
        card::service_of(&m),
        Some(crate::isolate::common_of(&repo).unwrap())
    );
    assert_eq!(
        git(&a.path, &["config", "--get", "dendra.test"]).trim(),
        "서비스 설정"
    );
    std::fs::write(a.path.join("일.txt"), "일\n").unwrap();
    git(&a.path, &["add", "-A"]);
    git(&a.path, &["commit", "-q", "-m", "일"]);
    assert!(import(&repo, &a.path, &a.branch).unwrap());
    assert_eq!(
        git(&repo, &["rev-parse", &a.branch]),
        git(&a.path, &["rev-parse", "HEAD"])
    );
}

#[test]
fn 카드_worktree의_git_파일은_git_폴더_아래를_가리키고_옛_꼴도_쓴다() {
    let t = temp("074 꼴");
    let repo = service_repo(&t.0, r"코드 저장소\결제 서비스");
    let root =
        t.0.join(crate::paths::native(r"데몬 데이터\노드 저장소\worktrees"));
    let a = Target {
        repo: repo.clone(),
        path: folder(&root, "결제", 1, "환불 두 번"),
        branch: branch_name(1, "환불 두 번"),
        base: "refs/heads/main".into(),
    };
    assert_eq!(ensure(&a, false).unwrap(), Ensured::Created);
    let m = card_git(&a.path);
    assert_eq!(crate::isolate::own_repo(&a.path), Some(m.clone()));
    let text = std::fs::read_to_string(a.path.join(".git")).unwrap();
    let admin = PathBuf::from(text.trim().strip_prefix("gitdir:").unwrap().trim());
    let up = admin.parent().unwrap();
    assert_eq!(up.file_name().unwrap(), "worktrees");
    assert_eq!(up.parent().unwrap().file_name().unwrap(), ".git");
    assert!(same_dir(up.parent().unwrap(), &m));
    let holder = m.parent().unwrap().to_path_buf();
    let names: Vec<_> = std::fs::read_dir(&holder)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(names, [".git"]);

    let moved = holder.with_file_name("옮기는 중");
    std::fs::rename(&m, &moved).unwrap();
    std::fs::remove_dir(&holder).unwrap();
    std::fs::rename(&moved, &holder).unwrap();
    assert_eq!(
        card::store_linked(&holder),
        !crate::isolate::ref_store(&holder)
    );
    card::relink_store(&holder).unwrap();
    assert!(card::store_linked(&holder));
    let old_admin = holder.join("worktrees").join(admin.file_name().unwrap());
    std::fs::write(
        a.path.join(".git"),
        format!("gitdir: {}\n", old_admin.display()),
    )
    .unwrap();
    assert_eq!(crate::isolate::own_repo(&a.path), Some(holder.clone()));
    assert!(is_worktree_of(&a.path, &repo));
    assert_eq!(ensure(&a, true).unwrap(), Ensured::Existing);
    std::fs::write(a.path.join("새 파일.txt"), "새\n").unwrap();
    git(&a.path, &["add", "-A"]);
    git(&a.path, &["commit", "-q", "-m", "옛 꼴에서 커밋"]);
    assert!(import(&repo, &a.path, &a.branch).unwrap());
    let tip = git(&a.path, &["rev-parse", "HEAD"]);
    assert_eq!(git(&repo, &["rev-parse", &a.branch]), tip);
    std::fs::remove_dir_all(&a.path).unwrap();
    assert_eq!(ensure(&a, true).unwrap(), Ensured::Recreated);
    assert_eq!(crate::isolate::own_repo(&a.path), Some(m.clone()));
    assert!(m.join("config").is_file() && !holder.join("config").exists());
    assert_eq!(git(&a.path, &["rev-parse", "HEAD"]), tip);
    let text = std::fs::read_to_string(a.path.join(".git")).unwrap();
    assert!(
        text.replace('\\', "/").contains("/.git/worktrees/"),
        "{text}"
    );
    git(&repo, &["merge", "-q", "--ff-only", &a.branch]);
    let c = cleanup(Some(&repo), &a.path, &a.branch, &a.base, &arc(&a.path));
    assert!(c.gone, "{c:?}");
    assert!(!holder.exists());
    assert!(!holder.parent().unwrap().exists());

    let b = Target {
        path: folder(&root, "결제", 2, "다시"),
        branch: branch_name(2, "다시"),
        ..a
    };
    assert_eq!(ensure(&b, false).unwrap(), Ensured::Created);
    let m2 = card_git(&b.path);
    assert_eq!(crate::isolate::own_repo(&b.path), Some(m2.clone()));
    let c = cleanup(Some(&repo), &b.path, &b.branch, &b.base, &arc(&b.path));
    assert!(c.gone, "{c:?}");
    assert!(!m2.parent().unwrap().exists());
    assert!(!m2.parent().unwrap().parent().unwrap().exists());
}

#[test]
fn 참조_폴더의_사본은_에이전트의_것을_남기고_바꾼다() {
    let a = "a".repeat(40);
    let b = "b".repeat(40);
    let c = "c".repeat(40);
    let d = "d".repeat(40);
    let cur = format!(
        "# pack-refs with: peeled fully-peeled sorted \n\
         {a} refs/heads/dendra/001-x\n\
         {b} refs/heads/gone\n\
         {d} refs/heads/main\n\
         ^{c}\n\
         {b} refs/tags/v1\n\
         zz refs/heads/bad\n\
         {a} refs/heads/two words\n\
         {c} refs/heads/agent\r\n\
         {c} refs/heads/agent2\n"
    );
    let old: card::Copies = [
        ("refs/heads/gone", b.as_str()),
        ("refs/heads/main", b.as_str()),
        ("refs/tags/v1", b.as_str()),
    ]
    .into_iter()
    .map(|(n, i)| (n.to_string(), i.to_string()))
    .collect();
    let copies = vec![
        (c.clone(), "refs/heads/main".to_string()),
        (c.clone(), "refs/tags/v1".to_string()),
        (c.clone(), "refs/heads/release".to_string()),
    ];
    let out = card::merge_packed(&cur, &old, &copies);
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(
        lines,
        [
            format!("{a} refs/heads/dendra/001-x"),
            format!("{d} refs/heads/main"),
            format!("{c} refs/heads/agent"),
            format!("{c} refs/heads/agent2"),
            format!("{c} refs/tags/v1"),
            format!("{c} refs/heads/release"),
        ]
    );
}

#[test]
fn 카드_브랜치의_커밋을_서비스_저장소에서_읽는다() {
    let t = temp("브랜치 커밋");
    let repo = service_repo(&t.0, r"코드 저장소\예약 서비스");
    let a = Target {
        repo: repo.clone(),
        path: folder(
            &t.0.join(crate::paths::native(r"데이터\worktrees")),
            "예약",
            3,
            "커밋 보기",
        ),
        branch: branch_name(3, "커밋 보기"),
        base: "refs/heads/main".into(),
    };
    ensure(&a, false).unwrap();
    assert_eq!(
        branch_commits(&repo, &a.branch, &a.base, 5).unwrap(),
        Some(Vec::new())
    );
    std::fs::create_dir_all(a.path.join("화면")).unwrap();
    std::fs::write(
        a.path.join(crate::paths::native(r"화면\목록 보기.js")),
        "1\n",
    )
    .unwrap();
    git(&a.path, &["add", "--", "화면"]);
    git(&a.path, &["commit", "-q", "-m", "목록 보기 고침"]);
    std::fs::write(a.path.join("README.md"), "둘\n").unwrap();
    git(&a.path, &["add", "--", "README.md"]);
    git(&a.path, &["commit", "-q", "-m", "설명 `고침`"]);
    assert_eq!(
        branch_commits(&repo, &a.branch, &a.base, 5).unwrap(),
        Some(Vec::new())
    );
    assert!(import(&repo, &a.path, &a.branch).unwrap());
    std::fs::write(repo.join("main만.txt"), "x\n").unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "main만"]);
    let c = branch_commits(&repo, &a.branch, &a.base, 5)
        .unwrap()
        .unwrap();
    assert_eq!(c.len(), 2, "{c:?}");
    assert_eq!(c[0].subject, "설명 `고침`");
    assert_eq!(c[0].files, ["README.md"]);
    assert_eq!(c[1].subject, "목록 보기 고침");
    assert_eq!(c[1].files, ["화면/목록 보기.js"]);
    assert_eq!(
        c[1].short,
        git(&a.path, &["rev-parse", "--short", "HEAD~1"]).trim()
    );
    assert_eq!(
        branch_commits(&repo, &a.branch, &a.base, 1)
            .unwrap()
            .unwrap()
            .len(),
        2
    );
    assert_eq!(
        branch_commits(&repo, "dendra/없는-가지", &a.base, 5).unwrap(),
        None
    );
    assert_eq!(
        branch_commits(&repo, &a.branch, "refs/heads/없음", 5).unwrap(),
        None
    );
}

#[cfg(windows)]
#[test]
fn 참조_폴더가_없어져도_예전_꼴로_바꾸지_않고_low가_돌면_다시_만들지_않는다() {
    let t = temp("참조 폴더 꼴 지킴");
    let repo = service_repo(&t.0, r"코드 저장소\결제 서비스");
    let root = t.0.join(crate::paths::native(r"데이터 폴더\worktrees"));
    let a = Target {
        repo: repo.clone(),
        path: folder(&root, "결제", 7, "참조 폴더"),
        branch: branch_name(7, "참조 폴더"),
        base: "refs/heads/main".into(),
    };
    ensure(&a, false).unwrap();
    let m = card_git(&a.path);
    let store = m.join(crate::isolate::CARD_REFS_DIR);
    assert!(crate::isolate::ref_store(&m));
    let service = crate::isolate::common_of(&repo).unwrap();
    let config = || std::fs::read_to_string(m.join("config")).unwrap();
    let before = config();
    assert!(before.contains("refStorage"), "{before}");

    std::fs::remove_dir_all(&store).unwrap();
    card::link(&m, &service).unwrap();
    assert_eq!(config(), before);
    assert!(crate::isolate::ref_store(&m));
    assert!(store.join("refs").join("heads").is_dir() && store.join("logs").is_dir());
    std::fs::remove_dir_all(&store).unwrap();
    std::fs::write(&store, "x").unwrap();
    let e = card::link(&m, &service).unwrap_err();
    assert!(
        e.contains("참조 폴더") && e.contains("링크이거나 파일"),
        "{e}"
    );
    assert_eq!(config(), before);
    std::fs::remove_file(&store).unwrap();
    std::fs::create_dir(&store).unwrap();

    static GATE: crate::isolate::LowGate = crate::isolate::LowGate::new();
    let branch_ref = format!("refs/heads/{}", a.branch);
    let m_text = m.to_str().unwrap().replace('\\', "/");
    git(
        &t.0,
        &[
            "--git-dir",
            &m_text,
            "update-ref",
            &branch_ref,
            git(&repo, &["rev-parse", "main"]).trim(),
        ],
    );
    std::fs::remove_dir_all(&a.path).unwrap();
    card::prune(&m).unwrap();
    let low = GATE.enter_low();
    let e = card::add_worktree_again_in(
        &m,
        &a.path,
        &a.branch,
        &GATE,
        std::time::Duration::from_millis(200),
    )
    .unwrap_err();
    assert!(
        e.contains("어느 카드에서든") && e.contains("모든 카드"),
        "{e}"
    );
    assert!(!a.path.exists());
    drop(low);
    card::add_worktree_again_in(
        &m,
        &a.path,
        &a.branch,
        &GATE,
        std::time::Duration::from_millis(200),
    )
    .unwrap();
    assert_eq!(
        git(&a.path, &["rev-parse", "HEAD"]),
        git(&repo, &["rev-parse", "main"])
    );
}

#[cfg(windows)]
#[test]
fn 사본_목록을_쓰다_멈춰도_낡은_사본을_남기지_않는다() {
    let t = temp("사본 목록 멈춤");
    let repo = service_repo(&t.0, r"코드 저장소\결제 서비스");
    let root = t.0.join(crate::paths::native(r"데이터 폴더\worktrees"));
    let a = Target {
        repo: repo.clone(),
        path: folder(&root, "결제", 8, "사본"),
        branch: branch_name(8, "사본"),
        base: "refs/heads/main".into(),
    };
    ensure(&a, false).unwrap();
    let m = card_git(&a.path);
    let store = m.join(crate::isolate::CARD_REFS_DIR);
    let branch_ref = format!("refs/heads/{}", a.branch);
    let first = git(&repo, &["rev-parse", "main"]).trim().to_string();
    let copies_path = m.join(card::COPIES);
    let old_copies = std::fs::read_to_string(&copies_path).unwrap();
    assert!(old_copies.contains(&format!("{first} refs/heads/main")));

    std::fs::write(repo.join("셋째.txt"), "셋째\n").unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "셋째"]);
    let second = git(&repo, &["rev-parse", "main"]).trim().to_string();
    card::sync_refs(&m, &repo, &branch_ref).unwrap();
    let new_copies = std::fs::read_to_string(&copies_path).unwrap();
    std::fs::write(&copies_path, format!("{old_copies}{new_copies}")).unwrap();
    std::fs::write(repo.join("넷째.txt"), "넷째\n").unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "넷째"]);
    let third = git(&repo, &["rev-parse", "main"]).trim().to_string();
    card::sync_refs(&m, &repo, &branch_ref).unwrap();
    assert_eq!(git(&a.path, &["rev-parse", "main"]).trim(), third);
    let packed = std::fs::read_to_string(store.join("packed-refs")).unwrap();
    assert!(
        !packed.contains(&first) && !packed.contains(&second),
        "{packed}"
    );
    assert_eq!(
        std::fs::read_to_string(&copies_path)
            .unwrap()
            .matches("refs/heads/main")
            .count(),
        1
    );

    std::fs::write(store.join("packed-refs.lock"), "").unwrap();
    std::fs::write(repo.join("다섯째.txt"), "다섯째\n").unwrap();
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "다섯째"]);
    let fourth = git(&repo, &["rev-parse", "main"]).trim().to_string();
    let e = card::sync_refs(&m, &repo, &branch_ref).unwrap_err();
    assert!(e.contains("packed-refs"), "{e}");
    assert_eq!(
        std::fs::read_to_string(store.join("packed-refs")).unwrap(),
        packed
    );
    assert!(store.join("packed-refs.lock").is_file());
    let once = std::fs::read_to_string(&copies_path).unwrap();
    for _ in 0..3 {
        card::sync_refs(&m, &repo, &branch_ref).unwrap_err();
    }
    let again = std::fs::read_to_string(&copies_path).unwrap();
    assert_eq!(again, once);
    let lines: Vec<&str> = again.lines().collect();
    let uniq: std::collections::HashSet<&str> = lines.iter().copied().collect();
    assert_eq!(lines.len(), uniq.len(), "{again}");
    std::fs::remove_file(store.join("packed-refs.lock")).unwrap();
    let big = std::fs::read(&copies_path).unwrap();
    std::fs::OpenOptions::new()
        .write(true)
        .open(&copies_path)
        .unwrap()
        .set_len(card::COPIES_MAX + 1)
        .unwrap();
    let e = card::sync_refs(&m, &repo, &branch_ref).unwrap_err();
    assert!(e.contains("사본 목록이 너무 커서"), "{e}");
    std::fs::write(&copies_path, big).unwrap();
    card::sync_refs(&m, &repo, &branch_ref).unwrap();
    assert_eq!(git(&a.path, &["rev-parse", "main"]).trim(), fourth);
    assert!(
        !std::fs::read_to_string(store.join("packed-refs"))
            .unwrap()
            .contains(&third)
    );
}

#[cfg(windows)]
#[test]
fn low_작업_폴더의_남은_파일도_커밋한다() {
    let t = temp("low 커밋");
    let repo = service_repo(&t.0, "저장소 하나");
    let data = t.0.join("데몬 데이터");
    let w = Target {
        repo: repo.clone(),
        path: folder(&data.join("worktrees"), "결제", 1, "시험"),
        branch: branch_name(1, "시험"),
        base: "refs/heads/main".into(),
    };
    ensure(&w, false).unwrap();
    let wt = paths::final_path(&w.path).unwrap();
    let id = crate::isolate::record_id(&wt, &repo).unwrap();
    crate::isolate::remember(&wt, crate::isolate::git_dirs(&repo, &id, &wt).unwrap());
    static GATE: crate::isolate::LowGate = crate::isolate::LowGate::new();
    assert_eq!(
        crate::isolate::revoke_shared_in(&GATE, &repo),
        crate::isolate::Revoke::Nothing
    );
    let plan = crate::isolate::plan(&data, None, &w.path, &t.0.join("projects")).unwrap();
    crate::isolate::apply(&plan).unwrap();
    assert_eq!(
        crate::isolate::label(&w.path),
        Some(crate::isolate::Level::Low)
    );
    std::fs::write(w.path.join("새 파일.txt"), "x\n").unwrap();
    commit_left(
        &w.path,
        &["새 파일.txt".into()],
        "김 대표",
        "카드 001: 시험",
    )
    .unwrap();
    let log = git(&w.path, &["log", "-1", "--format=%an|%s"]);
    assert_eq!(log.trim(), "김 대표|카드 001: 시험");
}

#[test]
fn 남은_파일_커밋은_작업_폴더의_훅을_돌리지_않는다() {
    let t = temp("훅");
    let repo = service_repo(&t.0, "저장소 둘");
    git(&repo, &["config", "user.email", "t@example.invalid"]);
    git(&repo, &["config", "core.hooksPath", ".hooks"]);
    std::fs::create_dir_all(repo.join(".hooks")).unwrap();
    std::fs::write(
        repo.join(".hooks").join("pre-commit"),
        "#!/bin/sh\nexit 1\n",
    )
    .unwrap();
    std::fs::write(repo.join("새 파일.txt"), "x\n").unwrap();
    commit_left(&repo, &["새 파일.txt".into()], "김 대표", "카드 001: 시험").unwrap();
    let log = git(&repo, &["log", "-1", "--format=%an|%s"]);
    assert_eq!(log.trim(), "김 대표|카드 001: 시험");
}

#[test]
fn 비밀이_들기_쉬운_이름은_커밋에서_뺀다() {
    for f in [
        ".env",
        "app/.env.local",
        "certs/a.pem",
        "id_ed25519",
        ".npmrc",
        "deep/credentials.json",
    ] {
        assert!(super::secret_like(f), "{f}");
    }
    for f in [".env.example", "src/env.rs", "game.js", "docs/key.md"] {
        assert!(!super::secret_like(f), "{f}");
    }
}

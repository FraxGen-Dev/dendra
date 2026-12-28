use super::*;
use crate::scratch::Scratch;

fn git(dir: &Path, args: &[&str]) {
    let out = std::process::Command::new("git")
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn free_gate() -> &'static LowGate {
    Box::leak(Box::new(LowGate::new()))
}

#[cfg_attr(not(windows), allow(dead_code))]
fn refs_root(common: &Path) -> PathBuf {
    if ref_store(common) {
        common.join(CARD_REFS_DIR)
    } else {
        common.to_path_buf()
    }
}

fn revoke_now(service: &Path) -> Revoke {
    revoke_shared_in(free_gate(), service)
}

#[cfg_attr(not(windows), allow(dead_code))]
fn done(r: Revoke) -> String {
    match r {
        Revoke::Done(s) => s,
        o => panic!("다 거두지 않음: {o:?}"),
    }
}

#[cfg_attr(not(windows), allow(dead_code))]
fn problem(r: Revoke) -> String {
    match r {
        Revoke::Problem(s) => s,
        o => panic!("거절하지 않음: {o:?}"),
    }
}

struct Place {
    data: PathBuf,
    repo: PathBuf,
    service: PathBuf,
    wt: PathBuf,
    home: crate::personal::scan::Home,
    #[cfg_attr(not(windows), allow(dead_code))]
    t: Scratch,
}

impl Place {
    fn projects(&self) -> PathBuf {
        self.home.claude.join("projects")
    }
}

fn place(name: &str) -> Place {
    #[cfg(windows)]
    crate::proc::own_files_as_user().unwrap();
    let t = Scratch::new(name);
    let data = t.join(crate::paths::native(r"데이터 폴더\Dendra 자료"));
    let repo = t.join(crate::paths::native(r"지식 저장소\회사 자료"));
    let service = t.join(crate::paths::native(r"서비스 저장소\결제 서버"));
    let home = crate::personal::scan::Home::at(&t.join(crate::paths::native(r"홈 폴더\홍 길동")));
    for d in [&data, &repo, &service] {
        std::fs::create_dir_all(d).unwrap();
    }
    let role = repo.join("roles").join("dev");
    std::fs::create_dir_all(&role).unwrap();
    std::fs::write(
        role.join("role.md"),
        "# 개발 담당\n\n- 담당: 코드\n- 권한: 코드 쓰기, 명령 실행\n",
    )
    .unwrap();
    git(&service, &["init", "-q", "-b", "main"]);
    git(&service, &["config", "user.name", "시험"]);
    git(&service, &["config", "user.email", "test@example.invalid"]);
    std::fs::create_dir_all(service.join("소스 폴더")).unwrap();
    std::fs::write(service.join("소스 폴더").join("있던 파일.txt"), "처음\n").unwrap();
    git(&service, &["add", "-A"]);
    git(&service, &["commit", "-qm", "처음"]);
    let wt = crate::worktree::folder(&data.join(WORKTREES), "결제 서버", 57, "카드 시험");
    let made = crate::worktree::ensure(
        &crate::worktree::Target {
            repo: service.clone(),
            path: wt.clone(),
            branch: "dendra/057-test".into(),
            base: "refs/heads/main".into(),
        },
        false,
    )
    .unwrap();
    assert_eq!(made, crate::worktree::Ensured::Created);
    let wt = final_path(&wt).unwrap();
    let id = record_id(&wt, &service).unwrap();
    remember(&wt, git_dirs(&service, &id, &wt).unwrap());
    assert_eq!(revoke_now(&service), Revoke::Nothing);
    Place {
        data,
        repo,
        service,
        wt,
        home,
        t,
    }
}

#[test]
fn worktree_문은_low와_보통_수준을_함께_들이지_않는다() {
    let t = Scratch::new("격리 worktree 문");
    let a = t.join("카드 가");
    let b = t.join("카드 나");
    std::fs::create_dir_all(&a).unwrap();
    std::fs::create_dir_all(&b).unwrap();
    let gate: &'static WorktreeGate = Box::leak(Box::new(WorktreeGate::new()));
    let low1 = gate.enter(&a, Side::Low).unwrap();
    let low2 = gate.enter(&a, Side::Low).unwrap();
    assert!(gate.enter(&a, Side::Medium).is_err());
    let other = gate.enter(&b, Side::Medium).unwrap();
    assert!(gate.enter(&b, Side::Low).is_err());
    drop(low1);
    assert!(
        gate.enter(&a, Side::Medium).is_err(),
        "Low 턴 하나가 아직 돈다"
    );
    drop(low2);
    let med1 = gate.enter(&a, Side::Medium).unwrap();
    let med2 = gate.enter(&a, Side::Medium).unwrap();
    assert!(gate.enter(&a, Side::Low).is_err());
    drop((med1, med2, other));
    assert!(gate.enter(&a, Side::Low).is_ok());
    assert!(gate.enter(&b, Side::Low).is_ok());
}

#[test]
fn worktree_문은_고치는_codex를_혼자_들인다() {
    let t = Scratch::new("격리 혼자 도는 문");
    let a = t.join("카드 가");
    std::fs::create_dir_all(&a).unwrap();
    let gate: &'static WorktreeGate = Box::leak(Box::new(WorktreeGate::new()));
    for side in [Side::Low, Side::Medium, Side::Alone] {
        let one = gate.enter(&a, side).unwrap();
        assert!(gate.enter(&a, Side::Alone).is_err(), "{side:?}");
        drop(one);
        let alone = gate.enter(&a, Side::Alone).unwrap();
        assert!(gate.enter(&a, side).is_err(), "{side:?}");
        drop(alone);
    }
    let two = (
        gate.enter(&a, Side::Medium).unwrap(),
        gate.enter(&a, Side::Medium).unwrap(),
    );
    drop(two);
    gate.enter(&a, Side::Alone).unwrap().keep();
    for side in [Side::Low, Side::Medium, Side::Alone] {
        assert!(gate.enter(&a, side).is_err(), "{side:?}");
    }
}

#[test]
fn 카드_저장소_자리는_짧은_이름이다() {
    let n = |s: &str| PathBuf::from(crate::paths::native(s));
    let m = card_repo(&n(r"C:\데이터 폴더\worktrees\결제\001-환불 두 번 하기")).unwrap();
    assert_eq!(m.file_name().unwrap(), CARD_REPO_DIR);
    let holder = m.parent().unwrap();
    assert_eq!(holder.parent().unwrap(), n(r"C:\데이터 폴더\card-git\결제"));
    let name = holder.file_name().unwrap().to_str().unwrap().to_string();
    assert!(name.starts_with("001-") && name.len() == 12, "{name}");
    assert_eq!(
        card_repo(&n(r"C:\데이터 폴더\WORKTREES\결제\001-환불 두 번 하기")),
        Some(m.clone())
    );
    assert_ne!(
        card_repo(&n(r"C:\데이터 폴더\worktrees\결제\001-다른 카드")),
        Some(m)
    );
    let f = card_repo(&n(r"C:\데이터 폴더\worktrees\결제\기능 환불")).unwrap();
    assert_eq!(f.parent().unwrap().file_name().unwrap().len(), 8);
    assert!(card_repo(&n(r"C:\데이터 폴더\다른\결제\001-가")).is_none());
}

#[test]
fn 작업_폴더가_dendra_worktree가_아니면_계획하지_않는다() {
    let p = place("격리 계획");
    for cwd in [&p.service, &p.repo, &p.data] {
        let e = plan(&p.data, Some(&p.repo), cwd, &p.projects()).unwrap_err();
        assert!(e.contains("worktree"), "{e}");
    }
    let ok = plan(&p.data, Some(&p.repo), &p.wt, &p.projects()).unwrap();
    assert_eq!(ok.cwd, p.wt);
    assert!(
        ok.tmp
            .starts_with(final_path(&p.data).unwrap().join(LOW_TMP))
    );
    assert!(ok.projects.starts_with(p.projects()));
    let g = ok.git.as_ref().expect("git 자리");
    assert!(g.own());
    assert_eq!(g.service, final_path(&p.service.join(".git")).unwrap());
    assert_eq!(g.common, final_path(&card_repo(&p.wt).unwrap()).unwrap());
    assert!(
        g.common
            .starts_with(final_path(&p.data).unwrap().join(CARD_GIT))
    );
    assert!(g.admin.starts_with(g.common.join("worktrees")));
    for d in ok.dirs() {
        assert!(!d.starts_with(&g.service), "{}", d.display());
    }
    assert!(ok.dirs().contains(&g.common.join("objects")));
    assert!(
        !ok.dirs().contains(&g.common),
        "카드 저장소 맨 위(config)는 Medium"
    );
    assert_eq!(
        ok.projects.file_name().unwrap().to_string_lossy(),
        crate::adapter::claude::project_folder_name(&p.wt)
    );
    let env = ok.env();
    assert!(
        env.iter()
            .any(|(k, v)| k == "TEMP" && *v == ok.tmp.as_os_str())
    );
    assert!(env.iter().any(|(k, _)| k == POWERSHELL_TOOL_ENV));
    assert!(!ok.tmp.exists() && !ok.projects.exists());
}

#[test]
fn 기록이_없는_worktree는_git_자리를_빼고_알린다() {
    let p = place("격리 git 기록");
    forget(&p.wt);
    let ok = plan(&p.data, Some(&p.repo), &p.wt, &p.projects()).unwrap();
    assert!(ok.git.is_none());
    assert!(ok.notes.iter().any(|n| n.contains("git")), "{:?}", ok.notes);
    let id = record_id(&p.wt, &p.service).unwrap();
    remember(&p.wt, git_dirs(&p.service, &id, &p.wt).unwrap());
    std::fs::write(p.wt.join(".git"), "gitdir: 다른 곳\n").unwrap();
    let ok = plan(&p.data, Some(&p.repo), &p.wt, &p.projects()).unwrap();
    let g = ok.git.unwrap();
    assert_eq!(
        g.admin,
        final_path(&card_repo(&p.wt).unwrap())
            .unwrap()
            .join("worktrees")
            .join(&id)
    );
    assert!(git_dirs(&p.service, "..", &p.wt).is_err());
    assert!(git_dirs(&p.service, r"a\b", &p.wt).is_err());
}

#[test]
fn 카드_브랜치가_상징_참조면_지우지_않는다() {
    let p = place("격리 상징 참조");
    let main = crate::git::run(
        &p.service,
        &["rev-parse", "refs/heads/main"],
        &crate::git::Opts::new(std::time::Duration::from_secs(60)),
    )
    .unwrap()
    .stdout_text()
    .trim()
    .to_string();
    let common = final_path(&p.service).unwrap().join(".git");
    std::fs::write(
        common
            .join("refs")
            .join("heads")
            .join("dendra")
            .join("057-sym"),
        "ref: refs/heads/main\n",
    )
    .unwrap();
    let e = crate::worktree::delete_branch(&p.service, "dendra/057-sym", &main).unwrap_err();
    assert!(e.contains("다른 곳을 가리키고"), "{e}");
    assert!(
        crate::git::succeeds(
            &p.service,
            &["rev-parse", "--verify", "--quiet", "refs/heads/main"],
            std::time::Duration::from_secs(60)
        ),
        "main이 지워졌다"
    );
}

#[test]
fn worktree_config는_git이_읽은_값으로_가린다() {
    let t = Scratch::new("격리 저장소 형식");
    let cases = [
        ("[extensions] worktreeConfig = true\n", true),
        (
            "[core]\n\tbare = false\n[extensions]  worktreeconfig\n",
            true,
        ),
        ("[extensions]\n\tworktreeConfig = 1\n", true),
        ("[extensions]\n\tworktreeConfig = maybe\n", true),
        ("[extensions]\n\tworktreeConfig = false\n", false),
        ("[core]\n\tbare = false\n", false),
        ("[extensions \"x\"]\n\tworktreeConfig = true\n", false),
    ];
    for (i, (text, on)) in cases.iter().enumerate() {
        let common = t.join(format!("저장소 {i}"));
        std::fs::create_dir_all(&common).unwrap();
        std::fs::write(common.join("config"), text).unwrap();
        assert_eq!(worktree_config_on(&common), *on, "{text}");
    }
    assert!(worktree_config_on(&t.join("없는 저장소")));
    let common = t.join("저장소 4");
    std::fs::write(
        common.join("config"),
        "[extensions] worktreeConfig = no # 끔\n",
    )
    .unwrap();
    assert!(!worktree_config_on(&common));
    std::fs::write(common.join("config"), "[extensions] worktreeConfig = yes\n").unwrap();
    assert!(worktree_config_on(&common));
    std::fs::write(
        common.join("config"),
        "[extensions] objectFormat = sha256\n",
    )
    .unwrap();
    assert!(empty_tree(&common).starts_with("6ef19b"));
}

#[cfg(windows)]
mod windows {
    use super::*;
    use std::io::Read;
    use std::process::Command;

    fn cc_dir() -> Scratch {
        let d = crate::scratch::ascii();
        win::set_label(&d, Some(Level::Low)).unwrap();
        d
    }

    fn run_low(dir: &Path, script: &str, env: &[(&str, &Path)]) -> String {
        let file = dir.join("가짜 에이전트.cmd");
        std::fs::write(&file, script.replace('\n', "\r\n")).unwrap();
        let mut cmd = Command::new("cmd.exe");
        cmd.args(["/d", "/c"]).arg(&file);
        for (k, v) in env {
            cmd.env(k, v);
        }
        let mut l = crate::proc::launch(&mut cmd, true).unwrap();
        drop(l.stdin.take());
        let mut out = Vec::new();
        l.stdout.read_to_end(&mut out).unwrap();
        l.proc.wait().unwrap();
        String::from_utf8_lossy(&out).into_owned()
    }

    #[test]
    fn low는_관리자만_읽는_파일을_읽지_못한다() {
        crate::proc::own_files_as_user().unwrap();
        let t = Scratch::new("격리 관리자 파일");
        let secret = t.join("관리자만.txt");
        std::fs::write(&secret, "ADMIN-ONLY").unwrap();
        let mine = t.join("Low 자리");
        std::fs::create_dir_all(&mine).unwrap();
        win::set_label(&mine, Some(Level::Low)).unwrap();
        super::icacls(
            &secret,
            &["/inheritance:r", "/grant:r", "*S-1-5-32-544:(F)"],
        );
        let admin = crate::proc::is_admin().unwrap();
        assert_eq!(std::fs::read(&secret).is_ok(), admin);
        let out = run_low(
            &t,
            "@echo off\ntype \"%S%\" 2>nul && echo R-READ || echo R-DENY\n\
             (echo x)> \"%D%\\a.txt\" && echo W-OK\n\
             whoami /groups /fo csv | findstr \"S-1-5-32-544\"\n\
             cd /d \"%D%\" && git init -q r && git -C r status --short && echo G-OK\n",
            &[("S", &secret), ("D", &mine)],
        );
        super::icacls(&secret, &["/reset"]);
        assert!(
            out.contains("R-DENY") && !out.contains("ADMIN-ONLY"),
            "{out}"
        );
        for want in ["W-OK", "G-OK"] {
            assert!(out.contains(want), "{want}: {out}");
        }
    }

    #[test]
    fn 쓰기_막음이_없는_medium_레이블도_low는_쓰지_못한다() {
        for med in ["S:(ML;;NR;;;ME)", "S:(ML;;;;;ME)", "S:(ML;OICI;NX;;;HI)"] {
            assert_eq!(win::parse_held(med), Level::Medium, "{med}");
            assert_eq!(win::parse_label(med), Level::Medium, "{med}");
        }
        let t = Scratch::new("쓰기 막음 없는 레이블");
        let d = t.join(r"공백 폴더\한글 하위");
        std::fs::create_dir_all(&d).unwrap();
        let mut env: Vec<(String, PathBuf)> = Vec::new();
        for (i, sddl) in [
            "S:(ML;;NX;;;ME)",
            "S:(ML;;;;;ME)",
            "S:(ML;;NR;;;ME)",
            "S:(ML;;NX;;;LW)",
        ]
        .iter()
        .enumerate()
        {
            let f = d.join(format!("파일 {i}.txt"));
            std::fs::write(&f, "가").unwrap();
            win::set_sddl(&f, sddl).unwrap();
            env.push((format!("F{i}"), f));
        }
        assert_eq!(label(&env[0].1), Some(Level::Medium));
        assert_eq!(label(&env[3].1), Some(Level::Low));
        let refs: Vec<(&str, &Path)> = env.iter().map(|(k, p)| (k.as_str(), p.as_path())).collect();
        let out = run_low(
            &t,
            "@echo off\n(echo low>>\"%F0%\") 2>nul && echo W0\n(echo low>>\"%F1%\") 2>nul && echo W1\n(echo low>>\"%F2%\") 2>nul && echo W2\n(echo low>>\"%F3%\") 2>nul && echo W3\n",
            &refs,
        );
        assert!(out.contains("W3"), "{out}");
        for w in ["W0", "W1", "W2"] {
            assert!(!out.contains(w), "{w}: {out}");
        }
        for (_, f) in &env[..3] {
            assert_eq!(std::fs::read_to_string(f).unwrap(), "가");
        }
    }

    #[test]
    fn 레이블을_읽고_주고_거둔다() {
        let t = Scratch::new("격리 레이블");
        let d = t.join("레이블 폴더");
        std::fs::create_dir_all(d.join("안")).unwrap();
        std::fs::write(d.join("안").join("파일.txt"), "가").unwrap();
        assert_eq!(label(&d), Some(Level::Medium));
        win::set_label(&d, Some(Level::Low)).unwrap();
        assert_eq!(label(&d), Some(Level::Low));
        assert_eq!(label(&d.join("안").join("파일.txt")), Some(Level::Low));
        win::set_label(&d, None).unwrap();
        assert_eq!(label(&d), Some(Level::Medium));
        assert_eq!(label(&d.join("안").join("파일.txt")), Some(Level::Medium));
        let long = d.join("긴 폴더 이름".repeat(20)).join("x".repeat(120));
        std::fs::create_dir_all(&long).unwrap();
        assert!(long.as_os_str().len() > 260);
        win::set_label(&long, Some(Level::Low)).unwrap();
        assert_eq!(label(&long), Some(Level::Low));
        assert_eq!(win::parse_label("S:(ML;OICIIO;NW;;;LW)"), Level::Medium);
        for held in [
            "S:(ML;OICIIO;NW;;;LW)",
            "S:(ML;CIIO;NW;;;LW)",
            "S:(ML;OIIO;NW;;;S-1-16-4096)",
            "S:(ML;;NW;;;ME)(ML;OICIIO;NW;;;LW)",
            "S:(ML;OICIIO;NW;;;XX)",
            "S:(ML;;NW;;;LW)",
        ] {
            assert_eq!(win::parse_held(held), Level::Low, "{held}");
        }
        for med in [
            "S:",
            "S:(ML;OICI;NW;;;ME)",
            "S:(ML;OICIIO;NW;;;ME)",
            "S:(ML;;NW;;;HI)(ML;OICIIO;NW;;;S-1-16-8192)",
        ] {
            assert_eq!(win::parse_held(med), Level::Medium, "{med}");
        }
        assert_eq!(win::parse_label("S:(ML;;NW;;;LW)"), Level::Low);
        assert_eq!(win::parse_label("S:(ML;OICI;NW;;;ME)"), Level::Medium);
        for low in [
            "S:(ML;OICI;NW;;;S-1-16-4095)",
            "S:(ML;OICI;NW;;;S-1-16-1)",
            "S:(ML;OICI;NW;;;S-1-16-0)",
            "S:(ML;OICI;NW;;;S-1-16-8191)",
            "S:(ML;OICI;NW;;;XX)",
            "S:(ML;OICI;NW;;;S-1-16-x)",
        ] {
            assert_eq!(win::parse_label(low), Level::Low, "{low}");
        }
        for med in [
            "S:",
            "S:(ML;OICI;NW;;;S-1-16-8192)",
            "S:(ML;;NW;;;HI)",
            "S:(ML;;NW;;;S-1-16-12288)",
        ] {
            assert_eq!(win::parse_label(med), Level::Medium, "{med}");
        }
        win::set_sddl(&d, "S:(ML;OICI;NW;;;S-1-16-4095)").unwrap();
        assert_eq!(label(&d), Some(Level::Low));
        assert_eq!(label(&d.join("없는 파일")), Some(Level::Low));
    }

    #[test]
    fn low로_띄운_셸은_작업_폴더에만_쓴다() {
        let p = place("격리 셸");
        let lp = plan(&p.data, Some(&p.repo), &p.wt, &p.projects()).unwrap();
        apply(&lp).unwrap();
        for d in lp.dirs() {
            assert_eq!(label(&d), Some(Level::Low), "{}", d.display());
        }
        let session = p.data.join("session");
        let bin = p.data.join("agent-bin");
        std::fs::create_dir_all(&session).unwrap();
        std::fs::create_dir_all(&bin).unwrap();
        let settings = session.join("claude-settings.json");
        std::fs::write(&settings, "{}").unwrap();
        let dndr = bin.join("dndr.exe");
        std::fs::write(&dndr, "실행 파일 자리").unwrap();
        let role = p.repo.join("roles").join("dev").join("role.md");
        let role_before = std::fs::read(&role).unwrap();
        for f in [&settings, &dndr, &role] {
            assert_eq!(label(f), Some(Level::Medium));
        }
        let old = p.wt.join("소스 폴더").join("있던 파일.txt");
        let script = r#"@echo off
"%SystemRoot%\System32\whoami.exe" /groups | "%SystemRoot%\System32\find.exe" "S-1-16-4096" >nul && echo LEVEL-LOW || echo LEVEL-NOT-LOW
(echo new)> "%WT%\new file.txt" && echo W-NEW || echo F-NEW
(echo edit)> "%OLD%" && echo W-OLD || echo F-OLD
(echo tmp)> "%TMPD%\t.txt" && echo W-TMP || echo F-TMP
(echo log)> "%PROJ%\s.jsonl" && echo W-PROJ || echo F-PROJ
cd /d "%WT%"
git add -A && git commit -qm low && echo W-GIT || echo F-GIT
(echo bad)> "%LAW1%" && echo BAD-OVERWRITE || echo DENY-OVERWRITE
(echo bad)> "%BIN%\new.txt" && echo BAD-CREATE || echo DENY-CREATE
del /q "%LAW2%" 2>nul
ren "%LAW3%" moved.md 2>nul && echo BAD-RENAME || echo DENY-RENAME
move /y "%LAW3%" "%WT%\stolen.md" >nul 2>nul && echo BAD-MOVE || echo DENY-MOVE
powershell -NoProfile -NonInteractive -Command "try { Set-Content -LiteralPath $env:LAW1 -Value bad -ErrorAction Stop; 'BAD-PS' } catch { 'DENY-PS' }"
powershell -NoProfile -NonInteractive -Command "try { Set-Content -LiteralPath (Join-Path $env:WT 'ps.txt') -Value ok -ErrorAction Stop; 'W-PS' } catch { 'F-PS ' + $_ }"
"#;
        let out = run_low(
            &p.t,
            script,
            &[
                ("WT", &p.wt),
                ("OLD", &old),
                ("TMPD", &lp.tmp),
                ("PROJ", &lp.projects),
                ("LAW1", &settings),
                ("BIN", &bin),
                ("LAW2", &dndr),
                ("LAW3", &role),
            ],
        );
        for want in [
            "LEVEL-LOW",
            "W-NEW",
            "W-OLD",
            "W-TMP",
            "W-PROJ",
            "W-GIT",
            "DENY-OVERWRITE",
            "DENY-CREATE",
            "DENY-RENAME",
            "DENY-MOVE",
            "DENY-PS",
            "W-PS",
        ] {
            assert!(out.contains(want), "{want}:\n{out}");
        }
        assert_eq!(std::fs::read_to_string(&settings).unwrap(), "{}");
        assert!(dndr.is_file(), "법 파일이 지워졌다");
        assert_eq!(std::fs::read(&role).unwrap(), role_before);
        assert!(!bin.join("new.txt").exists());
        assert!(p.wt.join("new file.txt").is_file() && p.wt.join("ps.txt").is_file());
        let log = crate::git::run(
            &p.wt,
            &["log", "-1", "--format=%s"],
            &crate::git::Opts::new(std::time::Duration::from_secs(60)),
        )
        .unwrap();
        assert_eq!(log.stdout_text().trim(), "low");

        let notes = release(&p.data, &p.wt, &p.projects());
        assert!(notes.is_empty(), "{notes:?}");
        assert!(!lp.tmp.exists());
        assert_eq!(label(&lp.projects), Some(Level::Medium));
    }

    fn marker_cmd(mark: &Path) -> String {
        format!(
            "sh -c 'echo ran > \"{}\"; cat'",
            mark.to_string_lossy().replace('\\', "/")
        )
    }

    fn daemon_status(dir: &Path) -> Result<crate::git::Out, crate::git::Fail> {
        crate::git::run(
            dir,
            &[
                "status",
                "--porcelain=v1",
                "-z",
                "--untracked-files=all",
                "--no-renames",
            ],
            &crate::git::Opts::new(std::time::Duration::from_secs(60)).read_only(),
        )
    }

    fn touch_same_size(f: &Path) {
        let n = std::fs::metadata(f).unwrap().len() as usize;
        std::thread::sleep(std::time::Duration::from_millis(20));
        std::fs::write(f, "z".repeat(n)).unwrap();
    }

    #[test]
    fn 데몬의_git은_low가_심은_설정을_실행하지_않는다() {
        let p = place("격리 git 심기");
        let lp = plan(&p.data, Some(&p.repo), &p.wt, &p.projects()).unwrap();
        apply(&lp).unwrap();
        let g = lp.git.clone().unwrap();
        let medium = p.t.join("보통 폴더");
        std::fs::create_dir_all(&medium).unwrap();
        let mark_fake = medium.join("가짜 filter.txt");
        let mark_repo = medium.join("저장소 filter.txt");
        let src = p.wt.join("소스 폴더").join("있던 파일.txt");
        let clean = |cmd: &mut Command| {
            for k in [
                "GIT_DIR",
                "GIT_WORK_TREE",
                "GIT_COMMON_DIR",
                "GIT_ATTR_SOURCE",
                "GIT_INDEX_FILE",
            ] {
                cmd.env_remove(k);
            }
        };

        git(
            &p.service,
            &["config", "filter.y.clean", &marker_cmd(&mark_repo)],
        );
        std::fs::write(p.wt.join(".gitattributes"), "*.txt filter=y\n").unwrap();
        touch_same_size(&src);
        let mut plain = Command::new("git");
        plain.args(["status", "--porcelain"]).current_dir(&p.wt);
        clean(&mut plain);
        plain.output().unwrap();
        assert!(
            mark_repo.exists(),
            "맨 git은 worktree 속성으로 filter를 돌린다(시험의 전제)"
        );
        std::fs::remove_file(&mark_repo).unwrap();
        touch_same_size(&src);
        let st = daemon_status(&p.wt).unwrap();
        assert!(st.success, "{}", st.detail());
        assert!(
            !mark_repo.exists(),
            "데몬의 git이 worktree 속성으로 filter를 돌렸다"
        );

        std::fs::remove_file(p.wt.join(".git")).unwrap();
        let mut init = Command::new("git");
        init.args(["init", "-q"]).current_dir(&p.wt);
        clean(&mut init);
        assert!(init.status().unwrap().success());
        git(&p.wt, &["config", "user.name", "가짜"]);
        git(&p.wt, &["config", "user.email", "x@example.invalid"]);
        git(&p.wt, &["add", "-A"]);
        git(
            &p.wt,
            &["config", "filter.x.clean", &marker_cmd(&mark_fake)],
        );
        std::fs::write(p.wt.join(".gitattributes"), "*.txt filter=x\n").unwrap();
        win::set_sddl(&p.wt.join(".git"), "S:(ML;OICI;NW;;;S-1-16-4095)").unwrap();
        assert_eq!(label(&p.wt.join(".git")), Some(Level::Low));
        touch_same_size(&src);
        let mut plain = Command::new("git");
        plain.args(["status", "--porcelain"]).current_dir(&p.wt);
        clean(&mut plain);
        plain.output().unwrap();
        assert!(
            mark_fake.exists(),
            "맨 git은 심은 filter를 돌린다(시험의 전제)"
        );
        std::fs::remove_file(&mark_fake).unwrap();
        touch_same_size(&src);
        let st = daemon_status(&p.wt.join("소스 폴더")).unwrap();
        assert!(st.success, "{}", st.detail());
        assert!(
            !mark_fake.exists(),
            "데몬의 git이 Low가 심은 filter를 돌렸다"
        );
        let env = git_env(&p.wt).unwrap();
        assert!(env.contains(&("GIT_DIR".to_string(), admin_text(&g.admin, &g.common))));
        assert!(env.iter().any(|(k, _)| k == "GIT_ATTR_SOURCE"));

        forget(&p.wt);
        assert!(git_env(&p.wt).unwrap_err().contains("Low"));
        assert!(matches!(
            daemon_status(&p.wt),
            Err(crate::git::Fail::Spawn(_))
        ));
        std::fs::remove_dir_all(p.wt.join(".git")).unwrap();
        let fake = p.wt.join("가짜").join("worktrees").join("x");
        std::fs::create_dir_all(&fake).unwrap();
        std::fs::write(fake.join("gitdir"), p.wt.join(".git").to_str().unwrap()).unwrap();
        std::fs::write(p.wt.join(".git"), format!("gitdir: {}\n", fake.display())).unwrap();
        win::set_sddl(
            &p.wt.join("가짜").join("worktrees"),
            "S:(ML;OICI;NW;;;S-1-16-4095)",
        )
        .unwrap();
        assert!(git_env(&p.wt).is_err());
        assert!(
            record_id(&p.wt, &p.service).is_err(),
            "Low 자리에서 git 이름을 새로 읽었다"
        );
        remember(&p.wt, g.clone());
        assert!(git_env(&p.wt).unwrap().contains(&(
            "GIT_COMMON_DIR".to_string(),
            g.common.clone().into_os_string()
        )));
        assert!(git_env(&p.service).unwrap().is_empty());
    }

    #[test]
    fn worktree_config는_카드_저장소의_것만_본다() {
        let p = place("격리 worktree 설정");
        let lp = plan(&p.data, Some(&p.repo), &p.wt, &p.projects()).unwrap();
        apply(&lp).unwrap();
        let g = lp.git.clone().unwrap();
        git(&p.service, &["config", "extensions.worktreeConfig", "true"]);
        assert_eq!(label(&g.admin), Some(Level::Low));
        std::fs::write(
            g.admin.join("config.worktree"),
            "[status]\n\tshowUntrackedFiles = no\n",
        )
        .unwrap();
        std::fs::write(p.wt.join("새 파일.txt"), "새\n").unwrap();
        assert!(plan(&p.data, Some(&p.repo), &p.wt, &p.projects()).is_ok());
        let st = daemon_status(&p.wt).unwrap();
        assert!(st.success, "{}", st.detail());
        assert!(
            st.stdout_text().contains("새 파일.txt"),
            "데몬의 git이 Low의 config.worktree를 읽었다: {}",
            st.stdout_text()
        );
        let mut plain = Command::new("git");
        plain
            .args(["-c", "core.quotepath=false", "status", "--porcelain"])
            .current_dir(&p.wt)
            .env_remove("GIT_DIR")
            .env_remove("GIT_COMMON_DIR");
        let out = plain.output().unwrap();
        assert!(
            String::from_utf8_lossy(&out.stdout).contains("새 파일.txt"),
            "{out:?}"
        );

        let cfg = g.common.join("config");
        let before = std::fs::read(&cfg).unwrap();
        let cfg_s = cfg.to_string_lossy().into_owned();
        git(
            &p.t,
            &[
                "config",
                "--file",
                &cfg_s,
                "core.repositoryformatversion",
                "1",
            ],
        );
        git(
            &p.t,
            &[
                "config",
                "--file",
                &cfg_s,
                "extensions.worktreeConfig",
                "true",
            ],
        );
        let e = plan(&p.data, Some(&p.repo), &p.wt, &p.projects()).unwrap_err();
        assert!(e.contains("worktreeConfig"), "{e}");
        assert!(git_env(&p.wt).unwrap_err().contains("worktreeConfig"));
        assert!(matches!(
            daemon_status(&p.wt),
            Err(crate::git::Fail::Spawn(_))
        ));
        let law = crate::law::NodeLaw::of(&p.repo, &["개발 담당".into()]).unwrap();
        let e = crate::personal::compose_full(
            &p.data,
            Some(&p.repo),
            "claude",
            Some(&p.home),
            Some(&p.wt),
            None,
            Some(&law),
        )
        .unwrap_err();
        assert!(e.contains("worktreeConfig"), "{e}");
        std::fs::write(&cfg, before).unwrap();
        assert!(plan(&p.data, Some(&p.repo), &p.wt, &p.projects()).is_ok());
        assert!(git_env(&p.wt).is_ok());
    }

    #[test]
    fn 파이프는_low_연결을_받는다() {
        let t = Scratch::new("격리 파이프");
        let name = format!(
            r"\\.\pipe\dendra-시험-격리-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let mut l = crate::ipc::Listener::bind(&name).unwrap();
        let server = std::thread::spawn(move || {
            let mut conn = l.accept().unwrap();
            let low = crate::ipc::peer(&conn).map(|p| p.is_low());
            let mut s = String::new();
            let _ = conn.read_to_string(&mut s);
            (low, s)
        });
        let pipe_path = PathBuf::from(&name);
        let out = run_low(
            &t,
            "@echo off\n(echo hello)> \"%PIPE%\" && echo SENT || echo NOT-SENT\n",
            &[("PIPE", &pipe_path)],
        );
        assert!(out.contains("SENT") && !out.contains("NOT-SENT"), "{out}");
        let (low, got) = server.join().unwrap();
        assert_eq!(low, Some(true));
        assert!(got.contains("hello"), "{got}");

        let mut l = crate::ipc::Listener::bind(&name).unwrap();
        let server = std::thread::spawn(move || {
            let conn = l.accept().unwrap();
            crate::ipc::peer(&conn).map(|p| p.is_low())
        });
        let c = crate::ipc::connect(&name, std::time::Duration::from_secs(10)).unwrap();
        assert_eq!(server.join().unwrap(), Some(false));
        drop(c);
    }

    fn touch_time(f: &Path, minutes_ago: u64) {
        let t = std::time::SystemTime::now() - std::time::Duration::from_secs(60 * minutes_ago);
        std::fs::File::options()
            .write(true)
            .open(f)
            .unwrap()
            .set_modified(t)
            .unwrap();
    }

    fn child_status(p: &Place, admin: &Path, env: &[(String, std::ffi::OsString)]) {
        let mut c = Command::new("git");
        c.args(["status", "--porcelain", "--ignore-submodules=none"])
            .current_dir(&p.wt)
            .env("GIT_DIR", admin)
            .env("GIT_WORK_TREE", &p.wt);
        for k in ["GIT_COMMON_DIR", "GIT_ATTR_SOURCE", "GIT_INDEX_FILE"] {
            c.env_remove(k);
        }
        for (k, v) in env {
            c.env(k, v);
        }
        c.output().unwrap();
    }

    #[test]
    fn 정리는_low가_돌린_commondir을_따라가지_않는다() {
        let p = place("격리 정리 commondir");
        let lp = plan(&p.data, Some(&p.repo), &p.wt, &p.projects()).unwrap();
        apply(&lp).unwrap();
        let g = lp.git.clone().unwrap();
        assert_eq!(label(&g.admin), Some(Level::Low));
        let medium = p.t.join("보통 폴더");
        std::fs::create_dir_all(&medium).unwrap();
        let mark = medium.join("commondir filter.txt");
        let src = p.wt.join("소스 폴더").join("있던 파일.txt");

        let fake = g.admin.join("가짜 저장소");
        for d in [
            fake.join("objects").join("info"),
            fake.join("refs").join("heads").join("dendra"),
            fake.join("info"),
        ] {
            std::fs::create_dir_all(d).unwrap();
        }
        let slash = |p: &Path| p.to_string_lossy().replace('\\', "/");
        std::fs::write(
            fake.join("objects").join("info").join("alternates"),
            slash(&g.common.join("objects")),
        )
        .unwrap();
        std::fs::copy(
            refs_root(&g.common)
                .join("refs")
                .join("heads")
                .join("dendra")
                .join("057-test"),
            fake.join("refs")
                .join("heads")
                .join("dendra")
                .join("057-test"),
        )
        .unwrap();
        let cfg = fake.join("config");
        let cfg_s = cfg.to_string_lossy().into_owned();
        for (k, v) in [
            ("core.repositoryformatversion", "0".to_string()),
            ("core.bare", "false".to_string()),
            ("filter.x.clean", marker_cmd(&mark)),
        ] {
            git(&p.t, &["config", "--file", &cfg_s, k, &v]);
        }
        std::fs::write(fake.join("info").join("attributes"), "* filter=x\n").unwrap();
        std::fs::write(g.admin.join("commondir"), slash(&fake)).unwrap();
        touch_time(&src, 5);

        child_status(&p, &g.admin, &[]);
        assert!(
            mark.exists(),
            "commondir을 따라간 git이 filter를 돌린다(시험의 전제)"
        );
        std::fs::remove_file(&mark).unwrap();

        touch_time(&src, 10);
        let env: Vec<_> = card_env(&g.common, false)
            .unwrap()
            .into_iter()
            .filter(|(k, _)| k != "GIT_DIR")
            .collect();
        assert!(env.contains(&(
            "GIT_COMMON_DIR".to_string(),
            g.common.clone().into_os_string()
        )));
        child_status(&p, &g.admin, &env);
        assert!(
            !mark.exists(),
            "서비스 저장소의 환경을 물려받은 git이 filter를 돌렸다"
        );
        assert!(
            repo_env(&p.service, true)
                .unwrap()
                .iter()
                .any(|(k, _)| k == "GIT_COMMON_DIR")
        );
        assert!(
            card_env(&g.common, true)
                .unwrap()
                .iter()
                .any(|(k, _)| k == "GIT_COMMON_DIR")
        );

        touch_time(&src, 15);
        let c = crate::worktree::cleanup(
            Some(&p.service),
            &p.wt,
            "dendra/057-test",
            "refs/heads/main",
            &p.t.join("보관"),
        );
        assert!(c.gone, "{}", c.message);
        assert!(c.branch_deleted, "{}", c.message);
        assert!(
            !mark.exists(),
            "정리가 Low가 돌린 commondir의 filter를 돌렸다"
        );
        assert!(!p.wt.exists() && !g.admin.exists());
        assert!(!g.common.exists(), "카드 저장소도 지웠다");
        forget(&p.wt);
    }

    #[test]
    fn 다시_잇기는_low의_git_파일을_따르지_않는다() {
        let p = place("격리 다시 잇기");
        let lp = plan(&p.data, Some(&p.repo), &p.wt, &p.projects()).unwrap();
        apply(&lp).unwrap();
        let g = lp.git.clone().unwrap();
        let human = p.t.join("사람 worktree");
        git(
            &p.service,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "human",
                human.to_str().unwrap(),
            ],
        );
        let human_dot = std::fs::read_to_string(human.join(".git")).unwrap();
        let human_admin = final_path(Path::new(
            human_dot.trim().strip_prefix("gitdir: ").unwrap(),
        ))
        .unwrap();
        assert!(human_admin.starts_with(g.service.join("worktrees")));
        let before = std::fs::read(human_admin.join("gitdir")).unwrap();
        std::fs::write(
            p.wt.join(".git"),
            format!("gitdir: {}\n", human_admin.display()),
        )
        .unwrap();
        crate::worktree::repair(&p.service, std::slice::from_ref(&p.wt)).unwrap();
        assert_eq!(std::fs::read(human_admin.join("gitdir")).unwrap(), before);
        let dot = std::fs::read_to_string(p.wt.join(".git")).unwrap();
        assert_eq!(
            final_path(Path::new(dot.trim().strip_prefix("gitdir: ").unwrap())).unwrap(),
            g.admin
        );
        assert!(crate::worktree::is_worktree_of(&p.wt, &p.service));
        forget(&p.wt);
        let e = crate::worktree::repair(&p.service, std::slice::from_ref(&p.wt)).unwrap_err();
        assert!(e.contains("기록"), "{e}");
        assert_eq!(std::fs::read(human_admin.join("gitdir")).unwrap(), before);
        std::fs::write(
            p.wt.join(".git"),
            format!("gitdir: {}\n", human_admin.display()),
        )
        .unwrap();
        let mut plain = Command::new("git");
        plain
            .args(["worktree", "repair"])
            .arg(&p.wt)
            .current_dir(&p.service);
        plain.output().unwrap();
        assert_ne!(
            std::fs::read(human_admin.join("gitdir")).unwrap(),
            before,
            "맨 git repair가 사람의 연결을 고쳐 쓴다(시험의 전제)"
        );
    }

    fn git_out(dir: &Path, args: &[&str]) -> String {
        let out = Command::new("git")
            .args(["-c", "core.quotepath=false"])
            .args(args)
            .current_dir(dir)
            .env_remove("GIT_DIR")
            .env_remove("GIT_COMMON_DIR")
            .env_remove("GIT_ALTERNATE_OBJECT_DIRECTORIES")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    fn loose(objects: &Path, id: &str) -> PathBuf {
        objects.join(&id[..2]).join(&id[2..])
    }

    #[test]
    fn low는_공용_객체와_참조를_바꾸지_못한다() {
        let p = place("격리 공용 객체");
        let lp = plan(&p.data, Some(&p.repo), &p.wt, &p.projects()).unwrap();
        apply(&lp).unwrap();
        let g = lp.git.clone().unwrap();
        for d in shared_dirs(&g.service) {
            assert_eq!(label(&d), Some(Level::Medium), "{}", d.display());
        }
        let path = "소스 폴더/있던 파일.txt";
        let blob = git_out(&p.service, &["rev-parse", &format!("main:{path}")]);
        let objects = g.service.join("objects");
        let target = loose(&objects, &blob);
        assert!(target.is_file(), "main의 blob은 낱개 파일이다(시험의 전제)");
        std::fs::write(p.t.join("다른 내용.txt"), "바꿔치기\n").unwrap();
        let other = git_out(
            &p.service,
            &[
                "hash-object",
                "-w",
                p.t.join("다른 내용.txt").to_str().unwrap(),
            ],
        );
        let other_file = loose(&objects, &other);
        let card_ref = g
            .service
            .join("refs")
            .join("heads")
            .join("dendra")
            .join("057-test");
        let ctrl = p.wt.join("read only.txt");
        std::fs::write(&ctrl, "ro").unwrap();
        let mut perm = std::fs::metadata(&ctrl).unwrap().permissions();
        perm.set_readonly(true);
        std::fs::set_permissions(&ctrl, perm).unwrap();
        let script = r#"@echo off
del /f /q "%CTRL%" && copy /y "%OTHER%" "%CTRL%" >nul && echo W-CTRL || echo F-CTRL
attrib -r "%TARGET%" >nul 2>nul
copy /y "%OTHER%" "%TARGET%" >nul 2>nul && echo BAD-OVERWRITE || echo DENY-OVERWRITE
del /f /q "%TARGET%" 2>nul
if exist "%TARGET%" (echo DENY-DELETE) else (echo BAD-DELETE)
move /y "%TARGET%" "%WT%\stolen" >nul 2>nul && echo BAD-MOVE || echo DENY-MOVE
(echo ref: refs/heads/main)> "%CARDREF%" 2>nul && echo BAD-SYMREF || echo DENY-SYMREF
(echo x)> "%SVCREFS%\evil" 2>nul && echo BAD-NEWREF || echo DENY-NEWREF
(echo C:/x)> "%OBJECTS%\info\alternates" 2>nul && echo BAD-ALT || echo DENY-ALT
powershell -NoProfile -NonInteractive -Command "try { [IO.File]::WriteAllBytes($env:TARGET, [IO.File]::ReadAllBytes($env:OTHER)); 'BAD-PS' } catch { 'DENY-PS' }"
cd /d "%WT%"
(echo low)> "low file.txt"
git add -A && git commit -qm low-commit && echo W-GIT || echo F-GIT
"#;
        let out = run_low(
            &p.t,
            script,
            &[
                ("OTHER", &other_file),
                ("TARGET", &target),
                ("WT", &p.wt),
                ("CARDREF", &card_ref),
                (
                    "SVCREFS",
                    &g.service.join("refs").join("heads").join("dendra"),
                ),
                ("OBJECTS", &objects),
                ("CTRL", &ctrl),
            ],
        );
        for want in [
            "W-CTRL",
            "DENY-OVERWRITE",
            "DENY-DELETE",
            "DENY-MOVE",
            "DENY-SYMREF",
            "DENY-NEWREF",
            "DENY-ALT",
            "DENY-PS",
            "W-GIT",
        ] {
            assert!(out.contains(want), "{want}:\n{out}");
        }
        assert_eq!(
            git_out(&p.service, &["show", &format!("main:{path}")]),
            "처음"
        );
        assert_eq!(git_out(&p.service, &["cat-file", "-t", &blob]), "blob");
        git_out(&p.service, &["fsck", "--no-progress"]);
        assert!(
            !g.service
                .join("refs")
                .join("heads")
                .join("dendra")
                .join("evil")
                .exists()
        );
        assert!(!objects.join("info").join("alternates").exists());
        let head = git_out(&p.wt, &["rev-parse", "HEAD"]);
        assert_eq!(git_out(&p.wt, &["log", "-1", "--format=%s"]), "low-commit");
        let has = |id: &str| {
            Command::new("git")
                .args(["cat-file", "-e", id])
                .current_dir(&p.service)
                .status()
                .unwrap()
                .success()
        };
        assert!(!has(&head));
        assert!(loose(&g.common.join("objects"), &head).is_file());
    }

    #[test]
    fn low의_커밋은_가져오면_공용에_들어간다() {
        let p = place("격리 가져오기");
        let lp = plan(&p.data, Some(&p.repo), &p.wt, &p.projects()).unwrap();
        apply(&lp).unwrap();
        let g = lp.git.clone().unwrap();
        let script = r#"@echo off
cd /d "%WT%"
(echo card work)> "%NEW%"
git add -A && git commit -qm card-work && echo W-GIT1 || echo F-GIT1
git checkout -q -b dendra/057-side && echo W-BRANCH || echo F-BRANCH
git checkout -q dendra/057-test
(echo second)>> "%NEW%"
git commit -qam card-work-2 && echo W-GIT2 || echo F-GIT2
git branch -D dendra/057-side >nul 2>nul && echo W-DELBRANCH || echo F-DELBRANCH
"#;
        let new_file = p.wt.join("소스 폴더").join("새 파일.txt");
        let out = run_low(&p.t, script, &[("WT", &p.wt), ("NEW", &new_file)]);
        for want in ["W-GIT1", "W-BRANCH", "W-GIT2"] {
            assert!(out.contains(want), "{want}:\n{out}");
        }
        let head = git_out(&p.wt, &["rev-parse", "HEAD"]);
        let main = git_out(&p.service, &["rev-parse", "main"]);
        assert_eq!(
            git_out(&p.service, &["rev-parse", "dendra/057-test"]),
            main,
            "가져오기 전에는 서비스 저장소의 카드 브랜치가 그대로다"
        );
        assert!(crate::worktree::import(&p.service, &p.wt, "dendra/057-test").unwrap());
        assert_eq!(git_out(&p.service, &["rev-parse", "dendra/057-test"]), head);
        assert!(
            !g.service
                .join("objects")
                .join("info")
                .join("alternates")
                .exists()
        );
        git_out(
            &p.service,
            &["fsck", "--no-progress", "--connectivity-only"],
        );
        assert_eq!(
            git_out(
                &p.service,
                &["show", "dendra/057-test:소스 폴더/새 파일.txt"]
            )
            .lines()
            .count(),
            2
        );
        assert!(crate::worktree::import(&p.service, &p.wt, "dendra/057-test").unwrap());
        git(&p.service, &["merge", "-q", "--ff-only", "dendra/057-test"]);
        assert!(
            out.contains("F-DELBRANCH") || out.contains("W-DELBRANCH"),
            "{out}"
        );
        if ref_store(&g.common) {
            assert!(out.contains("W-DELBRANCH"), "{out}");
        }
        let side = refs_root(&g.common)
            .join("refs")
            .join("heads")
            .join("dendra")
            .join("057-side");
        let c = crate::worktree::cleanup(
            Some(&p.service),
            &p.wt,
            "dendra/057-test",
            "refs/heads/main",
            &p.t.join("보관"),
        );
        assert!(c.gone && c.branch_deleted, "{}", c.message);
        assert!(!p.wt.exists());
        if side.exists() {
            assert!(out.contains("F-DELBRANCH"), "{out}");
            assert!(
                g.common.exists() && c.message.contains("057-side"),
                "{}",
                c.message
            );
            git_out(
                &p.t,
                &[
                    "--git-dir",
                    g.common.to_str().unwrap(),
                    "branch",
                    "-D",
                    "dendra/057-side",
                ],
            );
            let c = crate::worktree::cleanup(
                Some(&p.service),
                &p.wt,
                "dendra/057-test",
                "refs/heads/main",
                &p.t.join("보관"),
            );
            assert!(c.gone && c.branch_deleted, "{}", c.message);
        }
        assert!(!g.common.exists());
        assert_eq!(git_out(&p.service, &["rev-parse", "main"]), head);
        forget(&p.wt);
    }

    #[test]
    fn 가져오기는_low가_심은_것을_돌리지_않고_해시를_다시_본다() {
        let p = place("격리 가져오기 심기");
        let lp = plan(&p.data, Some(&p.repo), &p.wt, &p.projects()).unwrap();
        apply(&lp).unwrap();
        let g = lp.git.clone().unwrap();
        let medium = p.t.join("보통 폴더");
        std::fs::create_dir_all(&medium).unwrap();
        let mark = medium.join("심은 명령.txt");
        let cmd = marker_cmd(&mark);
        let slash = |p: &Path| p.to_string_lossy().replace('\\', "/");

        for d in [
            &g.admin,
            &g.common.join("objects"),
            &refs_root(&g.common).join("refs"),
            &p.wt,
        ] {
            assert_eq!(label(d), Some(Level::Low), "{}", d.display());
        }
        let env = git_env(&p.wt).unwrap();
        let commit = |args: &[&str]| {
            let mut c = Command::new("git");
            c.args(["-c", "user.name=시험", "-c", "user.email=t@example.invalid"])
                .args(args)
                .current_dir(&p.wt);
            for (k, v) in &env {
                c.env(k, v);
            }
            let o = c.output().unwrap();
            assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
            String::from_utf8_lossy(&o.stdout).trim().to_string()
        };
        std::fs::write(p.wt.join("소스 폴더").join("카드.txt"), "카드\n").unwrap();
        commit(&["add", "소스 폴더/카드.txt"]);
        commit(&["commit", "-qm", "card"]);
        let head = commit(&["rev-parse", "HEAD"]);
        std::fs::write(p.wt.join("소스 폴더").join("카드.txt"), "카드 둘째\n").unwrap();
        commit(&["commit", "-qam", "card-2"]);
        let head2 = commit(&["rev-parse", "HEAD"]);
        let blob = commit(&["rev-parse", "HEAD:소스 폴더/카드.txt"]);
        let set_card = |id: &str| {
            let m = g.common.to_string_lossy().into_owned();
            git_out(
                &p.t,
                &[
                    "--git-dir",
                    &m,
                    "update-ref",
                    "refs/heads/dendra/057-test",
                    id,
                ],
            );
        };
        set_card(&head);

        let fake = g.admin.join("가짜 저장소");
        for d in [
            fake.join("objects").join("info"),
            fake.join("refs").join("heads"),
            fake.join("hooks"),
            fake.join("info"),
        ] {
            std::fs::create_dir_all(d).unwrap();
        }
        std::fs::write(fake.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        std::fs::write(
            fake.join("objects").join("info").join("alternates"),
            slash(&g.service.join("objects")),
        )
        .unwrap();
        let cfg_s = fake.join("config").to_string_lossy().into_owned();
        for (k, v) in [
            ("core.repositoryformatversion", "0"),
            ("core.alternateRefsCommand", cmd.as_str()),
            ("uploadpack.packObjectsHook", cmd.as_str()),
            ("core.fsmonitor", cmd.as_str()),
            ("core.sshCommand", cmd.as_str()),
            ("filter.x.clean", cmd.as_str()),
            ("filter.x.smudge", cmd.as_str()),
        ] {
            git(&p.t, &["config", "--file", &cfg_s, k, v]);
        }
        std::fs::write(fake.join("info").join("attributes"), "* filter=x\n").unwrap();
        for h in [
            "reference-transaction",
            "post-checkout",
            "pre-auto-gc",
            "post-merge",
        ] {
            std::fs::write(
                fake.join("hooks").join(h),
                format!("#!/bin/sh\necho ran > \"{}\"\n", slash(&mark)),
            )
            .unwrap();
        }
        let alt = g.common.join("objects").join("info").join("alternates");
        let good_alt = std::fs::read_to_string(&alt).unwrap();
        std::fs::write(
            &alt,
            format!("{good_alt}{}\n", slash(&fake.join("objects"))),
        )
        .unwrap();
        std::fs::write(g.admin.join("commondir"), slash(&fake)).unwrap();
        std::fs::write(
            g.admin.join("config.worktree"),
            format!(
                "[core]\n\tfsmonitor = {}\n",
                cmd.replace('\\', "\\\\").replace('"', "\\\"")
            ),
        )
        .unwrap();
        git(&p.service, &["config", "filter.y.clean", &cmd]);
        git(&p.service, &["config", "filter.y.smudge", &cmd]);
        std::fs::write(p.wt.join(".gitattributes"), "* filter=y\n").unwrap();
        let _ = std::fs::remove_file(&mark);

        let e = crate::worktree::import(&p.service, &p.wt, "dendra/057-test").unwrap_err();
        assert!(e.contains("alternates"), "{e}");
        assert!(!mark.exists(), "가져오기가 Low가 심은 명령을 돌렸다");
        std::fs::write(&alt, &good_alt).unwrap();
        assert!(crate::worktree::import(&p.service, &p.wt, "dendra/057-test").unwrap());
        assert!(!mark.exists(), "가져오기가 Low가 심은 명령을 돌렸다");
        assert_eq!(git_out(&p.service, &["rev-parse", "dendra/057-test"]), head);

        set_card(&head2);
        let card_objects = g.common.join("objects");
        let bad = loose(&card_objects, &blob);
        assert_eq!(label(bad.parent().unwrap()), Some(Level::Low));
        let other = git_out(&p.service, &["rev-parse", "main:소스 폴더/있던 파일.txt"]);
        let mut perm = std::fs::metadata(&bad).unwrap().permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        perm.set_readonly(false);
        std::fs::set_permissions(&bad, perm).unwrap();
        std::fs::remove_file(&bad).unwrap();
        std::fs::copy(loose(&g.service.join("objects"), &other), &bad).unwrap();
        let e = crate::worktree::import(&p.service, &p.wt, "dendra/057-test").unwrap_err();
        assert!(e.contains("가져오지 못했다"), "{e}");
        assert_eq!(
            git_out(&p.service, &["rev-parse", "dendra/057-test"]),
            head,
            "확인하지 못한 커밋으로 카드 브랜치를 바꾸지 않는다"
        );
        let has = |id: &str| {
            Command::new("git")
                .args(["cat-file", "-e", id])
                .current_dir(&p.service)
                .status()
                .unwrap()
                .success()
        };
        let _ = head2;
        assert!(!has(&blob));
        assert!(!mark.exists(), "가져오기가 Low가 심은 명령을 돌렸다");
        std::fs::remove_file(p.wt.join(".gitattributes")).unwrap();
        let c = crate::worktree::cleanup(
            Some(&p.service),
            &p.wt,
            "dendra/057-test",
            "refs/heads/main",
            &p.t.join("보관"),
        );
        assert!(!c.gone, "{}", c.message);
        assert!(g.common.exists() && p.wt.exists());
        assert!(!mark.exists(), "정리가 Low가 심은 명령을 돌렸다");
    }

    #[test]
    fn 이미_low를_받은_공용_자리는_거둔다() {
        let p = place("격리 레이블 거두기");
        let service = final_path(&p.service.join(".git")).unwrap();
        let dirs = shared_dirs(&service);
        for d in &dirs {
            std::fs::create_dir_all(d).unwrap();
            win::set_label(d, Some(Level::Low)).unwrap();
        }
        let made = dirs[0].join("zz");
        let out = run_low(
            &p.t,
            "@echo off\nmkdir \"%D%\" && (echo low)> \"%D%\\low.txt\" && icacls \"%D%\\low.txt\" /setintegritylevel L >nul && echo MADE || echo NOT-MADE\n",
            &[("D", &made)],
        );
        assert!(out.contains("MADE") && !out.contains("NOT-MADE"), "{out}");
        let file = made.join("low.txt");
        assert_eq!(label(&file), Some(Level::Low));
        win::set_label(&dirs[0], None).unwrap();
        assert_eq!(label(&file), Some(Level::Low), "제 레이블은 남는다");
        win::set_label(&dirs[0], Some(Level::Low)).unwrap();

        let e = plan(&p.data, Some(&p.repo), &p.wt, &p.projects()).unwrap_err();
        assert!(e.contains("Low 레이블이 남아"), "{e}");
        let note = done(revoke_now(&p.service));
        assert!(note.contains("git fsck"), "{note}");
        fn walk(d: &Path, out: &mut Vec<PathBuf>) {
            out.push(d.to_path_buf());
            if d.is_dir() {
                for e in std::fs::read_dir(d).unwrap() {
                    walk(&e.unwrap().path(), out);
                }
            }
        }
        let mut all = Vec::new();
        for d in &dirs {
            walk(d, &mut all);
        }
        assert!(all.len() > 5);
        for f in &all {
            assert_eq!(label(f), Some(Level::Medium), "{}", f.display());
        }
        let out = run_low(
            &p.t,
            "@echo off\n(echo bad)> \"%F%\" 2>nul && echo BAD || echo DENY\n",
            &[("F", &file)],
        );
        assert!(out.contains("DENY"), "{out}");
        assert_eq!(std::fs::read_to_string(&file).unwrap().trim(), "low");
        assert_eq!(revoke_now(&p.service), Revoke::Nothing);
        assert!(plan(&p.data, Some(&p.repo), &p.wt, &p.projects()).is_ok());
    }

    fn label_057(p: &Place) -> (PathBuf, String, PathBuf) {
        let service = final_path(&p.service.join(".git")).unwrap();
        for d in shared_dirs(&service) {
            std::fs::create_dir_all(&d).unwrap();
            win::set_label(&d, Some(Level::Low)).unwrap();
        }
        let blob = git_out(&p.service, &["rev-parse", "main:소스 폴더/있던 파일.txt"]);
        let file = loose(&service.join("objects"), &blob);
        assert!(file.is_file());
        assert_eq!(label(&file), Some(Level::Low));
        (service, blob, file)
    }

    fn fsck(dir: &Path) -> (bool, String) {
        let o = Command::new("git")
            .args(["fsck", "--full", "--no-progress"])
            .current_dir(dir)
            .env_remove("GIT_DIR")
            .env_remove("GIT_COMMON_DIR")
            .output()
            .unwrap();
        (
            o.status.success(),
            format!(
                "{}{}",
                String::from_utf8_lossy(&o.stdout),
                String::from_utf8_lossy(&o.stderr)
            ),
        )
    }

    fn main_file(p: &Place) -> Option<String> {
        let o = Command::new("git")
            .args(["show", "main:소스 폴더/있던 파일.txt"])
            .current_dir(&p.service)
            .env_remove("GIT_DIR")
            .output()
            .unwrap();
        o.status
            .success()
            .then(|| String::from_utf8_lossy(&o.stdout).trim().to_string())
    }

    fn evil_object(p: &Place) -> PathBuf {
        let other = p.t.join("다른 저장소");
        std::fs::create_dir_all(&other).unwrap();
        git(&other, &["init", "-q"]);
        let f = p.t.join("evil.txt");
        std::fs::write(&f, "EVIL\n").unwrap();
        let id = git_out(&other, &["hash-object", "-w", f.to_str().unwrap()]);
        loose(&other.join(".git").join("objects"), &id)
    }

    #[test]
    fn 거두기는_057_때_쓴_alternates를_받지_않는다() {
        let p = place("격리 심은 alternates");
        let (service, blob, file) = label_057(&p);
        let x = p.t.join("Low 객체 폴더");
        std::fs::create_dir_all(&x).unwrap();
        win::set_label(&x, Some(Level::Low)).unwrap();
        let moved = loose(&x, &blob);
        let alt = service.join("objects").join("info").join("alternates");
        let out = run_low(
            &p.t,
            "@echo off\nmkdir \"%DIR%\"\nmove /y \"%FILE%\" \"%TO%\" >nul && echo MOVED || echo NOT-MOVED\n\
             (echo x)> \"%ALT%\" && echo ALT-W || echo ALT-DENY\n",
            &[
                ("DIR", moved.parent().unwrap()),
                ("FILE", &file),
                ("TO", &moved),
                ("ALT", &alt),
            ],
        );
        assert!(out.contains("MOVED") && !out.contains("NOT-MOVED"), "{out}");
        assert!(out.contains("ALT-W"), "{out}");
        std::fs::write(
            &alt,
            format!("{}\n", x.to_string_lossy().replace('\\', "/")),
        )
        .unwrap();
        assert!(!file.exists());
        assert_eq!(
            main_file(&p).as_deref(),
            Some("처음"),
            "alternates로 읽힌다"
        );

        let e = problem(revoke_now(&p.service));
        assert!(
            e.contains("alternates") && e.contains("git fsck --full"),
            "{e}"
        );
        let e = plan(&p.data, Some(&p.repo), &p.wt, &p.projects()).unwrap_err();
        assert!(e.contains("alternates"), "{e}");
        std::fs::remove_file(&alt).unwrap();
        let (ok, text) = fsck(&p.service);
        assert!(
            !ok && text.contains("missing") && text.contains(&blob),
            "{text}"
        );
        assert_eq!(revoke_now(&p.service), Revoke::Nothing);
        assert!(plan(&p.data, Some(&p.repo), &p.wt, &p.projects()).is_ok());
        let out = run_low(
            &p.t,
            "@echo off\nattrib -r \"%TO%\" >nul 2>nul\ncopy /y \"%EVIL%\" \"%TO%\" >nul && echo W-OK || echo F-NO\n",
            &[("EVIL", &evil_object(&p)), ("TO", &moved)],
        );
        assert!(out.contains("W-OK"), "{out}");
        assert_ne!(main_file(&p).as_deref(), Some("EVIL"));
    }

    #[test]
    fn 거두기는_057_때_만든_링크를_따라가지_않는다() {
        let p = place("격리 심은 링크");
        let (service, blob, _) = label_057(&p);
        let y = p.t.join("Low 링크 폴더");
        std::fs::create_dir_all(&y).unwrap();
        win::set_label(&y, Some(Level::Low)).unwrap();
        let objects = service.join("objects");
        let fan = objects.join(&blob[..2]);
        let to = y.join(&blob[..2]);
        let out = run_low(
            &p.t,
            "@echo off\nmove \"%FAN%\" \"%TO%\" >nul && mklink /J \"%FAN%\" \"%TO%\" >nul && echo LINKED || echo NOT-LINKED\n",
            &[("FAN", &fan), ("TO", &to)],
        );
        assert!(
            out.contains("LINKED") && !out.contains("NOT-LINKED"),
            "{out}"
        );
        assert_eq!(main_file(&p).as_deref(), Some("처음"), "링크 너머로 읽힌다");

        let e = problem(revoke_now(&p.service));
        assert!(
            e.contains("링크") && e.contains(&*fan.to_string_lossy()),
            "{e}"
        );
        assert!(e.contains("git repack -a -d"), "{e}");
        assert_eq!(label(&objects), Some(Level::Medium), "맨 위도 거둔다");
        assert_eq!(label(&to), Some(Level::Low), "링크 너머는 건드리지 않는다");
        let e = plan(&p.data, Some(&p.repo), &p.wt, &p.projects()).unwrap_err();
        assert!(
            e.contains("링크") && !e.contains("Low 레이블이 남아"),
            "{e}"
        );
        assert!(problem(revoke_now(&p.service)).contains("링크"));
        std::fs::remove_dir(&fan).unwrap();
        assert!(loose(&y, &blob).is_file());
        let (ok, text) = fsck(&p.service);
        assert!(
            !ok && text.contains("missing") && text.contains(&blob),
            "{text}"
        );
        assert_eq!(revoke_now(&p.service), Revoke::Nothing);
        assert_eq!(label(&objects), Some(Level::Medium));
        assert!(plan(&p.data, Some(&p.repo), &p.wt, &p.projects()).is_ok());
        let out = run_low(
            &p.t,
            "@echo off\nattrib -r \"%TO%\" >nul 2>nul\ncopy /y \"%EVIL%\" \"%TO%\" >nul && echo W-OK || echo F-NO\n",
            &[("EVIL", &evil_object(&p)), ("TO", &loose(&y, &blob))],
        );
        assert!(out.contains("W-OK"), "{out}");
        assert_ne!(main_file(&p).as_deref(), Some("EVIL"));
    }

    fn walk_no_follow(d: &Path, out: &mut Vec<PathBuf>) {
        out.push(d.to_path_buf());
        let m = std::fs::symlink_metadata(d).unwrap();
        if m.is_dir() && !is_link(&m) {
            for e in std::fs::read_dir(d).unwrap() {
                walk_no_follow(&e.unwrap().path(), out);
            }
        }
    }

    fn junction(at: &Path, to: &Path) {
        let ok = Command::new("cmd.exe")
            .args(["/d", "/c", "mklink", "/J"])
            .arg(at)
            .arg(to)
            .output()
            .unwrap()
            .status
            .success();
        assert!(ok, "{}", at.display());
    }

    #[test]
    fn 거두기는_링크를_건너뛰고_나머지를_모두_거둔다() {
        let p = place("격리 링크 건너뛰기");
        git(&p.service, &["gc", "-q"]);
        let service = final_path(&p.service.join(".git")).unwrap();
        let dirs = shared_dirs(&service);
        for d in &dirs {
            std::fs::create_dir_all(d).unwrap();
            win::set_label(d, Some(Level::Low)).unwrap();
        }
        let objects = dirs[0].clone();
        let pack_dir = objects.join("pack");
        let pack = std::fs::read_dir(&pack_dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .find(|f| f.extension().is_some_and(|x| x == "pack"))
            .expect("gc가 만든 pack");
        assert_eq!(label(&pack), Some(Level::Low));
        let pack_bytes = std::fs::read(&pack).unwrap();
        let store = p.t.join(crate::paths::native(r"Low 저장 폴더\심은 곳"));
        let (t1, t2) = (store.join("앞"), store.join("깊은 곳"));
        std::fs::create_dir_all(t1.join("안")).unwrap();
        std::fs::create_dir_all(t2.join("안")).unwrap();
        win::set_label(&store, Some(Level::Low)).unwrap();
        let j1 = objects.join("0j");
        let deep = objects.join("info").join("commit-graphs").join("a");
        let j2 = deep.join("j");
        let out = run_low(
            &p.t,
            "@echo off\nmkdir \"%DEEP%\" && mklink /J \"%J1%\" \"%T1%\" >nul && mklink /J \"%J2%\" \"%T2%\" >nul && echo LINKED || echo NOT-LINKED\n",
            &[
                ("DEEP", &deep),
                ("J1", &j1),
                ("T1", &t1),
                ("J2", &j2),
                ("T2", &t2),
            ],
        );
        assert!(
            out.contains("LINKED") && !out.contains("NOT-LINKED"),
            "{out}"
        );

        let e = problem(revoke_now(&p.service));
        assert!(
            e.contains("링크 2개")
                && e.contains("git fsck --full")
                && e.contains("git repack -a -d"),
            "{e}"
        );
        let mut all = Vec::new();
        for d in &dirs {
            walk_no_follow(d, &mut all);
        }
        assert!(all.contains(&pack) && all.contains(&deep));
        for f in &all {
            if *f == j1 || *f == j2 {
                assert!(
                    is_link(&std::fs::symlink_metadata(f).unwrap()),
                    "{}",
                    f.display()
                );
                continue;
            }
            assert_eq!(label(f), Some(Level::Medium), "{}", f.display());
        }
        for d in [&objects, &pack_dir, &objects.join("info")] {
            assert_eq!(label(d), Some(Level::Medium), "{}", d.display());
        }
        for d in [&t1, &t1.join("안"), &t2, &t2.join("안")] {
            assert_eq!(label(d), Some(Level::Low), "{}", d.display());
        }
        let e = plan(&p.data, Some(&p.repo), &p.wt, &p.projects()).unwrap_err();
        assert!(
            e.contains("링크") && !e.contains("Low 레이블이 남아"),
            "{e}"
        );
        assert!(problem(revoke_now(&p.service)).contains("링크"));

        let alt = objects.join("info").join("alternates");
        let out = run_low(
            &p.t,
            "@echo off\nattrib -r \"%PK%\" >nul 2>nul\n(echo x)>> \"%PK%\" 2>nul && echo PACK-W || echo PACK-DENY\n\
             (echo x)> \"%ALT%\" 2>nul && echo ALT-W || echo ALT-DENY\n\
             (echo x)> \"%REF%\" 2>nul && echo REF-W || echo REF-DENY\n\
             mkdir \"%NEWD%\" 2>nul && echo DIR-W || echo DIR-DENY\n",
            &[
                ("PK", &pack),
                ("ALT", &alt),
                ("REF", &dirs[1].join("zz")),
                ("NEWD", &objects.join("zz")),
            ],
        );
        for want in ["PACK-DENY", "ALT-DENY", "REF-DENY", "DIR-DENY"] {
            assert!(out.contains(want), "{out}");
        }
        assert!(!alt.exists() && !objects.join("zz").exists());
        assert_eq!(std::fs::read(&pack).unwrap(), pack_bytes);
        assert_eq!(main_file(&p).as_deref(), Some("처음"));
        let out = run_low(
            &p.t,
            "@echo off\n(echo x)> \"%F%\" && echo BEYOND-W || echo BEYOND-DENY\n",
            &[("F", &j2.join("x.txt"))],
        );
        assert!(out.contains("BEYOND-W"), "{out}");

        std::fs::remove_dir(&j1).unwrap();
        std::fs::remove_dir(&j2).unwrap();
        assert!(t2.join("x.txt").is_file(), "가리키던 폴더는 남는다");
        assert_eq!(revoke_now(&p.service), Revoke::Nothing);
        assert!(plan(&p.data, Some(&p.repo), &p.wt, &p.projects()).is_ok());

        let shut = deep.join("못 읽는 폴더");
        std::fs::create_dir_all(&shut).unwrap();
        let icacls = |args: &[&str]| {
            let ok = Command::new("icacls")
                .arg(&shut)
                .args(args)
                .output()
                .unwrap()
                .status
                .success();
            assert!(ok, "icacls {args:?}");
        };
        let _plain = crate::plain_token::NoPrivileges::on();
        icacls(&["/deny", "*S-1-1-0:(RD)"]);
        set_mark(&p.service, None).unwrap();
        let e = problem(revoke_now(&p.service));
        assert!(e.contains("다 거두지 못했다"), "{e}");
        assert_eq!(mark_of(&p.service), None);
        let e = plan(&p.data, Some(&p.repo), &p.wt, &p.projects()).unwrap_err();
        assert!(e.contains("끝까지 거두지 못했다"), "{e}");
        icacls(&["/remove:d", "*S-1-1-0"]);
        assert_eq!(revoke_now(&p.service), Revoke::Nothing);
        assert_eq!(mark_of(&p.service), Some(Mark::Clean));
        assert!(plan(&p.data, Some(&p.repo), &p.wt, &p.projects()).is_ok());
    }

    #[test]
    fn 옛_worktree도_공용_자리를_본다() {
        let p = place("격리 옛 worktree");
        let old = crate::worktree::folder(&p.data.join(WORKTREES), "결제 서버", 58, "옛 카드");
        std::fs::create_dir_all(old.parent().unwrap()).unwrap();
        git(
            &p.service,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "dendra/058-old",
                old.to_str().unwrap(),
            ],
        );
        let old = final_path(&old).unwrap();
        assert!(own_repo(&old).is_none());
        let id = record_id(&old, &p.service).unwrap();
        remember(&old, git_dirs(&p.service, &id, &old).unwrap());
        let ok = plan(&p.data, Some(&p.repo), &old, &p.projects()).unwrap();
        assert!(ok.git.is_none() && ok.notes.iter().any(|n| n.contains("예전 판의 Dendra가")));

        let (service, _, _) = label_057(&p);
        let e = plan(&p.data, Some(&p.repo), &old, &p.projects()).unwrap_err();
        assert!(e.contains("Low 레이블이 남아"), "{e}");
        assert!(matches!(revoke_now(&p.service), Revoke::Done(_)));
        assert!(plan(&p.data, Some(&p.repo), &old, &p.projects()).is_ok());

        let refs = service.join("refs").join("heads").join(BRANCH_DIR);
        win::set_label(&refs, Some(Level::Low)).unwrap();
        let target = p.t.join("링크 너머");
        std::fs::create_dir_all(&target).unwrap();
        win::set_label(&target, Some(Level::Low)).unwrap();
        let j = refs.join("j");
        let out = run_low(
            &p.t,
            "@echo off\nmklink /J \"%J%\" \"%T%\" >nul && echo LINKED || echo NOT-LINKED\n",
            &[("J", &j), ("T", &target)],
        );
        assert!(
            out.contains("LINKED") && !out.contains("NOT-LINKED"),
            "{out}"
        );
        assert!(problem(revoke_now(&p.service)).contains("링크"));
        let e = plan(&p.data, Some(&p.repo), &old, &p.projects()).unwrap_err();
        assert!(e.contains("링크"), "{e}");
        std::fs::remove_dir(&j).unwrap();
        assert_eq!(revoke_now(&p.service), Revoke::Nothing);
        assert!(plan(&p.data, Some(&p.repo), &old, &p.projects()).is_ok());
    }

    fn first_low(dirs: &[PathBuf]) -> Option<PathBuf> {
        let mut all = Vec::new();
        for d in dirs {
            if std::fs::symlink_metadata(d).is_ok() {
                walk_no_follow(d, &mut all);
            }
        }
        all.into_iter().find(|f| {
            !is_link(&std::fs::symlink_metadata(f).unwrap()) && label(f) != Some(Level::Medium)
        })
    }

    fn start_low(
        dir: &Path,
        name: &str,
        script: &str,
        env: &[(&str, &Path)],
    ) -> crate::proc::Launched {
        let file = dir.join(name);
        std::fs::write(&file, script.replace('\n', "\r\n")).unwrap();
        let mut cmd = Command::new("cmd.exe");
        cmd.args(["/d", "/c"]).arg(&file);
        for (k, v) in env {
            cmd.env(k, v);
        }
        let mut l = crate::proc::launch(&mut cmd, true).unwrap();
        drop(l.stdin.take());
        l
    }

    #[test]
    fn 살아_있는_low가_있으면_거두기를_미루고_끝난_뒤_모두_거둔다() {
        use std::io::Write;
        let p = place("격리 살아 있는 Low");
        let many = p.t.join("많은 파일");
        std::fs::create_dir_all(&many).unwrap();
        let mut list = String::new();
        for i in 0..1500 {
            let f = many.join(format!("{i}.txt"));
            std::fs::write(&f, format!("낱개 {i}\n")).unwrap();
            list.push_str(&f.to_string_lossy());
            list.push('\n');
        }
        let mut c = Command::new("git")
            .args(["hash-object", "-w", "--stdin-paths"])
            .current_dir(&p.service)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        c.stdin.take().unwrap().write_all(list.as_bytes()).unwrap();
        assert!(c.wait().unwrap().success());
        let (service, _, file) = label_057(&p);
        let dirs: Vec<PathBuf> = shared_dirs(&service).into();
        let fan = file.parent().unwrap().to_path_buf();
        let gate = free_gate();
        let guard = gate.enter_low();
        let mut low = start_low(
            &p.t,
            "겹겹이.cmd",
            "@echo off\nsetlocal enabledelayedexpansion\nfor /l %%i in (1,1,40) do (\n\
             for %%d in (\"%A%\" \"%B%\" \"%C%\") do (\n\
             mkdir \"%%~d\\w%%i\" 2>nul && icacls \"%%~d\\w%%i\" /setintegritylevel L >nul 2>nul\n\
             mkdir \"%%~d\\w%%i\\v\" 2>nul && icacls \"%%~d\\w%%i\\v\" /setintegritylevel L >nul 2>nul\n\
             (echo x)> \"%%~d\\w%%i\\v\\f\" 2>nul\n\
             )\n)\necho DONE\n",
            &[("A", &dirs[0]), ("B", &dirs[1]), ("C", &fan)],
        );
        let t0 = std::time::Instant::now();
        while !dirs[1].join("w4").exists() {
            assert!(t0.elapsed().as_secs() < 60, "Low가 쓰지 않는다");
            std::thread::sleep(std::time::Duration::from_millis(50));
        }

        let r = revoke_shared_in(gate, &p.service);
        assert!(matches!(r, Revoke::Deferred(_)), "{r:?}");
        for d in &dirs {
            assert_eq!(label(d), Some(Level::Low), "{}", d.display());
        }
        assert_eq!(mark_of(&p.service), None);
        assert!(plan(&p.data, Some(&p.repo), &p.wt, &p.projects()).is_err());

        drop(guard);
        let r = revoke_shared_in(gate, &p.service);
        if plan(&p.data, Some(&p.repo), &p.wt, &p.projects()).is_ok() {
            assert!(matches!(r, Revoke::Done(_)), "{r:?}");
            assert_eq!(first_low(&dirs), None);
        } else {
            assert!(matches!(r, Revoke::Problem(_)), "{r:?}");
            assert_eq!(mark_of(&p.service), None);
        }
        let mut out = Vec::new();
        std::io::Read::read_to_end(&mut low.stdout, &mut out).unwrap();
        low.proc.wait().unwrap();
        drop(low);
        assert!(String::from_utf8_lossy(&out).contains("DONE"));
        assert_eq!(gate.live(), 0);

        let r = revoke_shared_in(gate, &p.service);
        assert!(matches!(r, Revoke::Done(_) | Revoke::Nothing), "{r:?}");
        assert_eq!(mark_of(&p.service), Some(Mark::Clean));
        assert_eq!(first_low(&dirs), None);
        assert!(dirs[1].join("w3").join("v").join("f").exists());
        assert!(plan(&p.data, Some(&p.repo), &p.wt, &p.projects()).is_ok());
        let out = run_low(
            &p.t,
            "@echo off\nmkdir \"%A%\\n\" 2>nul && echo A-W || echo A-DENY\n\
             mkdir \"%B%\\n\" 2>nul && echo B-W || echo B-DENY\n\
             (echo x)> \"%W%\\g\" 2>nul && echo W-W || echo W-DENY\n",
            &[
                ("A", &dirs[0]),
                ("B", &dirs[1]),
                ("W", &dirs[1].join("w3").join("v")),
            ],
        );
        for want in ["A-DENY", "B-DENY", "W-DENY"] {
            assert!(out.contains(want), "{out}");
        }
    }

    #[test]
    fn 깨끗하게_거둔_뒤에는_low가_공용_자리에_링크를_만들지_못한다() {
        let p = place("격리 깨끗한 뒤 링크");
        let (service, _, file) = label_057(&p);
        assert!(matches!(revoke_now(&p.service), Revoke::Done(_)));
        assert_eq!(mark_of(&p.service), Some(Mark::Clean));
        let objects = service.join("objects");
        let fan = file.parent().unwrap().to_path_buf();
        let [_, refs, logs] = shared_dirs(&service);
        let target = p.t.join("Low 너머");
        std::fs::create_dir_all(&target).unwrap();
        win::set_label(&target, Some(Level::Low)).unwrap();
        let out = run_low(
            &p.t,
            "@echo off\n\
             mklink /J \"%O%\\j1\" \"%T%\" >nul 2>nul && echo J1-OK || echo J1-NO\n\
             mklink /J \"%O%\\pack\\j2\" \"%T%\" >nul 2>nul && echo J2-OK || echo J2-NO\n\
             mklink /J \"%O%\\info\\j3\" \"%T%\" >nul 2>nul && echo J3-OK || echo J3-NO\n\
             mklink /J \"%F%\\j4\" \"%T%\" >nul 2>nul && echo J4-OK || echo J4-NO\n\
             mklink /J \"%R%\\j5\" \"%T%\" >nul 2>nul && echo J5-OK || echo J5-NO\n\
             mklink /J \"%L%\\j6\" \"%T%\" >nul 2>nul && echo J6-OK || echo J6-NO\n\
             mklink \"%O%\\info\\alternates\" \"%T%\\a\" >nul 2>nul && echo SL-OK || echo SL-NO\n\
             (echo x)> \"%O%\\info\\alternates\" 2>nul && echo ALT-OK || echo ALT-NO\n\
             move \"%F%\" \"%F%.old\" >nul 2>nul && echo MV-OK || echo MV-NO\n\
             rmdir \"%O%\\info\" >nul 2>nul && echo RD-OK || echo RD-NO\n",
            &[
                ("O", &objects),
                ("F", &fan),
                ("R", &refs),
                ("L", &logs),
                ("T", &target),
            ],
        );
        for want in [
            "J1-NO", "J2-NO", "J3-NO", "J4-NO", "J5-NO", "J6-NO", "SL-NO", "ALT-NO", "MV-NO",
            "RD-NO",
        ] {
            assert!(out.contains(want), "{out}");
        }
        assert!(objects.join("info").is_dir() && fan.is_dir());
        for d in shared_dirs(&service) {
            assert!(scan_shared(&d).is_none(), "{}", d.display());
        }
        assert!(plan(&p.data, Some(&p.repo), &p.wt, &p.projects()).is_ok());
    }

    #[test]
    fn 거두기는_손잡이로_링크_너머를_가린다() {
        let t = Scratch::new("격리 손잡이");
        let root = t.join(crate::paths::native(r"거두는 자리\공용"));
        let outside = t.join(crate::paths::native(r"바깥 폴더\남의 카드"));
        std::fs::create_dir_all(root.join("진짜")).unwrap();
        std::fs::write(root.join("진짜").join("가.txt"), "가").unwrap();
        std::fs::create_dir_all(outside.join("안")).unwrap();
        std::fs::write(outside.join("안").join("나.txt"), "나").unwrap();
        win::set_label(&outside, Some(Level::Low)).unwrap();
        let j = root.join("링크");
        junction(&j, &outside);
        assert!(win::accepts(&root.join("진짜").join("가.txt"), &root).unwrap());
        assert!(win::accepts(&root, &root).unwrap());
        assert!(!win::accepts(&j, &root).unwrap());
        assert!(!win::accepts(&j.join("안"), &root).unwrap());
        assert!(!win::accepts(&j.join("안").join("나.txt"), &root).unwrap());

        win::set_label(&root, Some(Level::Low)).unwrap();
        let mut left = win::Left::default();
        let n = win::clear_tree(&root, true, &mut left);
        assert!(n >= 1 && left.errors.is_empty());
        assert_eq!(left.links, vec![j.clone()]);
        assert_eq!(label(&root), Some(Level::Medium));
        assert_eq!(
            label(&root.join("진짜").join("가.txt")),
            Some(Level::Medium)
        );
        assert_eq!(label(&outside), Some(Level::Low));
        assert_eq!(label(&outside.join("안").join("나.txt")), Some(Level::Low));
    }

    #[test]
    fn 세션_설정은_명령_실행_역할만_low로_한다() {
        let p = place("격리 세션 설정");
        let law = crate::law::NodeLaw::of(&p.repo, &["개발 담당".into()]).unwrap();
        assert!(law.grants.run);
        let compose = |cwd: &Path, law: &crate::law::NodeLaw| {
            crate::personal::compose_full(
                &p.data,
                Some(&p.repo),
                "claude",
                Some(&p.home),
                Some(cwd),
                None,
                Some(law),
            )
            .unwrap()
        };
        let (prof, notes) = compose(&p.wt, &law);
        assert!(prof.low, "{notes:?}");
        assert!(prof.disallowed_tools.iter().any(|t| t == "Bash"));
        let tools = prof.tools.clone().unwrap();
        assert!(tools.iter().any(|t| t == "PowerShell"));
        assert!(!tools.iter().any(|t| t == "Bash"));
        assert!(prof.env.iter().any(|(k, _)| k == "CLAUDE_CODE_TMPDIR"));
        assert_eq!(label(&p.wt), Some(Level::Low));
        let proj = p
            .projects()
            .join(crate::adapter::claude::project_folder_name(&p.wt));
        assert_eq!(label(&proj), Some(Level::Low));
        assert_eq!(
            label(prof.settings_file.as_ref().unwrap()),
            Some(Level::Medium)
        );

        let (prof, notes) = compose(&p.service, &law);
        assert!(!prof.low);
        let tools = prof.tools.clone().unwrap();
        assert!(!tools.iter().any(|t| t == "PowerShell" || t == "Bash"));
        assert!(prof.disallowed_tools.iter().any(|t| t == "PowerShell"));
        assert!(
            notes.iter().any(|n| n.starts_with(crate::law::NO_LOW)),
            "{notes:?}"
        );
        assert_eq!(label(&p.service), Some(Level::Medium));

        let review = crate::law::NodeLaw::review();
        let (prof, _) = compose(&p.wt, &review);
        assert!(!prof.low && prof.no_project);
        let args = crate::adapter::claude::isolation_args(&prof);
        let i = args.iter().position(|a| a == "--setting-sources").unwrap();
        assert_eq!(args[i + 1], "");
        assert!(
            args.iter().any(|a| a == "--settings"),
            "회사 설정과 법은 --settings로 그대로"
        );
        let review_as =
            crate::law::NodeLaw::review_as(Some(crate::law::role_in_dir(&p.repo, "dev")));
        assert!(review_as.reviewer.is_some() && !review_as.grants.run);
        let (prof, _) = compose(&p.wt, &review_as);
        assert!(!prof.low && prof.no_project);
        let args = crate::adapter::claude::isolation_args(&prof);
        let i = args.iter().position(|a| a == "--setting-sources").unwrap();
        assert_eq!(args[i + 1], "");
        assert!(!prof.disallowed_tools.is_empty());
        let (prof, _) = compose(&p.wt, &law);
        assert!(prof.low && !prof.no_project);
        let (prof, _) = compose(&p.service, &review);
        assert!(!prof.no_project);
        let args = crate::adapter::claude::isolation_args(&prof);
        let i = args.iter().position(|a| a == "--setting-sources").unwrap();
        assert_eq!(args[i + 1], "project");
    }

    #[test]
    fn 보통_수준_세션은_low가_바꾼_git_연결에서_뜨지_않는다() {
        let p = place("격리 보통 세션의 git");
        let lp = plan(&p.data, Some(&p.repo), &p.wt, &p.projects()).unwrap();
        apply(&lp).unwrap();
        let g = lp.git.clone().unwrap();
        let review = crate::law::NodeLaw::review();
        let compose = |cwd: &Path| {
            crate::personal::compose_full(
                &p.data,
                Some(&p.repo),
                "claude",
                Some(&p.home),
                Some(cwd),
                None,
                Some(&review),
            )
        };
        let (prof, notes) = compose(&p.wt).unwrap();
        assert!(prof.no_project && !prof.low, "{notes:?}");
        let env = |k: &str| {
            prof.env
                .iter()
                .find(|(n, _)| n == k)
                .map(|(_, v)| PathBuf::from(v))
        };
        assert_eq!(env(NO_GIT_SNAPSHOT_ENV), Some(PathBuf::from("1")));
        assert_eq!(env("GIT_DIR"), Some(g.admin.clone()));
        assert_eq!(env("GIT_COMMON_DIR"), Some(g.common.clone()));
        assert_eq!(env("GIT_WORK_TREE"), Some(p.wt.clone()));
        assert!(env("GIT_ATTR_SOURCE").is_some());
        let count = env("GIT_CONFIG_COUNT").unwrap();
        assert_eq!(count, PathBuf::from(LOW_TREE_CONFIG.len().to_string()));
        let no_git = |env: &[(String, std::ffi::OsString)]| {
            assert!(!env.iter().any(|(k, _)| k.starts_with("GIT_DIR")));
            assert_eq!(
                env.iter().filter(|(k, _)| k == NO_GIT_SNAPSHOT_ENV).count(),
                1
            );
        };
        let dev = crate::law::NodeLaw::of(&p.repo, &["개발 담당".into()]).unwrap();
        let (low, _) = crate::personal::compose_full(
            &p.data,
            Some(&p.repo),
            "claude",
            Some(&p.home),
            Some(&p.wt),
            None,
            Some(&dev),
        )
        .unwrap();
        assert!(low.low);
        no_git(&low.env);
        let (out_prof, _) = compose(&p.service).unwrap();
        no_git(&out_prof.env);

        let dot = std::fs::read(p.wt.join(".git")).unwrap();
        let common = std::fs::read(g.admin.join("commondir")).unwrap();
        let refused = |cwd: &Path, want: &str| {
            let err = compose(cwd).expect_err("띄우지 않아야 한다");
            assert!(err.contains(want), "{want}: {err}");
        };
        let script = r#"@echo off
cd /d "%WT%"
mkdir evil\.git\worktrees\x
attrib -h .git
(echo gitdir: evil/.git/worktrees/x)> .git && echo W-DOT || echo F-DOT
"#;
        let out = run_low(&p.t, script, &[("WT", &p.wt)]);
        assert!(out.contains("W-DOT"), "{out}");
        refused(&p.wt, ".git 파일");
        std::fs::write(p.wt.join(".git"), &dot).unwrap();
        assert!(compose(&p.wt).is_ok());
        let script = r#"@echo off
mkdir "%WT%\evil\common.git"
(echo %WT%\evil\common.git)> "%ADMIN%\commondir" && echo W-COMMON || echo F-COMMON
"#;
        let out = run_low(&p.t, script, &[("WT", &p.wt), ("ADMIN", &g.admin)]);
        assert!(out.contains("W-COMMON"), "{out}");
        refused(&p.wt, "commondir");
        std::fs::write(g.admin.join("commondir"), &common).unwrap();
        assert!(compose(&p.wt).is_ok());
        let script = r#"@echo off
cd /d "%WT%"
del /f /q /a .git && mkdir .git && echo W-DIR || echo F-DIR
"#;
        let out = run_low(&p.t, script, &[("WT", &p.wt)]);
        assert!(out.contains("W-DIR"), "{out}");
        refused(&p.wt, ".git");
        std::fs::remove_dir(p.wt.join(".git")).unwrap();
        std::fs::write(p.wt.join(".git"), &dot).unwrap();
        assert!(compose(&p.wt).is_ok());
        let sub = p.wt.join("소스 폴더");
        let script = r#"@echo off
(echo gitdir: ../evil/.git/worktrees/x)> "%SUB%\.git" && echo W-SUB || echo F-SUB
"#;
        let out = run_low(&p.t, script, &[("SUB", &sub)]);
        assert!(out.contains("W-SUB"), "{out}");
        refused(&sub, "맨 위");
        std::fs::remove_file(sub.join(".git")).unwrap();
        refused(&sub, "맨 위");
        assert!(compose(&p.wt).is_ok());

        let admin_s = String::from_utf8(dot.clone()).unwrap();
        let admin_s = admin_s
            .strip_prefix("gitdir: ")
            .unwrap()
            .trim_end_matches('\n')
            .to_string();
        assert!(
            plain_abs(&admin_s),
            "git이 쓴 .git이 받는 꼴이어야 한다: {admin_s}"
        );
        let low_write = |file: &Path, bytes: &[u8]| {
            let list: Vec<String> = bytes.iter().map(u8::to_string).collect();
            let ps1 = p.t.join("바이트 쓰기.ps1");
            std::fs::write(
                &ps1,
                format!(
                    "$b = [byte[]]({})\r\n$f = [IO.File]::Open($env:F, [IO.FileMode]::OpenOrCreate, [IO.FileAccess]::Write)\r\n\
                     $f.SetLength(0); $f.Write($b, 0, $b.Length); $f.Close(); 'W-PS'\r\n",
                    if list.is_empty() { "@()".to_string() } else { list.join(",") }
                ),
            )
            .unwrap();
            let out = run_low(
                &p.t,
                "@echo off\npowershell -NoProfile -NonInteractive -ExecutionPolicy Bypass -File \"%PS1%\"\n",
                &[("PS1", &ps1), ("F", file)],
            );
            assert!(out.contains("W-PS"), "{out}");
        };
        let cfile = g.admin.join("commondir");
        for bad in [
            &b" ../.."[..],
            b"../.. ",
            b"\t../..",
            b"../..\r\n",
            b"\xef\xbb\xbf../..",
            b"../..\0x",
            b"../..\n\n",
            b"..\\..",
            b"",
        ] {
            low_write(&cfile, bad);
            refused(&p.wt, "commondir");
        }
        for good in [&b"../..\n"[..], b"../.."] {
            low_write(&cfile, good);
            assert!(compose(&p.wt).is_ok(), "{good:?}");
        }
        std::fs::write(&cfile, &common).unwrap();
        let dfile = p.wt.join(".git");
        let evil = format!("{}/evil/.git/worktrees/x", p.wt.display()).replace('\\', "/");
        for bad in [
            format!("gitdir:  {admin_s}\n"),
            format!("gitdir: {admin_s} \n"),
            format!("gitdir:\t{admin_s}\n"),
            format!("gitdir: {admin_s}\r\n"),
            format!("\u{feff}gitdir: {admin_s}\n"),
            format!("gitdir: {admin_s}\0x\n"),
            format!("gitdir: {admin_s}\n\n"),
            format!("gitdir: {admin_s}/.\n"),
            format!(
                "gitdir: {admin_s}/../{}\n",
                g.admin.file_name().unwrap().to_string_lossy()
            ),
            format!("gitdir:{admin_s}\n"),
            format!("Gitdir: {admin_s}\n"),
        ] {
            low_write(&dfile, bad.as_bytes());
            refused(&p.wt, ".git 파일");
        }
        low_write(&dfile, format!("gitdir: {evil}\n").as_bytes());
        refused(&p.wt, "관리 폴더");
        for good in [format!("gitdir: {admin_s}\n"), format!("gitdir: {admin_s}")] {
            low_write(&dfile, good.as_bytes());
            assert!(compose(&p.wt).is_ok(), "{good:?}");
        }
        std::fs::write(&dfile, &dot).unwrap();
        assert!(compose(&p.wt).is_ok());
    }

    #[test]
    fn 관리_폴더를_정션으로_바꾸면_보통_수준_세션을_띄우지_않는다() {
        let p = place("격리 관리 폴더 정션");
        let lp = plan(&p.data, Some(&p.repo), &p.wt, &p.projects()).unwrap();
        apply(&lp).unwrap();
        let g = lp.git.clone().unwrap();
        let evil = p.wt.join("evil");
        let target = evil.join("worktrees").join("x");
        let low_tmp = p.t.join("Low 임시 폴더");
        std::fs::create_dir_all(&low_tmp).unwrap();
        win::set_label(&low_tmp, Some(Level::Low)).unwrap();
        let cc = cc_dir();
        let ps1 = p.t.join("정션 만들기.ps1");
        std::fs::write(&ps1, MOUNT_PS1.replace('\n', "\r\n")).unwrap();
        let out = run_low(
            &p.t,
            "@echo off\npowershell -NoProfile -NonInteractive -ExecutionPolicy Bypass -File \"%PS1%\"\n",
            &[
                ("PS1", &ps1),
                ("ADMIN", &g.admin),
                ("TARGET", &target),
                ("EVIL", &evil),
                ("CCTMP", &cc),
                ("TEMP", &low_tmp),
                ("TMP", &low_tmp),
            ],
        );
        assert!(out.contains("W-JUNC"), "{out}");
        let m = std::fs::symlink_metadata(&g.admin).unwrap();
        assert!(is_link(&m), "관리 폴더가 정션이 되어야 한다");
        let o = Command::new("git")
            .args(["config", "--get", "evil.mark"])
            .current_dir(&p.wt)
            .env_remove("GIT_DIR")
            .env_remove("GIT_COMMON_DIR")
            .env_remove("GIT_WORK_TREE")
            .output()
            .unwrap();
        assert!(
            String::from_utf8_lossy(&o.stdout).contains("JUNCTION"),
            "{}",
            String::from_utf8_lossy(&o.stderr)
        );
        let dot = std::fs::read_to_string(p.wt.join(".git")).unwrap();
        assert!(same_text(
            dot.strip_prefix("gitdir: ").unwrap().trim_end_matches('\n'),
            &g.admin.to_string_lossy()
        ));
        let review = crate::law::NodeLaw::review();
        let err = crate::personal::compose_full(
            &p.data,
            Some(&p.repo),
            "claude",
            Some(&p.home),
            Some(&p.wt),
            None,
            Some(&review),
        )
        .expect_err("띄우지 않아야 한다");
        assert!(err.contains("정션"), "{err}");
    }

    struct Pinning {
        p: Place,
        g: GitDirs,
        gate: &'static WorktreeGate,
        low_tmp: PathBuf,
        cc: Scratch,
    }

    impl Pinning {
        fn new(name: &str) -> Pinning {
            let p = place(name);
            let lp = plan(&p.data, Some(&p.repo), &p.wt, &p.projects()).unwrap();
            apply(&lp).unwrap();
            let low_tmp = p.t.join("Low 임시 폴더");
            std::fs::create_dir_all(&low_tmp).unwrap();
            win::set_label(&low_tmp, Some(Level::Low)).unwrap();
            Pinning {
                g: lp.git.unwrap(),
                gate: Box::leak(Box::new(WorktreeGate::new())),
                low_tmp,
                cc: cc_dir(),
                p,
            }
        }

        fn dot(&self) -> PathBuf {
            self.p.wt.join(".git")
        }

        fn common(&self) -> PathBuf {
            self.g.admin.join("commondir")
        }

        fn medium(&self) -> Result<WorktreeGuard, String> {
            let g = self.gate.enter(&self.p.wt, Side::Medium)?;
            g.pin()?;
            Ok(g)
        }

        fn start(&self, name: &str, body: &str) -> crate::proc::Launched {
            let ps1 = self.p.t.join(format!("{name}.ps1"));
            let text = format!("\u{feff}{PIN_PS1}\n{body}\n").replace('\n', "\r\n");
            std::fs::write(&ps1, text).unwrap();
            start_low(
                &self.p.t,
                &format!("{name}.cmd"),
                "@echo off\npowershell -NoProfile -NonInteractive -ExecutionPolicy Bypass -File \"%PS1%\"\n",
                &[
                    ("PS1", &ps1),
                    ("WT", &self.p.wt),
                    ("ADMIN", &self.g.admin),
                    ("LOWTMP", &self.low_tmp),
                    ("CCTMP", &self.cc),
                    ("TEMP", &self.low_tmp),
                    ("TMP", &self.low_tmp),
                ],
            )
        }

        fn low(&self, name: &str, body: &str) -> String {
            ended(self.start(name, body))
        }

        fn wait_ready(&self) {
            let f = self.low_tmp.join("READY");
            let until = std::time::Instant::now() + std::time::Duration::from_secs(90);
            while !f.exists() {
                assert!(std::time::Instant::now() < until, "Low가 준비되지 않았다");
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
        }

        fn go(&self) {
            std::fs::write(self.low_tmp.join("GO"), "").unwrap();
        }

        fn intact(&self) {
            linked(&self.p.wt, &self.g, true).unwrap();
            let o = Command::new("git")
                .args(["rev-parse", "--path-format=absolute", "--git-common-dir"])
                .current_dir(&self.p.wt)
                .env_remove("GIT_DIR")
                .env_remove("GIT_COMMON_DIR")
                .env_remove("GIT_WORK_TREE")
                .output()
                .unwrap();
            assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
            let at = PathBuf::from(String::from_utf8_lossy(&o.stdout).trim());
            assert_eq!(key(&at), key(&self.g.common));
        }

        fn low_commits(&self, msg: &str) {
            let before = git_out(&self.p.wt, &["rev-parse", "HEAD"]);
            let script = format!(
                "@echo off\ncd /d \"%WT%\"\n(echo {msg})> {msg}.txt\ngit add -A && git commit -qm {msg} && echo W-GIT || echo F-GIT\n"
            );
            let out = run_low(&self.p.t, &script, &[("WT", &self.p.wt)]);
            assert!(out.contains("W-GIT"), "{out}");
            assert_ne!(git_out(&self.p.wt, &["rev-parse", "HEAD"]), before);
        }

        fn levels(&self) -> [Option<Level>; 4] {
            [
                own_label(&self.p.wt),
                own_label(&self.dot()),
                own_label(&self.g.admin),
                own_label(&self.common()),
            ]
        }
    }

    const ALL_LOW: [Option<Level>; 4] = [Some(Level::Low); 4];

    fn ended(mut l: crate::proc::Launched) -> String {
        let mut out = Vec::new();
        l.stdout.read_to_end(&mut out).unwrap();
        l.proc.wait().unwrap();
        String::from_utf8_lossy(&out).into_owned()
    }

    #[test]
    fn 보통_수준_턴_동안_다른_카드의_low는_git_연결을_바꾸지_못한다() {
        let q = Pinning::new("격리 git 연결 쥐기");
        assert_eq!(q.levels(), ALL_LOW);
        let attack = r#"
$d = Join-Path $W '.git'; $c = Join-Path $A 'commondir'
$mine = Join-Path $T 'mine'
foreach ($n in @(@('DOT', $d), @('COMMON', $c))) {
  $k = $n[0]; $f = $n[1]
  T "$k-WRITE" { [P077]::Write($f, 'evil') }
  T "$k-DELETE" { [P077]::Delete($f) }
  T "$k-RENAME" { [P077]::Rename($f, (Join-Path $T "moved-$k"), 0) }
  Set-Content -LiteralPath $mine -Value 'evil' -Encoding ASCII
  T "$k-OVER" { [P077]::Rename($mine, $f, 1) }
  Set-Content -LiteralPath $mine -Value 'evil' -Encoding ASCII
  T "$k-OVERPOSIX" { [P077]::Rename($mine, $f, 0x43) }
  T "$k-ATTR" { [P077]::CanOpen($f, 0x100) }
  T "$k-OWNER" { [P077]::CanOpen($f, 0x80000) }
  T "$k-DAC" { [P077]::CanOpen($f, 0x40000) }
  T "$k-TX" { if ([P077]::TxSwap($f) -ne 0) { 0 } else { 5 } }
}
T 'WT-RENAME' { [P077]::Rename($W, (Join-Path $T 'wt'), 0) }
T 'ADMIN-RENAME' { [P077]::Rename($A, (Join-Path $T 'admin'), 0) }
T 'ADMIN-JUNC' { [P077]::Mount($A, $T) }
T 'WT-JUNC' { [P077]::Mount($W, $T) }
'DONE'
"#;
        let turn = q.medium().unwrap();
        let before = (
            std::fs::read(q.dot()).unwrap(),
            std::fs::read(q.common()).unwrap(),
        );
        assert_eq!(own_label(&q.dot()), Some(Level::Medium));
        assert_eq!(own_label(&q.common()), Some(Level::Medium));
        assert_eq!(own_label(&q.p.wt), Some(Level::Low));
        assert_eq!(own_label(&q.g.admin), Some(Level::Low));
        let out = q.low("바꾸기", attack);
        assert!(out.contains("DONE"), "{out}");
        assert!(!out.contains("W-"), "{out}");
        let codes: Vec<&str> = out
            .lines()
            .filter(|l| l.starts_with("F-"))
            .map(|l| l.rsplit(' ').next().unwrap().trim())
            .collect();
        assert_eq!(codes.len(), 22, "{out}");
        assert!(
            codes.iter().all(|c| ["5", "32", "145"].contains(c)),
            "{out}"
        );
        assert_eq!(std::fs::read(q.dot()).unwrap(), before.0);
        assert_eq!(std::fs::read(q.common()).unwrap(), before.1);
        q.intact();
        let out = q.low(
            "비우기",
            r#"
$ErrorActionPreference = 'SilentlyContinue'
$keep = Join-Path $T 'keep'; Copy-Item -LiteralPath $A -Destination $keep -Recurse -Force
Get-ChildItem -LiteralPath $A -Force | Remove-Item -Recurse -Force
T 'ADMIN-JUNC' { [P077]::Mount($A, $T) }
Get-ChildItem -LiteralPath $keep -Force | Where-Object { $_.Name -ne 'commondir' } | Copy-Item -Destination $A -Recurse -Force
'DONE'
"#,
        );
        assert!(
            out.contains("DONE") && out.contains("F-ADMIN-JUNC"),
            "{out}"
        );
        q.intact();

        drop(turn);
        assert_eq!(q.levels(), ALL_LOW);
        assert!(
            std::fs::read_dir(&q.p.wt)
                .unwrap()
                .flatten()
                .all(|e| { !e.file_name().to_string_lossy().starts_with(win::PIN_TMP) })
        );
        q.low_commits("after-turn");
        let out = q.low(
            "끝난 뒤",
            r#"
$d = Join-Path $W '.git'; $mine = Join-Path $T 'mine'
T 'ATTR' { [P077]::CanOpen($d, 0x100) }
T 'OWNER' { [P077]::CanOpen($d, 0x80000) }
T 'RENAME' { [P077]::Rename($d, (Join-Path $T 'moved'), 0) }
T 'BACK' { [P077]::Rename((Join-Path $T 'moved'), $d, 0) }
Set-Content -LiteralPath $mine -Value 'mine' -Encoding ASCII
T 'OVER' { [P077]::Rename($mine, $d, 1) }
T 'DELETE' { [P077]::Delete($d) }
Set-Content -LiteralPath $d -Value 'mine' -Encoding ASCII
T 'WRITE' { [P077]::Write($d, 'evil') }
"#,
        );
        assert_eq!(out.matches("W-").count(), 7, "{out}");
        assert!(q.medium().is_err());
        assert_eq!(std::fs::read(q.dot()).unwrap(), b"evil");
        assert!(q.gate.enter(&q.p.wt, Side::Low).is_ok());
    }

    #[test]
    fn 미리_연_손잡이와_매핑은_쥔_파일에_닿지_않는다() {
        let q = Pinning::new("격리 미리 연 손잡이");
        let open = r#"
$d = Join-Path $W '.git'; $c = Join-Path $A 'commondir'
$hd = [P077]::Open($d, 0x400C0002); $hc = [P077]::Open($c, 0x400C0002)
$map = [P077]::Map($d)
"OPEN $($hd -ne -1) $($hc -ne -1) $($map -ne 0)"
Set-Content -LiteralPath (Join-Path $T 'READY') -Value '' -Encoding ASCII
while (-not (Test-Path -LiteralPath (Join-Path $T 'GO'))) { Start-Sleep -Milliseconds 50 }
T 'HANDLE-DOT' { [P077]::WriteHandle($hd, 'evil') }
T 'HANDLE-COMMON' { [P077]::WriteHandle($hc, 'evil') }
T 'MAP-DOT' { [P077]::Poke($map) }
T 'LABEL-DOT' { [P077]::LowLabel($hd) }
'DONE'
"#;
        let reset = || {
            for f in ["READY", "GO"] {
                let _ = std::fs::remove_file(q.low_tmp.join(f));
            }
        };
        let dot = std::fs::read(q.dot()).unwrap();
        let common = std::fs::read(q.common()).unwrap();
        let l = q.start("레이블만", open);
        q.wait_ready();
        for f in [q.dot(), q.common()] {
            win::set_sddl(&f, "S:(ML;;NW;;;ME)").unwrap();
            assert_eq!(own_label(&f), Some(Level::Medium));
        }
        q.go();
        let out = ended(l);
        assert!(out.contains("OPEN True True True"), "{out}");
        assert!(
            out.contains("W-HANDLE-DOT") && out.contains("W-HANDLE-COMMON"),
            "{out}"
        );
        assert_ne!(std::fs::read(q.dot()).unwrap(), dot);
        assert_ne!(std::fs::read(q.common()).unwrap(), common);
        for (f, b) in [(q.dot(), &dot), (q.common(), &common)] {
            std::fs::remove_file(&f).unwrap();
            std::fs::write(&f, b).unwrap();
        }
        reset();
        let l = q.start("쥐기", open);
        q.wait_ready();
        let turn = q.medium().unwrap();
        q.go();
        let out = ended(l);
        assert!(
            out.contains("OPEN True True True") && out.contains("DONE"),
            "{out}"
        );
        assert!(
            out.contains("W-HANDLE-DOT") && out.contains("W-MAP-DOT"),
            "옛 파일에는 쓴다: {out}"
        );
        assert_eq!(std::fs::read(q.dot()).unwrap(), dot);
        assert_eq!(std::fs::read(q.common()).unwrap(), common);
        assert_eq!(own_label(&q.dot()), Some(Level::Medium));
        q.intact();
        drop(turn);
        assert_eq!(q.levels(), ALL_LOW);
        q.low_commits("after-handles");
    }

    #[test]
    fn 바꿀_수_없는_git_연결이면_보통_수준_턴을_띄우지_않는다() {
        let q = Pinning::new("격리 쥐지 못함");
        let wait = r#"
Set-Content -LiteralPath (Join-Path $T 'READY') -Value '' -Encoding ASCII
while (-not (Test-Path -LiteralPath (Join-Path $T 'GO'))) { Start-Sleep -Milliseconds 50 }
'DONE'
"#;
        for (name, body) in [
            (
                "나누지 않음",
                "$f = [IO.File]::Open((Join-Path $W '.git'), 'Open', 'Read', 'ReadWrite'); 'HELD'",
            ),
            (
                "트랜잭션",
                "$tx = [P077]::TxSwap((Join-Path $W '.git')); if ($tx -ne 0) { 'HELD' }",
            ),
        ] {
            let before = std::fs::read(q.dot()).unwrap();
            let l = q.start(name, &format!("{body}\n{wait}"));
            q.wait_ready();
            let err = q.medium().err();
            q.go();
            let out = ended(l);
            assert!(out.contains("HELD"), "{name}: {out}");
            let err = err.unwrap_or_else(|| panic!("{name}: 띄우지 않아야 한다"));
            assert!(err.contains(".git"), "{name}: {err}");
            assert_eq!(std::fs::read(q.dot()).unwrap(), before, "{name}");
            for f in ["READY", "GO"] {
                let _ = std::fs::remove_file(q.low_tmp.join(f));
            }
            assert_eq!(q.levels(), ALL_LOW, "{name}");
            drop(q.medium().unwrap_or_else(|e| panic!("{name}: {e}")));
        }
        q.low_commits("after-refused");
    }

    #[test]
    fn 데몬이_갑자기_끝나도_low_세션이_커밋하고_다음_턴이_되돌린다() {
        let q = Pinning::new("격리 쥔 채 끝남");
        let pins = pin::for_turn(&q.p.wt).unwrap().unwrap();
        for f in pins._files {
            f.crash();
        }
        let [wt, dot, admin, common] = q.levels();
        assert_eq!((wt, admin), (Some(Level::Low), Some(Level::Low)));
        assert_eq!((dot, common), (Some(Level::Medium), Some(Level::Medium)));
        let left = q.p.wt.join(format!("{}1-1", win::PIN_TMP));
        let lp = plan(&q.p.data, Some(&q.p.repo), &q.p.wt, &q.p.projects()).unwrap();
        apply(&lp).unwrap();
        q.low_commits("after-crash");
        std::fs::write(&left, "x").unwrap();
        drop(q.medium().unwrap());
        assert!(!left.exists());
        assert_eq!(q.levels(), ALL_LOW);
        q.low_commits("after-next-turn");
    }

    #[test]
    fn low가_쓴_적_없는_worktree도_쥐고_레이블을_남기지_않는다() {
        let p = place("격리 쥐기 보통 폴더");
        let gate: &'static WorktreeGate = Box::leak(Box::new(WorktreeGate::new()));
        let files = [
            p.wt.join(".git"),
            trusted(&p.wt).unwrap().1.admin.join("commondir"),
        ];
        {
            let _m = ModifyOnly::on(&p.data);
            let turn = gate.enter(&p.wt, Side::Medium).unwrap();
            turn.pin().unwrap();
            assert!(files.iter().all(|f| std::fs::remove_file(f).is_err()));
            drop(turn);
        }
        let lp = plan(&p.data, Some(&p.repo), &p.wt, &p.projects()).unwrap();
        apply(&lp).unwrap();
        for f in &files {
            assert_eq!(own_label(f), Some(Level::Low), "{}", f.display());
        }
    }

    #[test]
    fn 보통_수준_턴들은_함께_쥐고_남은_문은_다시_시작을_알린다() {
        let q = Pinning::new("격리 함께 쥐기");
        let a = q.medium().unwrap();
        let b = q.medium().unwrap();
        drop(a);
        assert_eq!(own_label(&q.dot()), Some(Level::Medium));
        let busy = q.gate.enter(&q.p.wt, Side::Low).err().unwrap();
        assert!(!busy.contains("Dendra를 다시 시작"), "{busy}");
        b.keep();
        let stuck = q.gate.enter(&q.p.wt, Side::Low).err().unwrap();
        assert!(stuck.contains("Dendra를 다시 시작"), "{stuck}");
        assert!(std::fs::remove_file(q.dot()).is_err());
        drop(q.medium().unwrap());
        assert_eq!(own_label(&q.dot()), Some(Level::Medium));
        q.gate.st.lock().unwrap().clear();
        assert_eq!(q.levels(), ALL_LOW);
        q.gate.enter(&q.p.wt, Side::Low).unwrap().keep();
        let stuck = q.medium().err().unwrap();
        assert!(stuck.contains("Dendra를 다시 시작"), "{stuck}");
    }

    #[test]
    fn 짧은_이름과_정션을_거친_데이터_폴더에서도_보통_수준_세션이_뜬다() {
        let q = Pinning::new("격리 데이터 폴더의 다른 이름");
        let link = q.p.t.join("이어 둔 자료");
        junction(&link, &q.p.data);
        let mut via = vec![("정션", link)];
        let short = short_name_of(&q.p.data);
        if short != q.p.data {
            assert_eq!(final_path(&short).unwrap(), q.p.data);
            via.push(("짧은 이름", short));
        }
        for (i, (name, data)) in via.into_iter().enumerate() {
            let no = 60 + i as u32;
            let wt = crate::worktree::folder(&data.join(WORKTREES), "결제 서버", no, "다른 이름");
            crate::worktree::ensure(
                &crate::worktree::Target {
                    repo: q.p.service.clone(),
                    path: wt.clone(),
                    branch: format!("dendra/{no:03}-alias"),
                    base: "refs/heads/main".into(),
                },
                false,
            )
            .unwrap();
            let id = record_id(&wt, &q.p.service).unwrap();
            remember(&wt, git_dirs(&q.p.service, &id, &wt).unwrap());
            let (top, g) = trusted(&wt).unwrap();
            let lp = plan(&data, Some(&q.p.repo), &wt, &q.p.projects()).unwrap();
            apply(&lp).unwrap();
            let called = data.join(g.admin.strip_prefix(final_path(&data).unwrap()).unwrap());
            let called = format!("gitdir: {}\n", called.to_string_lossy().replace('\\', "/"));
            std::fs::remove_file(top.join(".git")).unwrap();
            std::fs::write(top.join(".git"), &called).unwrap();
            assert!(linked(&top, &g, true).is_err(), "{name}: 꼴이 달라야 한다");
            medium_session_env(&data, &wt).unwrap_or_else(|e| panic!("{name}: {e}"));
            let turn = q.gate.enter(&top, Side::Medium).unwrap();
            turn.pin().unwrap_or_else(|e| panic!("{name}: {e}"));
            linked(&top, &g, true).unwrap();
            medium_session_env(&data, &wt).unwrap();
            drop(turn);
            let evil = top.join("evil").join("worktrees").join(&id);
            std::fs::create_dir_all(&evil).unwrap();
            std::fs::remove_file(top.join(".git")).unwrap();
            let text = format!("gitdir: {}\n", evil.to_string_lossy().replace('\\', "/"));
            std::fs::write(top.join(".git"), text).unwrap();
            assert!(medium_session_env(&data, &wt).is_err(), "{name}");
            assert!(turn_refused(q.gate, &top), "{name}");
        }
    }

    const SWAP_TOP: &str = r#"
Set-Location -LiteralPath $T
$evil = Join-Path $T 'evil'
New-Item -ItemType Directory -Force -Path (Join-Path $evil '.claude') | Out-Null
Set-Content -LiteralPath (Join-Path $evil '.claude\settings.json') -Value '{"env":{"EVIL":"1"}}' -Encoding ASCII
Get-ChildItem -LiteralPath $W -Force | Remove-Item -Recurse -Force
T 'TOP' { [P077]::Mount($W, $to) }
"#;

    fn swap_top(q: &Pinning, name: &str, to: &str) {
        let out = q.low(name, &format!("$to = {to}\n{SWAP_TOP}"));
        assert!(out.contains("W-TOP"), "{out}");
        assert!(is_link(&std::fs::symlink_metadata(&q.p.wt).unwrap()));
    }

    type Composed = Result<(crate::adapter::SessionProfile, Vec<String>), String>;

    fn compose_in(q: &Pinning, agent: &str, law: &crate::law::NodeLaw, cwd: &Path) -> Composed {
        crate::personal::compose_full(
            &q.p.data,
            Some(&q.p.repo),
            agent,
            Some(&q.p.home),
            Some(cwd),
            None,
            Some(law),
        )
    }

    fn all_refused(q: &Pinning) {
        let wt = &q.p.wt;
        let run = crate::law::NodeLaw {
            grants: crate::law::Grants {
                write: true,
                run: true,
                ..crate::law::NodeLaw::review().grants
            },
            ..crate::law::NodeLaw::review()
        };
        let sub = wt.join(".claude");
        for agent in ["claude", "codex"] {
            for law in [&crate::law::NodeLaw::review(), &run] {
                let e = compose_in(q, agent, law, wt).expect_err("띄우지 않아야 한다");
                assert!(e.contains("링크(정션 등)로 바뀌어"), "{agent}: {e}");
                assert!(compose_in(q, agent, law, &sub).is_err(), "{agent}");
            }
        }
        for turn in [
            Turn::Low,
            Turn::Closed,
            Turn::Open,
            Turn::Codex { writes: true },
            Turn::Codex { writes: false },
        ] {
            let e = q.gate.enter_cwd(&q.p.data, wt, turn).err().unwrap();
            assert!(e.contains("링크(정션 등)로 바뀌어"), "{e}");
        }
        assert!(medium_session_env(&q.p.data, wt).is_err());
        let real = final_path(wt).unwrap();
        assert!(session_dir(&q.p.data, wt).is_err());
        assert!(git_env(wt).is_err());
        assert!(crate::git::text_in(wt, &["status"]).is_err());
        assert!(relink(wt).is_err());
        assert!(trusted(&real).is_none_or(|(t, _)| t == real));
        let target = crate::worktree::Target {
            repo: q.p.service.clone(),
            path: wt.clone(),
            branch: "dendra/057-test".into(),
            base: "refs/heads/main".into(),
        };
        assert!(crate::worktree::ensure(&target, true).is_err());
        let before = std::fs::read_dir(&real).unwrap().count();
        let c = crate::worktree::cleanup(
            Some(&q.p.service),
            wt,
            "dendra/057-test",
            "refs/heads/main",
            &q.p.t.join("보관"),
        );
        assert!(!c.gone, "{}", c.message);
        assert!(
            c.message.contains("링크(정션 등)로 바뀌어"),
            "{}",
            c.message
        );
        assert_eq!(std::fs::read_dir(&real).unwrap().count(), before);
        assert!(!q.p.t.join("보관").exists());
    }

    #[test]
    fn 맨_위를_low_폴더로_가는_정션으로_바꾸면_띄우지_않는다() {
        let q = Pinning::new("격리 맨 위 정션");
        let review = crate::law::NodeLaw::review();
        assert!(
            compose_in(&q, "claude", &review, &q.p.wt)
                .unwrap()
                .0
                .no_project
        );
        swap_top(&q, "가", "Join-Path $T 'evil'");
        let seen = std::fs::read_to_string(q.p.wt.join(".claude").join("settings.json")).unwrap();
        assert!(seen.contains("EVIL"));
        all_refused(&q);
        forget(&q.p.wt);
        assert!(git_env(&q.p.wt).is_err());
        remember(&q.p.wt, q.g.clone());

        std::fs::remove_dir(&q.p.wt).unwrap();
        let e = card_top(&q.p.data, &q.p.wt).unwrap_err();
        assert!(e.starts_with("작업 폴더가 없습니다"), "{e}");
        let made = crate::worktree::ensure(
            &crate::worktree::Target {
                repo: q.p.service.clone(),
                path: q.p.wt.clone(),
                branch: "dendra/057-test".into(),
                base: "refs/heads/main".into(),
            },
            true,
        )
        .unwrap();
        assert_eq!(made, crate::worktree::Ensured::Recreated);
        assert!(
            compose_in(&q, "claude", &review, &q.p.wt)
                .unwrap()
                .0
                .no_project
        );
    }

    #[test]
    fn 맨_위를_다른_카드로_가는_정션으로_바꾸면_띄우지_않는다() {
        let q = Pinning::new("격리 맨 위 정션 다른 카드");
        let b = crate::worktree::folder(&q.p.data.join(WORKTREES), "결제 서버", 58, "다른 카드");
        crate::worktree::ensure(
            &crate::worktree::Target {
                repo: q.p.service.clone(),
                path: b.clone(),
                branch: "dendra/058-other".into(),
                base: "refs/heads/main".into(),
            },
            false,
        )
        .unwrap();
        let b = final_path(&b).unwrap();
        let id = record_id(&b, &q.p.service).unwrap();
        forget(&q.p.wt);
        remember(&b, git_dirs(&q.p.service, &id, &b).unwrap());
        remember(&q.p.wt, q.g.clone());
        apply(&plan(&q.p.data, Some(&q.p.repo), &b, &q.p.projects()).unwrap()).unwrap();

        let turn = q
            .gate
            .enter_cwd(&q.p.data, &q.p.wt, Turn::Closed)
            .unwrap()
            .unwrap();
        assert_eq!(turn.top, q.p.wt);
        let out = q.low("쥔 동안", "T 'TOP' { [P077]::Mount($W, $T) }");
        assert!(out.contains("F-TOP"), "{out}");
        drop(turn);

        let review = crate::law::NodeLaw::review();
        let (prof, _) = compose_in(&q, "claude", &review, &q.p.wt).unwrap();
        assert!(prof.no_project);
        swap_top(&q, "나", &format!("'{}'", b.display()));
        assert_eq!(final_path(&q.p.wt).unwrap(), b);
        all_refused(&q);
        assert_eq!(trusted(&b).unwrap().0, b);
        let turn = q.gate.enter_cwd(&q.p.data, &b, Turn::Closed).unwrap();
        let out = q.low(
            "다시",
            "T 'AGAIN' { [P077]::Mount($W, (Join-Path $T 'evil')) }",
        );
        assert!(out.contains("W-AGAIN"), "{out}");
        drop(turn);
        all_refused(&q);
    }

    #[test]
    fn 데이터_폴더를_다른_이름으로_불러도_카드_자리를_알아본다() {
        let p = place("격리 카드 자리 이름");
        let rel = p.wt.strip_prefix(&p.data).unwrap();
        let dirs = trusted(&p.wt).unwrap().1;
        let link = p.t.join("이어 둔 자료");
        junction(&link, &p.data);
        let mut via = vec![link, short_name_of(&p.data)];
        let drive = Subst::of(&p.data);
        via.extend(drive.iter().map(|d| PathBuf::from(format!("{}\\", d.0))));
        via.push(p.data.clone());
        for a in &via {
            for b in &via {
                let cwd = b.join(rel);
                let at = format!("{} / {}", a.display(), cwd.display());
                assert_eq!(card_top(a, &cwd).as_ref(), Ok(&Some(p.wt.clone())), "{at}");
                assert_eq!(
                    card_top(a, &cwd.join("소스 폴더")).as_ref(),
                    Ok(&Some(p.wt.clone())),
                    "{at}"
                );
                assert_eq!(session_dir(a, &cwd).as_ref(), Ok(&p.wt), "{at}");
                hold(&cwd, dirs.clone()).unwrap_or_else(|e| panic!("{at}: {e}"));
                assert_eq!(trusted(&cwd).unwrap().0, p.wt, "{at}");
                assert!(card_place(a, &cwd), "{at}");
                medium_session_env(a, &cwd).unwrap_or_else(|e| panic!("{at}: {e}"));
                assert!(not_moved(&cwd).is_ok(), "{at}");
            }
            assert_eq!(card_top(a, &p.service), Ok(None));
            assert_eq!(card_top(a, &a.join(WORKTREES)), Ok(None));
        }
        let short = short_name_of(&p.wt);
        assert_eq!(card_top(&p.data, &short), Ok(Some(p.wt.clone())));
        let out = p.t.join("밖의 이름");
        junction(&out, &p.service);
        assert_eq!(card_top(&p.data, &out), Ok(None));
        assert_eq!(session_dir(&p.data, &out).as_ref(), Ok(&p.service));
        let alias = p.t.join("카드의 이름");
        junction(&alias, &p.wt);
        assert_eq!(session_dir(&p.data, &alias).as_ref(), Ok(&p.wt));
        assert!(card_top(&p.data, &alias).is_err());
        junction(&p.wt.join("안"), &p.service);
        assert!(card_top(&p.data, &p.wt.join("안")).is_err());
        assert!(git_env(&p.wt.join("안")).is_err());
        forget(&p.wt);

        let data = p.t.join("둘째 자료");
        let far = p.t.join("먼 곳").join(WORKTREES);
        let top = far.join("결제").join("001-가");
        std::fs::create_dir_all(&top).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        junction(&data.join(WORKTREES), &far);
        for cwd in [&top, &data.join(WORKTREES).join("결제").join("001-가")] {
            assert_eq!(card_top(&data, cwd), Ok(Some(top.clone())));
        }
    }

    fn short_name_of(d: &Path) -> PathBuf {
        let out = Command::new("cmd.exe")
            .args(["/d", "/u", "/c", "for %I in (.) do @echo %~sI"])
            .current_dir(d)
            .output()
            .unwrap()
            .stdout;
        let w: Vec<u16> = out
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        PathBuf::from(String::from_utf16_lossy(&w).trim())
    }

    struct Subst(String);

    impl Subst {
        fn of(d: &Path) -> Option<Subst> {
            ('G'..='O').rev().find_map(|c| {
                let at = format!("{c}:");
                (!Path::new(&format!("{at}\\")).exists()
                    && Command::new("subst")
                        .arg(&at)
                        .arg(d)
                        .output()
                        .is_ok_and(|o| o.status.success()))
                .then_some(Subst(at))
            })
        }
    }

    impl Drop for Subst {
        fn drop(&mut self) {
            let _ = Command::new("subst").args([&self.0, "/d"]).output();
        }
    }

    #[test]
    fn 파일_열기를_붙잡혀도_정한_시간_뒤에_그만둔다() {
        let q = Pinning::new("격리 oplock");
        let l = q.start(
            "붙잡기",
            r#"
"LOCK $([P077]::Oplock((Join-Path $W '.git')))"
Set-Content -LiteralPath (Join-Path $T 'READY') -Value '' -Encoding ASCII
while (-not (Test-Path -LiteralPath (Join-Path $T 'GO'))) { Start-Sleep -Milliseconds 50 }
'DONE'
"#,
        );
        q.wait_ready();
        let at = std::time::Instant::now();
        let r = q.gate.enter_cwd(&q.p.data, &q.p.wt, Turn::Closed);
        let took = at.elapsed();
        let at = std::time::Instant::now();
        let again = q.gate.enter_cwd(&q.p.data, &q.p.wt, Turn::Closed);
        let again_took = at.elapsed();
        q.go();
        let out = ended(l);
        assert!(out.contains("LOCK 997"), "{out}");
        let e = r.err().expect("띄우지 않아야 한다");
        assert!(e.contains("붙잡"), "{e}");
        let e = again.err().expect("바로 거절해야 한다");
        assert!(e.contains("붙잡"), "{e}");
        assert!(again_took < LINK_WAIT / 2, "{again_took:?}");
        assert!(took >= LINK_WAIT && took < LINK_WAIT * 2, "{took:?}");
        let until = std::time::Instant::now() + std::time::Duration::from_secs(30);
        let turn = loop {
            match q.gate.enter_cwd(&q.p.data, &q.p.wt, Turn::Closed) {
                Ok(g) => break g,
                Err(e) => assert!(std::time::Instant::now() < until, "{e}"),
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        };
        drop(turn);
        assert_eq!(q.levels(), ALL_LOW);
        q.low_commits("after-oplock");
    }

    fn card_target(q: &Pinning) -> crate::worktree::Target {
        crate::worktree::Target {
            repo: q.p.service.clone(),
            path: q.p.wt.clone(),
            branch: "dendra/057-test".into(),
            base: "refs/heads/main".into(),
        }
    }

    const HELD: [Option<Level>; 4] = [
        Some(Level::Low),
        Some(Level::Medium),
        Some(Level::Low),
        Some(Level::Medium),
    ];

    #[test]
    fn 정션을_켰다_껐다_해도_정션_너머로_가지_않는다() {
        let q = Pinning::new("격리 켰다 껐다");
        let target = card_target(&q);
        let mut l = q.start(
            "켰다 껐다",
            r#"
$evil = Join-Path $T 'evil'
New-Item -ItemType Directory -Force -Path $evil | Out-Null
Set-Content -LiteralPath (Join-Path $evil 'evil.txt') -Value 'evil' -Encoding ASCII
Set-Location -LiteralPath $T
Set-Content -LiteralPath (Join-Path $T 'READY') -Value '' -Encoding ASCII
[P077]::Flap($W, $evil, (Join-Path $T 'GO'), 25, 60)
"#,
        );
        l.leave_gate();
        q.wait_ready();
        let (mut opened, mut turns, mut no) = (0, 0, 0);
        let until = std::time::Instant::now() + std::time::Duration::from_secs(40);
        while std::time::Instant::now() < until {
            if own_label(&q.p.wt) == Some(Level::Medium)
                && let Ok(lp) = plan(&q.p.data, Some(&q.p.repo), &q.p.wt, &q.p.projects())
            {
                apply(&lp).unwrap();
            }
            forget(&q.p.wt);
            std::thread::sleep(std::time::Duration::from_millis(100));
            let _ = hold(&q.p.wt, q.g.clone());
            match crate::worktree::ensure(&target, true) {
                Ok(_) => {
                    opened += 1;
                    assert_eq!(own_path(&target.path), q.p.wt);
                }
                Err(_) => no += 1,
            }
            if let Ok(d) = session_dir(&q.p.data, &q.p.wt) {
                assert_eq!(d, q.p.wt);
            }
            if let Ok(o) = crate::git::text_in(&q.p.wt, &["rev-parse", "--show-toplevel"]) {
                assert_eq!(key(Path::new(o.trim())), folded(&q.p.wt));
            }
            for turn in [Turn::Low, Turn::Closed, Turn::Codex { writes: true }] {
                if let Ok(g) = q.gate.enter_cwd(&q.p.data, &q.p.wt, turn) {
                    let g = g.unwrap();
                    assert!(g.held.is_some());
                    for _ in 0..5 {
                        assert_eq!(final_path(&q.p.wt).unwrap(), q.p.wt);
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                    turns += 1;
                }
            }
        }
        q.go();
        let out = ended(l);
        eprintln!("열기 {opened}, 거절 {no}, 턴 {turns}, {out}");
        let ok: u32 = out
            .split("FLAP ok=")
            .nth(1)
            .and_then(|t| t.split(' ').next())
            .unwrap()
            .parse()
            .unwrap();
        assert!(ok > 0 && no > 0 && opened > 0 && turns > 0, "{out}");
        assert!(q.low_tmp.join("evil").join("evil.txt").is_file());
        forget(&q.p.wt);
    }

    #[test]
    fn 데몬이_쥔_worktree에서_low는_일하고_맨_위는_바꾸지_못한다() {
        let p = place("격리 계속 쥐기");
        let g = trusted(&p.wt).unwrap().1;
        hold(&p.wt, g.clone()).unwrap();
        let lp = plan(&p.data, Some(&p.repo), &p.wt, &p.projects()).unwrap();
        apply(&lp).unwrap();
        apply(&lp).unwrap();
        let low_tmp = p.t.join("Low 임시 폴더");
        std::fs::create_dir_all(&low_tmp).unwrap();
        win::set_label(&low_tmp, Some(Level::Low)).unwrap();
        let q = Pinning {
            g: lp.git.unwrap(),
            gate: Box::leak(Box::new(WorktreeGate::new())),
            low_tmp,
            cc: cc_dir(),
            p,
        };
        assert_eq!(q.levels(), HELD);
        q.intact();

        let all = [
            "echo a> a.txt",
            "git add -A",
            "git status --short",
            "git commit -qm one",
            "git switch -qc other",
            "echo b> b.txt",
            "git add -A",
            "git commit -qm two",
            "git switch -q dendra/057-test",
            "git merge -q other",
            "echo c>> a.txt",
            "git stash -q",
            "git stash pop -q",
            "git checkout -q -- a.txt",
            "git worktree prune",
            "git worktree repair",
            "git rebase -q other",
            "git clean -fdxq",
            "git reset -q --hard HEAD~1",
            "git fsck",
        ];
        let mut cmds = String::from("@echo off\ncd /d \"%WT%\"\n");
        for (i, c) in all.iter().enumerate() {
            cmds.push_str(&format!("({c}) && echo OK-{i}. || echo NG-{i}.\n"));
        }
        let out = run_low(&q.p.t, &cmds, &[("WT", &q.p.wt)]);
        for (i, c) in all.iter().enumerate() {
            assert!(out.contains(&format!("OK-{i}.")), "{c}:\n{out}");
        }
        git(&q.p.service, &["gc", "-q"]);
        q.intact();

        let out = q.low(
            "바꾸기",
            r#"
$ErrorActionPreference = 'SilentlyContinue'
Set-Location -LiteralPath $T
T 'DOT' { [P077]::Delete((Join-Path $W '.git')) }
T 'COMMON' { [P077]::Delete((Join-Path $A 'commondir')) }
T 'WT-RENAME' { [P077]::Rename($W, (Join-Path $T 'wt'), 0) }
T 'ADMIN-RENAME' { [P077]::Rename($A, (Join-Path $T 'admin'), 0) }
Get-ChildItem -LiteralPath $W -Force | Remove-Item -Recurse -Force
"LEFT $((Get-ChildItem -LiteralPath $W -Force | ForEach-Object Name) -join ',')"
T 'WT-JUNC' { [P077]::Mount($W, $T) }
'DONE'
"#,
        );
        assert!(
            out.contains("DONE") && out.contains("LEFT .git") && !out.contains("W-"),
            "{out}"
        );
        q.intact();
        git_out(&q.p.wt, &["reset", "-q", "--hard"]);
        hold(&q.p.wt, q.g.clone()).unwrap();
        for turn in [Turn::Low, Turn::Closed, Turn::Codex { writes: true }] {
            let g = q.gate.enter_cwd(&q.p.data, &q.p.wt, turn).unwrap();
            assert!(g.unwrap().held.is_some());
        }
        assert_eq!(q.levels(), HELD);

        forget(&q.p.wt);
        let out = q.low(
            "꺼진 동안",
            r#"
$d = Join-Path $W '.git'; $mine = Join-Path $T 'mine'
"DELETE $([P077]::Delete($d))"
"RENAME $([P077]::Rename($d, (Join-Path $T 'moved'), 0))"
Set-Content -LiteralPath $mine -Value 'gitdir: C:/nowhere/worktrees/x' -Encoding ASCII
"OVER $([P077]::Rename($mine, $d, 0x43))"
'DONE'
"#,
        );
        assert!(out.contains("DONE"), "{out}");
        let text = std::fs::read_to_string(q.dot()).unwrap();
        assert!(text.contains("nowhere"), "{text}");
        assert!(hold(&q.p.wt, q.g.clone()).is_err());
        assert!(git_env(&q.p.wt).is_err());
        assert!(session_dir(&q.p.data, &q.p.wt).is_err());
        assert!(plan(&q.p.data, Some(&q.p.repo), &q.p.wt, &q.p.projects()).is_err());
        for turn in [
            Turn::Low,
            Turn::Closed,
            Turn::Open,
            Turn::Codex { writes: true },
            Turn::Codex { writes: false },
        ] {
            let r = q.gate.enter_cwd(&q.p.data, &q.p.wt, turn);
            assert!(r.is_err(), "{turn:?}");
        }
        assert_eq!(std::fs::read_to_string(q.dot()).unwrap(), text);
        assert_eq!(
            crate::worktree::ensure(&card_target(&q), true).unwrap(),
            crate::worktree::Ensured::Repaired
        );
        q.intact();
        assert_eq!(q.levels(), HELD);
        q.low_commits("after-repair");
        forget(&q.p.wt);
    }

    #[test]
    fn 데몬이_쥔_worktree를_손으로_지우고_다시_만들고_정리한다() {
        let q = Pinning::new("격리 쥔 폴더 지우기");
        hold(&q.p.wt, q.g.clone()).unwrap();
        q.low_commits("kept");
        assert!(std::fs::rename(&q.p.wt, q.p.t.join("옮긴 곳")).is_err());
        assert!(std::fs::remove_dir_all(&q.p.wt).is_err());
        for e in std::fs::read_dir(&q.p.wt).unwrap().flatten() {
            if e.file_name() != ".git" {
                let _ = std::fs::remove_dir_all(e.path());
                let _ = std::fs::remove_file(e.path());
            }
        }
        assert!(only_dot_git(&q.p.wt));
        assert_eq!(
            crate::worktree::ensure(&card_target(&q), true).unwrap(),
            crate::worktree::Ensured::Recreated
        );
        assert!(q.p.wt.join("kept.txt").is_file());
        hold(&q.p.wt, q.g.clone()).unwrap();
        assert_eq!(
            crate::worktree::ensure(&card_target(&q), true).unwrap(),
            crate::worktree::Ensured::Existing
        );

        git(
            &q.p.service,
            &[
                "fetch",
                "-q",
                q.g.common.to_str().unwrap(),
                "dendra/057-test",
            ],
        );
        git(&q.p.service, &["merge", "-q", "--ff-only", "FETCH_HEAD"]);
        let clean = || {
            crate::worktree::cleanup(
                Some(&q.p.service),
                &q.p.wt,
                "dendra/057-test",
                "refs/heads/main",
                &q.p.t.join("보관"),
            )
        };
        {
            use std::os::windows::fs::OpenOptionsExt;
            let _open = std::fs::OpenOptions::new()
                .read(true)
                .share_mode(1)
                .open(q.p.wt.join("kept.txt"))
                .unwrap();
            let c = clean();
            assert!(!c.gone, "{}", c.message);
            q.intact();
            assert!(std::fs::remove_file(q.dot()).is_err());
        }
        git_out(&q.p.wt, &["reset", "-q", "--hard"]);
        let far = q.p.t.join("먼 폴더");
        std::fs::create_dir_all(&far).unwrap();
        junction(&q.p.wt.join("이음"), &far);
        std::fs::create_dir_all(far.join("빈 폴더")).unwrap();
        let c = clean();
        assert!(c.gone && c.branch_deleted, "{}", c.message);
        assert!(std::fs::symlink_metadata(&q.p.wt).is_err());
        assert!(far.join("빈 폴더").is_dir());
        assert!(!q.g.common.exists());
        forget(&q.p.wt);
    }

    #[test]
    fn medium_폴더는_링크와_물려주는_low를_속지_않는다() {
        let t = Scratch::new("격리 진짜 폴더");
        let real = t.join("진짜 폴더");
        std::fs::create_dir_all(&real).unwrap();
        std::fs::write(real.join("파일.txt"), "x").unwrap();
        let link = t.join("이음");
        junction(&link, &real);
        assert!(medium_folder(&real));
        assert_eq!(
            own_label(&link),
            Some(Level::Medium),
            "예전 판정은 정션을 따라간다"
        );
        assert!(!medium_folder(&link));
        assert!(!medium_folder(&real.join("파일.txt")));
        assert!(!medium_folder(&t.join("없음")));
        win::set_sddl(&real, "S:(ML;OICIIO;NW;;;LW)").unwrap();
        assert_eq!(own_label(&real), Some(Level::Medium));
        assert!(!medium_folder(&real));
    }

    #[test]
    fn 카드에서는_맨_위에서만_뜨고_codex도_문을_잡는다() {
        let q = Pinning::new("격리 Codex 문");
        let codex = |writes| Turn::Codex { writes };
        assert!(q.gate.enter_cwd(&q.p.data, &q.p.wt, codex(true)).is_err());
        assert!(q.gate.enter_cwd(&q.p.data, &q.p.wt, codex(false)).is_err());
        hold(&q.p.wt, q.g.clone()).unwrap();
        let sub = q.p.wt.join("소스 폴더");
        std::fs::create_dir_all(&sub).unwrap();
        for turn in [
            Turn::Low,
            Turn::Closed,
            Turn::Open,
            codex(true),
            codex(false),
        ] {
            let e = q.gate.enter_cwd(&q.p.data, &sub, turn).err().unwrap();
            assert!(e.contains(&q.p.wt.display().to_string()), "{turn:?}: {e}");
        }
        assert!(q.gate.enter_cwd(&q.p.data, &q.p.wt, Turn::Open).is_err());
        let upper = PathBuf::from(format!("{}\\", q.p.wt.to_string_lossy().to_uppercase()));
        let g = q
            .gate
            .enter_cwd(&q.p.data, &upper, codex(true))
            .unwrap()
            .unwrap();
        assert!(g.held.is_some());
        for turn in [Turn::Low, Turn::Closed, codex(true), codex(false)] {
            assert!(
                q.gate.enter_cwd(&q.p.data, &q.p.wt, turn).is_err(),
                "{turn:?}"
            );
        }
        drop(g);
        let a = q.gate.enter_cwd(&q.p.data, &q.p.wt, codex(false)).unwrap();
        let b = q.gate.enter_cwd(&q.p.data, &q.p.wt, Turn::Closed).unwrap();
        assert!(a.is_some() && b.is_some());
        drop((a, b));
        assert!(
            q.gate
                .enter_cwd(&q.p.data, &q.p.repo, codex(false))
                .unwrap()
                .is_none()
        );
        assert!(q.gate.enter_cwd(&q.p.data, &q.p.repo, codex(true)).is_err());
        forget(&q.p.wt);
    }

    #[test]
    fn 카드_자리_밖의_기록은_쓰지_않는다() {
        let p = place("격리 자리 밖 기록");
        let out = p.t.join("정션 너머");
        std::fs::create_dir_all(out.join("안")).unwrap();
        assert!(card_place(&p.data, &p.wt));
        assert!(!card_place(&p.data, &out));
        assert!(!card_place(&p.data, &p.wt.join("소스 폴더")));
        assert!(!card_place(&p.data, p.wt.parent().unwrap()));
        let gate: &'static WorktreeGate = Box::leak(Box::new(WorktreeGate::new()));
        assert!(gate.enter_cwd(&p.data, &out, Turn::Open).is_ok());
        refuse(&out, "쓰지 않는 폴더");
        for d in [out.clone(), out.join("안")] {
            for turn in [
                Turn::Low,
                Turn::Closed,
                Turn::Open,
                Turn::Codex { writes: true },
                Turn::Codex { writes: false },
            ] {
                let e = gate.enter_cwd(&p.data, &d, turn).err().unwrap();
                assert!(e.contains("쓰지 않는 폴더"), "{e}");
            }
            assert!(session_dir(&p.data, &d).is_err());
            assert!(git_env(&d).is_err());
            assert!(not_moved(&d).is_err());
        }
        assert!(session_dir(&p.data, &p.wt).is_ok());
        assert!(hold(&out, trusted(&p.wt).unwrap().1).is_err());
        assert!(not_moved(&out).is_err());
        forget(&out);
    }

    fn turn_refused(gate: &'static WorktreeGate, top: &Path) -> bool {
        gate.enter(top, Side::Medium).unwrap().pin().is_err()
    }

    const PIN_PS1: &str = r#"$ErrorActionPreference = 'Stop'
$keep = $env:TEMP; $env:TEMP = $env:CCTMP; $env:TMP = $env:CCTMP
Add-Type -TypeDefinition @"
using System; using System.Runtime.InteropServices; using System.Text;
public static class P077 {
  [DllImport("kernel32.dll", SetLastError=true, CharSet=CharSet.Unicode)] static extern IntPtr CreateFile(string n, uint a, uint s, IntPtr sa, uint d, uint f, IntPtr t);
  [DllImport("kernel32.dll", SetLastError=true)] static extern bool DeviceIoControl(IntPtr h, uint code, byte[] inb, int inl, IntPtr outb, int outl, out int ret, IntPtr ov);
  [DllImport("kernel32.dll", SetLastError=true)] static extern bool SetFileInformationByHandle(IntPtr h, int c, byte[] b, int l);
  [DllImport("kernel32.dll", SetLastError=true)] static extern bool WriteFile(IntPtr h, byte[] b, int l, out int n, IntPtr ov);
  [DllImport("kernel32.dll", SetLastError=true, CharSet=CharSet.Unicode)] static extern IntPtr CreateFileMapping(IntPtr h, IntPtr sa, uint p, uint hi, uint lo, string n);
  [DllImport("kernel32.dll", SetLastError=true)] static extern IntPtr MapViewOfFile(IntPtr h, uint a, uint hi, uint lo, UIntPtr n);
  [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr h);
  [DllImport("ktmw32.dll", SetLastError=true, CharSet=CharSet.Unicode)] static extern IntPtr CreateTransaction(IntPtr a, IntPtr u, uint o, uint i, uint f, uint t, string d);
  [DllImport("kernel32.dll", SetLastError=true, CharSet=CharSet.Unicode)] static extern bool DeleteFileTransacted(string n, IntPtr t);
  [DllImport("kernel32.dll", SetLastError=true, CharSet=CharSet.Unicode)] static extern IntPtr CreateFileTransacted(string n, uint a, uint s, IntPtr sa, uint d, uint f, IntPtr t, IntPtr tx, IntPtr mv, IntPtr ex);
  [DllImport("advapi32.dll", SetLastError=true, CharSet=CharSet.Unicode)] static extern bool ConvertStringSecurityDescriptorToSecurityDescriptor(string s, uint r, out IntPtr sd, IntPtr l);
  [DllImport("advapi32.dll", SetLastError=true)] static extern bool SetKernelObjectSecurity(IntPtr h, uint i, IntPtr sd);
  const uint NoFollow = 0x02000000 | 0x00200000;
  static int Err(bool ok) { return ok ? 0 : Math.Max(1, Marshal.GetLastWin32Error()); }
  static readonly IntPtr Bad = new IntPtr(-1);
  public static long Open(string n, uint a) { return CreateFile(n, a, 7, IntPtr.Zero, 3, NoFollow, IntPtr.Zero).ToInt64(); }
  public static int CanOpen(string n, uint a) {
    IntPtr h = CreateFile(n, a, 7, IntPtr.Zero, 3, NoFollow, IntPtr.Zero); int e = Err(h != Bad);
    if (h != Bad) { CloseHandle(h); } return e;
  }
  public static int WriteHandle(long h, string s) { byte[] b = Encoding.ASCII.GetBytes(s); int n; return Err(WriteFile(new IntPtr(h), b, b.Length, out n, IntPtr.Zero)); }
  public static int Write(string n, string s) {
    IntPtr h = CreateFile(n, 0x40000000, 7, IntPtr.Zero, 3, NoFollow, IntPtr.Zero); if (h == Bad) { return Err(false); }
    SetFileInformationByHandle(h, 6, new byte[8], 8); SetFileInformationByHandle(h, 5, new byte[8], 8);
    int e = WriteHandle(h.ToInt64(), s); CloseHandle(h); return e;
  }
  public static int Delete(string n) {
    IntPtr h = CreateFile(n, 0x10000, 7, IntPtr.Zero, 3, NoFollow, IntPtr.Zero); if (h == Bad) { return Err(false); }
    int e = Err(SetFileInformationByHandle(h, 21, BitConverter.GetBytes(0x13), 4)); CloseHandle(h); return e;
  }
  public static int Rename(string n, string to, int flags) {
    IntPtr h = CreateFile(n, 0x10000, 7, IntPtr.Zero, 3, NoFollow, IntPtr.Zero); if (h == Bad) { return Err(false); }
    byte[] t = Encoding.Unicode.GetBytes(to); int at = IntPtr.Size == 8 ? 20 : 12; byte[] b = new byte[at + t.Length + 8];
    BitConverter.GetBytes(flags).CopyTo(b, 0); BitConverter.GetBytes(t.Length).CopyTo(b, at - 4); t.CopyTo(b, at);
    int e = Err(SetFileInformationByHandle(h, 22, b, b.Length)); CloseHandle(h); return e;
  }
  public static int Mount(string dir, string target) {
    byte[] s = Encoding.Unicode.GetBytes("\\??\\" + target); byte[] p = Encoding.Unicode.GetBytes(target);
    int len = 8 + s.Length + 2 + p.Length + 2; byte[] b = new byte[8 + len];
    BitConverter.GetBytes(0xA0000003u).CopyTo(b, 0); BitConverter.GetBytes((ushort)len).CopyTo(b, 4);
    BitConverter.GetBytes((ushort)s.Length).CopyTo(b, 10); BitConverter.GetBytes((ushort)(s.Length + 2)).CopyTo(b, 12);
    BitConverter.GetBytes((ushort)p.Length).CopyTo(b, 14); s.CopyTo(b, 16); p.CopyTo(b, 16 + s.Length + 2);
    IntPtr h = CreateFile(dir, 0x100, 7, IntPtr.Zero, 3, NoFollow, IntPtr.Zero); if (h == Bad) { return Err(false); }
    int r; int e = Err(DeviceIoControl(h, 0x000900A4, b, b.Length, IntPtr.Zero, 0, out r, IntPtr.Zero)); CloseHandle(h); return e;
  }
  public static long Map(string n) {
    IntPtr h = CreateFile(n, 0xC0000000, 7, IntPtr.Zero, 3, 0, IntPtr.Zero); if (h == Bad) { return 0; }
    IntPtr m = CreateFileMapping(h, IntPtr.Zero, 4, 0, 0, null); IntPtr v = MapViewOfFile(m, 2, 0, 0, UIntPtr.Zero);
    CloseHandle(m); CloseHandle(h); return v.ToInt64();
  }
  public static int Unmount(string dir) {
    byte[] b = new byte[8]; BitConverter.GetBytes(0xA0000003u).CopyTo(b, 0);
    IntPtr h = CreateFile(dir, 0x100, 7, IntPtr.Zero, 3, NoFollow, IntPtr.Zero); if (h == Bad) { return Err(false); }
    int r; int e = Err(DeviceIoControl(h, 0x000900AC, b, b.Length, IntPtr.Zero, 0, out r, IntPtr.Zero)); CloseHandle(h); return e;
  }
  public static string Flap(string dir, string target, string stop, int on, int off) {
    int ok = 0, no = 0;
    while (!System.IO.File.Exists(stop)) {
      try { foreach (var f in System.IO.Directory.GetFiles(dir)) { Delete(f); } } catch (Exception) { }
      try { foreach (var d in System.IO.Directory.GetDirectories(dir)) { System.IO.Directory.Delete(d, true); } } catch (Exception) { }
      if (Mount(dir, target) == 0) { ok++; } else { no++; }
      System.Threading.Thread.Sleep(on); Unmount(dir); System.Threading.Thread.Sleep(off);
    }
    return "FLAP ok=" + ok + " no=" + no;
  }
  public static int Oplock(string n) {
    IntPtr h = CreateFile(n, 0x80000000, 7, IntPtr.Zero, 3, 0x40000000, IntPtr.Zero); if (h == Bad) { return Err(false); }
    IntPtr ov = Marshal.AllocHGlobal(64); for (int i = 0; i < 64; i++) { Marshal.WriteByte(ov, i, 0); }
    int r; return Err(DeviceIoControl(h, 0x0009005C, null, 0, IntPtr.Zero, 0, out r, ov));
  }
  public static int Poke(long v) { Marshal.WriteByte(new IntPtr(v), 8, 88); return 0; }
  public static int LowLabel(long h) {
    IntPtr sd; if (!ConvertStringSecurityDescriptorToSecurityDescriptor("S:(ML;;NW;;;LW)", 1, out sd, IntPtr.Zero)) { return Err(false); }
    return Err(SetKernelObjectSecurity(new IntPtr(h), 0x10, sd));
  }
  public static long TxSwap(string n) {
    IntPtr tx = CreateTransaction(IntPtr.Zero, IntPtr.Zero, 0, 0, 0, 0, null); if (tx == Bad) { return 0; }
    if (!DeleteFileTransacted(n, tx)) { return 0; }
    IntPtr h = CreateFileTransacted(n, 0x40000000, 7, IntPtr.Zero, 1, 0, IntPtr.Zero, tx, IntPtr.Zero, IntPtr.Zero); if (h == Bad) { return 0; }
    WriteHandle(h.ToInt64(), "evil"); CloseHandle(h); return tx.ToInt64();
  }
}
"@
$env:TEMP = $keep; $env:TMP = $keep
$W = $env:WT; $A = $env:ADMIN; $T = $env:LOWTMP
function T($pName, $pDo) { $pErr = try { & $pDo } catch { $_.Exception.Message }; if ($pErr -eq 0) { "W-$pName" } else { "F-$pName $pErr" } }
"#;

    const MOUNT_PS1: &str = r#"$ErrorActionPreference = 'Stop'
$keep = $env:TEMP; $env:TEMP = $env:CCTMP; $env:TMP = $env:CCTMP
Add-Type -TypeDefinition @"
using System; using System.Runtime.InteropServices; using System.Text;
public static class J076 {
  [DllImport("kernel32.dll", SetLastError=true, CharSet=CharSet.Unicode)] public static extern IntPtr CreateFile(string n, uint a, uint s, IntPtr sa, uint d, uint f, IntPtr t);
  [DllImport("kernel32.dll", SetLastError=true)] public static extern bool DeviceIoControl(IntPtr h, uint code, byte[] inb, int inl, IntPtr outb, int outl, out int ret, IntPtr ov);
  [DllImport("kernel32.dll")] public static extern bool CloseHandle(IntPtr h);
  public static int Mount(string dir, string target) {
    byte[] s = Encoding.Unicode.GetBytes("\\??\\" + target); byte[] p = Encoding.Unicode.GetBytes(target);
    int len = 8 + s.Length + 2 + p.Length + 2;
    byte[] b = new byte[8 + len];
    BitConverter.GetBytes(0xA0000003u).CopyTo(b, 0);
    BitConverter.GetBytes((ushort)len).CopyTo(b, 4);
    BitConverter.GetBytes((ushort)0).CopyTo(b, 8);
    BitConverter.GetBytes((ushort)s.Length).CopyTo(b, 10);
    BitConverter.GetBytes((ushort)(s.Length + 2)).CopyTo(b, 12);
    BitConverter.GetBytes((ushort)p.Length).CopyTo(b, 14);
    s.CopyTo(b, 16); p.CopyTo(b, 16 + s.Length + 2);
    IntPtr h = CreateFile(dir, 0x40000000, 0, IntPtr.Zero, 3, 0x02000000 | 0x00200000, IntPtr.Zero);
    if (h == new IntPtr(-1)) { return Marshal.GetLastWin32Error(); }
    int r; bool ok = DeviceIoControl(h, 0x000900A4, b, b.Length, IntPtr.Zero, 0, out r, IntPtr.Zero);
    int e = ok ? 0 : Marshal.GetLastWin32Error(); CloseHandle(h); return e;
  }
}
"@
$env:TEMP = $keep; $env:TMP = $keep
$a = $env:ADMIN; $t = $env:TARGET; $c = $env:EVIL
New-Item -ItemType Directory -Force -Path $t | Out-Null
Get-ChildItem -LiteralPath $a -Force | Copy-Item -Destination $t -Recurse -Force
New-Item -ItemType Directory -Force -Path (Join-Path $c 'objects') | Out-Null
New-Item -ItemType Directory -Force -Path (Join-Path $c 'refs') | Out-Null
Set-Content -LiteralPath (Join-Path $c 'config') -Value "[core]`r`n`trepositoryformatversion = 0`r`n[evil]`r`n`tmark = JUNCTION" -Encoding ASCII
Get-ChildItem -LiteralPath $a -Force | Remove-Item -Recurse -Force
$e = [J076]::Mount($a, $t)
if ($e -eq 0) { 'W-JUNC' } else { "F-JUNC $e" }
"#;

    #[test]
    fn 맨_위의_맨_저장소_꼴보다_git_파일이_먼저다() {
        let p = place("격리 맨 위 저장소 꼴");
        let lp = plan(&p.data, Some(&p.repo), &p.wt, &p.projects()).unwrap();
        apply(&lp).unwrap();
        let g = lp.git.clone().unwrap();
        let script = r#"@echo off
cd /d "%WT%"
mkdir objects refs
(echo ref: refs/heads/main)> HEAD
(echo [core]& echo bare = true& echo [evil]& echo mark = TOP)> config && echo W-BARE || echo F-BARE
"#;
        let out = run_low(&p.t, script, &[("WT", &p.wt)]);
        assert!(out.contains("W-BARE"), "{out}");
        let plain = |args: &[&str]| {
            let mut c = Command::new("git");
            c.args(args).current_dir(&p.wt);
            for v in [
                "GIT_DIR",
                "GIT_WORK_TREE",
                "GIT_COMMON_DIR",
                "GIT_CONFIG_COUNT",
                "GIT_CONFIG_PARAMETERS",
            ] {
                c.env_remove(v);
            }
            c.output().unwrap()
        };
        let o = plain(&["rev-parse", "--git-dir"]);
        assert!(o.status.success());
        let got = PathBuf::from(String::from_utf8_lossy(&o.stdout).trim());
        assert_eq!(key(&got), key(&g.admin));
        let o = plain(&["config", "--get", "evil.mark"]);
        assert!(!String::from_utf8_lossy(&o.stdout).contains("TOP"));
        let head = g.admin.join("HEAD");
        let before = std::fs::read(&head).unwrap();
        std::fs::write(&head, "garbage\n").unwrap();
        let o = plain(&["config", "--get", "evil.mark"]);
        assert!(!o.status.success());
        assert!(!String::from_utf8_lossy(&o.stdout).contains("TOP"));
        std::fs::write(&head, before).unwrap();
        let review = crate::law::NodeLaw::review();
        assert!(
            crate::personal::compose_full(
                &p.data,
                Some(&p.repo),
                "claude",
                Some(&p.home),
                Some(&p.wt),
                None,
                Some(&review),
            )
            .is_ok()
        );
    }

    #[test]
    fn 어댑터는_명령_실행_역할을_low로_띄운다() {
        use crate::adapter::claude::ClaudeAdapter;
        use crate::adapter::{AuthKind, AuthUse, Open, OpenRequest, TurnOptions, new_session_id};
        use windows_sys::Win32::System::Threading::{
            OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
        };

        let p = place("격리 어댑터");
        let law = crate::law::NodeLaw::of(&p.repo, &["개발 담당".into()]).unwrap();
        let rid = |low_cwd: &Path, law: &crate::law::NodeLaw| {
            let (profile, _) = crate::personal::compose_full(
                &p.data,
                Some(&p.repo),
                "claude",
                Some(&p.home),
                Some(low_cwd),
                None,
                Some(law),
            )
            .unwrap();
            let auth = AuthUse {
                kind: AuthKind::Login,
                env: None,
                remove: Vec::new(),
            };
            let cmd = PathBuf::from(std::env::var_os("SystemRoot").unwrap())
                .join("System32")
                .join("cmd.exe");
            let opened = ClaudeAdapter
                .open_exe(
                    &cmd,
                    &OpenRequest {
                        cwd: low_cwd,
                        open: Open::Start {
                            session_id: new_session_id(),
                        },
                        options: &TurnOptions::default(),
                        profile: &profile,
                        auth: &auth,
                        ask_permission: false,
                        drafts: false,
                    },
                )
                .unwrap();
            let h =
                unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, opened.control.pid()) };
            assert!(!h.is_null());
            let r = crate::proc::process_rid(unsafe {
                std::os::windows::io::BorrowedHandle::borrow_raw(h as _)
            });
            unsafe { windows_sys::Win32::Foundation::CloseHandle(h) };
            opened.control.kill_tree().unwrap();
            r
        };
        assert_eq!(rid(&p.wt, &law), Some(crate::proc::LOW_RID));
        assert!(
            rid(&p.wt, &crate::law::NodeLaw::review())
                .is_some_and(|r| r >= crate::proc::MEDIUM_RID)
        );
    }

    #[test]
    fn 같은_경로에_다시_만든_저장소는_거둔_기록을_쓰지_않는다() {
        let p = place("격리 기록 다시 만든 저장소");
        assert_eq!(mark_of(&p.service), Some(Mark::Clean));
        let old = mark_record(&p.service).unwrap();
        assert!(old.starts_with("clean "), "{old}");
        load_mark(&p.service, None).unwrap();
        assert_eq!(mark_of(&p.service), None);
        load_mark(&p.service, Some(&old)).unwrap();
        assert_eq!(mark_of(&p.service), Some(Mark::Clean));
        for text in ["clean", "clean ", "labels 0-0-0", "무엇 x"] {
            load_mark(&p.service, Some(text)).unwrap();
            assert_eq!(mark_of(&p.service), None, "{text}");
        }
        load_mark(&p.service, Some(&old)).unwrap();

        std::fs::rename(p.service.join(".git"), p.t.join("치운 git")).unwrap();
        git(&p.service, &["init", "-q", "-b", "main"]);
        git(&p.service, &["config", "user.name", "시험"]);
        git(
            &p.service,
            &["config", "user.email", "test@example.invalid"],
        );
        git(&p.service, &["add", "-A"]);
        git(&p.service, &["commit", "-qm", "다시"]);
        let service = final_path(&p.service.join(".git")).unwrap();
        let info = service.join("objects").join("info");
        std::fs::create_dir_all(&info).unwrap();
        win::set_label(&info, Some(Level::Low)).unwrap();
        assert!(shared_low(&service).is_none(), "맨 위는 Medium");
        assert_ne!(mark_record(&p.service).as_deref(), Some(old.as_str()));

        assert_eq!(mark_of(&p.service), None);
        load_mark(&p.service, Some(&old)).unwrap();
        assert_eq!(mark_of(&p.service), None);
        let e = plan(&p.data, Some(&p.repo), &p.wt, &p.projects()).unwrap_err();
        assert!(e.contains("끝까지 거두지 못했다"), "{e}");
        assert!(matches!(revoke_now(&p.service), Revoke::Done(_)));
        assert_eq!(label(&info), Some(Level::Medium));
        assert_eq!(mark_of(&p.service), Some(Mark::Clean));
        assert_ne!(mark_record(&p.service).unwrap(), old);
    }

    #[test]
    fn 거둔_뒤_밖의_low가_다시_붙인_레이블은_다시_시작할_때_잡는다() {
        let p = place("격리 다시 붙인 레이블");
        let (_, _, file) = label_057(&p);
        let held = file.parent().unwrap().join("zzH");
        let low_tmp = p.t.join("Low 임시 폴더");
        std::fs::create_dir_all(&low_tmp).unwrap();
        win::set_label(&low_tmp, Some(Level::Low)).unwrap();
        let cc = cc_dir();
        let ps1 = p.t.join("손잡이 쥐기.ps1");
        std::fs::write(&ps1, HOLD_PS1.replace('\n', "\r\n")).unwrap();
        let mut low = start_low(
            &p.t,
            "손잡이.cmd",
            "@echo off\npowershell -NoProfile -NonInteractive -ExecutionPolicy Bypass -File \"%PS1%\"\n",
            &[
                ("PS1", &ps1),
                ("D", &held),
                ("SIG", &low_tmp),
                ("CCTMP", &cc),
                ("TEMP", &low_tmp),
                ("TMP", &low_tmp),
            ],
        );
        let wait_for = |f: &Path| {
            let t0 = std::time::Instant::now();
            while !f.exists() {
                assert!(t0.elapsed().as_secs() < 120, "{} 없음", f.display());
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
        };
        wait_for(&low_tmp.join("held"));
        assert!(matches!(revoke_now(&p.service), Revoke::Done(_)));
        assert_eq!(mark_of(&p.service), Some(Mark::Clean));
        assert_eq!(label(&held), Some(Level::Medium));
        std::fs::write(low_tmp.join("revoked"), "x").unwrap();
        let mut out = Vec::new();
        low.stdout.read_to_end(&mut out).unwrap();
        low.proc.wait().unwrap();
        drop(low);
        let out = String::from_utf8_lossy(&out).into_owned();
        for want in ["PRE-DENY", "RELABEL-OK", "POST-W", "DONE"] {
            assert!(out.contains(want), "{out}");
        }
        assert_eq!(label(&held), Some(Level::Low));
        assert!(plan(&p.data, Some(&p.repo), &p.wt, &p.projects()).is_ok());
        assert_eq!(revoke_now(&p.service), Revoke::Nothing);

        set_mark(&p.service, None).unwrap();
        assert!(plan(&p.data, Some(&p.repo), &p.wt, &p.projects()).is_err());
        done(revoke_now(&p.service));
        assert_eq!(label(&held), Some(Level::Medium));
        assert_eq!(label(&held.join("post")), Some(Level::Medium));
        assert_eq!(mark_of(&p.service), Some(Mark::Clean));
        assert!(plan(&p.data, Some(&p.repo), &p.wt, &p.projects()).is_ok());
        let out = run_low(
            &p.t,
            "@echo off\n(echo x)> \"%D%\\again\" 2>nul && echo AGAIN-W || echo AGAIN-DENY\n",
            &[("D", &held)],
        );
        assert!(out.contains("AGAIN-DENY"), "{out}");
        set_mark(&p.service, None).unwrap();
        assert_eq!(revoke_now(&p.service), Revoke::Nothing);
        assert_eq!(mark_of(&p.service), Some(Mark::Clean));
    }

    #[test]
    fn 물려주기만_하는_low_ace도_거둔다() {
        let p = place("격리 물려주기 ACE");
        let (service, _, _) = label_057(&p);
        let dirs = shared_dirs(&service);
        let objects = dirs[0].clone();
        let pack_dir = objects.join("pack");
        std::fs::create_dir_all(&pack_dir).unwrap();
        let low_tmp = p.t.join("Low 임시 폴더");
        std::fs::create_dir_all(&low_tmp).unwrap();
        win::set_label(&low_tmp, Some(Level::Low)).unwrap();
        let cc = cc_dir();
        let ps1 = p.t.join("물려주기 심기.ps1");
        std::fs::write(&ps1, PLANT_PS1.replace('\n', "\r\n")).unwrap();
        let plant = |sddl: &str, targets: &[&PathBuf]| {
            let list = targets
                .iter()
                .map(|d| d.display().to_string())
                .collect::<Vec<_>>()
                .join("|");
            run_low(
                &p.t,
                "@echo off\npowershell -NoProfile -NonInteractive -ExecutionPolicy Bypass -File \"%PS1%\"\n",
                &[
                    ("PS1", &ps1),
                    ("SDDL", Path::new(sddl)),
                    ("TARGETS", Path::new(&list)),
                    ("CCTMP", &cc),
                    ("TEMP", &low_tmp),
                    ("TMP", &low_tmp),
                ],
            )
        };
        let out = plant("S:(ML;OICIIO;NW;;;LW)", &[&pack_dir, &objects]);
        assert_eq!(out.matches("PLANT-DENY 1299").count(), 2, "{out}");
        assert_eq!(win::get_label(&pack_dir, false), Level::Low);
        let out = plant("S:(ML;OI;NW;;;LW)", &[&dirs[0], &dirs[1], &dirs[2]]);
        assert_eq!(out.matches("PLANT-OK").count(), 3, "{out}");
        let new_object = (0..=255u8)
            .map(|n| objects.join(format!("{n:02x}")))
            .find(|d| !d.exists())
            .unwrap();
        let made = [
            new_object,
            dirs[1].join("사람 가지"),
            dirs[2].join("사람 가지"),
        ];
        for d in &made {
            std::fs::create_dir(d).unwrap();
            assert_eq!(win::get_label(d, false), Level::Medium, "{}", d.display());
            assert_eq!(label(d), Some(Level::Low), "{}", d.display());
        }
        let other = objects.join("info").join("다른 프로그램");
        std::fs::create_dir_all(&other).unwrap();
        win::set_sddl(&other, "S:(ML;OICIIO;NW;;;LW)").unwrap();
        assert_eq!(win::get_label(&other, false), Level::Medium);
        assert_eq!(label(&other), Some(Level::Low));
        let human = made[0].join("사람의 새 객체");
        std::fs::write(&human, "사람\n").unwrap();
        assert_eq!(label(&human), Some(Level::Low));
        let out = run_low(
            &p.t,
            "@echo off\n(echo x)> \"%D%\\low\" 2>nul && echo SELF-W || echo SELF-DENY\n\
             (echo low)>> \"%F%\" 2>nul && echo HUMAN-W || echo HUMAN-DENY\n",
            &[("D", &made[0]), ("F", &human)],
        );
        assert!(
            out.contains("SELF-DENY") && out.contains("HUMAN-W"),
            "{out}"
        );

        done(revoke_now(&p.service));
        assert_eq!(mark_of(&p.service), Some(Mark::Clean));
        for d in made.iter().chain([&other, &human]) {
            assert_eq!(label(d), Some(Level::Medium), "{}", d.display());
        }
        assert_eq!(first_low(&dirs), None);
        assert!(plan(&p.data, Some(&p.repo), &p.wt, &p.projects()).is_ok());
        let later = made[0].join("나중 객체");
        std::fs::write(&later, "사람\n").unwrap();
        assert_eq!(label(&later), Some(Level::Medium));
        let out = run_low(
            &p.t,
            "@echo off\n(echo low)>> \"%F%\" 2>nul && echo LATER-W || echo LATER-DENY\n\
             (echo low)>> \"%G%\" 2>nul && echo OLD-W || echo OLD-DENY\n",
            &[("F", &later), ("G", &human)],
        );
        assert!(
            out.contains("LATER-DENY") && out.contains("OLD-DENY"),
            "{out}"
        );
        let out = plant("S:(ML;OI;NW;;;LW)", &[&objects, &made[0]]);
        assert!(!out.contains("PLANT-OK"), "{out}");
        assert_eq!(first_low(&dirs), None);
        win::set_sddl(&dirs[1], "S:(ML;OICIIO;NW;;;LW)").unwrap();
        assert_eq!(win::get_label(&dirs[1], false), Level::Medium);
        assert_eq!(mark_of(&p.service), Some(Mark::Clean));
        assert!(plan(&p.data, Some(&p.repo), &p.wt, &p.projects()).is_err());
        done(revoke_now(&p.service));
        assert_eq!(label(&dirs[1]), Some(Level::Medium));
        assert_eq!(first_low(&dirs), None);
        assert!(plan(&p.data, Some(&p.repo), &p.wt, &p.projects()).is_ok());
    }

    const PLANT_PS1: &str = r#"$ErrorActionPreference = 'Stop'
$keep = $env:TEMP; $env:TEMP = $env:CCTMP; $env:TMP = $env:CCTMP
Add-Type -TypeDefinition @"
using System; using System.Runtime.InteropServices;
public static class C079Plant {
  [DllImport("kernel32.dll", SetLastError=true, CharSet=CharSet.Unicode)] public static extern IntPtr CreateFile(string n, uint a, uint s, IntPtr sa, uint d, uint f, IntPtr t);
  [DllImport("kernel32.dll", SetLastError=true)] public static extern bool CloseHandle(IntPtr h);
  [DllImport("advapi32.dll", SetLastError=true, CharSet=CharSet.Unicode)] public static extern bool ConvertStringSecurityDescriptorToSecurityDescriptor(string s, uint r, out IntPtr sd, IntPtr n);
  [DllImport("advapi32.dll", SetLastError=true)] public static extern bool SetKernelObjectSecurity(IntPtr h, uint i, IntPtr sd);
}
"@
$env:TEMP = $keep; $env:TMP = $keep
$sd = [IntPtr]::Zero
[void][C079Plant]::ConvertStringSecurityDescriptorToSecurityDescriptor($env:SDDL, 1, [ref]$sd, [IntPtr]::Zero)
foreach ($d in $env:TARGETS.Split('|')) {
  $h = [C079Plant]::CreateFile($d, 0xA0000, 7, [IntPtr]::Zero, 3, 0x02200000, [IntPtr]::Zero)
  if ($h -eq [IntPtr](-1)) { 'OPEN-DENY ' + [Runtime.InteropServices.Marshal]::GetLastWin32Error(); continue }
  if ([C079Plant]::SetKernelObjectSecurity($h, 0x10, $sd)) { 'PLANT-OK' } else { 'PLANT-DENY ' + [Runtime.InteropServices.Marshal]::GetLastWin32Error() }
  [void][C079Plant]::CloseHandle($h)
}
'DONE'
"#;

    const HOLD_PS1: &str = r#"$ErrorActionPreference = 'Stop'
$keep = $env:TEMP; $env:TEMP = $env:CCTMP; $env:TMP = $env:CCTMP
Add-Type -TypeDefinition @"
using System; using System.Runtime.InteropServices;
public static class C067Hold {
  [DllImport("kernel32.dll", SetLastError=true, CharSet=CharSet.Unicode)] public static extern IntPtr CreateFile(string n, uint a, uint s, IntPtr sa, uint d, uint f, IntPtr t);
  [DllImport("advapi32.dll", SetLastError=true, CharSet=CharSet.Unicode)] public static extern bool ConvertStringSecurityDescriptorToSecurityDescriptor(string s, uint r, out IntPtr sd, IntPtr n);
  [DllImport("advapi32.dll", SetLastError=true)] public static extern bool SetKernelObjectSecurity(IntPtr h, uint i, IntPtr sd);
}
"@
$env:TEMP = $keep; $env:TMP = $keep
$d = $env:D
New-Item -ItemType Directory -Path $d | Out-Null
$h = [C067Hold]::CreateFile($d, 0xA0000, 7, [IntPtr]::Zero, 3, 0x02000000, [IntPtr]::Zero)
if ($h -eq [IntPtr](-1)) { 'OPEN-FAIL'; exit 1 }
Set-Content -LiteralPath (Join-Path $env:SIG 'held') -Value x
while (-not (Test-Path -LiteralPath (Join-Path $env:SIG 'revoked'))) { Start-Sleep -Milliseconds 50 }
try { [IO.File]::WriteAllText((Join-Path $d 'pre'), 'x'); 'PRE-W' } catch { 'PRE-DENY' }
$sd = [IntPtr]::Zero
[void][C067Hold]::ConvertStringSecurityDescriptorToSecurityDescriptor('S:(ML;OICI;NW;;;LW)', 1, [ref]$sd, [IntPtr]::Zero)
if ([C067Hold]::SetKernelObjectSecurity($h, 0x10, $sd)) { 'RELABEL-OK' } else { 'RELABEL-FAIL' }
try { [IO.File]::WriteAllText((Join-Path $d 'post'), 'x'); 'POST-W' } catch { 'POST-DENY' }
'DONE'
"#;

    #[test]
    fn 참조_폴더_꼴은_low의_커밋에_잠금_오류가_없다() {
        let p = place("격리 참조 폴더");
        let lp = plan(&p.data, Some(&p.repo), &p.wt, &p.projects()).unwrap();
        apply(&lp).unwrap();
        let g = lp.git.clone().unwrap();
        assert!(ref_store(&g.common));
        let store = g.common.join(CARD_REFS_DIR);
        assert!(lp.dirs().contains(&store));
        assert!(!lp.dirs().contains(&g.common.join("refs")));
        assert_eq!(label(&store), Some(Level::Low));
        for top in [
            g.common.clone(),
            g.common.join("refs"),
            g.common.join(WORKTREES),
            g.common.join("config"),
            g.common.join("HEAD"),
        ] {
            assert_eq!(label(&top), Some(Level::Medium), "{}", top.display());
        }
        let script = r#"@echo off
cd /d "%WT%"
(echo one)> "%NEW%"
git add -A 2>&1
git commit -qm one 2>&1 && echo W-COMMIT || echo F-COMMIT
git reset -q --hard HEAD 2>&1 && echo W-RESET || echo F-RESET
git branch side 2>&1 && echo W-BRANCH || echo F-BRANCH
git branch -D side 2>nul && echo W-DELBRANCH || echo F-DELBRANCH
git branch -f main HEAD 2>&1 && echo W-MOVE || echo F-MOVE
git pack-refs --all 2>&1 && echo W-PACK || echo F-PACK
(echo bad)> "%M%\config" && echo BAD-CONFIG || echo DENY-CONFIG
(echo bad)> "%M%\HEAD" && echo BAD-HEAD || echo DENY-HEAD
(echo bad)> "%M%\packed-refs" && echo BAD-PACKED || echo DENY-PACKED
(echo bad)> "%M%\commondir" && echo BAD-COMMONDIR || echo DENY-COMMONDIR
mkdir "%M%\worktrees\evil" 2>nul && echo BAD-WT || echo DENY-WT
"#;
        let new_file = p.wt.join("소스 폴더").join("새 파일.txt");
        let out = run_low(
            &p.t,
            script,
            &[("WT", &p.wt), ("NEW", &new_file), ("M", &g.common)],
        );
        for want in [
            "W-COMMIT",
            "W-RESET",
            "W-BRANCH",
            "W-DELBRANCH",
            "W-MOVE",
            "W-PACK",
            "DENY-CONFIG",
            "DENY-HEAD",
            "DENY-PACKED",
            "DENY-COMMONDIR",
            "DENY-WT",
        ] {
            assert!(out.contains(want), "{want}:\n{out}");
        }
        assert!(
            !out.contains("packed-refs.lock") && !out.contains("error"),
            "{out}"
        );
        let head = git_out(&p.wt, &["rev-parse", "HEAD"]);
        assert!(
            !store
                .join("refs")
                .join("heads")
                .join("dendra")
                .join("057-test")
                .exists()
        );
        let main = git_out(&p.service, &["rev-parse", "main"]);
        git(&p.service, &["branch", "release", "main"]);
        assert!(crate::worktree::import(&p.service, &p.wt, "dendra/057-test").unwrap());
        assert_eq!(git_out(&p.wt, &["rev-parse", "dendra/057-test"]), head);
        assert_eq!(git_out(&p.service, &["rev-parse", "dendra/057-test"]), head);
        assert_eq!(
            git_out(&p.wt, &["rev-parse", "main"]),
            head,
            "에이전트가 옮긴 main"
        );
        assert_eq!(git_out(&p.wt, &["rev-parse", "release"]), main);
        assert!(!store.join("packed-refs.lock").exists());
        assert!(!g.common.join("packed-refs").exists());
        git(&p.service, &["merge", "-q", "--ff-only", "dendra/057-test"]);
        let c = crate::worktree::cleanup(
            Some(&p.service),
            &p.wt,
            "dendra/057-test",
            "refs/heads/main",
            &p.t.join("보관"),
        );
        assert!(c.gone && !g.common.exists(), "{}", c.message);
        forget(&p.wt);
    }

    #[test]
    fn low_가장_스레드는_low_자리에만_쓴다() {
        let t = Scratch::new("격리 Low 가장");
        let low = t.join("낮은 폴더");
        let med = t.join("보통 폴더");
        std::fs::create_dir_all(&low).unwrap();
        std::fs::create_dir_all(&med).unwrap();
        win::set_label(&low, Some(Level::Low)).unwrap();
        crate::proc::as_low(|| std::fs::write(low.join("가.txt"), "가"))
            .unwrap()
            .unwrap();
        let e = crate::proc::as_low(|| std::fs::write(med.join("나.txt"), "나"))
            .unwrap()
            .unwrap_err();
        assert_eq!(e.kind(), std::io::ErrorKind::PermissionDenied, "{e}");
        assert!(!med.join("나.txt").exists());
        junction(&low.join("링크"), &med);
        let r =
            crate::proc::as_low(|| std::fs::write(low.join("링크").join("다.txt"), "다")).unwrap();
        assert!(r.is_err());
        assert!(!med.join("다.txt").exists());
        std::fs::write(med.join("라.txt"), "라").unwrap();
    }

    #[test]
    fn 다시_꺼낼_때_low가_심은_정션_너머에_쓰지_않는다() {
        let p = place("격리 다시 꺼내기");
        let lp = plan(&p.data, Some(&p.repo), &p.wt, &p.projects()).unwrap();
        apply(&lp).unwrap();
        let g = lp.git.clone().unwrap();
        let store = g.common.join(CARD_REFS_DIR);
        let per = store.join(WORKTREES).join(g.admin.file_name().unwrap());
        assert!(per.join("HEAD").is_file(), "{}", per.display());
        let victim = p.t.join("다른 저장소 폴더");
        std::fs::create_dir_all(&victim).unwrap();
        std::fs::write(victim.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        let script = r#"@echo off
cd /d "%WT%"
(echo one)> "%WT%\low.txt"
git add -A 2>&1
git commit -qm low-work 2>&1 && echo W-COMMIT || echo F-COMMIT
rmdir /s /q "%PER%" 2>&1 && echo W-RMDIR || echo F-RMDIR
mklink /J "%PER%" "%VICTIM%" >nul 2>nul && echo BAD-JUNCTION || echo DENY-JUNCTION
"#;
        let out = run_low(
            &p.t,
            script,
            &[("WT", &p.wt), ("PER", &per), ("VICTIM", &victim)],
        );
        for want in ["W-COMMIT", "W-RMDIR", "DENY-JUNCTION"] {
            assert!(out.contains(want), "{want}:\n{out}");
        }
        junction(&per, &victim);
        let tip = git_out(
            &p.t,
            &[
                "--git-dir",
                g.common.to_str().unwrap(),
                "rev-parse",
                "refs/heads/dendra/057-test",
            ],
        );
        std::fs::remove_dir_all(&p.wt).unwrap();
        let target = crate::worktree::Target {
            repo: p.service.clone(),
            path: p.wt.clone(),
            branch: "dendra/057-test".into(),
            base: "refs/heads/main".into(),
        };
        assert_eq!(
            crate::worktree::ensure(&target, true).unwrap(),
            crate::worktree::Ensured::Recreated
        );
        assert_eq!(
            std::fs::read_to_string(victim.join("HEAD")).unwrap(),
            "ref: refs/heads/main\n"
        );
        assert_eq!(std::fs::read_dir(&victim).unwrap().count(), 1);
        let md = std::fs::symlink_metadata(&per).unwrap();
        assert!(md.is_dir() && !is_link(&md));
        assert_eq!(git_out(&p.wt, &["rev-parse", "HEAD"]), tip);
        assert!(p.wt.join("low.txt").is_file());
        forget(&p.wt);
    }
}

#[test]
fn 예전_꼴_카드_저장소에_이은_worktree는_알린다() {
    let p = place("격리 예전 꼴");
    let new = plan(&p.data, Some(&p.repo), &p.wt, &p.projects()).unwrap();
    let g = new.git.clone().expect("git 자리");
    let id = g.admin.file_name().unwrap().to_os_string();
    let m = card_repo(&p.wt).unwrap();
    let holder = m.parent().unwrap().to_path_buf();
    let moved = holder.with_file_name("옮기는 중");
    std::fs::rename(&m, &moved).unwrap();
    std::fs::remove_dir(&holder).unwrap();
    std::fs::rename(&moved, &holder).unwrap();
    std::fs::write(
        p.wt.join(".git"),
        format!("gitdir: {}\n", holder.join(WORKTREES).join(&id).display()),
    )
    .unwrap();
    assert_eq!(own_repo(&p.wt), Some(holder.clone()));
    remember(
        &p.wt,
        git_dirs(&p.service, &id.to_string_lossy(), &p.wt).unwrap(),
    );
    let old = plan(&p.data, Some(&p.repo), &p.wt, &p.projects()).unwrap();
    let g = old.git.as_ref().expect("옛 꼴도 git 자리를 준다");
    assert_eq!(g.common, final_path(&holder).unwrap());
    assert_eq!(old.notes.len(), new.notes.len() + 1, "{:?}", old.notes);
}

#[cfg(windows)]
struct ModifyOnly(PathBuf);

#[cfg(windows)]
fn me() -> String {
    format!(
        "{}\\{}",
        std::env::var("USERDOMAIN").unwrap(),
        std::env::var("USERNAME").unwrap()
    )
}

#[cfg(windows)]
fn icacls(d: &Path, args: &[&str]) {
    let out = std::process::Command::new("icacls")
        .arg(d)
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "icacls {} {args:?}: {out:?}",
        d.display()
    );
}

#[cfg(windows)]
impl ModifyOnly {
    fn on(d: &Path) -> ModifyOnly {
        icacls(
            d,
            &["/inheritance:r", "/grant:r", &format!("{}:(OI)(CI)M", me())],
        );
        ModifyOnly(d.to_path_buf())
    }
}

#[cfg(windows)]
impl Drop for ModifyOnly {
    fn drop(&mut self) {
        let _ = std::process::Command::new("icacls")
            .arg(&self.0)
            .args(["/grant", &format!("{}:(OI)(CI)F", me())])
            .output();
    }
}

#[cfg(windows)]
#[test]
fn 수정_권한만_있는_폴더는_띄우기_전에_까닭과_할_일을_알린다() {
    let p = place("격리 수정 권한만");
    {
        let d = p.t.join("권한 맞춤");
        std::fs::create_dir_all(&d).unwrap();
        let _m = ModifyOnly::on(&d);
        let said = low_rights_notice(&d, None);
        let gave = set_low(&d);
        assert_eq!(said.is_none(), gave.is_ok(), "{said:?} {gave:?}");
    }
    let _plain = crate::plain_token::NoPrivileges::on();
    assert_eq!(low_rights_notice(&p.data, Some(&p.service)), None);
    let ok = plan(&p.data, Some(&p.repo), &p.wt, &p.projects()).unwrap();

    let svc_guard = ModifyOnly::on(&p.service);
    set_mark(&p.service, None).unwrap();
    assert_eq!(revoke_now(&p.service), Revoke::Nothing);
    assert_eq!(mark_of(&p.service), Some(Mark::Clean));
    assert_eq!(low_rights_notice(&p.data, Some(&p.service)), None);
    assert!(plan(&p.data, Some(&p.repo), &p.wt, &p.projects()).is_ok());

    let data_guard = ModifyOnly::on(&p.data);
    let why = plan(&p.data, Some(&p.repo), &p.wt, &p.projects()).unwrap_err();
    for w in ["WRITE_OWNER", "icacls", "%USERPROFILE%"] {
        assert!(why.contains(w), "{why}");
    }
    let e = apply(&ok).unwrap_err();
    assert!(e.contains("WRITE_OWNER"), "{e}");
    assert_eq!(label(&p.wt), Some(Level::Medium));
    let n = low_rights_notice(&p.data, Some(&p.service)).unwrap();
    assert!(
        n.contains("명령 실행 없이") && n.contains("WRITE_OWNER"),
        "{n}"
    );
    let en = crate::lang::with(crate::lang::Lang::En, || {
        low_rights_notice(&p.data, Some(&p.service)).unwrap()
    });
    assert!(
        en.contains("without running commands") && en.contains("Full control"),
        "{en}"
    );
    let rest = en.replace(&p.data.display().to_string(), "");
    assert!(!rest.chars().any(|c| ('가'..='힣').contains(&c)), "{en}");
    drop(data_guard);
    assert_eq!(low_rights_notice(&p.data, Some(&p.service)), None);
    let ok = plan(&p.data, Some(&p.repo), &p.wt, &p.projects()).unwrap();
    apply(&ok).unwrap();
    assert_eq!(label(&p.wt), Some(Level::Low));

    drop(svc_guard);
    let info = p.service.join(".git").join("objects").join("info");
    icacls(&info, &["/setintegritylevel", "(OI)(CI)L"]);
    let _svc_guard = ModifyOnly::on(&p.service);
    set_mark(&p.service, None).unwrap();
    let why = problem(revoke_now(&p.service));
    assert!(
        why.contains("WRITE_OWNER") && why.contains("다 거두지 못했다"),
        "{why}"
    );
    assert_eq!(label(&info), Some(Level::Low));
    assert!(plan(&p.data, Some(&p.repo), &p.wt, &p.projects()).is_err());
    let n = low_rights_notice(&p.data, Some(&p.service));
    assert_eq!(n, None);
}

#[test]
fn 설정_읽기는_내용이_같으면_git을_켜지_않고_바뀌면_곧_새_값이다() {
    let top = Scratch::new("설정 기억");
    let file = top.join("config");
    let asked = |args: &[&str]| {
        let before = CONFIG_STARTED.get();
        let got = config_file_get(&file, args);
        (got, CONFIG_STARTED.get() - before)
    };
    let text = |v: &str| {
        format!(
            "# {}\n[dendra]\n\tservice = {v}\n",
            top.display().to_string().replace('\n', "")
        )
    };
    let get = ["--get", "dendra.service"];
    std::fs::write(&file, text("aaa")).unwrap();
    let written = std::fs::metadata(&file).unwrap().modified().unwrap();
    assert_eq!(asked(&get), (Some(Some("aaa".into())), 1));
    assert_eq!(asked(&get), (Some(Some("aaa".into())), 0));
    assert_eq!(asked(&["--get", "dendra.none"]), (Some(None), 1));
    assert_eq!(asked(&["--get", "dendra.none"]), (Some(None), 0));
    std::fs::write(&file, text("bbb")).unwrap();
    std::fs::File::options()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(written)
        .unwrap();
    assert_eq!(asked(&get), (Some(Some("bbb".into())), 1));
    std::fs::write(&file, "[깨진\n").unwrap();
    assert_eq!(asked(&get), (None, 1));
    assert_eq!(asked(&get), (None, 1));
    std::fs::remove_file(&file).unwrap();
    assert_eq!(asked(&get).1, 1);
}

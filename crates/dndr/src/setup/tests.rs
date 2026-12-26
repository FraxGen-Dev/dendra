use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use super::win::{self, Value};
use super::*;

static N: AtomicU32 = AtomicU32::new(0);

struct Root {
    dir: PathBuf,
    reg: String,
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = win::unregister(&self.reg);
        crate::scratch::clean(&self.dir);
    }
}

fn root(name: &str) -> Root {
    let n = N.fetch_add(1, Ordering::SeqCst);
    let pid = std::process::id();
    let dir = std::env::temp_dir().join(format!("dendra 시험 설치 {name} {pid}-{n}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    Root {
        dir,
        reg: format!("{TEST_REG_PREFIX}{pid}-{n}"),
    }
}

struct Gone(PathBuf);

impl Drop for Gone {
    fn drop(&mut self) {
        crate::scratch::clean(&self.0);
    }
}

fn native(s: &str) -> PathBuf {
    PathBuf::from(dendra_core::paths::native(s))
}

fn unpacked(root: &Path) -> PathBuf {
    let src = root.join(native(r"받은 파일\Dendra (x64)"));
    std::fs::create_dir_all(&src).unwrap();
    for name in FILES {
        std::fs::write(src.join(name), format!("{name} 1판")).unwrap();
    }
    src
}

#[derive(Default)]
struct FakeAsk {
    proceed: bool,
    remove_data: bool,
    asked_data: RefCell<Vec<DataQuestion>>,
    done: Cell<bool>,
}

impl Ask for FakeAsk {
    fn proceed(&self) -> bool {
        self.proceed
    }
    fn remove_data(&self, q: &DataQuestion) -> bool {
        self.asked_data.borrow_mut().push(q.clone());
        self.remove_data
    }
    fn done(&self, _report: &Report) {
        self.done.set(true);
    }
}

fn nobody(_: &Path) -> Vec<(u32, String)> {
    Vec::new()
}

fn hooks<'a>(stop: &'a dyn Fn() -> Result<(), String>, default: Option<&Path>) -> Hooks<'a> {
    Hooks {
        stop_daemon: stop,
        others_running: &nobody,
        default_data_dir: default.map(Path::to_path_buf),
    }
}

fn ok() -> Result<(), String> {
    Ok(())
}

#[test]
fn 사용자_자리에_깔고_바로가기와_제거_항목을_만든다() {
    let r = root("깔기");
    let layout = Layout::under(&r.dir.join(native(r"사용자 폴더\홍 길동")), &r.reg);
    let src = unpacked(&r.dir);
    let stops = Cell::new(0);
    let stop = || {
        stops.set(stops.get() + 1);
        Ok(())
    };

    let done = install(&src, &layout, &stop).unwrap();
    assert_eq!(done.dir, layout.dir);
    assert_eq!(stops.get(), 0);
    for name in FILES {
        assert_eq!(
            std::fs::read_to_string(layout.dir.join(name)).unwrap(),
            format!("{name} 1판")
        );
        assert!(!layout.dir.join(format!("{name}.new")).exists());
    }
    for link in layout.links() {
        assert!(link.is_file(), "{}", link.display());
        assert_eq!(win::link_target(&link).unwrap(), layout.launcher());
    }
    let key = &layout.reg_key;
    let launcher = layout.launcher().display().to_string();
    assert_eq!(
        win::read_string(key, "DisplayName").as_deref(),
        Some("Dendra")
    );
    assert_eq!(
        win::read_string(key, "UninstallString").unwrap(),
        format!("\"{launcher}\" uninstall")
    );
    assert_eq!(
        win::read_string(key, "QuietUninstallString").unwrap(),
        format!("\"{launcher}\" uninstall --quiet")
    );
    assert_eq!(
        win::read_string(key, "DisplayIcon").unwrap(),
        format!("{launcher},0")
    );
    assert_eq!(
        win::read_string(key, "InstallLocation").unwrap(),
        layout.dir.display().to_string()
    );
    assert_eq!(
        win::read_string(key, "DisplayVersion").as_deref(),
        Some(dendra_daemon::VERSION)
    );
    assert!(entry(&layout).iter().all(|(n, v)| match v {
        Value::Str(s) if n.contains("Uninstall") =>
            s.contains("dendra.exe") && !s.contains("dndr.exe"),
        _ => true,
    }));

    for name in FILES {
        std::fs::write(src.join(name), format!("{name} 2판")).unwrap();
    }
    install(&src, &layout, &stop).unwrap();
    assert_eq!(stops.get(), 1);
    assert_eq!(
        std::fs::read_to_string(layout.dir.join("dndr.exe")).unwrap(),
        "dndr.exe 2판"
    );
    let err = install(&src, &layout, &|| Err("막힘".into())).unwrap_err();
    assert_eq!(err, "막힘");

    std::fs::remove_file(&layout.links()[1]).unwrap();
    install(&layout.dir, &layout, &|| panic!("끄지 않는다")).unwrap();
    assert!(layout.links()[1].is_file());
}

#[test]
fn 실행_파일이_빠진_묶음은_깔지_않는다() {
    let r = root("빠짐");
    let layout = Layout::under(&r.dir.join("사용자"), &r.reg);
    let src = unpacked(&r.dir);
    std::fs::remove_file(src.join("dendra.exe")).unwrap();
    let err = install(&src, &layout, &|| Ok(())).unwrap_err();
    assert!(err.contains("dendra.exe"), "{err}");
    assert!(!layout.dir.exists());
    assert_eq!(win::read_string(&layout.reg_key, "DisplayName"), None);
}

#[test]
fn 제거는_남는_것이_없고_데이터_폴더는_고른_대로다() {
    let r = root("지우기");
    let layout = Layout::under(&r.dir.join(native(r"사용자 폴더\홍 길동")), &r.reg);
    let src = unpacked(&r.dir);
    let data = r.dir.join(native(r"데이터 폴더\Dendra"));
    std::fs::create_dir_all(data.join("worktrees")).unwrap();
    std::fs::write(dendra_core::paths::db_path(&data), b"").unwrap();

    install(&src, &layout, &|| Ok(())).unwrap();
    let no = FakeAsk::default();
    let stops = Cell::new(0);
    let stop = || {
        stops.set(stops.get() + 1);
        Ok(())
    };
    assert!(
        uninstall(&layout, &data, &no, &hooks(&stop, None))
            .unwrap()
            .is_none()
    );
    assert_eq!(stops.get(), 0);
    assert!(layout.links().iter().all(|l| l.is_file()));
    assert!(win::read_string(&layout.reg_key, "DisplayName").is_some());

    let yes = FakeAsk {
        proceed: true,
        ..FakeAsk::default()
    };
    let blocked = || Err("막힘".to_string());
    assert!(uninstall(&layout, &data, &yes, &hooks(&blocked, None)).is_err());
    assert!(layout.launcher().is_file());

    let report = uninstall(&layout, &data, &yes, &hooks(&stop, Some(&data)))
        .unwrap()
        .unwrap();
    assert_eq!(stops.get(), 1);
    assert!(yes.done.get());
    assert_eq!(yes.asked_data.borrow().len(), 1);
    assert_eq!(yes.asked_data.borrow()[0].dir, data);
    assert_eq!(yes.asked_data.borrow()[0].not_default, None);
    assert!(report.data_found && !report.data_removed && !report.deferred);
    for link in layout.links() {
        assert!(!link.exists(), "{}", link.display());
    }
    assert_eq!(win::read_string(&layout.reg_key, "DisplayName"), None);
    assert!(!layout.dir.exists(), "{}", layout.dir.display());
    assert!(dendra_core::paths::db_path(&data).is_file());
    let text = report.text();
    assert!(text.contains("데이터 폴더는 남겼습니다"), "{text}");
    assert!(!text.contains("곧 지워집니다"), "{text}");

    install(&src, &layout, &|| Ok(())).unwrap();
    let repo = data.join("회사 지식");
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    std::fs::write(repo.join("README.md"), "회사").unwrap();
    std::fs::write(data.join("내 메모.txt"), "내 것").unwrap();
    let rm = FakeAsk {
        proceed: true,
        remove_data: true,
        ..FakeAsk::default()
    };
    let default = r.dir.join(native(r"기본 자리\Dendra"));
    let report = uninstall(&layout, &data, &rm, &hooks(&ok, Some(&default)))
        .unwrap()
        .unwrap();
    assert_eq!(rm.asked_data.borrow()[0].not_default, Some(default));
    assert!(report.data_removed);
    assert!(repo.join("README.md").is_file());
    assert!(data.join("내 메모.txt").is_file());
    assert!(!data.join("worktrees").exists());
    assert!(!dendra_core::paths::db_path(&data).exists());
    assert!(!layout.dir.exists());
    let text = report.text();
    assert!(text.contains("Dendra가 만든 것을 지웠습니다"), "{text}");
    assert!(
        text.contains("남김") && text.contains("회사 지식") && text.contains("내 메모.txt"),
        "{text}"
    );
}

#[test]
fn 설치_폴더의_다른_dendra가_돌면_아무것도_지우지_않고_닫으라고_한다() {
    let r = root("도는 중");
    let layout = Layout::under(&r.dir.join("사용자"), &r.reg);
    install(&unpacked(&r.dir), &layout, &|| Ok(())).unwrap();
    let data = r.dir.join("데이터");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(dendra_core::paths::db_path(&data), b"").unwrap();
    let yes = FakeAsk {
        proceed: true,
        remove_data: true,
        ..FakeAsk::default()
    };
    let running = |_: &Path| vec![(4242, "dndr.exe".to_string())];
    let h = Hooks {
        stop_daemon: &ok,
        others_running: &running,
        default_data_dir: None,
    };
    let err = uninstall(&layout, &data, &yes, &h).unwrap_err();
    assert!(err.contains("dndr.exe(pid 4242)"), "{err}");
    assert!(err.contains("닫은 뒤 다시 제거하십시오"), "{err}");
    assert!(!err.contains("제거했습니다"), "{err}");
    assert!(!yes.done.get());
    assert!(yes.asked_data.borrow().is_empty());
    assert!(layout.links().iter().all(|l| l.is_file()));
    assert!(FILES.iter().all(|n| layout.dir.join(n).is_file()));
    assert!(win::read_string(&layout.reg_key, "DisplayName").is_some());
    assert!(dendra_core::paths::db_path(&data).is_file());
}

#[test]
fn 설치_폴더에서_띄운_다른_dndr를_찾는다() {
    let r = root("다른 것 찾기 %i !x! (1)");
    let dir = r.dir.join(native(r"Programs\Dendra"));
    std::fs::create_dir_all(&dir).unwrap();
    let sys = PathBuf::from(std::env::var_os("SystemRoot").unwrap());
    let fake = dir.join("dndr.exe");
    std::fs::copy(sys.join(native(r"System32\PING.EXE")), &fake).unwrap();
    let other = r.dir.join("다른 폴더");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::copy(&fake, other.join("dndr.exe")).unwrap();
    struct Kill(Vec<std::process::Child>);
    impl Drop for Kill {
        fn drop(&mut self) {
            for c in &mut self.0 {
                let _ = c.kill();
                let _ = c.wait();
            }
        }
    }
    let spawn = |exe: &Path| {
        use std::os::windows::process::CommandExt as _;
        std::process::Command::new(exe)
            .args(["-n", "30", "127.0.0.1"])
            .stdout(std::process::Stdio::null())
            .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
            .spawn()
            .unwrap()
    };
    let kids = Kill(vec![spawn(&fake), spawn(&other.join("dndr.exe"))]);
    let found = win::others_running(&dir);
    assert_eq!(found, vec![(kids.0[0].id(), "dndr.exe".to_string())]);
    drop(kids);
    assert!(win::others_running(&r.dir).is_empty());
}

#[test]
fn 데이터_폴더가_아니면_묻지_않고_남긴다() {
    let r = root("데이터 없음");
    let layout = Layout::under(&r.dir.join("사용자"), &r.reg);
    install(&unpacked(&r.dir), &layout, &|| Ok(())).unwrap();
    let elsewhere = r.dir.join("다른 폴더");
    std::fs::create_dir_all(&elsewhere).unwrap();
    std::fs::write(elsewhere.join("중요.txt"), "x").unwrap();
    let rm = FakeAsk {
        proceed: true,
        remove_data: true,
        ..FakeAsk::default()
    };
    let report = uninstall(&layout, &elsewhere, &rm, &hooks(&ok, None))
        .unwrap()
        .unwrap();
    assert!(!report.data_found && !report.data_removed);
    assert!(rm.asked_data.borrow().is_empty());
    assert!(elsewhere.join("중요.txt").is_file());
}

#[test]
fn 묻는_글은_쉬운_한국어이고_기본은_남김이다() {
    let r = root("글");
    let layout = Layout::under(&r.dir.join("사용자"), &r.reg);
    let p = win::proceed_text(&layout);
    assert!(p.starts_with("Dendra를 이 PC에서 제거할까요?"), "{p}");
    assert!(p.contains("지식 저장소는 지우지 않습니다"), "{p}");
    let mut q = DataQuestion {
        dir: PathBuf::from(r"C:\Users\홍 길동\AppData\Local\Dendra"),
        knowledge: Some(PathBuf::from(r"D:\회사 지식")),
        not_default: None,
    };
    let d = win::data_text(&q);
    assert!(d.contains(r"C:\Users\홍 길동\AppData\Local\Dendra"), "{d}");
    assert!(d.contains(r"D:\회사 지식"), "{d}");
    assert!(d.contains("되돌릴 수 없습니다"), "{d}");
    assert!(d.contains("그 밖의 파일과 git 저장소는 남깁니다"), "{d}");
    assert!(!d.contains("기본 자리"), "{d}");
    assert!(d.ends_with("[아니요] 남깁니다(권장)"), "{d}");
    q.dir = PathBuf::from(r"D:\내 문서");
    q.not_default = Some(PathBuf::from(r"C:\Users\홍 길동\AppData\Local\Dendra"));
    let d2 = win::data_text(&q);
    assert!(
        d2.contains(r"기본 자리(C:\Users\홍 길동\AppData\Local\Dendra)가 아닙니다"),
        "{d2}"
    );
    for word in ["worktree", "daemon", "registry", "dndr"] {
        assert!(
            !p.contains(word) && !d.contains(word) && !d2.contains(word),
            "{word}"
        );
    }
}

#[test]
fn 시험용_레지스트리_키는_정해진_이름만_쓴다() {
    let r = root("키");
    assert!(r.reg.starts_with(TEST_REG_PREFIX));
    let layout = Layout::under(&r.dir, &r.reg);
    assert!(layout.reg_key.starts_with(TEST_REG_PREFIX));
    assert_ne!(layout.reg_key, UNINSTALL_KEY);
    win::register(
        &layout.reg_key,
        &[("X", Value::Dword(7)), ("Y", Value::Str("가 나".into()))],
    )
    .unwrap();
    assert_eq!(
        win::read_string(&layout.reg_key, "Y").as_deref(),
        Some("가 나")
    );
    win::unregister(&r.reg).unwrap();
    assert_eq!(win::read_string(&layout.reg_key, "Y"), None);
    win::unregister(&r.reg).unwrap();
}

#[test]
fn 실행_파일이_잡혀_있으면_끝난_뒤_지우고_제거_항목은_그_뒤에_지운다() {
    let r = root("나중에 a&b ^c (d) %OS% !x! %i %~fi 한글");
    let layout = Layout::under(&r.dir, &r.reg);
    install(&unpacked(&r.dir), &layout, &|| Ok(())).unwrap();
    let decoy = PathBuf::from(r.dir.to_string_lossy().replacen("%i", "1", 1))
        .join(native(r"Programs\Dendra"));
    assert_ne!(decoy, layout.dir);
    std::fs::create_dir_all(&decoy).unwrap();
    for name in FILES {
        std::fs::write(decoy.join(name), "남아야 한다").unwrap();
    }
    let _decoy_root = Gone(decoy.parent().unwrap().parent().unwrap().to_path_buf());
    let sibling = r.dir.join(native(r"Programs\dndr.exe"));
    std::fs::write(&sibling, "남아야 한다").unwrap();
    let held = {
        use std::os::windows::fs::OpenOptionsExt as _;
        std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1) // FILE_SHARE_READ
            .open(layout.dir.join("dndr.exe"))
            .unwrap()
    };
    let yes = FakeAsk {
        proceed: true,
        ..FakeAsk::default()
    };
    let report = uninstall(&layout, &r.dir.join("없는 데이터"), &yes, &hooks(&ok, None))
        .unwrap()
        .unwrap();
    assert!(report.deferred);
    assert!(report.text().contains("곧 지워집니다"), "{}", report.text());
    std::thread::sleep(Duration::from_millis(2500));
    assert!(
        layout.dir.join("dndr.exe").exists(),
        "잡혀 있는 동안은 남는다"
    );
    assert!(win::read_string(&layout.reg_key, "DisplayName").is_some());
    drop(held);
    let start = Instant::now();
    while (layout.dir.exists() || win::read_string(&layout.reg_key, "DisplayName").is_some())
        && start.elapsed() < Duration::from_secs(20)
    {
        std::thread::sleep(Duration::from_millis(200));
    }
    assert!(!layout.dir.exists(), "{}", layout.dir.display());
    assert_eq!(win::read_string(&layout.reg_key, "DisplayName"), None);
    assert_eq!(std::fs::read_to_string(&sibling).unwrap(), "남아야 한다");
    for name in FILES {
        assert_eq!(
            std::fs::read_to_string(decoy.join(name)).unwrap(),
            "남아야 한다"
        );
    }
}

#[test]
fn 사람이_넣은_파일이_있으면_설치_폴더는_남긴다() {
    let r = root("남은 파일");
    let layout = Layout::under(&r.dir.join("사용자"), &r.reg);
    install(&unpacked(&r.dir), &layout, &|| Ok(())).unwrap();
    std::fs::write(layout.dir.join("메모.txt"), "내 것").unwrap();
    let yes = FakeAsk {
        proceed: true,
        ..FakeAsk::default()
    };
    uninstall(&layout, &r.dir.join("없는 데이터"), &yes, &hooks(&ok, None))
        .unwrap()
        .unwrap();
    assert!(layout.dir.join("메모.txt").is_file());
    for name in FILES {
        assert!(!layout.dir.join(name).exists(), "{name}");
    }
}

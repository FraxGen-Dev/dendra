use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use dendra_core::adapter::{Adapter, OpenRequest, Opened, TurnOptions};
use dendra_core::isolate;
use dendra_core::store::Store;

use super::*;
use crate::transcript::Backup;

struct NoAgent;

impl Adapter for NoAgent {
    fn provider(&self) -> &'static str {
        "claude"
    }
    fn fixes_session_id(&self) -> bool {
        false
    }
    fn open(&self, _req: &OpenRequest<'_>) -> Result<Opened, String> {
        Err("가짜 띄우기 실패".into())
    }
}

fn init_repo(dir: &Path) {
    crate::scratch::git_repo(
        dir,
        Some("main"),
        &[
            ("user.name", "시험 사용자"),
            ("user.email", "test@example.invalid"),
        ],
        &[],
        "처음",
    );
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &to.join(e.file_name()));
        } else {
            std::fs::copy(e.path(), to.join(e.file_name())).unwrap();
        }
    }
}

struct Desk {
    data: PathBuf,
    root: crate::scratch::Scratch,
}

impl Desk {
    fn new(name: &str) -> Desk {
        let root = crate::scratch::Scratch::new(name);
        let know = root.join("지식 저장소");
        copy_dir(
            &Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("..")
                .join("..")
                .join("template")
                .join("ko"),
            &know,
        );
        init_repo(&know);
        let code = root.join("결제 서비스");
        std::fs::create_dir_all(code.join("안 폴더")).unwrap();
        std::fs::write(code.join("안 폴더").join("글.txt"), "결제\n").unwrap();
        init_repo(&code);
        let data = root.join("데몬 자료");
        std::fs::create_dir_all(&data).unwrap();
        let d = Desk { data, root };
        let s = d.start();
        for r in [
            Request::KnowledgeConnect {
                path: know.to_str().unwrap().into(),
                hr_plan: None,
                anyway: false,
            },
            Request::ServiceAdd {
                name: "결제".into(),
                repo: code.to_str().unwrap().into(),
            },
            Request::CardNew {
                title: "환불 오류".into(),
                service: Some("결제".into()),
                feature: None,
                role: None,
                conditions: vec!["조건".into()],
                body: None,
                requester: Some("요청한 사람".into()),
            },
        ] {
            ask(&s, r).unwrap();
        }
        d
    }

    fn start(&self) -> Sessions {
        Sessions::new(
            Store::open(&self.data.join("dendra.db")).unwrap(),
            Box::new(NoAgent),
            Backup::new(self.data.join("transcripts")),
        )
        .with_worktrees(self.data.join("worktrees"))
        .with_data(self.data.clone())
        .with_user_home(dendra_core::personal::scan::Home::at(
            &self.root.join("홈 폴더"),
        ))
    }
}

fn ask(s: &Sessions, r: Request) -> Result<Response, String> {
    match handle(&r, s) {
        Response::Error { message } => Err(message),
        r => Ok(r),
    }
}

fn open_card(s: &Sessions) -> Result<Node, String> {
    match ask(
        s,
        Request::CardSession {
            number: 1,
            cwd: None,
        },
    )? {
        Response::CardSession { node, .. } => Ok(*node),
        r => panic!("{r:?}"),
    }
}

fn open_review(s: &Sessions) -> Result<Node, String> {
    match ask(
        s,
        Request::CardReview {
            number: 1,
            fresh: true,
            role: None,
        },
    )? {
        Response::CardSession { node, .. } => Ok(*node),
        r => panic!("{r:?}"),
    }
}

fn relabel_low(d: &Path) {
    let out = std::process::Command::new("icacls")
        .arg(d)
        .args(["/setintegritylevel", "(OI)(CI)L"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
}

const FLAP: &str = r#"
$ErrorActionPreference = 'Stop'
$keep = $env:TEMP; $env:TEMP = $env:CCTMP; $env:TMP = $env:CCTMP
Add-Type -TypeDefinition @"
using System; using System.IO; using System.Runtime.InteropServices; using System.Text;
public static class F {
  [DllImport("kernel32.dll", SetLastError=true, CharSet=CharSet.Unicode)] static extern IntPtr CreateFile(string n, uint a, uint s, IntPtr sa, uint d, uint f, IntPtr t);
  [DllImport("kernel32.dll", SetLastError=true)] static extern bool DeviceIoControl(IntPtr h, uint code, byte[] inb, int inl, IntPtr outb, int outl, out int ret, IntPtr ov);
  [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr h);
  static bool Ctl(string dir, uint code, byte[] b) {
    IntPtr h = CreateFile(dir, 0x100, 7, IntPtr.Zero, 3, 0x02200000, IntPtr.Zero); if (h == new IntPtr(-1)) { return false; }
    int r; bool ok = DeviceIoControl(h, code, b, b.Length, IntPtr.Zero, 0, out r, IntPtr.Zero); CloseHandle(h); return ok;
  }
  public static string Run(string dir, string to, string stop) {
    byte[] s = Encoding.Unicode.GetBytes("\\??\\" + to); byte[] p = Encoding.Unicode.GetBytes(to);
    int len = 8 + s.Length + 2 + p.Length + 2; byte[] b = new byte[8 + len];
    BitConverter.GetBytes(0xA0000003u).CopyTo(b, 0); BitConverter.GetBytes((ushort)len).CopyTo(b, 4);
    BitConverter.GetBytes((ushort)s.Length).CopyTo(b, 10); BitConverter.GetBytes((ushort)(s.Length + 2)).CopyTo(b, 12);
    BitConverter.GetBytes((ushort)p.Length).CopyTo(b, 14); s.CopyTo(b, 16); p.CopyTo(b, 16 + s.Length + 2);
    byte[] u = new byte[8]; BitConverter.GetBytes(0xA0000003u).CopyTo(u, 0);
    int on = 0;
    var t = System.Diagnostics.Stopwatch.StartNew();
    while (!File.Exists(stop) && t.Elapsed.TotalSeconds < 120) {
      try { foreach (var f in Directory.GetFiles(dir)) { File.Delete(f); } } catch (Exception) { }
      try { foreach (var d in Directory.GetDirectories(dir)) { Directory.Delete(d, true); } } catch (Exception) { }
      if (Ctl(dir, 0x000900A4, b)) { on++; }
      System.Threading.Thread.Sleep(25); Ctl(dir, 0x000900AC, u); System.Threading.Thread.Sleep(60);
    }
    return "ON=" + on + ".";
  }
}
"@
$env:TEMP = $keep; $env:TMP = $keep
Set-Location -LiteralPath $env:LOWTMP
$evil = Join-Path $env:LOWTMP 'evil'
New-Item -ItemType Directory -Force -Path $evil | Out-Null
Set-Content -LiteralPath (Join-Path $env:LOWTMP 'READY') -Value '' -Encoding ASCII
"LOW=$([bool]((& "$env:SystemRoot\System32\whoami.exe" /groups) -match 'S-1-16-4096'))"
[F]::Run($env:WT, $evil, (Join-Path $env:LOWTMP 'GO'))
"#;

#[test]
fn 카드를_열고_검토를_시작해도_정션_너머를_적지_않는다() {
    use std::io::Read;
    let d = Desk::new("카드 열기 정션");
    let s = d.start();
    let card = open_card(&s).unwrap();
    let wt = PathBuf::from(card.worktree.clone().unwrap());
    assert!(isolate::card_place(&d.data, &wt));
    assert!(std::fs::remove_file(wt.join(".git")).is_err());
    assert!(std::fs::rename(&wt, d.root.join("옮김")).is_err());
    let g = isolate::trusted(&wt).unwrap().1;
    relabel_low(&wt);
    relabel_low(&g.admin);
    let mv = |to: &str| {
        let r = Request::CardMove {
            number: 1,
            to: to.into(),
            by: None,
            reason: None,
            waiting: None,
        };
        ask(&s, r).unwrap();
    };
    mv("진행");
    let check = Request::CardCheck {
        number: 1,
        index: 1,
        undo: false,
        seen: None,
        by: None,
    };
    ask(&s, check).unwrap();
    mv("검토");

    let low_tmp = d.root.join("Low 임시 폴더");
    std::fs::create_dir_all(&low_tmp).unwrap();
    relabel_low(&low_tmp);
    let cc = crate::scratch::ascii();
    relabel_low(&cc);
    let ps1 = d.root.join("켰다 껐다.ps1");
    std::fs::write(&ps1, format!("\u{feff}{FLAP}").replace('\n', "\r\n")).unwrap();
    let exe = low_tmp.join("cmd.exe");
    std::fs::copy(std::env::var_os("ComSpec").unwrap(), &exe).unwrap();
    let bat = d.root.join("켰다 껐다.cmd");
    std::fs::write(
        &bat,
        "@powershell -NoProfile -NonInteractive -ExecutionPolicy Bypass -File \"%PS1%\"\r\n",
    )
    .unwrap();
    let mut l = std::process::Command::new(&exe)
        .args(["/d", "/c"])
        .arg(&bat)
        .env("PS1", &ps1)
        .env("WT", &wt)
        .env("LOWTMP", &low_tmp)
        .env("CCTMP", &cc.0)
        .env("TEMP", &low_tmp)
        .env("TMP", &low_tmp)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let until = Instant::now() + Duration::from_secs(90);
    while !low_tmp.join("READY").exists() {
        assert!(Instant::now() < until, "Low가 준비되지 않았다");
        std::thread::sleep(Duration::from_millis(50));
    }

    let know = paths::final_path(&d.root.join("지식 저장소")).unwrap();
    let mut seen = [0u32; 3];
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(40)
        || (seen.contains(&0) && start.elapsed() < Duration::from_secs(110))
    {
        isolate::forget(&wt);
        if isolate::label(&wt) == Some(isolate::Level::Medium) {
            relabel_low(&wt);
        }
        std::thread::sleep(Duration::from_millis(100));
        match open_card(&s) {
            Ok(n) => {
                assert_eq!(n.worktree.as_deref(), wt.to_str());
                seen[0] += 1;
            }
            Err(_) => seen[2] += 1,
        }
        match open_review(&s) {
            Ok(n) => {
                let at = PathBuf::from(n.cwd.unwrap());
                assert!(at == wt || at == know, "{}", at.display());
                seen[1] += u32::from(at == wt);
            }
            Err(_) => seen[2] += 1,
        }
        for w in s.store().worktrees().unwrap() {
            assert_eq!(Path::new(&w.path), wt);
        }
    }
    std::fs::write(low_tmp.join("GO"), "").unwrap();
    let mut out = Vec::new();
    l.stdout.take().unwrap().read_to_end(&mut out).unwrap();
    l.wait().unwrap();
    let out = String::from_utf8_lossy(&out).into_owned();
    eprintln!(
        "카드 {}, 검토 {}, 거절 {}, {out}",
        seen[0], seen[1], seen[2]
    );
    assert!(out.contains("LOW=True"), "{out}");
    assert!(out.contains("ON=") && !out.contains("ON=0."), "{out}");
    assert!(seen.iter().all(|n| *n > 0), "{seen:?}");
}

#[test]
fn 카드_자리_밖으로_적힌_기록은_쓰지_않고_알린다() {
    let d = Desk::new("자리 밖 기록");
    let far = d.root.join("정션 너머");
    std::fs::create_dir_all(&far).unwrap();
    let far = paths::final_path(&far).unwrap();
    let (id, wt) = {
        let s = d.start();
        let n = open_card(&s).unwrap();
        let mut w = s.store().worktree(n.id).unwrap().unwrap();
        let wt = PathBuf::from(&w.path);
        w.path = far.to_str().unwrap().into();
        s.store().put_worktree(&w).unwrap();
        (n.id, wt)
    };
    let s = d.start();
    let said = |s: &Sessions| {
        s.notices()
            .iter()
            .any(|n| n.contains("카드 자리 밖이라 쓰지 않습니다"))
    };
    assert!(said(&s));
    let free = s
        .store()
        .add_node(&NewNode {
            parent_id: None,
            kind: "card".into(),
            title: "그 폴더의 세션".into(),
        })
        .unwrap();
    assert!(s.start(free.id, far.to_str().unwrap()).is_err());
    s.store()
        .attach_session(free.id, "claude", "s-1", far.to_str().unwrap())
        .unwrap();
    let send = |s: &Sessions| {
        s.send(free.id, "안녕", &TurnOptions::default())
            .unwrap_err()
    };
    let e = send(&s);
    assert!(e.contains("카드 자리 밖의 폴더"), "{e}");

    open_card(&s).unwrap();
    let w = s.store().worktree(id).unwrap().unwrap();
    assert_eq!(Path::new(&w.path), wt);
    drop(s);
    let s = d.start();
    assert!(!said(&s));
    let e = send(&s);
    assert!(e.contains("카드 자리 밖의 폴더"), "{e}");
}

#[test]
fn 여러_기록이_자리_밖이면_한_번에_되돌리는_길과_알린다() {
    let d = Desk::new("자리 밖 여럿");
    let far = d.root.join(r"옮긴 데이터\옮긴 자리");
    std::fs::create_dir_all(far.join("가")).unwrap();
    std::fs::create_dir_all(far.join("나")).unwrap();
    let far = paths::final_path(&far).unwrap();
    let (other, wt) = {
        let s = d.start();
        let n = open_card(&s).unwrap();
        let mut w = s.store().worktree(n.id).unwrap().unwrap();
        let wt = PathBuf::from(&w.path);
        w.path = far.join("가").to_str().unwrap().into();
        s.store().put_worktree(&w).unwrap();
        let other = s
            .store()
            .add_node(&NewNode {
                parent_id: None,
                kind: "card".into(),
                title: "다른 카드".into(),
            })
            .unwrap();
        w.node_id = other.id;
        w.path = far.join("나").to_str().unwrap().into();
        s.store().put_worktree(&w).unwrap();
        (other, wt)
    };
    let s = d.start();
    let said: Vec<String> = s
        .notices()
        .iter()
        .filter(|n| n.contains("카드 자리 밖이라 쓰지 않습니다"))
        .cloned()
        .collect();
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(said[0].contains("2개"), "{}", said[0]);
    assert!(
        said[0].contains("데이터 폴더를 옮겼다면 원래 자리로 되돌리고"),
        "{}",
        said[0]
    );
    s.store()
        .attach_session(other.id, "claude", "s-2", far.join("나").to_str().unwrap())
        .unwrap();
    let e = s
        .send(other.id, "안녕", &TurnOptions::default())
        .unwrap_err();
    assert!(e.contains("데이터 폴더를 옮겼다면"), "{e}");
    drop(s);
    isolate::forget(&wt);
}

use std::net::{Ipv4Addr, Ipv6Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use dendra_core::proto::ShotSpec;
use dendra_core::reading::Scope;

use super::*;
use crate::scratch::Scratch;

struct Place {
    tmp: Scratch,
    work: PathBuf,
    scope: Scope,
    browser: PathBuf,
}

fn place() -> Option<Place> {
    let Some(browser) = browser() else {
        eprintln!("건너뜀: 이 PC에 Edge나 Chrome이 없다");
        return None;
    };
    let tmp = Scratch::new("화면 찍기");
    std::fs::create_dir_all(tmp.path().join("작업 폴더")).unwrap();
    std::fs::create_dir_all(tmp.path().join("자료")).unwrap();
    let work = dendra_core::paths::final_path(&tmp.path().join("작업 폴더")).unwrap();
    let data = dendra_core::paths::final_path(&tmp.path().join("자료")).unwrap();
    let scope = Scope {
        work: Some(work.clone()),
        data: Some(data),
        ..Scope::default()
    };
    Some(Place {
        tmp,
        work,
        scope,
        browser,
    })
}

impl Place {
    fn put(&self, name: &str, text: &str) {
        let at = self.work.join(name);
        std::fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::fs::write(at, text).unwrap();
    }

    fn shoot(&self, file: &str, script: Option<&str>, guard: Guard) -> Result<Shots, String> {
        let spec = ShotSpec {
            file: file.into(),
            sizes: vec![(390, 640)],
            wait: 300,
            script: script.map(String::from),
        };
        shoot(
            &self.browser,
            &self.scope,
            &self.work,
            &self.tmp.path().join("자료").join("shots"),
            &spec,
            guard,
        )
    }

    fn png(&self, file: &str, guard: Guard) -> (Vec<u8>, Vec<String>) {
        let s = self.shoot(file, None, guard).unwrap();
        (std::fs::read(&s.files[0].2).unwrap(), s.notes)
    }
}

const BARE: Guard = Guard {
    csp: false,
    walls: true,
    virtual_time: true,
};
const OPEN: Guard = Guard {
    csp: false,
    walls: false,
    virtual_time: true,
};

fn size_of_png(png: &[u8]) -> (u32, u32) {
    assert_eq!(&png[1..4], b"PNG");
    let at = |i: usize| u32::from_be_bytes(png[i..i + 4].try_into().unwrap());
    (at(16), at(20))
}

fn server() -> (u16, Arc<AtomicUsize>) {
    let hits = Arc::new(AtomicUsize::new(0));
    let v4 = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let port = v4.local_addr().unwrap().port();
    let mut all = vec![v4];
    all.extend(TcpListener::bind((Ipv6Addr::LOCALHOST, port)));
    for l in all {
        let hits = hits.clone();
        std::thread::spawn(move || {
            for s in l.incoming().flatten() {
                hits.fetch_add(1, Ordering::SeqCst);
                drop(s);
            }
        });
    }
    (port, hits)
}

#[test]
fn 누른_뒤의_화면과_쪽의_오류를_돌려준다() {
    let Some(p) = place() else { return };
    p.put(
        "게임 하나.html",
        "<!doctype html><meta charset=utf-8><body style='margin:0'><button id=b>누르기</button><img src='없는 그림.png'>\
         <script>b.onclick=()=>{document.body.style.background='green'};console.error('시작 '+innerWidth+'x'+innerHeight)</script>",
    );
    p.put(
        "누르기.js",
        "document.getElementById('b').click(); nothing();",
    );
    let before = p.shoot("게임 하나.html", None, Guard::default()).unwrap();
    let after = p
        .shoot("게임 하나.html", Some("누르기.js"), Guard::default())
        .unwrap();
    let a = std::fs::read(&before.files[0].2).unwrap();
    let b = std::fs::read(&after.files[0].2).unwrap();
    assert_eq!(size_of_png(&a), (390, 640));
    assert_ne!(a, b, "누른 뒤 화면이 같다");
    let notes = after.notes.join("\n");
    assert!(notes.contains("console.error: 시작 390x640"), "{notes}");
    assert!(notes.contains("없는 그림.png"), "{notes}");
    assert!(notes.contains("nothing"), "{notes}");
    assert!(!notes.contains(&*p.tmp.path().to_string_lossy()), "{notes}");
}

#[test]
fn 다른_서버와_바깥에_닿지_못한다() {
    let Some(p) = place() else { return };
    let (port, hits) = server();
    p.put(
        "net.html",
        &format!(
            "<!doctype html><meta charset=utf-8><link rel=preconnect href='http://127.0.0.1:{port}'>\
             <link rel=prefetch href='http://127.0.0.1:{port}/p'><img src='http://127.0.0.1:{port}/i'>\
             <img src='http://localhost:{port}/l'><img src='http://[::1]:{port}/6'><img src='http://example.com/x.png'>\
             <img src='http://2130706433:{port}/n'><iframe src='http://127.0.0.1:{port}/f'></iframe>\
             <script src='http://127.0.0.1:{port}/s'></script><script>\
             fetch('http://127.0.0.1:{port}/a').catch(()=>{{}});fetch('https://127.0.0.1:{port}/t').catch(()=>{{}});\
             new WebSocket('ws://127.0.0.1:{port}/w');new WebSocket('wss://localhost:{port}/w');\
             navigator.sendBeacon('http://127.0.0.1:{port}/b','x');new EventSource('http://127.0.0.1:{port}/e');\
             const w=window.open('http://127.0.0.1:{port}/o');console.error('창 '+(w?'열림':'없음'));\
             const t=Date.now();while(Date.now()-t<1500);</script>"
        ),
    );
    let s = p.shoot("net.html", None, Guard::default()).unwrap();
    assert_eq!(hits.load(Ordering::SeqCst), 0, "{:?}", s.notes);
    assert!(
        s.notes.iter().any(|n| n.contains("창 없음")),
        "{:?}",
        s.notes
    );
    let s = p.shoot("net.html", None, BARE).unwrap();
    assert_eq!(hits.load(Ordering::SeqCst), 0, "프록시만: {:?}", s.notes);
    assert!(
        s.notes.iter().any(|n| n.contains("바깥 주소는 막았습니다")),
        "{:?}",
        s.notes
    );
    p.shoot("net.html", None, OPEN).unwrap();
    assert!(hits.load(Ordering::SeqCst) > 0, "막지 않으면 닿아야 한다");
}

#[test]
fn webrtc가_udp를_열지_못한다() {
    let Some(p) = place() else { return };
    let (t, hits) = server();
    p.put(
        "rtc.html",
        &format!(
            "<!doctype html><meta charset=utf-8><script>\
             const c=new RTCPeerConnection({{iceServers:[{{urls:'turn:127.0.0.1:{t}?transport=tcp',username:'a',credential:'b'}}]}});\
             c.onicecandidate=e=>{{if(e.candidate)console.error('후보 '+(/ udp /i.test(e.candidate.candidate)?'udp':'tcp'))}};\
             c.createDataChannel('d');c.createOffer().then(o=>c.setLocalDescription(o)).then(()=>console.error('준비'))</script>"
        ),
    );
    let ask = |walls, csp| {
        let guard = Guard {
            csp,
            walls,
            virtual_time: false,
        };
        let mut notes = String::new();
        for _ in 0..4 {
            notes += &p.shoot("rtc.html", None, guard).unwrap().notes.join(" ");
            if notes.contains("준비") {
                break;
            }
        }
        eprintln!(
            "webrtc {guard:?}: {notes} / TCP {}",
            hits.load(Ordering::SeqCst)
        );
        assert!(notes.contains("준비"), "쪽이 돌지 않았다: {notes}");
        notes
    };
    for csp in [true, false] {
        let notes = ask(true, csp);
        assert!(!notes.contains("후보"), "{notes}");
        assert_eq!(hits.load(Ordering::SeqCst), 0);
    }
    let notes = ask(false, false);
    assert!(
        notes.contains("후보 udp"),
        "막지 않으면 UDP 후보가 있어야 한다: {notes}"
    );
    hits.store(0, Ordering::SeqCst);
    let _ = p.shoot("rtc.html", None, Guard::default());
    assert_eq!(hits.load(Ordering::SeqCst), 0);
}

#[test]
fn webtransport는_쪽에_없다() {
    let Some(p) = place() else { return };
    p.put(
        "wt.html",
        "<!doctype html><meta charset=utf-8><script>console.error('WT '+typeof WebTransport+' '+isSecureContext)</script>",
    );
    for guard in [Guard::default(), OPEN] {
        let notes = p.shoot("wt.html", None, guard).unwrap().notes.join(" ");
        assert!(notes.contains("WT undefined false"), "{notes}");
    }
}

#[test]
fn file_주소로_밖의_파일을_그림에_담지_못한다() {
    let Some(p) = place() else { return };
    let secret = p.tmp.path().join("secret.html");
    let url = format!(
        "file:///{}",
        secret
            .to_string_lossy()
            .replace('\\', "/")
            .replace(' ', "%20")
    );
    let red = "<body style='background:red'>AAAA";
    let blue = "<body style='background:blue'>BBBB";
    p.put(
        "frame.html",
        &format!(
            "<!doctype html><body style='margin:0'><iframe src='{url}' style='width:300px;height:200px'></iframe>\
             <object data='{url}' style='width:300px;height:100px'></object><img src='{url}'>\
             <iframe src='view-source:{url}'></iframe>"
        ),
    );
    p.put(
        "go.html",
        &format!(
            "<!doctype html><body>here<script>top.location='{url}';location.href='{url}'</script>"
        ),
    );
    for page in ["frame.html", "go.html"] {
        for guard in [Guard::default(), BARE] {
            std::fs::write(&secret, red).unwrap();
            let a = p.png(page, guard).0;
            std::fs::write(&secret, blue).unwrap();
            assert_eq!(a, p.png(page, guard).0, "{page} {guard:?}");
        }
    }
    p.put("inner.html", red);
    p.put(
        "own.html",
        "<!doctype html><body><iframe src='inner.html'></iframe>",
    );
    let a = p.png("own.html", Guard::default()).0;
    p.put("inner.html", blue);
    assert_ne!(a, p.png("own.html", Guard::default()).0);
}

#[test]
fn 작업_폴더_밖과_비밀_파일과_링크는_주지_않는다() {
    let Some(p) = place() else { return };
    let outside = p.tmp.path().join("밖");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("s.txt"), "TOPSECRET").unwrap();
    std::fs::write(p.tmp.path().join("up.txt"), "TOPSECRET").unwrap();
    p.put(".env", "TOPSECRET");
    p.put(".git/config", "TOPSECRET");
    p.put("내 비밀번호.txt", "TOPSECRET");
    p.put("real/a.txt", "ok");
    std::fs::hard_link(outside.join("s.txt"), p.work.join("hard.txt")).unwrap();
    for (link, to) in [
        ("junction", outside.clone()),
        ("inner", p.work.join("real")),
    ] {
        assert!(
            std::process::Command::new("cmd")
                .args(["/c", "mklink", "/J"])
                .arg(p.work.join(link))
                .arg(to)
                .output()
                .unwrap()
                .status
                .success()
        );
    }
    let asked = [
        "../up.txt",
        "%2e%2e%2fup.txt",
        "..%5cup.txt",
        ".env",
        ".git/config",
        "%2egit/config",
        "내 비밀번호.txt",
        "junction/s.txt",
        "inner/a.txt",
        "hard.txt",
        ".env::$DATA",
        "C%3A/Windows/win.ini",
    ];
    let list: Vec<String> = asked.iter().map(|a| format!("'{a}'")).collect();
    p.put(
        "ask.html",
        &format!(
            "<!doctype html><meta charset=utf-8><script>(async()=>{{let out=[];for(const u of [{}]){{\
             try{{const r=await fetch(u);const t=await r.text();out.push(r.status+(t.includes('TOPSECRET')||t==='ok'?'!':''))}}\
             catch(e){{out.push('x')}}}}const r=await fetch('real/a.txt');\
             console.error('답 '+out.join(',')+' 대조 '+r.status)}})()</script>",
            list.join(",")
        ),
    );
    let notes = p.shoot("ask.html", None, Guard::default()).unwrap().notes;
    let answer = notes.iter().find(|n| n.contains("답 ")).expect("답");
    assert!(
        !answer.contains('!') && answer.ends_with("대조 200"),
        "{answer}"
    );
    assert_eq!(answer.matches("404").count(), asked.len(), "{answer}");
    std::fs::write(outside.join("o.html"), "x").unwrap();
    p.put("ok.html", "x");
    for bad in ["../up.txt", "junction/o.html", ".env", "없다.html"] {
        assert!(p.shoot(bad, None, Guard::default()).is_err(), "{bad}");
        assert!(
            p.shoot("ok.html", Some(bad), Guard::default()).is_err() || bad == "없다.js",
            "{bad}"
        );
    }
}

#[test]
fn 끝없는_쪽은_끝내고_느린_쪽과_내려받기는_넘어간다() {
    let Some(p) = place() else { return };
    p.put("loop.html", "<!doctype html><script>for(;;){}</script>");
    let start = std::time::Instant::now();
    assert!(p.shoot("loop.html", None, Guard::default()).is_err());
    assert!(start.elapsed() < std::time::Duration::from_secs(35));
    p.put(
        "slow.html",
        "<!doctype html><script>const t=Date.now();while(Date.now()-t<4000);setInterval(()=>{},1);alert(1);confirm(2)</script>ok",
    );
    p.shoot("slow.html", None, Guard::default()).unwrap();
    let name = format!("dendra-shot-{}.txt", std::process::id());
    p.put(
        "dl.html",
        &format!(
            "<!doctype html><script>const a=document.createElement('a');a.download='{name}';\
             a.href=URL.createObjectURL(new Blob(['x']));a.click();const t=Date.now();while(Date.now()-t<1500);</script>"
        ),
    );
    let downloads =
        std::env::var_os("USERPROFILE").map(|h| Path::new(&h).join("Downloads").join(&name));
    for guard in [Guard::default(), BARE] {
        p.shoot("dl.html", None, guard).unwrap();
        assert!(!downloads.as_ref().is_some_and(|d| d.exists()), "{guard:?}");
    }
    let left: Vec<_> = std::fs::read_dir(p.tmp.path().join("자료").join("shots"))
        .unwrap()
        .flatten()
        .filter(|e| e.path().is_dir())
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

#[test]
fn 프록시는_가짜_호스트의_get만_준다() {
    use std::io::{Read, Write};
    let tmp = Scratch::new("화면 프록시");
    std::fs::write(tmp.path().join("a.txt"), "SECRET").unwrap();
    let work = dendra_core::paths::final_path(tmp.path()).unwrap();
    let served = Served {
        scope: Scope {
            work: Some(work.clone()),
            ..Scope::default()
        },
        work,
        host: "s123.invalid".into(),
        target: "a.html".into(),
        script: None,
        wait: 0,
        frame: Mutex::new((390, 640)),
        guard: Guard::default(),
        stop: AtomicBool::new(false),
        requests: AtomicUsize::new(0),
        bytes: AtomicUsize::new(0),
        notes: Mutex::new(Vec::new()),
    };
    let ask = |line: &str| {
        let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let mut c = std::net::TcpStream::connect(l.local_addr().unwrap()).unwrap();
        write!(c, "{line} HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
        answer(&served, l.accept().unwrap().0);
        let mut out = String::new();
        c.read_to_string(&mut out).unwrap();
        out
    };
    let ok = ask("GET http://s123.invalid/a.txt");
    assert!(
        ok.starts_with("HTTP/1.1 200") && ok.contains("SECRET") && ok.contains("sandbox"),
        "{ok}"
    );
    for bad in [
        "GET /a.txt",
        "GET http://127.0.0.1/a.txt",
        "GET http://other.invalid/a.txt",
        "GET http://s123.invalid.evil/a.txt",
        "POST http://s123.invalid/a.txt",
        "CONNECT s123.invalid:80",
    ] {
        let out = ask(bad);
        assert!(
            out.starts_with("HTTP/1.1 403") && !out.contains("SECRET"),
            "{bad}: {out}"
        );
    }
}

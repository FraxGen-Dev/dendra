use dendra_core::proto::{Request, Response, ShotSpec};
use dendra_core::t;

use super::args::{self, many, value};
use super::client::Daemon;
use super::fail::unexpected;
use super::registry::{Autostart, Bare, Command, Group, Section};
use super::{Ctx, Fail};

const SIZE: (u32, u32) = (1280, 800);
const WAIT: u32 = 500;

pub static GROUP: Group = Group {
    name: "shot",
    section: Section::Records,
    about: || t!("만든 화면 찍어 보기"),
    commands: &[Command {
        verb: "",
        usage: || t!("shot <파일.html> [--size 390x844]... [--wait <밀리초>] [--do <파일.js>]"),
        about: || {
            t!(
                "작업 폴더의 HTML을 PC의 Edge나 Chrome으로 창 없이 찍는다(에이전트의 턴에서, Dendra 도구로 부르면 답에 그림이\n\
                실린다). --size는 셋까지(기본 1280x800). --do는 다 읽은 뒤 그 화면에서 돌릴 js 파일이다(단추 누르기 등).\n\
                쪽은 작업 폴더의 파일만 읽고 인터넷과 이 PC의 다른 곳에는 닿지 않는다."
            )
        },
        model: false,
    }],
    bare: Bare::Help,
    autostart: Autostart::No,
    run,
};

fn parse(a: &[String]) -> Result<Request, Fail> {
    let p = args::parse("shot", a, &[many("--size"), value("--wait"), value("--do")])?;
    let usage = || {
        Fail::usage(t!(
            "사용법: dndr {usage}",
            usage = t!("shot <파일.html> [--size 390x844]... [--wait <밀리초>] [--do <파일.js>]")
        ))
    };
    let [file] = p.positional.as_slice() else {
        return Err(usage());
    };
    let mut sizes = Vec::new();
    for s in p.values("--size") {
        for one in s.split(',') {
            let (w, h) = one.split_once(['x', 'X']).ok_or_else(usage)?;
            sizes.push((
                w.trim().parse().map_err(|_| usage())?,
                h.trim().parse().map_err(|_| usage())?,
            ));
        }
    }
    if sizes.is_empty() {
        sizes.push(SIZE);
    }
    let wait = p
        .value("--wait")
        .map(|w| w.parse().map_err(|_| usage()))
        .transpose()?
        .unwrap_or(WAIT);
    Ok(Request::Shot {
        spec: Box::new(ShotSpec {
            file: file.clone(),
            sizes,
            wait,
            script: p.value("--do"),
        }),
        node: None,
    })
}

fn take(a: &[String], daemon: &dyn Daemon) -> Result<(String, Vec<String>), Fail> {
    match daemon.request(&parse(a)?)? {
        Response::Shot { text, files } => Ok((text, files)),
        other => Err(unexpected(other)),
    }
}

pub fn images(a: &[String], daemon: &dyn Daemon) -> Result<(String, Vec<String>), Fail> {
    let (text, files) = take(a, daemon)?;
    let mut images = Vec::new();
    for f in files {
        let bytes = std::fs::read(&f)
            .map_err(|e| Fail::Other(t!("찍은 그림을 읽지 못했습니다: {e}", e = e)))?;
        let _ = std::fs::remove_file(&f);
        images.push(base64(&bytes));
    }
    Ok((text, images))
}

fn run(a: &[String], ctx: &mut Ctx) -> Result<(), Fail> {
    let (text, files) = take(a, ctx.daemon)?;
    for f in files {
        let _ = std::fs::remove_file(f);
    }
    ctx.out.out(&text);
    ctx.out.out(t!(
        "그림은 Dendra 도구(mcp__dendra__dndr)로 부르면 답에 바로 실립니다. 셸로 부르면 오류 목록만 보입니다."
    ));
    Ok(())
}

fn base64(bytes: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let n = c
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, &b)| n | u32::from(b) << (16 - 8 * i));
        for i in 0..4 {
            out.push(if i <= c.len() {
                T[(n >> (18 - 6 * i) & 63) as usize] as char
            } else {
                '='
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 크기와_선택을_읽고_base64를_만든다() {
        let a: Vec<String> = [
            "화면 하나.html",
            "--size",
            "390x844,1280x800",
            "--do",
            "누르기.js",
        ]
        .map(String::from)
        .to_vec();
        let Ok(Request::Shot { spec, node: None }) = parse(&a) else {
            panic!()
        };
        assert_eq!(spec.sizes, [(390, 844), (1280, 800)]);
        assert_eq!(spec.wait, WAIT);
        assert_eq!(spec.script.as_deref(), Some("누르기.js"));
        assert!(parse(&["a.html".into(), "--size".into(), "큰것".into()]).is_err());
        for (from, to) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
        ] {
            assert_eq!(base64(from.as_bytes()), to);
        }
    }
}

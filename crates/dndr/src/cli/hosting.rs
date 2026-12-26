use dendra_core::hosting::me::PersonRole;
use dendra_core::hosting::{Host, words};
use dendra_core::proto::hosting::{HostingOp, View};
use dendra_core::proto::{Request, Response};
use dendra_core::t;

use super::args::{self, flag, many, value};
use super::fail::unexpected;
use super::output::Output;
use super::registry::{Bare, Command, Group, Section};
use super::{Ctx, Fail};

pub static GROUP: Group = Group {
    name: "hosting",
    section: Section::Start,
    about: || t!("회사 저장소를 GitHub·GitLab에 잇기, 받아 오기, 올리기"),
    commands: &[
        Command {
            verb: "",
            usage: || t!("hosting [--check] [--json]"),
            about: || {
                t!(
                    "연결된 저장소마다 올리지 않은 변경, 받아 올 변경, 마지막 올리기를 본다. --check면 gh·glab과\n\
                    로그인 상태(공식 상태 명령의 끝 코드)도 본다. 네트워크로 받아 오지 않는다."
                )
            },
            model: false,
        },
        Command {
            verb: "create",
            usage: || t!("hosting create --host github|gitlab --repo <주인/이름>"),
            about: || t!("지식 저장소를 새 비공개 저장소로 만들어 올린다(처음 한 번)."),
            model: false,
        },
        Command {
            verb: "link",
            usage: || t!("hosting link --host github|gitlab --repo <주인/이름>"),
            about: || t!("이미 그 저장소를 가리키는 지식 저장소를 연결만 한다(비공개인지 본다)."),
            model: false,
        },
        Command {
            verb: "clone",
            usage: || {
                t!(
                    "hosting clone --host github|gitlab --repo <주인/이름> [--to <폴더>] [--extra <이름>]"
                )
            },
            about: || {
                t!(
                    "회사 저장소를 받아 온다. --extra가 없으면 지식 저장소로 연결한다(--to 필요).\n\
                    --extra <이름>이면 인사·경영 같은 덧붙인 저장소로 둔다(세션에 싣지 않는다)."
                )
            },
            model: false,
        },
        Command {
            verb: "sync",
            usage: || t!("hosting sync [--name <저장소>] [--keep-theirs]"),
            about: || {
                t!(
                    "받아 오기: 회사 저장소의 변경을 받고 내 변경을 그 뒤에 다시 맞춘다. 같은 줄을 서로 고쳤으면\n\
                    아무것도 바꾸지 않고 알린다. --keep-theirs: 내 변경을 갈래에 보관하고 회사 것을 받는다."
                )
            },
            model: false,
        },
        Command {
            verb: "share",
            usage: || t!("hosting share [--name <저장소>] [--title <제목>]"),
            about: || {
                t!(
                    "올리기: 아직 올리지 않은 내 변경을 새 갈래로 올리고 PR(GitLab은 MR)을 연다. 기본 갈래에는\n\
                    바로 올리지 않는다. 역할·규칙·세션 설정은 승인권자가 보고 합친다."
                )
            },
            model: false,
        },
        Command {
            verb: "protect",
            usage: || {
                t!("hosting protect --owner <@이름>... [--reviews <수>] [--name <저장소>] [--yes]")
            },
            about: || {
                t!(
                    "서버 쪽 막기(선택): 기본 갈래에 바로 올리지 못하게 하고, CODEOWNERS에 승인자를\n\
                    적어 올린다. 요금제가 거절하면 \"서버 쪽 막기 없음\"을 보인다. --yes가 없으면 무엇을 할지만 보인다."
                )
            },
            model: false,
        },
        Command {
            verb: "me",
            usage: || t!("hosting me [--role <직원|승인권자>]"),
            about: || {
                t!(
                    "이 PC의 Dendra에서 나의 자리. 직원은 업무만 보고, 역할·규칙·세션 설정 변경의\n\
                    승인은 승인권자가 한다. 거짓으로 정하는 것은 Dendra가 막지 않는다(회사의 관리 책임)."
                )
            },
            model: false,
        },
        Command {
            verb: "guide",
            usage: || t!("hosting guide"),
            about: || t!("저장소 나누기 안내(공용, 인사, 경영)"),
            model: false,
        },
    ],
    bare: Bare::Run,
    autostart: super::registry::Autostart::Yes,
    run,
};

fn host(p: &args::Parsed, usage: &str) -> Result<Host, Fail> {
    let v = p
        .value("--host")
        .ok_or_else(|| Fail::usage(t!("사용법: dndr {usage}", usage = usage)))?;
    Host::parse(&v).ok_or_else(|| Fail::usage(t!("--host는 github이나 gitlab입니다: {v}", v = v)))
}

fn repo(p: &args::Parsed, usage: &str) -> Result<String, Fail> {
    p.value("--repo")
        .ok_or_else(|| Fail::usage(t!("사용법: dndr {usage}", usage = usage)))
}

fn parse(a: &[String]) -> Result<(Option<HostingOp>, bool), Fail> {
    let (verb, rest) = match a.first() {
        Some(v) if !v.starts_with("--") => (v.as_str(), &a[1..]),
        _ => ("", a),
    };
    let target = [value("--host"), value("--repo")];
    Ok(match verb {
        "" => {
            let p = args::parse("hosting", rest, &[flag("--check"), flag("--json")])?;
            p.exactly(0, t!("hosting [--check] [--json]"))?;
            (
                Some(HostingOp::Status {
                    check: p.flag("--check"),
                }),
                p.flag("--json"),
            )
        }
        "create" | "link" => {
            let usage = if verb == "create" {
                t!("hosting create --host github|gitlab --repo <주인/이름>")
            } else {
                t!("hosting link --host github|gitlab --repo <주인/이름>")
            };
            let p = args::parse(&format!("hosting {verb}"), rest, &target)?;
            p.exactly(0, usage)?;
            let (host, path) = (host(&p, usage)?, repo(&p, usage)?);
            (
                Some(if verb == "create" {
                    HostingOp::Create { host, path }
                } else {
                    HostingOp::Link { host, path }
                }),
                false,
            )
        }
        "clone" => {
            let usage = t!(
                "hosting clone --host github|gitlab --repo <주인/이름> [--to <폴더>] [--extra <이름>]"
            );
            let p = args::parse(
                "hosting clone",
                rest,
                &[
                    value("--host"),
                    value("--repo"),
                    value("--to"),
                    value("--extra"),
                ],
            )?;
            p.exactly(0, usage)?;
            let dest = p
                .value("--to")
                .map(|d| args::absolute(&d, t!("받을 폴더")))
                .transpose()?;
            let extra = p.value("--extra");
            if dest.is_none() && extra.is_none() {
                return Err(Fail::usage(t!(
                    "지식 저장소로 받으려면 --to <폴더>를, 덧붙일 저장소면 --extra <이름>을 주십시오"
                )));
            }
            (
                Some(HostingOp::Clone {
                    host: host(&p, usage)?,
                    path: repo(&p, usage)?,
                    dest,
                    extra,
                }),
                false,
            )
        }
        "sync" => {
            let p = args::parse(
                "hosting sync",
                rest,
                &[value("--name"), flag("--keep-theirs"), flag("--json")],
            )?;
            p.exactly(0, t!("hosting sync [--name <저장소>] [--keep-theirs]"))?;
            (
                Some(HostingOp::Sync {
                    repo: p.value("--name"),
                    keep_theirs: p.flag("--keep-theirs"),
                }),
                p.flag("--json"),
            )
        }
        "share" => {
            let p = args::parse(
                "hosting share",
                rest,
                &[value("--name"), value("--title"), flag("--json")],
            )?;
            p.exactly(0, t!("hosting share [--name <저장소>] [--title <제목>]"))?;
            (
                Some(HostingOp::Share {
                    repo: p.value("--name"),
                    title: p.value("--title"),
                }),
                p.flag("--json"),
            )
        }
        "protect" => {
            let usage =
                t!("hosting protect --owner <@이름>... [--reviews <수>] [--name <저장소>] [--yes]");
            let p = args::parse(
                "hosting protect",
                rest,
                &[
                    many("--owner"),
                    value("--reviews"),
                    value("--name"),
                    flag("--yes"),
                    flag("--json"),
                ],
            )?;
            p.exactly(0, usage)?;
            let reviews = match p.value("--reviews") {
                Some(n) => n
                    .parse::<u8>()
                    .ok()
                    .filter(|n| *n <= 6)
                    .ok_or_else(|| Fail::usage(t!("--reviews는 0에서 6 사이의 수입니다")))?,
                None => 0,
            };
            (
                Some(HostingOp::Protect {
                    repo: p.value("--name"),
                    owners: p.values("--owner"),
                    reviews,
                    yes: p.flag("--yes"),
                }),
                p.flag("--json"),
            )
        }
        "me" => {
            let p = args::parse("hosting me", rest, &[value("--role"), flag("--json")])?;
            p.exactly(0, t!("hosting me [--role <직원|승인권자>]"))?;
            let role = match p.value("--role") {
                Some(r) => Some(PersonRole::parse(&r).ok_or_else(|| {
                    Fail::usage(t!("--role은 직원이나 승인권자입니다: {r}", r = r))
                })?),
                None => None,
            };
            (Some(HostingOp::Me { role }), p.flag("--json"))
        }
        "guide" => {
            let p = args::parse("hosting guide", rest, &[])?;
            p.exactly(0, t!("hosting guide"))?;
            (None, false)
        }
        other => {
            return Err(Fail::usage(t!(
                "알 수 없는 동작: hosting {other}",
                other = other
            )));
        }
    })
}

fn run(a: &[String], ctx: &mut Ctx) -> Result<(), Fail> {
    let (op, json) = parse(a)?;
    let Some(op) = op else {
        ctx.out.line(words::split_guide());
        return Ok(());
    };
    match ctx.daemon.request(&Request::Hosting { op })? {
        Response::Hosting { view } => ctx.out.show(json, &*view, |v, o| text(v, o)),
        other => Err(unexpected(other)),
    }
}

fn text(v: &View, o: &mut dyn Output) {
    for d in &v.done {
        o.line(d);
    }
    for n in &v.notices {
        o.line(&t!("알림: {n}", n = n));
    }
    if let Some(p) = &v.preview {
        o.line("");
        o.line(t!("CODEOWNERS(이렇게 고친다):"));
        for l in p.lines() {
            o.line(&format!("  {l}"));
        }
    }
    if !v.done.is_empty() || !v.notices.is_empty() || v.preview.is_some() {
        o.line("");
    }
    let me = words::me_line(&v.me);
    if !v.notices.contains(&me) {
        o.line(&me);
    }
    if v.repos.is_empty() {
        o.line(&words::no_repo());
        return;
    }
    for r in &v.repos {
        o.line(&format!("{} · {}", r.name, r.folder));
        for l in &r.lines {
            o.line(&format!("  {l}"));
        }
        for f in &r.guarded {
            o.line(&format!("    {f}"));
        }
    }
    if v.conflict.is_some() {
        o.line("");
        o.line(words::merge_tip());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn 인자를_요청으로_읽는다() {
        assert_eq!(
            parse(&s(&[])).unwrap(),
            (Some(HostingOp::Status { check: false }), false)
        );
        assert_eq!(
            parse(&s(&["create", "--host", "GitHub", "--repo", "acme/k"]))
                .unwrap()
                .0,
            Some(HostingOp::Create {
                host: Host::Github,
                path: "acme/k".into()
            })
        );
        assert!(parse(&s(&["create", "--host", "bitbucket", "--repo", "a/b"])).is_err());
        assert_eq!(
            parse(&s(&["me", "--role", "직원"])).unwrap().0,
            Some(HostingOp::Me {
                role: Some(PersonRole::Staff)
            })
        );
        assert_eq!(
            parse(&s(&["me"])).unwrap().0,
            Some(HostingOp::Me { role: None })
        );
        assert!(parse(&s(&["me", "--role", "관리자"])).is_err());
        assert!(parse(&s(&["clone", "--host", "gitlab", "--repo", "a/b"])).is_err());
        assert_eq!(
            parse(&s(&["sync", "--keep-theirs"])).unwrap().0,
            Some(HostingOp::Sync {
                repo: None,
                keep_theirs: true
            })
        );
        assert_eq!(
            parse(&s(&[
                "protect",
                "--owner",
                "@kim",
                "--owner",
                "lee",
                "--reviews",
                "1"
            ]))
            .unwrap()
            .0,
            Some(HostingOp::Protect {
                repo: None,
                owners: s(&["@kim", "lee"]),
                reviews: 1,
                yes: false
            })
        );
        assert!(parse(&s(&["protect", "--reviews", "7"])).is_err());
        assert_eq!(parse(&s(&["guide"])).unwrap().0, None);
        assert!(parse(&s(&["push"])).is_err());
    }
}

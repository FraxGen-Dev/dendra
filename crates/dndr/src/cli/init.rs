use dendra_core::proto::{Request, Response};
use dendra_core::t;

use super::args::{self, flag, value};
use super::client::AsApi;
use super::fail::unexpected;
use super::registry::{Bare, Command, Group, Section};
use super::{Ctx, Fail};
use crate::onboard::{answers, flow::Flow, repo};
use crate::ui::{Start, action};

pub static GROUP: Group = Group {
    name: "init",
    section: Section::Start,
    about: || t!("첫 실행 온보딩(회사 지식 저장소 만들기)"),
    commands: &[
        Command {
            verb: "",
            usage: || t!("init [--repo <폴더>] [--answers <파일>]"),
            about: || {
                t!(
                    "질문에 답하면 회사 지식 저장소를 만들고(뼈대 복사, git init, 답 채우기, CLAUDE.md, 검수 skill,\n\
                    첫 커밋) 연결한다. 모델은 부르지 않는다. 지식 저장소가 이미 연결돼 있으면 거절한다.\n\
                    --answers가 없으면 화면에서 묻는다. 폴더는 비었거나 없어야 한다."
                )
            },
            model: false,
        },
        Command {
            verb: "",
            usage: || t!("init --resume [--answers <파일>]"),
            about: || {
                t!(
                    "연결한 지식 저장소에서 미정(나중에)으로 둔 칸만 다시 묻고, 바뀐 파일만 커밋한다."
                )
            },
            model: false,
        },
    ],
    bare: Bare::Run,
    autostart: super::registry::Autostart::Yes,
    run,
};

#[derive(Debug, PartialEq, Eq)]
struct Init {
    answers: Option<String>,
    repo: Option<String>,
    resume: bool,
}

fn parse(a: &[String]) -> Result<Init, Fail> {
    let p = args::parse(
        "init",
        a,
        &[value("--answers"), value("--repo"), flag("--resume")],
    )?;
    if !p.positional.is_empty() {
        return Err(Fail::usage(t!(
            "init의 알 수 없는 인자: {args}",
            args = p.positional.join(" ")
        )));
    }
    let i = Init {
        answers: p.value("--answers"),
        repo: p.value("--repo"),
        resume: p.flag("--resume"),
    };
    if i.resume && i.repo.is_some() {
        return Err(Fail::usage(t!(
            "--resume은 연결한 지식 저장소를 이어 채웁니다. --repo는 함께 쓰지 않습니다"
        )));
    }
    Ok(i)
}

fn run(a: &[String], ctx: &mut Ctx) -> Result<(), Fail> {
    let i = parse(a)?;
    let connected = match ctx.daemon.request(&Request::KnowledgeShow)? {
        Response::Knowledge { path, .. } => path,
        other => return Err(unexpected(other)),
    };
    let api = AsApi(ctx.daemon);
    let spec = crate::onboard::spec_static()?;
    let file = match &i.answers {
        Some(f) => {
            let t = std::fs::read_to_string(f).map_err(|e| {
                Fail::Other(t!("답 파일을 읽을 수 없습니다: {f}: {e}", f = f, e = e))
            })?;
            Some(answers::parse(&t)?)
        }
        None => None,
    };
    if i.resume {
        let Some(path) = connected else {
            return Err(Fail::Other(
                t!(
                    "연결된 지식 저장소가 없어 이어 채울 것이 없습니다. `dndr init`으로 만들거나 \
                     `dndr connect <폴더>`로 연결하십시오."
                )
                .into(),
            ));
        };
        let spec =
            crate::onboard::spec_static_in(dendra_core::lang::repo(std::path::Path::new(&path)))?;
        let start = repo::resume_start(spec, std::path::Path::new(&path))?;
        let Some(file) = file else {
            return ctx.screen.open(Start::Resume(Box::new(start)));
        };
        let mut flow = Flow::with(spec, start.start.clone()).limited(std::iter::empty());
        flow.ctx.repo_path = start.record.repo_path.clone();
        answers::run(&mut flow, &file)?;
        for l in action::onboard_resume(&api, spec, &start, &flow.answers)? {
            ctx.out.line(&l);
        }
        return Ok(());
    }
    if let Some(p) = connected {
        return Err(Fail::Other(t!(
            "지식 저장소가 이미 연결돼 있습니다: {p}. 미정으로 둔 칸은 `dndr init --resume`으로 채우고, \
             다른 저장소는 `dndr connect <폴더>`로 연결합니다.",
            p = p
        )));
    }
    let Some(file) = file else {
        ctx.screen.open(Start::Onboard { repo: i.repo })?;
        if let Ok(Response::Knowledge { path: Some(_), .. }) =
            ctx.daemon.request(&Request::KnowledgeShow)
        {
            ctx.out.line(personal_hint());
        }
        return Ok(());
    };
    let target = i.repo.or_else(|| file.repo.clone()).ok_or_else(|| {
        Fail::usage(t!(
            "지식 저장소를 만들 위치가 없습니다: --repo <폴더>나 답 파일의 repo"
        ))
    })?;
    let target = std::path::absolute(&target).map_err(|e| {
        Fail::usage(t!(
            "경로를 해석할 수 없습니다: {target}: {e}",
            target = target,
            e = e
        ))
    })?;
    repo::check_target(&target)?;
    let mut flow = Flow::first(spec);
    flow.ctx.repo_path = target.to_str().unwrap_or_default().to_string();
    answers::run(&mut flow, &file)?;
    let target = target
        .to_str()
        .ok_or_else(|| Fail::usage(t!("경로가 UTF-8이 아닙니다")))?;
    for l in action::onboard_create(&api, spec, &flow.answers, target)? {
        ctx.out.line(&l);
    }
    ctx.out.line(personal_hint());
    Ok(())
}

pub fn personal_hint() -> &'static str {
    t!(
        "개인 설정: Dendra 세션은 개인 전역 설정(~/.claude, ~/.codex)을 싣지 않습니다. \
         쓰던 규칙이나 skill을 가져오려면 `dndr personal`로 목록을 보고 고른 항목만 옮기십시오."
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn 이어_채우기와_위치는_함께_쓰지_않는다() {
        let e = parse(&s(&["--resume", "--repo", r"C:\새 폴더\회사"])).unwrap_err();
        assert_eq!(e.code(), 2);
        assert_eq!(
            parse(&s(&["--answers", r"C:\답 폴더\답.json"])).unwrap(),
            Init {
                answers: Some(r"C:\답 폴더\답.json".into()),
                repo: None,
                resume: false
            }
        );
        assert_eq!(parse(&s(&["남는 인자"])).unwrap_err().code(), 2);
    }
}

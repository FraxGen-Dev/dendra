use std::path::Path;

use dendra_core::lang::{self, Lang, Source};
use dendra_core::t;
use serde::Serialize;

use super::args::{self, flag};
use super::output::Output;
use super::registry::{Bare, Command, Group, Section};
use super::{Ctx, Fail};

pub static GROUP: Group = Group {
    name: "lang",
    section: Section::Start,
    about: || t!("화면 말(English, 한국어)"),
    commands: &[Command {
        verb: "",
        usage: || t!("lang [en|ko] [--json]"),
        about: || {
            t!(
                "인자 없이: 지금 화면 말과 그 말이 정해진 곳(환경 변수, 저장한 설정, OS 표시 언어로 짐작), 고를 수 있는 말을 본다.\n\
                en이나 ko를 주면 데이터 폴더에 저장한다. 돌고 있는 데몬과 웹 화면은 2초 안에 따른다.\n\
                환경 변수 DENDRA_LANG이 있으면 그 값이 저장한 설정보다 앞선다. 에이전트 턴 안에서는 바꾸지 못한다.\n\
                지식 저장소에 쓰는 글(카드 칸, 커밋 메시지)의 말은 저장소마다 정해져 있고 이것으로 바뀌지 않는다."
            )
        },
        model: false,
    }],
    bare: Bare::Run,
    autostart: super::registry::Autostart::No,
    run,
};

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct View {
    pub lang: &'static str,
    pub source: &'static str,
    pub saved: Option<&'static str>,
    pub env: Option<String>,
    pub choices: Vec<Choice>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub changed: Option<&'static str>,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct Choice {
    pub code: &'static str,
    pub name: &'static str,
}

fn source_id(s: Source) -> &'static str {
    match s {
        Source::Env => "env",
        Source::Setting => "setting",
        Source::Os => "os",
        Source::Thread => "thread",
    }
}

fn view(data_dir: &Path, changed: Option<Lang>) -> View {
    let (l, src) = lang::ui_source();
    View {
        lang: l.code(),
        source: source_id(src),
        saved: lang::saved(data_dir).map(Lang::code),
        env: std::env::var(lang::ENV)
            .ok()
            .filter(|v| !v.trim().is_empty()),
        choices: lang::ALL
            .iter()
            .map(|l| Choice {
                code: l.code(),
                name: l.native(),
            })
            .collect(),
        changed: changed.map(Lang::code),
    }
}

fn name_of(code: &str) -> String {
    match Lang::parse(code) {
        Some(l) => format!("{} ({})", l.native(), l.code()),
        None => code.to_string(),
    }
}

fn text(v: &View, data_dir: &Path, out: &mut dyn Output) {
    if let Some(c) = v.changed {
        out.line(&t!(
            "화면 말을 {name}(으)로 저장했습니다. 돌고 있는 데몬과 웹 화면은 2초 안에 따릅니다.",
            name = name_of(c)
        ));
        if v.source == "env" && v.lang != c {
            out.note(&t!(
                "dndr: 환경 변수 DENDRA_LANG={env}이(가) 저장한 설정보다 앞섭니다. 이 환경에서 띄운 명령과 데몬은 {now}(으)로 보입니다.",
                env = v.env.as_deref().unwrap_or(""),
                now = name_of(v.lang)
            ));
        } else if v.source == "env" {
            out.note(&t!(
                "dndr: 환경 변수 DENDRA_LANG={env}이(가) 저장한 설정보다 앞섭니다.",
                env = v.env.as_deref().unwrap_or("")
            ));
        }
        return;
    }
    out.line(&t!("화면 말: {name}", name = name_of(v.lang)));
    let from = match v.source {
        "env" => t!(
            "환경 변수 DENDRA_LANG={env} (저장한 설정보다 앞선다)",
            env = v.env.as_deref().unwrap_or("")
        ),
        "setting" => t!(
            "저장한 설정 ({file})",
            file = data_dir.join(lang::SETTING_FILE).display()
        ),
        "os" => t!("OS 표시 언어로 짐작 (저장한 설정 없음)").to_string(),
        _ => t!("시험").to_string(),
    };
    out.line(&t!("정한 곳: {from}", from = from));
    if v.source == "env"
        && let Some(s) = v.saved
    {
        out.line(&t!("저장한 설정: {name}", name = name_of(s)));
    }
    let choices: Vec<String> = v
        .choices
        .iter()
        .map(|c| format!("{} ({})", c.code, c.name))
        .collect();
    out.line(&t!(
        "고를 수 있는 말: {choices}",
        choices = choices.join(", ")
    ));
    out.line(t!("바꾸려면: dndr lang <en|ko>"));
}

fn parse(a: &[String]) -> Result<(Option<Lang>, bool), Fail> {
    let p = args::parse("lang", a, &[flag("--json")])?;
    let to = match p.positional.as_slice() {
        [] => None,
        [v] => Some(Lang::parse(v).ok_or_else(|| {
            Fail::usage(t!("모르는 말입니다: {v}. 고를 수 있는 말: en, ko", v = v))
        })?),
        _ => return Err(Fail::usage(t!("사용법: dndr lang [en|ko] [--json]"))),
    };
    Ok((to, p.flag("--json")))
}

fn execute(a: &[String], data_dir: &Path, in_turn: bool, out: &mut dyn Output) -> Result<(), Fail> {
    let (to, json) = parse(a)?;
    if let Some(l) = to {
        if in_turn {
            return Err(Fail::Other(t!(
                "에이전트 턴 안에서는 화면 말을 바꾸지 못합니다(사람의 설정입니다). 사람이 직접 `dndr lang {code}`를 실행합니다.",
                code = l.code()
            )));
        }
        std::fs::create_dir_all(data_dir)
            .and_then(|()| lang::save(data_dir, l))
            .map_err(|e| {
                Fail::Other(t!(
                    "화면 말을 저장하지 못했습니다: {path}: {e}",
                    path = data_dir.join(lang::SETTING_FILE).display(),
                    e = e
                ))
            })?;
    }
    let v = view(data_dir, to);
    out.show(json, &v, |v, out| text(v, data_dir, out))
}

fn run(a: &[String], ctx: &mut Ctx) -> Result<(), Fail> {
    execute(
        a,
        &ctx.place.data_dir,
        dendra_core::proc::in_dendra_job(),
        ctx.out,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::output::Captured;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn 인자를_읽는다() {
        assert_eq!(parse(&[]).unwrap(), (None, false));
        assert_eq!(
            parse(&s(&["en", "--json"])).unwrap(),
            (Some(Lang::En), true)
        );
        assert_eq!(parse(&s(&["한국어"])).unwrap(), (Some(Lang::Ko), false));
        assert_eq!(parse(&s(&["fr"])).unwrap_err().code(), 2);
        assert_eq!(parse(&s(&["en", "ko"])).unwrap_err().code(), 2);
        assert!(!GROUP.calls_model(""));
    }

    #[test]
    fn 턴_안에서는_바꾸지_못하고_보기는_된다() {
        let dir =
            std::env::temp_dir().join(format!("dendra 시험 dndr lang {}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut out = Captured::default();
        let e = execute(&s(&["en"]), &dir, true, &mut out).unwrap_err();
        assert_eq!(e.code(), 1);
        assert!(!dir.join(lang::SETTING_FILE).exists());
        let mut out = Captured::default();
        execute(&s(&["--json"]), &dir, true, &mut out).unwrap();
        let v: serde_json::Value = serde_json::from_str(&out.out).unwrap();
        assert!(v["saved"].is_null(), "{v}");
        assert_eq!(v["choices"][0]["code"], "en");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

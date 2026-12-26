use dendra_core::proto::{Request, Response};
use dendra_core::t;
use dendra_core::table::Spec;

use super::args::{self, flag, many, value};
use super::fail::unexpected;
use super::registry::{Autostart, Bare, Command, Group, Section};
use super::{Ctx, Fail};

pub static GROUP: Group = Group {
    name: "table",
    section: Section::Records,
    about: || t!("큰 CSV·TSV 셈하기"),
    commands: &[Command {
        verb: "",
        usage: || {
            t!(
                "table <파일>... [--join 둘째파일 --on 열[=둘째열] [--keep-unmatched]] [--days 이름=나중열-먼저열]...\n\
                \x20     [--where \"열=값\"]... [--by 열[,열]] [--count] [--sum 열] [--avg 열] [--min 열] [--max 열] [--distinct 열]\n\
                \x20     [--percent \"이름=셈/셈\"]... [--ratio \"이름=셈/셈\"]... [--sort 열] [--top N] [--columns]"
            )
        },
        about: || {
            t!(
                "CSV나 TSV를 읽기만 하며 셈한다. 옵션이 없거나 --columns면 열 이름, 줄 수, 처음 3줄, 값의 종류.\n\
                --where의 비교는 = != < <= > >= ~(들어 있음)이고 여러 번 주면 모두 맞아야 한다. YYYY-MM-DD 날짜는\n\
                글로 견주고, --by 날짜:month는 달로 묶는다(:year, :day). --sort 열[:asc|:desc].\n\
                열이 같은 파일 여럿은 이어서 센다. --join은 --on 열이 같은 줄끼리 둘째 표를 잇는다. 두 표에 모두 있는\n\
                열은 1.열, 2.열로 적는다. --days는 두 날짜의 날 수 차이를 열로 만든다(--where, --by에 쓴다).\n\
                --percent(백분율), --ratio의 셈은 sum(열), distinct(열), count()이고 괄호 안에 쉼표로 조건을 붙인다.\n\
                0으로 나누면 -.\n\
                예: dndr table 주문.csv --where \"날짜>=2026-01-01\" --by 지점 --sum 금액 --count --sort 금액\n\
                예(다음 날 다시 온 비율): dndr table 접속.csv --join 가입.csv --on user --days 경과=date-가입일\n\
                \x20 --by 가입일 --percent \"D1=distinct(user,경과=1)/distinct(user)\""
            )
        },
        model: false,
    }],
    bare: Bare::Help,
    autostart: Autostart::Yes,
    run,
};

fn parse(a: &[String], cwd: Option<String>) -> Result<Request, Fail> {
    let p = args::parse(
        "table",
        a,
        &[
            many("--where"),
            many("--by"),
            many("--sum"),
            many("--avg"),
            many("--min"),
            many("--max"),
            many("--distinct"),
            flag("--count"),
            flag("--columns"),
            value("--sort"),
            value("--top"),
            value("--join"),
            many("--on"),
            flag("--keep-unmatched"),
            many("--days"),
            many("--ratio"),
            many("--percent"),
        ],
    )?;
    let Some((file, more)) = p.positional.split_first() else {
        return Err(Fail::usage(t!(
            "사용법: dndr {usage}",
            usage = t!("table <파일> [옵션]")
        )));
    };
    let top = p
        .value("--top")
        .map(|n| {
            n.parse::<u32>()
                .map_err(|_| Fail::usage(t!("--top은 숫자여야 합니다: {n}", n = n)))
        })
        .transpose()?;
    Ok(Request::Table {
        file: file.clone(),
        spec: Box::new(Spec {
            wheres: p.values("--where"),
            by: p.values("--by"),
            sum: p.values("--sum"),
            avg: p.values("--avg"),
            min: p.values("--min"),
            max: p.values("--max"),
            distinct: p.values("--distinct"),
            count: p.flag("--count"),
            sort: p.value("--sort"),
            top,
            columns: p.flag("--columns"),
            more: more.to_vec(),
            join: p.value("--join"),
            on: p.values("--on"),
            keep_unmatched: p.flag("--keep-unmatched"),
            days: p.values("--days"),
            ratio: p.values("--ratio"),
            percent: p.values("--percent"),
        }),
        cwd,
        node: None,
    })
}

fn run(a: &[String], ctx: &mut Ctx) -> Result<(), Fail> {
    let cwd = std::env::current_dir()
        .ok()
        .map(|d| d.to_string_lossy().into_owned());
    let req = parse(a, cwd)?;
    match ctx.daemon.request(&req)? {
        Response::Table { text } => {
            ctx.out.out(&text);
            Ok(())
        }
        other => Err(unexpected(other)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 여러_파일과_잇기_옵션을_읽는다() {
        let a: Vec<String> = [
            "접속 11.csv",
            "접속 12.csv",
            "--join",
            "가입.csv",
            "--on",
            "user",
            "--days",
            "경과=date-가입일",
            "--percent",
            "D1=distinct(user,경과=1)/distinct(user)",
        ]
        .map(String::from)
        .into();
        let Ok(Request::Table { file, spec, .. }) = parse(&a, None) else {
            panic!("요청이 아니다");
        };
        assert_eq!(file, "접속 11.csv");
        assert_eq!(spec.more, ["접속 12.csv"]);
        assert_eq!(spec.join.as_deref(), Some("가입.csv"));
        assert_eq!(spec.on, ["user"]);
        assert_eq!(spec.percent.len(), 1);
        assert!(parse(&[], None).is_err());
    }
}

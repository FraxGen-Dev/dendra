use dendra_core::t;

use super::Fail;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Flag,
    Value,
    Many,
}

#[derive(Debug, Clone, Copy)]
pub struct Opt {
    name: &'static str,
    kind: Kind,
}

pub const fn flag(name: &'static str) -> Opt {
    Opt {
        name,
        kind: Kind::Flag,
    }
}

pub const fn value(name: &'static str) -> Opt {
    Opt {
        name,
        kind: Kind::Value,
    }
}

pub const fn many(name: &'static str) -> Opt {
    Opt {
        name,
        kind: Kind::Many,
    }
}

#[derive(Debug, Default)]
pub struct Parsed {
    flags: Vec<&'static str>,
    values: Vec<(&'static str, String)>,
    pub positional: Vec<String>,
    pub dashdash: Option<usize>,
}

impl Parsed {
    pub fn flag(&self, name: &str) -> bool {
        self.flags.contains(&name)
    }

    pub fn value(&self, name: &str) -> Option<String> {
        self.values
            .iter()
            .rev()
            .find(|(n, _)| *n == name)
            .map(|(_, v)| v.clone())
    }

    pub fn values(&self, name: &str) -> Vec<String> {
        self.values
            .iter()
            .filter(|(n, _)| *n == name)
            .map(|(_, v)| v.clone())
            .collect()
    }

    pub fn exactly(&self, n: usize, usage: &str) -> Result<&[String], Fail> {
        if self.positional.len() == n {
            Ok(&self.positional)
        } else {
            Err(Fail::usage(t!("사용법: dndr {usage}", usage = usage)))
        }
    }
}

pub fn parse(cmd: &str, args: &[String], opts: &[Opt]) -> Result<Parsed, Fail> {
    let mut p = Parsed::default();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        if a == "--" {
            p.dashdash = Some(p.positional.len());
            p.positional.extend(it.by_ref().cloned());
            break;
        }
        if !a.starts_with("--") {
            p.positional.push(a.clone());
            continue;
        }
        let opt = opts
            .iter()
            .find(|o| o.name == a)
            .ok_or_else(|| Fail::usage(t!("{cmd}의 알 수 없는 인자: {a}", cmd = cmd, a = a)))?;
        match opt.kind {
            Kind::Flag => p.flags.push(opt.name),
            Kind::Value | Kind::Many => {
                let v = it
                    .next()
                    .ok_or_else(|| Fail::usage(t!("{a} 뒤에 값이 필요합니다", a = a)))?;
                p.values.push((opt.name, v.clone()));
            }
        }
    }
    Ok(p)
}

pub fn node_id(s: &str) -> Result<i64, Fail> {
    s.parse::<i64>()
        .map_err(|_| Fail::usage(t!("노드 id는 숫자여야 합니다: {s}", s = s)))
}

pub fn card_number(s: &str) -> Result<u32, Fail> {
    s.parse::<u32>()
        .map_err(|_| Fail::usage(t!("카드 번호는 숫자여야 합니다: {s}", s = s)))
}

pub fn ledger_id(s: &str) -> Result<i64, Fail> {
    s.parse::<i64>()
        .map_err(|_| Fail::usage(t!("대장 id는 숫자여야 합니다: {s}", s = s)))
}

pub fn absolute(path: &str, what: &str) -> Result<String, Fail> {
    let p = std::path::absolute(path).map_err(|e| {
        Fail::usage(t!(
            "{what} 경로를 해석할 수 없습니다: {path}: {e}",
            what = what,
            path = path,
            e = e
        ))
    })?;
    p.to_str()
        .map(str::to_string)
        .ok_or_else(|| Fail::usage(t!("{what} 경로가 UTF-8이 아닙니다", what = what)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(v: &[&str]) -> Vec<String> {
        v.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn 옵션과_위치_인자를_나누고_대시대시_뒤는_모두_위치_인자다() {
        let opts = [flag("--json"), value("--model"), many("--allowed-tools")];
        let p = parse(
            "session send",
            &s(&[
                "3",
                "--model",
                "haiku",
                "--allowed-tools",
                "Read",
                "--json",
                "--allowed-tools",
                "Bash(git:*)",
                "--",
                "--help",
                "한글 메시지",
            ]),
            &opts,
        )
        .unwrap();
        assert!(p.flag("--json"));
        assert_eq!(p.value("--model").as_deref(), Some("haiku"));
        assert_eq!(p.values("--allowed-tools"), ["Read", "Bash(git:*)"]);
        assert_eq!(p.positional, ["3", "--help", "한글 메시지"]);
        assert_eq!(p.dashdash, Some(1));
    }

    #[test]
    fn 모르는_옵션과_값이_빠진_옵션은_사용법_오류다() {
        let opts = [value("--title")];
        let e = parse("card new", &s(&["--모름"]), &opts).unwrap_err();
        assert_eq!(e.code(), 2);
        assert!(e.message().contains("card new의 알 수 없는 인자: --모름"));
        let e = parse("card new", &s(&["--title"]), &opts).unwrap_err();
        assert_eq!(e.code(), 2);
        assert!(e.message().contains("--title 뒤에 값이 필요합니다"));
    }

    #[test]
    fn 숫자가_아닌_번호는_사용법_오류다() {
        assert_eq!(card_number("일").unwrap_err().code(), 2);
        assert_eq!(node_id("x").unwrap_err().code(), 2);
        assert_eq!(ledger_id("-").unwrap_err().code(), 2);
        assert_eq!(card_number("007").unwrap(), 7);
    }
}

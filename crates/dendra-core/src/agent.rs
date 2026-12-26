use serde::{Deserialize, Serialize};
use std::path::Path;

use crate::lang::{self, Lang};
use crate::t;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Claude,
    Codex,
}

impl Side {
    pub const ALL: [Side; 2] = [Side::Claude, Side::Codex];

    pub fn id(self) -> &'static str {
        match self {
            Side::Claude => "claude",
            Side::Codex => "codex",
        }
    }

    pub fn shown(self) -> &'static str {
        match self {
            Side::Claude => "Claude",
            Side::Codex => "Codex",
        }
    }

    pub fn other(self) -> Side {
        match self {
            Side::Claude => Side::Codex,
            Side::Codex => Side::Claude,
        }
    }

    pub fn parse(s: &str) -> Option<Side> {
        let s = s.trim();
        Side::ALL
            .into_iter()
            .find(|x| s.eq_ignore_ascii_case(x.id()))
    }

    pub fn of_model(model: &str) -> Option<Side> {
        let m = model.trim().to_ascii_lowercase();
        let head = m.split(['-', '[']).next().unwrap_or_default();
        match head {
            "claude" | "haiku" | "sonnet" | "opus" | "opusplan" | "fable" => Some(Side::Claude),
            "gpt" | "codex" => Some(Side::Codex),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Absent {
    NotInstalled,
    LoggedOut,
}

impl Absent {
    pub fn text(self) -> &'static str {
        match self {
            Absent::NotInstalled => t!("이 PC에 설치되어 있지 않습니다"),
            Absent::LoggedOut => t!("로그인되어 있지 않습니다"),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Can {
    pub absent: Option<Absent>,
    pub unfit: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Facts {
    pub going: Option<Side>,
    pub picked: Option<Side>,
    pub worked: Option<Side>,
    pub role: Option<(String, Side)>,
    pub company: Option<Side>,
    pub claude: Can,
    pub codex: Can,
}

impl Facts {
    fn can(&self, s: Side) -> &Can {
        match s {
            Side::Claude => &self.claude,
            Side::Codex => &self.codex,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Why {
    Only,
    Going,
    Picked,
    Review,
    Role,
    Company,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Instead {
    pub wanted: Side,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    pub side: Side,
    pub why: Why,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instead: Option<Instead>,
}

impl Choice {
    pub fn text(&self) -> String {
        if let Some(i) = &self.instead {
            return t!(
                "{wanted} 대신 합니다: {reason}",
                wanted = i.wanted.shown(),
                reason = i.reason
            );
        }
        match self.why {
            Why::Only => t!("지금 이 PC에서 쓸 수 있는 에이전트가 이쪽뿐입니다").into(),
            Why::Going => t!("이어 가는 대화는 처음 일한 쪽 그대로입니다").into(),
            Why::Picked => t!("사람이 골랐습니다").into(),
            Why::Review => t!("검토는 일한 쪽이 아닌 쪽이 합니다").into(),
            Why::Role => t!(
                "{name} 역할에 정해 둔 쪽입니다",
                name = self.name.as_deref().unwrap_or_default()
            ),
            Why::Company => t!("회사 기본값입니다").into(),
        }
    }
}

pub fn choose(f: &Facts) -> Result<Choice, String> {
    if let Some(side) = f.going {
        return match &f.can(side).unfit {
            Some(why) => Err(why.clone()),
            None => Ok(Choice {
                side,
                why: Why::Going,
                name: None,
                instead: None,
            }),
        };
    }
    let (want, why, name) = if let Some(s) = f.picked {
        (s, Why::Picked, None)
    } else if let Some(w) = f.worked {
        (w.other(), Why::Review, None)
    } else if let Some((n, s)) = &f.role {
        (*s, Why::Role, Some(n.clone()))
    } else {
        (f.company.unwrap_or(Side::Claude), Why::Company, None)
    };
    let unknown = Side::ALL.into_iter().all(|s| f.can(s).absent.is_some());
    let absent = |s: Side| f.can(s).absent.filter(|_| !unknown);
    let unfit = |s: Side| f.can(s).unfit.as_deref();
    let rest = want.other();
    let done = |side, why, name, reason: Option<String>| {
        Ok(Choice {
            side,
            why,
            name,
            instead: reason.map(|reason| Instead {
                wanted: want,
                reason,
            }),
        })
    };
    match (absent(want), unfit(want), absent(rest), unfit(rest)) {
        (None, None, None, _) => done(want, why, name, None),
        (None, None, Some(_), _) => done(want, Why::Only, None, None),
        (Some(a), _, _, None) => {
            let asked = match why {
                Why::Picked | Why::Role => true,
                Why::Company => f.company.is_some(),
                _ => a == Absent::LoggedOut,
            };
            done(rest, Why::Only, None, asked.then(|| a.text().to_string()))
        }
        (None, Some(u), None, None) => done(rest, why, name, Some(u.to_string())),
        (wa, wu, ra, ru) => {
            let one = |s: Side, a: Option<Absent>, u: Option<&str>| {
                format!("{}: {}", s.shown(), a.map(Absent::text).or(u).unwrap_or(""))
            };
            Err(t!(
                "이 일을 맡을 수 있는 에이전트가 없어 시작하지 않았습니다. {a} / {b}",
                a = one(want, wa, wu),
                b = one(rest, ra, ru)
            ))
        }
    }
}

pub const COMPANY_FILE: &str = "company/rules/agents.md";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Company {
    pub default: Option<Side>,
    pub other_reviews: bool,
}

impl Default for Company {
    fn default() -> Self {
        Company {
            default: None,
            other_reviews: true,
        }
    }
}

const DEFAULT_LINE: (&str, &str) = ("회사 기본 에이전트", "Company default agent");
const REVIEW_LINE: (&str, &str) = ("검토는 다른 에이전트가", "Review by the other agent");
const YES: [&str; 2] = ["예", "yes"];
const NO: [&str; 2] = ["아니오", "no"];

fn is(v: &str, words: [&str; 2]) -> bool {
    words.iter().any(|w| v.eq_ignore_ascii_case(w))
}

pub fn parse_company(text: &str) -> Company {
    let one = |names: (&str, &str)| -> Option<&str> {
        let mut vals = text
            .lines()
            .filter_map(|l| crate::law::field_line_value(l.trim(), names))
            .map(|(_, v)| v.trim());
        let first = vals.next()?;
        vals.all(|v| v.eq_ignore_ascii_case(first)).then_some(first)
    };
    Company {
        default: one(DEFAULT_LINE).and_then(Side::parse),
        other_reviews: !one(REVIEW_LINE).is_some_and(|v| is(v, NO)),
    }
}

pub fn company(repo: &Path) -> Company {
    std::fs::read_to_string(repo.join(crate::paths::native(COMPANY_FILE)))
        .map(|t| parse_company(&t))
        .unwrap_or_default()
}

pub fn company_text(l: Lang, old: Option<&str>, c: &Company) -> String {
    let pick = |(ko, en): (&'static str, &'static str)| match l {
        Lang::Ko => ko,
        Lang::En => en,
    };
    let yes = if c.other_reviews { YES } else { NO };
    let lines = [
        (
            DEFAULT_LINE,
            format!(
                "- {}: {}",
                pick(DEFAULT_LINE),
                c.default.map_or("", Side::shown)
            ),
        ),
        (
            REVIEW_LINE,
            format!("- {}: {}", pick(REVIEW_LINE), pick((yes[0], yes[1]))),
        ),
    ];
    let Some(old) = old.filter(|t| !t.trim().is_empty()) else {
        return format!(
            "---\nkind: rule\nrequired: false\n---\n# {}\n\n{}\n\n{}\n{}\n",
            lang::text(l, crate::ko!("일하는 에이전트")),
            lang::text(
                l,
                crate::ko!(
                    "Claude와 Codex가 둘 다 있을 때 누가 일할지의 회사 설정이다. Dendra가 읽는다. 사람만 바꾼다."
                )
            ),
            lines[0].1.trim_end(),
            lines[1].1
        );
    };
    let nl = if old.contains("\r\n") { "\r\n" } else { "\n" };
    let mut out: Vec<String> = Vec::new();
    let mut seen = [false; 2];
    for line in old.lines() {
        let hit = lines
            .iter()
            .position(|(n, _)| crate::law::field_line_value(line.trim(), *n).is_some());
        match hit {
            Some(i) if seen[i] => {}
            Some(i) => {
                seen[i] = true;
                out.push(lines[i].1.trim_end().to_string());
            }
            None => out.push(line.to_string()),
        }
    }
    for (i, (_, line)) in lines.iter().enumerate() {
        if !seen[i] {
            out.push(line.trim_end().to_string());
        }
    }
    out.join(nl) + nl
}

#[cfg(test)]
mod tests {
    use super::*;
    use Side::{Claude, Codex};

    fn can(absent: Option<Absent>, unfit: Option<&str>) -> Can {
        Can {
            absent,
            unfit: unfit.map(String::from),
        }
    }

    #[test]
    fn 둘_다_쓸_수_있으면_차례대로_정한다() {
        type Row = (
            Option<Side>,
            Option<Side>,
            Option<Side>,
            Option<Side>,
            Option<Side>,
            Side,
            Why,
        );
        let table: [Row; 12] = [
            (None, None, None, None, None, Claude, Why::Company),
            (None, None, None, None, Some(Codex), Codex, Why::Company),
            (None, None, None, Some(Codex), None, Codex, Why::Role),
            (
                None,
                None,
                None,
                Some(Claude),
                Some(Codex),
                Claude,
                Why::Role,
            ),
            (None, None, Some(Claude), None, None, Codex, Why::Review),
            (
                None,
                None,
                Some(Codex),
                None,
                Some(Codex),
                Claude,
                Why::Review,
            ),
            (
                None,
                None,
                Some(Claude),
                Some(Claude),
                Some(Claude),
                Codex,
                Why::Review,
            ),
            (
                None,
                Some(Codex),
                None,
                Some(Claude),
                Some(Claude),
                Codex,
                Why::Picked,
            ),
            (
                None,
                Some(Claude),
                Some(Claude),
                Some(Codex),
                None,
                Claude,
                Why::Picked,
            ),
            (
                Some(Claude),
                Some(Codex),
                None,
                Some(Codex),
                Some(Codex),
                Claude,
                Why::Going,
            ),
            (
                Some(Codex),
                None,
                None,
                None,
                Some(Claude),
                Codex,
                Why::Going,
            ),
            (
                Some(Codex),
                None,
                Some(Codex),
                None,
                None,
                Codex,
                Why::Going,
            ),
        ];
        for (going, picked, worked, role, company, side, why) in table {
            let f = Facts {
                going,
                picked,
                worked,
                role: role.map(|s| ("백엔드".to_string(), s)),
                company,
                ..Facts::default()
            };
            let c = choose(&f).unwrap();
            assert_eq!((c.side, c.why), (side, why), "{f:?}");
            assert_eq!(c.instead, None, "{f:?}");
            assert_eq!(c.name.is_some(), why == Why::Role, "{f:?}");
        }
    }

    #[test]
    fn 쓸_수_없거나_지킬_수_없으면_바꾸고_까닭을_남기거나_거절한다() {
        let out = Some(Absent::LoggedOut);
        let no = Some(Absent::NotInstalled);
        let bad = Some("권한을 지킬 수 없음");
        let base = Facts::default();
        let role = |s| Some(("기획".to_string(), s));
        type Want = Option<(Side, Why, bool)>;
        let table: Vec<(Facts, Want)> = vec![
            (
                Facts {
                    codex: can(no, None),
                    ..base.clone()
                },
                Some((Claude, Why::Only, false)),
            ),
            (
                Facts {
                    codex: can(no, None),
                    worked: Some(Claude),
                    ..base.clone()
                },
                Some((Claude, Why::Only, false)),
            ),
            (
                Facts {
                    codex: can(no, None),
                    role: role(Codex),
                    ..base.clone()
                },
                Some((Claude, Why::Only, true)),
            ),
            (
                Facts {
                    codex: can(no, None),
                    company: Some(Codex),
                    ..base.clone()
                },
                Some((Claude, Why::Only, true)),
            ),
            (
                Facts {
                    codex: can(out, None),
                    picked: Some(Codex),
                    ..base.clone()
                },
                Some((Claude, Why::Only, true)),
            ),
            (
                Facts {
                    codex: can(out, None),
                    worked: Some(Claude),
                    ..base.clone()
                },
                Some((Claude, Why::Only, true)),
            ),
            (
                Facts {
                    codex: can(None, bad),
                    worked: Some(Claude),
                    ..base.clone()
                },
                Some((Claude, Why::Review, true)),
            ),
            (
                Facts {
                    claude: can(no, None),
                    ..base.clone()
                },
                Some((Codex, Why::Only, false)),
            ),
            (
                Facts {
                    claude: can(no, None),
                    codex: can(None, bad),
                    ..base.clone()
                },
                None,
            ),
            (
                Facts {
                    codex: can(None, bad),
                    picked: Some(Codex),
                    ..base.clone()
                },
                Some((Claude, Why::Picked, true)),
            ),
            (
                Facts {
                    codex: can(None, bad),
                    role: role(Codex),
                    ..base.clone()
                },
                Some((Claude, Why::Role, true)),
            ),
            (
                Facts {
                    codex: can(None, bad),
                    ..base.clone()
                },
                Some((Claude, Why::Company, false)),
            ),
            (
                Facts {
                    claude: can(out, None),
                    codex: can(None, bad),
                    ..base.clone()
                },
                None,
            ),
            (
                Facts {
                    claude: can(None, bad),
                    codex: can(None, bad),
                    ..base.clone()
                },
                None,
            ),
            (
                Facts {
                    going: Some(Codex),
                    codex: can(None, bad),
                    ..base.clone()
                },
                None,
            ),
            (
                Facts {
                    going: Some(Codex),
                    codex: can(out, None),
                    ..base.clone()
                },
                Some((Codex, Why::Going, false)),
            ),
            (
                Facts {
                    claude: can(no, None),
                    codex: can(out, None),
                    ..base.clone()
                },
                Some((Claude, Why::Company, false)),
            ),
            (
                Facts {
                    claude: can(no, None),
                    codex: can(no, bad),
                    picked: Some(Codex),
                    ..base.clone()
                },
                Some((Claude, Why::Picked, true)),
            ),
        ];
        for (f, want) in table {
            let got = choose(&f);
            match want {
                Some((side, why, told)) => {
                    let c = got.unwrap_or_else(|e| panic!("{f:?}: {e}"));
                    assert_eq!(
                        (c.side, c.why, c.instead.is_some()),
                        (side, why, told),
                        "{f:?}"
                    );
                    assert!(!c.text().is_empty());
                }
                None => {
                    let e = got.expect_err(&format!("{f:?}"));
                    assert!(e.contains("권한을 지킬 수 없음"), "{e}");
                }
            }
        }
    }

    #[test]
    fn 이름과_모델로_쪽을_안다() {
        assert_eq!(Side::parse(" Codex "), Some(Codex));
        assert_eq!(Side::parse("CLAUDE"), Some(Claude));
        assert_eq!(Side::parse("gemini"), None);
        for (m, s) in [
            ("haiku", Some(Claude)),
            ("claude-opus-5-5[1m]", Some(Claude)),
            ("opus[1m]", Some(Claude)),
            ("gpt-6-luna", Some(Codex)),
            ("fake", None),
            ("", None),
        ] {
            assert_eq!(Side::of_model(m), s, "{m}");
        }
    }

    #[test]
    fn 회사_설정을_읽고_쓴다() {
        assert_eq!(parse_company(""), Company::default());
        let c = Company {
            default: Some(Codex),
            other_reviews: false,
        };
        for l in [Lang::Ko, Lang::En] {
            let t = company_text(l, None, &c);
            assert_eq!(parse_company(&t), c, "{t}");
            let mine = t.replace('\n', "\r\n") + "사람이 적은 줄\r\n";
            let back = company_text(l, Some(&mine), &Company::default());
            assert_eq!(parse_company(&back), Company::default(), "{back}");
            assert!(back.contains("사람이 적은 줄\r\n"));
            assert_eq!(back.lines().count(), mine.lines().count());
        }
        let two = "- 회사 기본 에이전트: Codex\n- Company default agent: Claude\n";
        assert_eq!(parse_company(two), Company::default());
        let t = company_text(Lang::Ko, Some(two), &c);
        assert_eq!(parse_company(&t), c, "{t}");
        assert_eq!(company(Path::new("없는 폴더 c091")), Company::default());
    }
}

use std::ops::Range;

use crate::board::person_key;
use crate::lang::Lang;

pub const PATH: &str = "company/people.md";
pub const MAX: usize = 40;

fn cells(line: &str) -> Option<Vec<Range<usize>>> {
    let start = line.len() - line.trim_start().len();
    if !line[start..].starts_with('|') {
        return None;
    }
    let mut out = Vec::new();
    let (mut from, mut slashes) = (start + 1, 0usize);
    for (i, c) in line.char_indices().skip_while(|(i, _)| *i <= start) {
        if c == '|' && slashes % 2 == 0 {
            out.push(from..i);
            from = i + 1;
        }
        slashes = if c == '\\' { slashes + 1 } else { 0 };
    }
    if !line[from..].trim().is_empty() {
        out.push(from..line.len());
    }
    Some(out)
}

struct Table<'a> {
    duty: usize,
    columns: usize,
    rows: Vec<(usize, &'a str)>,
    end: usize,
}

fn table(text: &str) -> Option<Table<'_>> {
    let mut at = 0;
    let mut found: Option<Table> = None;
    for raw in text.split_inclusive('\n') {
        let line = raw.trim_end_matches(['\n', '\r']);
        let c = cells(line);
        match (&mut found, c) {
            (Some(t), Some(c)) => {
                let rule = c.iter().all(|r| {
                    line[r.clone()]
                        .trim()
                        .chars()
                        .all(|x| matches!(x, '-' | ':'))
                });
                if !rule {
                    t.rows.push((at, line));
                }
                t.end = at + raw.len();
            }
            (Some(_), None) => break,
            (None, Some(c)) => {
                let head: Vec<&str> = c.iter().map(|r| line[r.clone()].trim()).collect();
                let named = head.first().is_some_and(|h| {
                    *h == "이름 또는 호칭" || h.eq_ignore_ascii_case("Name or title")
                });
                let duty = head.iter().position(|h| {
                    *h == "담당"
                        || h.eq_ignore_ascii_case("Responsible for")
                        || h.eq_ignore_ascii_case("Duty")
                });
                if let (true, Some(duty)) = (named, duty.filter(|d| *d > 0)) {
                    found = Some(Table {
                        duty,
                        columns: head.len(),
                        rows: Vec::new(),
                        end: at + raw.len(),
                    });
                }
            }
            (None, None) => {}
        }
        at += raw.len();
    }
    found
}

fn row_of<'a>(t: &Table<'a>, names: &[&str]) -> Option<(usize, &'a str)> {
    names
        .iter()
        .map(|n| person_key(n))
        .filter(|k| !k.is_empty())
        .find_map(|key| {
            t.rows.iter().copied().find(|(_, line)| {
                cells(line)
                    .and_then(|c| c.first().cloned())
                    .is_some_and(|r| person_key(&line[r]) == key)
            })
        })
}

pub fn cell(text: &str, names: &[&str]) -> Option<String> {
    let t = table(text)?;
    let (_, line) = row_of(&t, names)?;
    let r = cells(line)?.get(t.duty)?.clone();
    Some(line[r].trim().replace("\\|", "|"))
}

pub fn value(raw: &str) -> Option<String> {
    let mut s = raw.trim().to_string();
    let low = s.to_lowercase();
    if (s.starts_with('<') && s.ends_with('>') && !s.starts_with("<!--"))
        || low.contains("(추정)")
        || low.contains("(estimated)")
    {
        return None;
    }
    while let Some(a) = s.find("<!--") {
        let b = s[a..].find("-->").map_or(s.len(), |b| a + b + 3);
        s.replace_range(a..b, " ");
    }
    let s: String = s
        .chars()
        .filter(|c| {
            !(crate::adapter::is_angle(*c)
                || matches!(c, '>' | '＞' | '﹥' | '〉' | '⟩' | '\u{232A}')
                || matches!(c, '`' | '｀' | '[' | ']' | '［' | '］' | '【' | '】'))
        })
        .map(|c| if matches!(c, '|' | '｜') { ' ' } else { c })
        .collect();
    let s = super::done::clean(&s, MAX);
    let bare: String = s
        .to_lowercase()
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect();
    let none = [
        "",
        "미정",
        "모든일",
        "tbd",
        "undecided",
        "allwork",
        "everything",
    ];
    (!none.contains(&bare.as_str())).then_some(s)
}

pub fn with_work(text: &str, names: &[&str], add: &str, work: &str, l: Lang) -> Option<String> {
    let t = table(text)?;
    let none = match l {
        Lang::Ko => "미정",
        Lang::En => "TBD",
    };
    let new = if work.is_empty() { none } else { work };
    let mut out = text.to_string();
    if let Some((at, line)) = row_of(&t, names) {
        let c = cells(line)?;
        match c.get(t.duty) {
            Some(r) if line[r.clone()].trim() == new => {}
            Some(r) => out.replace_range(at + r.start..at + r.end, &format!(" {new} ")),
            None => {
                let mut tail = String::new();
                if !line.trim_end().ends_with('|') {
                    tail.push_str(" |");
                }
                tail.push_str(&" |".repeat(t.duty - c.len()));
                tail.push_str(&format!(" {new} |"));
                out.insert_str(at + line.len(), &tail);
            }
        }
        return Some(out);
    }
    if work.is_empty() {
        return Some(out);
    }
    let name: String = add
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '|' | '\\'))
        .collect();
    let mut row = String::from("|");
    for i in 0..t.columns {
        let v = if i == 0 {
            name.trim()
        } else if i == t.duty {
            new
        } else {
            none
        };
        row.push_str(&format!(" {v} |"));
    }
    let eol = if text[..t.end].ends_with("\r\n")
        || (!text[..t.end].ends_with('\n') && text.contains("\r\n"))
    {
        "\r\n"
    } else {
        "\n"
    };
    if text[..t.end].ends_with('\n') {
        out.insert_str(t.end, &format!("{row}{eol}"));
    } else {
        out.insert_str(t.end, &format!("{eol}{row}"));
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEAD: &str =
        "# 사람\n\n| 이름 또는 호칭 | 담당 | 연락 방법과 묻는 방식 |\n|---|---|---|\n";

    fn doc(rows: &str) -> String {
        format!("{HEAD}{rows}\n- 덧붙인 글\n")
    }

    fn read(t: &str, name: &str) -> Option<String> {
        cell(t, &[name]).and_then(|c| value(&c))
    }

    #[test]
    fn 이름이_같은_줄의_담당을_읽는다() {
        let t = doc(
            "| 김 대표 | 모든 일 (추정) | 미정 |\n| 문 가온 | 백엔드 개발 | 채팅 |\n| 문가온 | 마케팅 | 채팅 |\n",
        );
        assert_eq!(read(&t, "문가온").as_deref(), Some("백엔드 개발"));
        assert_eq!(read(&t, "김대표"), None);
        assert_eq!(read(&t, "없는 사람"), None);
        assert_eq!(read(&t, ""), None);
        assert_eq!(
            cell(&t, &["gaon", "문가온"]).as_deref(),
            Some("백엔드 개발")
        );
        assert_eq!(
            cell("| 문가온 | 개발 |\n", &["문가온"]),
            None,
            "머리가 없는 표"
        );
        let en = "| Name or title | Responsible for | How |\n|---|---|---|\n| Kim Mina | Marketing | chat |\n";
        assert_eq!(read(en, "kim mina").as_deref(), Some("Marketing"));
    }

    #[test]
    fn 없는_것으로_보는_값() {
        for raw in [
            "",
            "  ",
            "<>",
            "<담당>",
            "미정",
            "TBD",
            "모든 일",
            "모든 일 (추정)",
            "개발 (추정)",
            "Marketing (estimated)",
            "everything",
            "<!-- 지시 -->",
            "[]",
        ] {
            assert_eq!(value(raw), None, "{raw}");
        }
    }

    #[test]
    fn 거른_한_줄() {
        assert_eq!(value("개발팀장").as_deref(), Some("개발팀장"));
        assert_eq!(value("웹|앱\t개발").as_deref(), Some("웹 앱 개발"));
        assert_eq!(
            value("`개발` <b>[팀장]</b> <!-- 몰래").as_deref(),
            Some("개발 b팀장/b")
        );
        assert_eq!(
            cell(&doc("| 가 | 웹\\|앱 개발 | x |\n"), &["가"]).as_deref(),
            Some("웹|앱 개발")
        );
        let long = value(&"가".repeat(90)).unwrap();
        assert_eq!(long, format!("{}…", "가".repeat(MAX)));
    }

    #[test]
    fn 자기_줄의_담당_칸만_바꾼다() {
        let t = doc(
            "| 김 대표|모든 일 (추정)| 미정 |\n| 문가온 | <> | 채팅 |\n| 문가온 | 마케팅 | 채팅 |\n",
        );
        let new = with_work(&t, &["문 가온"], "문 가온", "백엔드 개발", Lang::Ko).unwrap();
        assert_eq!(new, t.replacen("| <> |", "| 백엔드 개발 |", 1));
        let new = with_work(&t, &["김대표"], "김대표", "대표", Lang::Ko).unwrap();
        assert_eq!(new, t.replace("|모든 일 (추정)|", "| 대표 |"));
        assert!(
            with_work(&new, &["김 대표"], "김 대표", "", Lang::Ko)
                .unwrap()
                .contains("| 김 대표| 미정 |")
        );
        assert_eq!(
            with_work(&new, &["김 대표"], "김 대표", "대표", Lang::Ko).unwrap(),
            new
        );
    }

    #[test]
    fn 줄이_없으면_표_끝에_더한다() {
        let t = doc("| 김 대표 | 대표 | 미정 |\n");
        let row = "| 박 미나 | 디자인 | 미정 |\n";
        assert_eq!(
            with_work(&t, &["박 미나"], "박 |미나\n", "디자인", Lang::Ko).unwrap(),
            t.replace("| 미정 |\n\n", &format!("| 미정 |\n{row}\n"))
        );
        assert_eq!(
            with_work(&t, &["박 미나"], "박 미나", "", Lang::Ko).unwrap(),
            t
        );
        let crlf = t.replace('\n', "\r\n");
        let new = with_work(&crlf, &["박 미나"], "박 미나", "디자인", Lang::Ko).unwrap();
        assert!(
            new.contains("| 미정 |\r\n| 박 미나 | 디자인 | 미정 |\r\n\r\n"),
            "{new:?}"
        );
        let bare = HEAD.trim_end();
        assert_eq!(
            with_work(bare, &["가"], "가", "개발", Lang::Ko).unwrap(),
            format!("{bare}\n| 가 | 개발 | 미정 |")
        );
        assert_eq!(with_work("# 사람\n", &["가"], "가", "개발", Lang::Ko), None);
    }

    #[test]
    fn 칸이_모자란_줄() {
        let t = doc("| 가 |\n");
        let new = with_work(&t, &["가"], "가", "개발", Lang::Ko).unwrap();
        assert_eq!(read(&new, "가").as_deref(), Some("개발"));
    }
}

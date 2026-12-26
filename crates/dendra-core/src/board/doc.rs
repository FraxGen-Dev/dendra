#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub text: String,
    pub end: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Doc {
    pub bom: bool,
    pub lines: Vec<Line>,
    pub nl: &'static str,
}

const BOM: char = '\u{feff}';

impl Doc {
    pub fn parse(s: &str) -> Doc {
        let (bom, body) = match s.strip_prefix(BOM) {
            Some(rest) => (true, rest),
            None => (false, s),
        };
        let mut lines = Vec::new();
        let (mut crlf, mut lf) = (0usize, 0usize);
        let mut rest = body;
        while !rest.is_empty() {
            match rest.find('\n') {
                Some(i) => {
                    let raw = &rest[..i];
                    let (text, end) = match raw.strip_suffix('\r') {
                        Some(t) => {
                            crlf += 1;
                            (t, "\r\n")
                        }
                        None => {
                            lf += 1;
                            (raw, "\n")
                        }
                    };
                    lines.push(Line {
                        text: text.to_string(),
                        end,
                    });
                    rest = &rest[i + 1..];
                }
                None => {
                    lines.push(Line {
                        text: rest.to_string(),
                        end: "",
                    });
                    rest = "";
                }
            }
        }
        let nl = if crlf > lf { "\r\n" } else { "\n" };
        Doc { bom, lines, nl }
    }

    pub fn render(&self) -> String {
        let mut s = String::new();
        if self.bom {
            s.push(BOM);
        }
        for l in &self.lines {
            s.push_str(&l.text);
            s.push_str(l.end);
        }
        s
    }

    pub fn insert(&mut self, at: usize, text: String) {
        if at > 0 && self.lines[at - 1].end.is_empty() {
            self.lines[at - 1].end = self.nl;
        }
        let end = self.nl;
        self.lines.insert(at, Line { text, end });
    }

    pub fn fenced(&self) -> Vec<bool> {
        let mut out = Vec::with_capacity(self.lines.len());
        let mut open: Option<&str> = None;
        for l in &self.lines {
            let t = l.text.trim_start();
            let fence = if t.starts_with("```") {
                Some("```")
            } else if t.starts_with("~~~") {
                Some("~~~")
            } else {
                None
            };
            match (open, fence) {
                (None, Some(f)) => {
                    open = Some(f);
                    out.push(true);
                }
                (Some(o), Some(f)) if o == f => {
                    open = None;
                    out.push(true);
                }
                (Some(_), _) => out.push(true),
                (None, None) => out.push(false),
            }
        }
        out
    }

    pub fn layout(&self) -> Layout {
        let fenced = self.fenced();
        let mut title = None;
        let mut header_end = self.lines.len();
        let mut sections: Vec<Section> = Vec::new();
        for (i, l) in self.lines.iter().enumerate() {
            if fenced[i] {
                continue;
            }
            match heading(&l.text) {
                Some((1, _)) => {
                    if title.is_none() && sections.is_empty() && header_end == self.lines.len() {
                        title = Some(i);
                    } else if let Some(s) = sections.last_mut()
                        && s.end == self.lines.len()
                    {
                        s.end = i;
                    }
                }
                Some((2, name)) => {
                    if header_end == self.lines.len() {
                        header_end = i;
                    }
                    if let Some(s) = sections.last_mut()
                        && s.end == self.lines.len()
                    {
                        s.end = i;
                    }
                    sections.push(Section {
                        key: squash(&name),
                        heading: i,
                        end: self.lines.len(),
                    });
                }
                _ => {}
            }
        }
        Layout {
            title,
            header_end,
            sections,
            fenced,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Layout {
    pub title: Option<usize>,
    pub header_end: usize,
    pub sections: Vec<Section>,
    pub fenced: Vec<bool>,
}

#[derive(Debug, Clone)]
pub struct Section {
    pub key: String,
    pub heading: usize,
    pub end: usize,
}

impl Layout {
    pub fn section(&self, name: &str) -> Option<&Section> {
        let key = squash(name);
        self.sections.iter().find(|s| s.key == key)
    }
}

pub fn squash(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

pub fn heading(text: &str) -> Option<(usize, String)> {
    let indent = text.len() - text.trim_start_matches(' ').len();
    if indent > 3 {
        return None;
    }
    let t = &text[indent..];
    let level = t.len() - t.trim_start_matches('#').len();
    if level == 0 || level > 6 {
        return None;
    }
    let rest = &t[level..];
    if !(rest.is_empty() || rest.starts_with(' ') || rest.starts_with('\t')) {
        return None;
    }
    Some((level, rest.trim().to_string()))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldLine {
    pub line: usize,
    pub key: String,
    pub value_at: usize,
}

pub fn field_line(i: usize, text: &str) -> Option<FieldLine> {
    let t = text.trim_start();
    let lead = text.len() - t.len();
    let mut chars = t.char_indices();
    let (_, b) = chars.next()?;
    if !matches!(b, '-' | '*' | '+') {
        return None;
    }
    let after = &t[1..];
    if !after.starts_with([' ', '\t']) {
        return None;
    }
    let colon = after.find([':', '：'])?;
    let label = &after[..colon];
    let key = squash(label);
    if key.is_empty() || key.starts_with('[') {
        return None;
    }
    let colon_len = after[colon..].chars().next()?.len_utf8();
    let rest = &after[colon + colon_len..];
    let pad = rest.len() - rest.trim_start().len();
    Some(FieldLine {
        line: i,
        key,
        value_at: lead + 1 + colon + colon_len + pad,
    })
}

pub fn real_value(v: &str) -> Option<String> {
    let v = v.trim();
    if v.is_empty() || (v.starts_with('<') && v.ends_with('>')) {
        None
    } else {
        Some(v.to_string())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckLine {
    pub line: usize,
    pub checked: bool,
    pub mark_at: usize,
    pub text: String,
}

pub fn check_line(i: usize, text: &str) -> Option<CheckLine> {
    let t = text.trim_start();
    let lead = text.len() - t.len();
    let b = t.chars().next()?;
    if !matches!(b, '-' | '*' | '+') {
        return None;
    }
    let after = &t[1..];
    let body = after.trim_start();
    if body.len() == after.len() {
        return None;
    }
    let pad = after.len() - body.len();
    let bytes = body.as_bytes();
    if bytes.len() < 3 || bytes[0] != b'[' || bytes[2] != b']' {
        return None;
    }
    let checked = match bytes[1] {
        b' ' => false,
        b'x' | b'X' => true,
        _ => return None,
    };
    Some(CheckLine {
        line: i,
        checked,
        mark_at: lead + 1 + pad + 1,
        text: body[3..].trim().to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 읽고_다시_쓰면_바이트까지_같다() {
        for s in [
            "",
            "한 줄",
            "a\nb\n",
            "a\r\nb\r\n",
            "a\r\nb\nc",
            "\u{feff}# 001 제목\r\n\r\n- 상태: 대기\r\n",
            "끝에 CR만\r",
            "\n\n\n",
        ] {
            assert_eq!(Doc::parse(s).render(), s, "{s:?}");
        }
    }

    #[test]
    fn 새_줄은_많은_쪽의_줄_끝을_쓴다() {
        let mut d = Doc::parse("a\r\nb\r\nc");
        assert_eq!(d.nl, "\r\n");
        let n = d.lines.len();
        d.insert(n, "d".into());
        assert_eq!(d.render(), "a\r\nb\r\nc\r\nd\r\n");
        let mut d = Doc::parse("a\nb\n");
        d.insert(1, "끼움".into());
        assert_eq!(d.render(), "a\n끼움\nb\n");
    }

    #[test]
    fn 칸_줄과_체크_줄을_알아본다() {
        let f = field_line(0, "- 서비스 / 기능: 결제 / 환불").unwrap();
        assert_eq!(f.key, "서비스/기능");
        assert_eq!(&"- 서비스 / 기능: 결제 / 환불"[f.value_at..], "결제 / 환불");
        let t = "  *  상태 ：진행 (메모)";
        let f = field_line(0, t).unwrap();
        assert_eq!(f.key, "상태");
        assert_eq!(&t[f.value_at..], "진행 (메모)");
        assert!(field_line(0, "-상태: 진행").is_none());
        assert!(field_line(0, "상태: 진행").is_none());
        assert!(field_line(0, "- [ ] 조건: 쌍점 있음").is_none());

        let c = check_line(3, "- [x] 끝났다").unwrap();
        assert!(c.checked);
        assert_eq!(c.text, "끝났다");
        let t = "  * [ ]   공백 많음  ";
        let c = check_line(0, t).unwrap();
        assert!(!c.checked);
        assert_eq!(&t[c.mark_at..c.mark_at + 1], " ");
        assert_eq!(c.text, "공백 많음");
        assert!(check_line(0, "- [X]붙음").unwrap().checked);
        assert!(check_line(0, "- [?] 모름").is_none());
        assert!(check_line(0, "- 그냥 줄").is_none());
        assert!(check_line(0, "-[ ] 띄움 없음").is_none());
    }

    #[test]
    fn 코드_블록_안의_제목은_절로_보지_않는다() {
        let d = Doc::parse(
            "# 1 가\n- 상태: 대기\n## 할 일\n```\n## 가짜\n```\n### 작은 제목\n## 기록\n- x\n",
        );
        let l = d.layout();
        assert_eq!(l.title, Some(0));
        assert_eq!(l.header_end, 2);
        let keys: Vec<_> = l.sections.iter().map(|s| s.key.as_str()).collect();
        assert_eq!(keys, ["할일", "기록"]);
        assert_eq!(l.section("할 일").unwrap().end, 7);
        assert_eq!(l.section("기록").unwrap().end, 9);
    }
}

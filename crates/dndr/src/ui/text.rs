use ratatui::text::Span;

pub fn char_width(c: char) -> usize {
    let mut buf = [0u8; 4];
    Span::raw(&*c.encode_utf8(&mut buf)).width()
}

pub fn width(s: &str) -> usize {
    Span::raw(s).width()
}

pub fn clean(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '→' => out.push_str("->"),
            '←' => out.push_str("<-"),
            '·' => out.push('/'),
            '…' => out.push_str("..."),
            '：' => out.push(':'),
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

pub fn fit(s: &str, max: usize) -> String {
    let s = clean(s);
    if width(&s) <= max {
        return s;
    }
    let mark = if max >= 4 { ".." } else { "" };
    let room = max - mark.len();
    let mut out = String::new();
    let mut w = 0;
    for c in s.chars() {
        let cw = char_width(c);
        if w + cw > room {
            break;
        }
        w += cw;
        out.push(c);
    }
    out.push_str(mark);
    out
}

pub fn pad(s: &str, w: usize) -> String {
    let mut t = fit(s, w);
    let n = w.saturating_sub(width(&t));
    t.extend(std::iter::repeat_n(' ', n));
    t
}

pub fn wrap(s: &str, w: usize) -> Vec<String> {
    let w = w.max(2);
    let mut out = Vec::new();
    for raw in s.split('\n') {
        let line = clean(raw.trim_end_matches('\r'));
        let mut cur = String::new();
        let mut cw = 0;
        for c in line.chars() {
            let x = char_width(c);
            if cw + x > w {
                out.push(std::mem::take(&mut cur));
                cw = 0;
            }
            cur.push(c);
            cw += x;
        }
        out.push(cur);
    }
    out
}

pub fn wrap_words(s: &str, w: usize) -> Vec<String> {
    let w = w.max(2);
    let mut out = Vec::new();
    for raw in s.split('\n') {
        let line = clean(raw.trim_end_matches('\r'));
        let mut cur = String::new();
        let mut cw = 0;
        for word in line.split(' ').filter(|x| !x.is_empty()) {
            let ww = width(word);
            let gap = usize::from(!cur.is_empty());
            if cw + gap + ww <= w {
                if gap == 1 {
                    cur.push(' ');
                }
                cur.push_str(word);
                cw += gap + ww;
                continue;
            }
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
                cw = 0;
            }
            if ww <= w {
                cur.push_str(word);
                cw = ww;
                continue;
            }
            for c in word.chars() {
                let x = char_width(c);
                if cw + x > w {
                    out.push(std::mem::take(&mut cur));
                    cw = 0;
                }
                cur.push(c);
                cw += x;
            }
        }
        out.push(cur);
    }
    out
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Input {
    chars: Vec<char>,
    cursor: usize,
}

impl Input {
    pub fn text(&self) -> String {
        self.chars.iter().collect()
    }

    pub fn is_blank(&self) -> bool {
        self.chars.iter().all(|c| c.is_whitespace())
    }

    pub fn clear(&mut self) {
        self.chars.clear();
        self.cursor = 0;
    }

    pub fn set(&mut self, s: &str) {
        self.chars = s.chars().collect();
        self.cursor = self.chars.len();
    }

    pub fn insert(&mut self, c: char) {
        self.chars.insert(self.cursor, c);
        self.cursor += 1;
    }

    pub fn backspace(&mut self) {
        if self.cursor > 0 {
            self.cursor -= 1;
            self.chars.remove(self.cursor);
        }
    }

    pub fn delete(&mut self) {
        if self.cursor < self.chars.len() {
            self.chars.remove(self.cursor);
        }
    }

    pub fn left(&mut self) {
        self.cursor = self.cursor.saturating_sub(1);
    }

    pub fn right(&mut self) {
        self.cursor = (self.cursor + 1).min(self.chars.len());
    }

    pub fn home(&mut self) {
        self.cursor = 0;
    }

    pub fn end(&mut self) {
        self.cursor = self.chars.len();
    }

    pub fn view(&self, w: usize) -> (String, usize) {
        let shown = |c: char| if c == '\n' { '/' } else { c };
        let w = w.max(2);
        let mut start = self.cursor;
        let mut before = 0;
        while start > 0 {
            let cw = char_width(shown(self.chars[start - 1]));
            if before + cw + 1 > w {
                break;
            }
            before += cw;
            start -= 1;
        }
        let mut out = String::new();
        let mut used = 0;
        for &c in &self.chars[start..] {
            let c = shown(c);
            let cw = char_width(c);
            if used + cw > w {
                break;
            }
            used += cw;
            out.push(c);
        }
        (out, before)
    }
}

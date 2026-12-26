use dendra_core::board::doc::Doc;
use dendra_core::lang::Lang;
use dendra_core::{t, t_in};

use super::flow::{
    Ans, Answers, Ctx, Scope, Val, eval, item_label, render, render_cell, render_self,
};
use super::spec::{Form, Question, Spec, Target};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Loc {
    Item(String),
    Cell(String, usize),
    Section(String),
    Rows(String),
    Title,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Edit {
    pub file: String,
    pub loc: Loc,
    pub value: String,
}

pub fn edits(spec: &Spec, answers: &Answers, ctx: &Ctx) -> Vec<Edit> {
    edits_of(&spec.questions, spec, answers, ctx)
}

pub fn edits_of(qs: &[Question], spec: &Spec, answers: &Answers, ctx: &Ctx) -> Vec<Edit> {
    let mut out: Vec<Edit> = Vec::new();
    let top = Scope::top(answers);
    for q in qs {
        if let Some(w) = &q.when
            && !eval(spec, w, &top)
        {
            continue;
        }
        let Some(a) = answers.get(&q.id) else {
            continue;
        };
        if q.form == Form::Group {
            let Val::Group(g) = &a.val else { continue };
            for t in &q.targets {
                if !t.when.as_ref().is_none_or(|w| eval(spec, w, &top)) {
                    continue;
                }
                let (Some(rows), Some(row)) = (&t.rows, &t.row) else {
                    continue;
                };
                let lines: Vec<String> = g
                    .items
                    .iter()
                    .map(|i| {
                        let label = item_label(i);
                        let sc = Scope {
                            top: answers,
                            item: Some(i),
                            item_label: label.as_deref(),
                        };
                        render_cell(spec, row, &sc, ctx, true, None)
                    })
                    .collect();
                push(
                    &mut out,
                    Edit {
                        file: t.file.clone(),
                        loc: Loc::Rows(rows.clone()),
                        value: lines.join("\n"),
                    },
                );
            }
            for i in &g.items {
                let label = item_label(i);
                let sc = Scope {
                    top: answers,
                    item: Some(i),
                    item_label: label.as_deref(),
                };
                for f in &q.fields {
                    let Some(fa) = i.get(&f.id) else { continue };
                    for t in &f.targets {
                        if let Some(e) = edit_for(spec, t, &sc, ctx, fa) {
                            push(&mut out, e);
                        }
                    }
                }
            }
            continue;
        }
        for t in &q.targets {
            if let Some(e) = edit_for(spec, t, &top, ctx, a) {
                push(&mut out, e);
            }
        }
    }
    out
}

fn push(out: &mut Vec<Edit>, e: Edit) {
    if !out.iter().any(|x| x.file == e.file && x.loc == e.loc) {
        out.push(e);
    }
}

pub fn edit_for(spec: &Spec, t: &Target, s: &Scope, ctx: &Ctx, a: &Ans) -> Option<Edit> {
    if !t.when.as_ref().is_none_or(|w| eval(spec, w, s)) {
        return None;
    }
    let loc = if let Some(i) = &t.item {
        Loc::Item(i.clone())
    } else if let Some((r, c)) = &t.cell {
        Loc::Cell(r.clone(), *c)
    } else if let Some(sec) = &t.section {
        Loc::Section(sec.clone())
    } else if t.title {
        Loc::Title
    } else if let Some(r) = &t.rows {
        Loc::Rows(r.clone())
    } else {
        return None;
    };
    let tpl = t.value.as_deref().or(t.row.as_deref()).unwrap_or("{self}");
    let value = match loc {
        Loc::Cell(..) | Loc::Rows(_) => render_cell(spec, tpl, s, ctx, true, Some(a)),
        _ => render_self(spec, tpl, s, ctx, true, a),
    };
    let file = render(spec, &t.file, s, ctx, false);
    let value = if asset_file(&file) {
        hide_path(spec.lang(), &value)
    } else {
        value
    };
    Some(Edit { file, loc, value })
}

// ---------------------------------------------------------------------------------------------

fn asset_file(file: &str) -> bool {
    file.starts_with("services/") && file.ends_with("/assets.md")
}

pub fn hide_path(l: Lang, v: &str) -> String {
    let t = v.trim().trim_matches(['`', '"', '\'']).trim();
    let b = t.as_bytes();
    let drive =
        b.len() > 2 && b[0].is_ascii_alphabetic() && b[1] == b':' && matches!(b[2], b'\\' | b'/');
    if !(drive || t.starts_with("\\\\") || t.starts_with('/') && !t.starts_with("//")) {
        return v.to_string();
    }
    let name = t
        .split(['\\', '/'])
        .rfind(|p| !p.is_empty() && !p.ends_with(':'))
        .unwrap_or("?");
    t_in!(l, "이 PC의 `{name}` 폴더(주소는 적지 않음)", name = name)
}

fn hide_written(l: Lang, doc: &mut Doc) {
    for line in &mut doc.lines {
        let Some((head, value)) = line.text.split_once(':') else {
            continue;
        };
        if !head.trim_start().starts_with("- ") {
            continue;
        }
        let hidden = hide_path(l, value.trim());
        if hidden != value.trim() {
            line.text = format!("{head}: {hidden}");
        }
    }
}

pub fn is_placeholder(v: &str) -> bool {
    let t = v.trim();
    t.starts_with('<') && t.ends_with('>')
}

pub fn apply(l: Lang, doc: &mut Doc, e: &Edit, was: Option<&str>) -> Result<bool, String> {
    if asset_file(&e.file) {
        hide_written(l, doc);
    }
    let fenced = doc.fenced();
    let same = |cur: &str| match was {
        None => true,
        Some(w) => cur.trim() == w.trim() || is_placeholder(cur),
    };
    let nl = doc.nl;
    match &e.loc {
        Loc::Item(label) => {
            for (i, l) in doc.lines.iter_mut().enumerate() {
                if fenced[i] {
                    continue;
                }
                let Some(rest) = l.text.trim_start().strip_prefix("- ") else {
                    continue;
                };
                let Some(cur) = rest
                    .strip_prefix(label.as_str())
                    .and_then(|r| r.strip_prefix(':'))
                else {
                    continue;
                };
                if !same(cur) {
                    return Ok(false);
                }
                let indent = &l.text[..l.text.len() - l.text.trim_start().len()];
                l.text = format!("{indent}- {label}: {}", one_line(&e.value));
                return Ok(true);
            }
            Err(t!(
                "칸을 찾지 못했습니다: {file} > {label}",
                file = e.file,
                label = label
            ))
        }
        Loc::Cell(row, col) => {
            for (i, l) in doc.lines.iter_mut().enumerate() {
                if fenced[i] {
                    continue;
                }
                let Some(mut cells) = table_cells(&l.text) else {
                    continue;
                };
                if cells.first().map(|c| c.trim()) != Some(row.as_str()) || *col >= cells.len() {
                    continue;
                }
                if !same(&cells[*col]) {
                    return Ok(false);
                }
                cells[*col] = one_line(&e.value);
                l.text = table_line(&cells);
                return Ok(true);
            }
            Err(t!(
                "칸을 찾지 못했습니다: {file} > {row} > {col}",
                file = e.file,
                row = row,
                col = col
            ))
        }
        Loc::Title => {
            for (i, l) in doc.lines.iter_mut().enumerate() {
                if fenced[i] {
                    continue;
                }
                if let Some(cur) = l.text.strip_prefix("# ") {
                    if !same(cur) {
                        return Ok(false);
                    }
                    l.text = format!("# {}", one_line(&e.value));
                    return Ok(true);
                }
            }
            Err(t!("제목 줄을 찾지 못했습니다: {file}", file = e.file))
        }
        Loc::Section(name) => {
            let start = doc
                .lines
                .iter()
                .enumerate()
                .position(|(i, l)| !fenced[i] && l.text.trim() == format!("## {name}"))
                .ok_or_else(|| {
                    t!(
                        "절을 찾지 못했습니다: {file} > {name}",
                        file = e.file,
                        name = name
                    )
                })?;
            let end = (start + 1..doc.lines.len())
                .find(|&i| !fenced[i] && doc.lines[i].text.starts_with('#'))
                .unwrap_or(doc.lines.len());
            let new: Vec<String> = e.value.split('\n').map(str::to_string).collect();
            if let Some(i) = (start + 1..end).find(|&i| is_placeholder(&doc.lines[i].text)) {
                replace_lines(doc, i, 1, &new, nl);
                return Ok(true);
            }
            let Some(w) = was else {
                return Err(t!(
                    "절에 빈칸이 없습니다: {file} > {name}",
                    file = e.file,
                    name = name
                ));
            };
            let old: Vec<&str> = w.split('\n').collect();
            let found = (start + 1..end).find(|&i| {
                i + old.len() <= end
                    && old
                        .iter()
                        .enumerate()
                        .all(|(k, o)| doc.lines[i + k].text.trim() == o.trim())
            });
            match found {
                Some(i) => {
                    replace_lines(doc, i, old.len(), &new, nl);
                    Ok(true)
                }
                None => Ok(false),
            }
        }
        Loc::Rows(header) => {
            let head = doc
                .lines
                .iter()
                .enumerate()
                .position(|(i, l)| {
                    !fenced[i]
                        && table_cells(&l.text)
                            .is_some_and(|c| c.first().map(|x| x.trim()) == Some(header.as_str()))
                })
                .ok_or_else(|| {
                    t!(
                        "표를 찾지 못했습니다: {file} > {header}",
                        file = e.file,
                        header = header
                    )
                })?;
            let body = head + 2;
            let end = (body..doc.lines.len())
                .find(|&i| table_cells(&doc.lines[i].text).is_none())
                .unwrap_or(doc.lines.len());
            let cur: Vec<String> = doc.lines[body..end]
                .iter()
                .map(|l| l.text.trim().to_string())
                .collect();
            let fresh = cur.iter().all(|r| {
                table_cells(r)
                    .is_some_and(|c| c.iter().all(|x| x.trim().is_empty() || is_placeholder(x)))
            });
            let ok = match was {
                None => fresh,
                Some(w) => fresh || cur.join("\n") == w.trim(),
            };
            if !ok {
                return if was.is_some() {
                    Ok(false)
                } else {
                    Err(t!(
                        "표가 뼈대 그대로가 아닙니다: {file} > {header}",
                        file = e.file,
                        header = header
                    ))
                };
            }
            let new: Vec<String> = e.value.split('\n').map(str::to_string).collect();
            replace_lines(doc, body, end - body, &new, nl);
            Ok(true)
        }
    }
}

fn one_line(s: &str) -> String {
    s.replace(['\r', '\n'], " ")
}

pub fn table_cells(line: &str) -> Option<Vec<String>> {
    let t = line.trim();
    let inner = t.strip_prefix('|')?.strip_suffix('|')?;
    let mut cells = Vec::new();
    let mut cur = String::new();
    let mut prev = '\0';
    for c in inner.chars() {
        if c == '|' && prev != '\\' {
            cells.push(cur.trim().to_string());
            cur.clear();
        } else {
            cur.push(c);
        }
        prev = c;
    }
    cells.push(cur.trim().to_string());
    Some(cells)
}

fn table_line(cells: &[String]) -> String {
    let mut s = String::from("|");
    for c in cells {
        if c.is_empty() {
            s.push_str("  |");
        } else {
            s.push_str(&format!(" {c} |"));
        }
    }
    s
}

fn replace_lines(doc: &mut Doc, at: usize, n: usize, new: &[String], nl: &'static str) {
    let end = doc.lines.get(at + n - 1).map(|l| l.end).unwrap_or(nl);
    let mut repl: Vec<dendra_core::board::doc::Line> = new
        .iter()
        .map(|t| dendra_core::board::doc::Line {
            text: t.clone(),
            end: nl,
        })
        .collect();
    if let Some(last) = repl.last_mut() {
        last.end = if end.is_empty() { "" } else { nl };
    }
    doc.lines.splice(at..at + n, repl);
}

#[cfg(test)]
mod path_tests {
    use super::*;

    #[test]
    fn 자산_파일에는_이_pc의_폴더_주소를_적지_않는다() {
        for (v, hidden) in [
            (r"C:\Users\kim\가게 앱", true),
            ("D:/work/shop", true),
            (r"\\nas\share\shop", true),
            ("/home/kim/shop", true),
            ("https://github.com/example/shop.git", false),
            ("git@github.com:example/shop.git", false),
            ("미정", false),
        ] {
            let got = hide_path(Lang::Ko, v);
            assert_eq!(got != v, hidden, "{v} -> {got}");
            assert!(!got.contains("kim") && !got.contains("nas"), "{got}");
        }
        let mut doc =
            Doc::parse("# 자산\n\n- 저장소 또는 폴더: C:\\Users\\kim\\shop\n- 기술 구성: <>\n");
        let e = Edit {
            file: "services/가게/assets.md".into(),
            loc: Loc::Item("기술 구성".into()),
            value: "Rust".into(),
        };
        assert!(apply(Lang::Ko, &mut doc, &e, None).unwrap());
        let out = doc.render();
        assert!(
            !out.contains("kim") && out.contains("`shop`") && out.contains("Rust"),
            "{out}"
        );
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Seen {
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub conditions: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct EditClash {
    pub now_title: String,
    pub now_conditions: Vec<String>,
    pub title: String,
    pub conditions: Vec<String>,
    #[serde(default)]
    pub changes: Vec<LineChange>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LineKind {
    Added,
    Changed,
    Removed,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct LineChange {
    pub kind: LineKind,
    #[serde(default)]
    pub title: bool,
    #[serde(default)]
    pub before: Option<String>,
    #[serde(default)]
    pub after: Option<String>,
    #[serde(default)]
    pub who: Option<String>,
}

pub fn changes(base: &[String], now: &[String]) -> Vec<LineChange> {
    let s = side(base, now);
    let line = |kind, before: Option<&String>, after: Option<&String>| LineChange {
        kind,
        title: false,
        before: before.cloned(),
        after: after.cloned(),
        who: None,
    };
    let mut out: Vec<LineChange> = s
        .fate
        .iter()
        .enumerate()
        .filter_map(|(i, f)| match f {
            None => None,
            Some(None) => Some(line(LineKind::Removed, Some(&base[i]), None)),
            Some(Some(t)) => Some(line(LineKind::Changed, Some(&base[i]), Some(t))),
        })
        .collect();
    out.extend(
        s.added
            .iter()
            .map(|(_, t)| line(LineKind::Added, None, Some(t))),
    );
    out
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clash {
    pub before: Option<String>,
    pub mine: Option<String>,
}

pub fn title(base: &str, mine: &str, theirs: &str) -> Option<String> {
    if mine == base || mine == theirs {
        Some(theirs.to_string())
    } else if theirs == base {
        Some(mine.to_string())
    } else {
        None
    }
}

struct Side {
    fate: Vec<Option<Option<String>>>,
    added: Vec<(Option<usize>, String)>,
    from: Vec<Option<usize>>,
}

fn alike(a: &str, b: &str) -> usize {
    let mut rest: Vec<char> = b.chars().filter(|c| !c.is_whitespace()).collect();
    let total = rest.len() + a.chars().filter(|c| !c.is_whitespace()).count();
    let mut same = 0usize;
    for c in a.chars().filter(|c| !c.is_whitespace()) {
        if let Some(k) = rest.iter().position(|x| *x == c) {
            rest.swap_remove(k);
            same += 1;
        }
    }
    (same * 2000).checked_div(total).unwrap_or(0)
}

fn side(base: &[String], list: &[String]) -> Side {
    let mut from: Vec<Option<usize>> = vec![None; list.len()];
    let mut kept = vec![false; base.len()];
    for (i, b) in base.iter().enumerate() {
        if let Some(j) = (0..list.len()).find(|&j| from[j].is_none() && list[j] == *b) {
            from[j] = Some(i);
            kept[i] = true;
        }
    }
    let mut removed: Vec<(Option<usize>, usize)> = Vec::new();
    let mut anchor = None;
    for (i, k) in kept.iter().enumerate() {
        if *k {
            anchor = Some(i);
        } else {
            removed.push((anchor, i));
        }
    }
    let mut new: Vec<(Option<usize>, usize)> = Vec::new();
    let mut anchor = None;
    for (j, f) in from.iter().enumerate() {
        match f {
            Some(i) => anchor = Some(*i),
            None => new.push((anchor, j)),
        }
    }
    let mut pairs: Vec<(usize, usize, usize)> = Vec::new();
    for (a, i) in &removed {
        for (b, j) in &new {
            if a == b {
                pairs.push((alike(&base[*i], &list[*j]), *i, *j));
            }
        }
    }
    pairs.sort_by(|a, b| b.0.cmp(&a.0).then((a.1, a.2).cmp(&(b.1, b.2))));
    let mut fate: Vec<Option<Option<String>>> = kept.iter().map(|k| (!k).then_some(None)).collect();
    for (_, i, j) in pairs {
        if fate[i] == Some(None) && from[j].is_none() {
            fate[i] = Some(Some(list[j].clone()));
            from[j] = Some(i);
        }
    }
    let mut added = Vec::new();
    let mut anchor = None;
    for (j, f) in from.iter().enumerate() {
        match f {
            Some(i) => anchor = Some(*i),
            None => added.push((anchor, list[j].clone())),
        }
    }
    Side { fate, added, from }
}

pub fn conditions(
    base: &[String],
    mine: &[String],
    theirs: &[String],
    keep_mine: bool,
) -> (Vec<String>, Vec<Clash>) {
    if mine == base || mine == theirs {
        return (theirs.to_vec(), Vec::new());
    }
    if theirs == base {
        return (mine.to_vec(), Vec::new());
    }
    if base.is_empty() {
        let clashes = mine
            .iter()
            .map(|m| Clash {
                before: None,
                mine: Some(m.clone()),
            })
            .collect();
        let kept = if keep_mine { mine } else { theirs };
        return (kept.to_vec(), clashes);
    }
    let me = side(base, mine);
    let them = side(base, theirs);
    let mut out: Vec<(Option<usize>, String)> = Vec::new();
    let mut clashes = Vec::new();
    let clash = |i: usize, mine: &Option<String>| Clash {
        before: Some(base[i].clone()),
        mine: mine.clone(),
    };
    for (j, text) in theirs.iter().enumerate() {
        let Some(i) = them.from[j] else {
            out.push((None, text.clone()));
            continue;
        };
        let edited = them.fate[i].is_some();
        match &me.fate[i] {
            None => out.push((Some(i), text.clone())),
            Some(m) if !edited => {
                if let Some(m) = m {
                    out.push((Some(i), m.clone()));
                }
            }
            Some(Some(m)) if m == text => out.push((Some(i), text.clone())),
            Some(m) => {
                clashes.push(clash(i, m));
                match (keep_mine, m) {
                    (false, _) => out.push((Some(i), text.clone())),
                    (true, Some(m)) => out.push((Some(i), m.clone())),
                    (true, None) => {}
                }
            }
        }
    }
    let place = |out: &[(Option<usize>, String)], anchor: Option<usize>| {
        let mut at = anchor
            .and_then(|a| {
                (0..=a)
                    .rev()
                    .find_map(|k| out.iter().position(|(i, _)| *i == Some(k)))
            })
            .map_or(0, |p| p + 1);
        while at < out.len() && out[at].0.is_none() {
            at += 1;
        }
        at
    };
    for (i, f) in them.fate.iter().enumerate() {
        if *f != Some(None) {
            continue;
        }
        if let Some(Some(m)) = &me.fate[i]
            && !theirs.contains(m)
        {
            clashes.push(clash(i, &Some(m.clone())));
            if keep_mine {
                let at = place(&out, i.checked_sub(1));
                out.insert(at, (Some(i), m.clone()));
            }
        }
    }
    for (anchor, text) in &me.added {
        if out.iter().any(|(i, t)| i.is_none() && t == text) {
            continue;
        }
        let at = place(&out, *anchor);
        out.insert(at, (None, text.clone()));
    }
    (out.into_iter().map(|(_, t)| t).collect(), clashes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &[&str]) -> Vec<String> {
        s.iter().map(|s| s.to_string()).collect()
    }

    fn ok(base: &[&str], mine: &[&str], theirs: &[&str], want: &[&str]) {
        let (got, clashes) = conditions(&v(base), &v(mine), &v(theirs), false);
        assert!(clashes.is_empty(), "{mine:?} {theirs:?}: {clashes:?}");
        assert_eq!(got, v(want), "{mine:?} {theirs:?}");
    }

    #[test]
    fn 다른_조건의_바꾸기는_둘_다_남는다() {
        ok(
            &["금요일까지"],
            &["금요일까지", "가격"],
            &["월요일까지"],
            &["월요일까지", "가격"],
        );
        ok(
            &["가", "나"],
            &["가2", "나"],
            &["가", "나2"],
            &["가2", "나2"],
        );
        ok(&["가"], &["가", "내"], &["가", "남"], &["가", "남", "내"]);
        ok(&["가"], &["가2", "내"], &["가", "남"], &["가2", "남", "내"]);
        ok(&["가", "나"], &["나"], &["가", "나2"], &["나2"]);
        ok(&["가", "나"], &["가2", "나"], &["가"], &["가2"]);
        ok(
            &["가", "나"],
            &["가", "새", "나"],
            &["가2", "나"],
            &["가2", "새", "나"],
        );
        ok(
            &["가", "나"],
            &["다", "나", "라"],
            &["다", "나"],
            &["다", "나", "라"],
        );
        ok(&["가"], &["가"], &[], &[]);
        ok(&[], &["가"], &[], &["가"]);
        ok(&[], &["가"], &["가"], &["가"]);
    }

    #[test]
    fn 같은_조건을_다르게_바꾸면_어긋남이다() {
        for (base, mine, theirs, kept_theirs, kept_mine) in [
            (
                &["가"][..],
                &["내"][..],
                &["남"][..],
                &["남"][..],
                &["내"][..],
            ),
            (
                &["가", "나"],
                &["나"],
                &["남", "나"],
                &["남", "나"],
                &["나"],
            ),
            (
                &["가", "나"],
                &["내", "나"],
                &["나"],
                &["나"],
                &["내", "나"],
            ),
            (&[], &["내"], &["남"], &["남"], &["내"]),
        ] {
            let (got, c) = conditions(&v(base), &v(mine), &v(theirs), false);
            assert_eq!((got, c.len()), (v(kept_theirs), 1), "{mine:?} {theirs:?}");
            let (got, _) = conditions(&v(base), &v(mine), &v(theirs), true);
            assert_eq!(got, v(kept_mine), "{mine:?} {theirs:?}");
        }
    }

    #[test]
    fn 한_줄을_지우고_옆_줄을_고친_것은_글이_닮은_것끼리_짝짓는다() {
        let base = v(&["사진 세 장", "가격을 적는다"]);
        let theirs = v(&["가격을 크게 적는다"]);
        let mine = v(&["사진 세 장"]);
        let (got, c) = conditions(&base, &mine, &theirs, false);
        assert_eq!((got, c.len()), (theirs, 1));
        assert_eq!(c[0].before.as_deref(), Some("가격을 적는다"));
    }

    #[test]
    fn 제목() {
        assert_eq!(title("가", "가", "남"), Some("남".into()));
        assert_eq!(title("가", "내", "가"), Some("내".into()));
        assert_eq!(title("가", "남", "남"), Some("남".into()));
        assert_eq!(title("가", "내", "남"), None);
    }
}

use std::path::{Path, PathBuf};

use crate::agent::Side;
use crate::lang::Lang;
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const ROLES_DIR: &str = "roles";

const ROLE_MAX: u64 = 64 * 1024;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Grants {
    pub write: bool,
    pub run: bool,
    pub outbound: bool,
}

impl Grants {
    pub const READ_ONLY: Grants = Grants {
        write: false,
        run: false,
        outbound: false,
    };

    pub const NO_ROLE: Grants = Grants {
        write: true,
        run: false,
        outbound: false,
    };

    pub const ALL: Grants = Grants {
        write: true,
        run: true,
        outbound: true,
    };

    pub fn wider_than(self, o: Grants) -> bool {
        (self.write && !o.write) || (self.run && !o.run) || (self.outbound && !o.outbound)
    }

    pub fn and(self, o: Grants) -> Grants {
        Grants {
            write: self.write && o.write,
            run: self.run && o.run,
            outbound: self.outbound && o.outbound,
        }
    }

    pub fn text(self) -> String {
        self.text_in(crate::lang::ui())
    }

    pub fn text_in(self, l: crate::lang::Lang) -> String {
        let mut on = vec![crate::t_in!(l, "읽기")];
        let mut off = Vec::new();
        for (yes, name) in [
            (self.write, crate::t_in!(l, "작업 폴더 쓰기")),
            (self.run, crate::t_in!(l, "명령 실행")),
            (self.outbound, crate::t_in!(l, "밖으로 보내기")),
        ] {
            if yes {
                on.push(name);
            } else {
                off.push(name);
            }
        }
        if off.is_empty() {
            on.join(", ")
        } else {
            crate::t_in!(
                l,
                "{on} · 막음: {off}",
                on = on.join(", "),
                off = off.join(", ")
            )
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Form {
    Read,
    ReadOnly,
    Records,
    Proposal,
    Write(bool),
    Run(bool),
    Outbound(bool),
}

impl Form {
    fn label(self) -> &'static str {
        use crate::t;
        match self {
            Form::Read => t!("읽기"),
            Form::ReadOnly => t!("읽기만"),
            Form::Records => t!("카드와 대장 기록(dndr 명령, 명령 실행이 있어야 함)"),
            Form::Proposal => t!("수정안(파일을 쓰지 않음)"),
            Form::Write(false) => t!("작업 폴더 쓰기"),
            Form::Write(true) => t!("작업 폴더 쓰기 없음"),
            Form::Run(false) => t!("명령 실행"),
            Form::Run(true) => t!("명령 실행 없음"),
            Form::Outbound(false) => t!("밖으로 보내기"),
            Form::Outbound(true) => t!("밖으로 보내기 없음"),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Parsed {
    pub grants: Grants,
    pub forms: Vec<String>,
    pub unknown: Vec<String>,
}

const PARTICLES: [&str; 17] = [
    "의",
    "을",
    "를",
    "은",
    "는",
    "이",
    "가",
    "에",
    "에서",
    "에서의",
    "으로",
    "로",
    "도",
    "만",
    "까지",
    "부터",
    "과의",
];
const CONJ_WORDS: [&str; 2] = ["및", "그리고"];
const READ_VERBS: [&str; 6] = ["읽기", "검색", "분석", "조회", "열람", "보기"];
const READ_OBJS: [&str; 19] = [
    "파일",
    "문서",
    "코드",
    "지식",
    "저장소",
    "전체",
    "모든",
    "보드",
    "대장",
    "작업",
    "카드",
    "로그",
    "서비스",
    "역할",
    "회사",
    "이력",
    "내역",
    "결과",
    "시험",
];
const RECORD_OBJS: [&str; 3] = ["카드", "작업", "대장"];
const RECORD_VERBS: [&str; 4] = ["기록", "쓰기", "작성", "만들기"];
const PROPOSAL_OBJS: [&str; 6] = ["사실", "규칙", "종류", "지식", "파일", "문서"];
const WRITE_VERBS: [&str; 6] = ["수정", "작성", "쓰기", "고치기", "편집", "만들기"];
const WRITE_OBJS: [&str; 6] = ["코드", "파일", "문서", "사실", "종류", "지식"];
const RUN_VERBS: [&str; 2] = ["실행", "돌리기"];
const RUN_OBJS: [&str; 7] = ["명령", "명령어", "시험", "테스트", "스크립트", "빌드", "셸"];
const RUN_ALONE: [&str; 3] = ["빌드", "시험", "테스트"];
const OUT_PLACES: [&str; 6] = ["밖", "외부", "대외", "네트워크", "인터넷", "웹"];
const OUT_VERBS: [&str; 7] = ["보내기", "전송", "발신", "접속", "검색", "읽기", "통신"];
const NEG_WORDS: [&str; 6] = ["없음", "없이", "금지", "불가", "안함", "않음"];
const SCOPE_WORDS: [&str; 4] = ["작업", "폴더", "안", "worktree"];
const ONLY_WORDS: [&str; 1] = ["전용"];

fn vocab() -> Vec<&'static str> {
    READ_VERBS
        .iter()
        .chain(READ_OBJS.iter())
        .chain(RECORD_OBJS.iter())
        .chain(RECORD_VERBS.iter())
        .chain(PROPOSAL_OBJS.iter())
        .chain(["수정안"].iter())
        .chain(WRITE_VERBS.iter())
        .chain(WRITE_OBJS.iter())
        .chain(RUN_VERBS.iter())
        .chain(RUN_OBJS.iter())
        .chain(OUT_PLACES.iter())
        .chain(OUT_VERBS.iter())
        .chain(NEG_WORDS.iter())
        .chain(SCOPE_WORDS.iter())
        .chain(ONLY_WORDS.iter())
        .chain(["하지", "않는다"].iter())
        .copied()
        .collect()
}

fn clauses(text: &str) -> impl Iterator<Item = &str> {
    text.split([',', '.', ';', '\n', '、', '·', '，'])
        .map(str::trim)
        .filter(|c| !c.is_empty())
}

type Token = (String, bool, bool);

fn tokens(clause: &str, vocab: &[&str]) -> Vec<Token> {
    let known = |w: &str| vocab.contains(&w);
    let cleaned = clause
        .to_lowercase()
        .replace(['(', ')', '[', ']', '"', '\'', '`', '-'], " ");
    let mut out: Vec<Token> = Vec::new();
    for raw in cleaned.split_whitespace() {
        let w = raw.trim_matches(|c: char| matches!(c, ':' | '!' | '?'));
        if w.is_empty() {
            continue;
        }
        if CONJ_WORDS.contains(&w) {
            if let Some(last) = out.last_mut() {
                last.1 = true;
            }
            continue;
        }
        if known(w) {
            out.push((w.to_string(), false, false));
            continue;
        }
        if let Some(st) = ["와", "과"]
            .iter()
            .find_map(|s| w.strip_suffix(s).filter(|st| known(st)))
        {
            out.push((st.to_string(), true, false));
            continue;
        }
        match PARTICLES
            .iter()
            .find_map(|p| w.strip_suffix(p).filter(|st| known(st)).map(|st| (st, *p)))
        {
            Some((st, p)) => {
                out.push((st.to_string(), false, p == "만" && READ_VERBS.contains(&st)))
            }
            None => out.push((w.to_string(), false, false)),
        }
    }
    out
}

fn all_in(ws: &[&str], set: &[&str]) -> bool {
    ws.iter().all(|w| set.contains(w))
}

fn fragment(words: &[&str], only: bool) -> Option<Form> {
    let (neg, body): (bool, &[&str]) = match words {
        [b @ .., "하지", "않음" | "않는다"] => (true, b),
        [b @ .., last] if NEG_WORDS.contains(last) => (true, b),
        _ => (false, words),
    };
    let (only, body): (bool, &[&str]) = match body {
        [b @ .., last] if ONLY_WORDS.contains(last) => (true, b),
        _ => (only, body),
    };
    let (last, head) = body.split_last()?;
    if READ_VERBS.contains(last) && all_in(head, &READ_OBJS) {
        return (!neg).then_some(if only { Form::ReadOnly } else { Form::Read });
    }
    if only {
        return None;
    }
    if RECORD_VERBS.contains(last)
        && !head.is_empty()
        && all_in(head, &RECORD_OBJS)
        && head.iter().any(|w| *w == "카드" || *w == "대장")
    {
        return Some(Form::Records);
    }
    let proposal = match body {
        [h @ .., "수정안", "작성"] | [h @ .., "수정안"] => Some(h),
        _ => None,
    };
    if let Some(h) = proposal {
        return all_in(h, &PROPOSAL_OBJS).then_some(Form::Proposal);
    }
    if WRITE_VERBS.contains(last) && !head.is_empty() && all_in(head, &WRITE_OBJS) {
        return Some(Form::Write(neg));
    }
    if (RUN_VERBS.contains(last) && !head.is_empty() && all_in(head, &RUN_OBJS))
        || (head.is_empty() && RUN_ALONE.contains(last))
    {
        return Some(Form::Run(neg));
    }
    let places = |ws: &[&str]| !ws.is_empty() && all_in(ws, &OUT_PLACES);
    if (OUT_VERBS.contains(last) && places(head)) || (head.is_empty() && places(&[*last])) {
        return Some(Form::Outbound(neg));
    }
    None
}

fn clause_forms(clause: &str, vocab: &[&str]) -> Option<Vec<Form>> {
    let t = tokens(clause, vocab);
    if t.is_empty() || t.iter().any(|(w, ..)| !vocab.contains(&w.as_str())) {
        return None;
    }
    let words: Vec<&str> = t.iter().map(|(w, ..)| w.as_str()).collect();
    let start = match words.as_slice() {
        ["작업", "폴더", "worktree", "안", ..] => 4,
        ["작업", "폴더", "안", ..] => 3,
        ["worktree", "안", ..] => 2,
        _ => 0,
    };
    if start > 0 && t[start - 1].1 {
        return None;
    }
    let mut frags: Vec<(Vec<&str>, bool)> = vec![(Vec::new(), false)];
    for (w, split, only) in &t[start..] {
        let f = frags.last_mut().expect("조각");
        f.0.push(w.as_str());
        f.1 |= *only;
        if *split {
            frags.push((Vec::new(), false));
        }
    }
    if frags.iter().any(|(f, _)| f.is_empty()) {
        return None;
    }
    let objects: Vec<&str> = READ_OBJS
        .iter()
        .chain(RECORD_OBJS.iter())
        .chain(WRITE_OBJS.iter())
        .chain(RUN_OBJS.iter())
        .chain(PROPOSAL_OBJS.iter())
        .chain(OUT_PLACES.iter())
        .copied()
        .collect();
    let mut out = Vec::new();
    let mut carry: Vec<&str> = Vec::new();
    let n = frags.len();
    for (i, (f, only)) in frags.into_iter().enumerate() {
        let mut whole = carry.clone();
        whole.extend(f.iter().copied());
        if let Some(form) = fragment(&whole, only) {
            out.push(form);
            carry.clear();
            continue;
        }
        if i + 1 < n && f.iter().all(|w| objects.contains(w)) {
            carry = whole;
            continue;
        }
        return None;
    }
    carry.is_empty().then_some(out)
}

//

const EN_CONJ: [&str; 1] = ["and"];
const EN_READ_VERBS: [&str; 4] = ["read", "search", "analyze", "view"];
const EN_READ_OBJS: [&str; 27] = [
    "files",
    "file",
    "code",
    "docs",
    "documents",
    "knowledge",
    "repo",
    "repository",
    "board",
    "ledger",
    "cards",
    "card",
    "logs",
    "log",
    "all",
    "the",
    "whole",
    "entire",
    "everything",
    "results",
    "history",
    "service",
    "services",
    "roles",
    "company",
    "tests",
    "work",
];
const EN_RECORD_VERBS: [&str; 4] = ["write", "create", "record", "update"];
const EN_RECORD_OBJS: [&str; 6] = ["cards", "card", "ledger", "the", "work", "records"];
const EN_PROPOSAL_VERBS: [&str; 2] = ["propose", "suggest"];
const EN_PROPOSAL_OBJS: [&str; 14] = [
    "changes",
    "change",
    "edits",
    "to",
    "the",
    "facts",
    "fact",
    "rules",
    "rule",
    "knowledge",
    "files",
    "file",
    "docs",
    "kind",
];
const EN_WRITE_VERBS: [&str; 6] = ["write", "edit", "change", "modify", "update", "create"];
const EN_WRITE_OBJS: [&str; 11] = [
    "code",
    "files",
    "file",
    "docs",
    "documents",
    "facts",
    "fact",
    "knowledge",
    "kind",
    "the",
    "all",
];
const EN_RUN_VERBS: [&str; 2] = ["run", "execute"];
const EN_RUN_OBJS: [&str; 10] = [
    "commands", "command", "tests", "test", "scripts", "script", "builds", "build", "shell", "the",
];
const EN_RUN_ALONE: [&str; 3] = ["build", "test", "tests"];
const EN_OUT_VERBS: [&str; 5] = ["send", "access", "use", "reach", "search"];
const EN_OUT_PLACES: [&str; 7] = [
    "outside", "network", "internet", "web", "external", "the", "to",
];
const EN_OUT_NOUNS: [&str; 2] = ["access", "search"];
const EN_SCOPE: [&str; 5] = ["in", "inside", "work", "folder", "worktree"];
const EN_NEG: [&str; 6] = ["no", "not", "never", "without", "don", "none"];
const EN_OTHER: [&str; 4] = ["only", "do", "t", "proposals"];

fn en_vocab() -> Vec<&'static str> {
    EN_CONJ
        .iter()
        .chain(EN_READ_VERBS.iter())
        .chain(EN_READ_OBJS.iter())
        .chain(EN_RECORD_VERBS.iter())
        .chain(EN_RECORD_OBJS.iter())
        .chain(EN_PROPOSAL_VERBS.iter())
        .chain(EN_PROPOSAL_OBJS.iter())
        .chain(EN_WRITE_VERBS.iter())
        .chain(EN_WRITE_OBJS.iter())
        .chain(EN_RUN_VERBS.iter())
        .chain(EN_RUN_OBJS.iter())
        .chain(EN_OUT_VERBS.iter())
        .chain(EN_OUT_PLACES.iter())
        .chain(EN_SCOPE.iter())
        .chain(EN_NEG.iter())
        .chain(EN_OTHER.iter())
        .copied()
        .collect()
}

fn has_hangul(s: &str) -> bool {
    s.chars().any(|c| {
        ('\u{AC00}'..='\u{D7A3}').contains(&c)
            || ('\u{1100}'..='\u{11FF}').contains(&c)
            || ('\u{3131}'..='\u{318E}').contains(&c)
    })
}

fn en_words(clause: &str) -> Vec<String> {
    clause
        .to_lowercase()
        .replace(['(', ')', '[', ']', '"', '\'', '`', '-', '/'], " ")
        .split_whitespace()
        .map(|w| {
            w.trim_matches(|c: char| matches!(c, ':' | '!' | '?'))
                .to_string()
        })
        .filter(|w| !w.is_empty())
        .collect()
}

fn en_strip_scope<'a>(mut w: &'a [&'a str]) -> &'a [&'a str] {
    let scope = |x: &[&str]| -> Option<usize> {
        match x {
            ["in" | "inside", "the", "work", "folder", "worktree", ..] => Some(5),
            ["in" | "inside", "work", "folder", "worktree", ..] => Some(4),
            ["in" | "inside", "the", "work", "folder", ..] => Some(4),
            ["in" | "inside", "work", "folder", ..] => Some(3),
            ["in" | "inside", "the", "worktree", ..] => Some(3),
            ["in" | "inside", "worktree", ..] => Some(2),
            _ => None,
        }
    };
    if let Some(n) = scope(w) {
        w = &w[n..];
    }
    for n in [5, 4, 3, 2] {
        if w.len() >= n && scope(&w[w.len() - n..]) == Some(n) {
            return &w[..w.len() - n];
        }
    }
    w
}

fn en_fragment(words: &[&str]) -> Option<Form> {
    let (neg, body): (bool, &[&str]) = match words {
        ["do", "not", b @ ..] | ["don", "t", b @ ..] => (true, b),
        ["no" | "not" | "never" | "without", b @ ..] => (true, b),
        [b @ .., "none"] => (true, b),
        _ => (false, words),
    };
    let (only, body): (bool, &[&str]) = match body {
        ["only", b @ ..] => (true, b),
        [b @ .., "only"] => (true, b),
        _ => (false, body),
    };
    let (first, rest) = body.split_first()?;
    if EN_READ_VERBS.contains(first) && all_in(rest, &EN_READ_OBJS) {
        return (!neg).then_some(if only { Form::ReadOnly } else { Form::Read });
    }
    if only {
        return None;
    }
    if EN_RECORD_VERBS.contains(first)
        && !rest.is_empty()
        && all_in(rest, &EN_RECORD_OBJS)
        && rest
            .iter()
            .any(|w| matches!(*w, "cards" | "card" | "ledger"))
    {
        return (!neg).then_some(Form::Records);
    }
    if EN_PROPOSAL_VERBS.contains(first) && all_in(rest, &EN_PROPOSAL_OBJS) {
        return (!neg).then_some(Form::Proposal);
    }
    if let [h @ .., "proposals"] = body
        && all_in(h, &EN_PROPOSAL_OBJS)
    {
        return (!neg).then_some(Form::Proposal);
    }
    if EN_WRITE_VERBS.contains(first)
        && rest.iter().any(|w| *w != "the" && *w != "all")
        && all_in(rest, &EN_WRITE_OBJS)
    {
        return Some(Form::Write(neg));
    }
    if (EN_RUN_VERBS.contains(first)
        && rest.iter().any(|w| *w != "the")
        && all_in(rest, &EN_RUN_OBJS))
        || (rest.is_empty() && EN_RUN_ALONE.contains(first))
    {
        return Some(Form::Run(neg));
    }
    if neg && body.iter().any(|w| *w != "the") && all_in(body, &EN_RUN_OBJS) {
        return Some(Form::Run(true));
    }
    let places =
        |ws: &[&str]| ws.iter().any(|w| !matches!(*w, "the" | "to")) && all_in(ws, &EN_OUT_PLACES);
    if EN_OUT_VERBS.contains(first) && places(rest) {
        return Some(Form::Outbound(neg));
    }
    if let [h @ .., last] = body
        && EN_OUT_NOUNS.contains(last)
        && places(h)
    {
        return Some(Form::Outbound(neg));
    }
    if let [p] = body
        && places(&[*p])
    {
        return Some(Form::Outbound(neg));
    }
    None
}

fn en_clause_forms(clause: &str, vocab: &[&str]) -> Option<Vec<Form>> {
    let owned = en_words(clause);
    if owned.is_empty() || owned.iter().any(|w| !vocab.contains(&w.as_str())) {
        return None;
    }
    let words: Vec<&str> = owned.iter().map(String::as_str).collect();
    let whole = words.len();
    let words = en_strip_scope(&words);
    if words.len() < whole && matches!(words, ["write" | "edit"]) {
        return Some(vec![Form::Write(false)]);
    }
    let joined: Vec<&str> = words
        .iter()
        .copied()
        .filter(|w| !EN_CONJ.contains(w))
        .collect();
    if joined.len() < words.len()
        && words.first().is_some_and(|w| !EN_CONJ.contains(w))
        && words.last().is_some_and(|w| !EN_CONJ.contains(w))
        && let Some(f) = en_fragment(&joined)
    {
        return Some(vec![f]);
    }
    let mut out = Vec::new();
    for f in words.split(|w| EN_CONJ.contains(w)) {
        if f.is_empty() {
            return None;
        }
        out.push(en_fragment(f)?);
    }
    (!out.is_empty()).then_some(out)
}

fn screen_label_form(l: Lang, clause: &str) -> Option<Form> {
    let norm = |s: &str| {
        s.split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase()
    };
    let c = norm(clause);
    let label = |l: Lang, f: Form| -> &'static str {
        match f {
            Form::Write(false) => crate::t_in!(l, "작업 폴더 쓰기"),
            Form::Write(true) => crate::t_in!(l, "작업 폴더 쓰기 없음"),
            Form::Run(false) => crate::t_in!(l, "명령 실행"),
            Form::Run(true) => crate::t_in!(l, "명령 실행 없음"),
            Form::Outbound(false) => crate::t_in!(l, "밖으로 보내기"),
            Form::Outbound(true) => crate::t_in!(l, "밖으로 보내기 없음"),
            _ => crate::t_in!(l, "읽기"),
        }
    };
    [
        Form::Read,
        Form::Write(false),
        Form::Write(true),
        Form::Run(false),
        Form::Run(true),
        Form::Outbound(false),
        Form::Outbound(true),
    ]
    .into_iter()
    .find(|f| norm(label(l, *f)) == c)
}

fn lang_clause_forms(l: Lang, clause: &str, ko: &[&str], en: &[&str]) -> Option<Vec<Form>> {
    if let Some(f) = screen_label_form(l, clause) {
        return Some(vec![f]);
    }
    match (l, has_hangul(clause)) {
        (Lang::Ko, true) => clause_forms(clause, ko),
        (Lang::En, false) => en_clause_forms(clause, en),
        _ => None,
    }
}

fn blank_value(t: &str) -> bool {
    t.is_empty()
        || (t.starts_with('<') && t.ends_with('>'))
        || t == "미정"
        || t.eq_ignore_ascii_case("tbd")
}

pub fn parse(l: Lang, text: Option<&str>) -> Parsed {
    let mut p = Parsed::default();
    let t = text.map(str::trim).unwrap_or("");
    if blank_value(t) {
        p.unknown.push(if t.is_empty() {
            crate::t!("(권한 칸이 비어 있음)").to_string()
        } else {
            t.to_string()
        });
        return p;
    }
    let vocab = vocab();
    let en = en_vocab();
    let mut grant = Grants::READ_ONLY;
    let mut taken = Grants::READ_ONLY;
    let mut only = false;
    for c in clauses(t) {
        let Some(mut forms) = lang_clause_forms(l, c, &vocab, &en) else {
            p.unknown.push(c.to_string());
            continue;
        };
        let neg = |f: &Form| {
            matches!(
                f,
                Form::Write(true) | Form::Run(true) | Form::Outbound(true)
            )
        };
        if forms.iter().any(neg) {
            for f in forms.iter_mut() {
                *f = match *f {
                    Form::Write(_) => Form::Write(true),
                    Form::Run(_) => Form::Run(true),
                    Form::Outbound(_) => Form::Outbound(true),
                    other => other,
                };
            }
        }
        let labels: Vec<&str> = forms.iter().map(|f| f.label()).collect();
        p.forms.push(format!("{c} → {}", labels.join(", ")));
        for f in forms {
            match f {
                Form::ReadOnly => only = true,
                Form::Write(false) => grant.write = true,
                Form::Write(true) => taken.write = true,
                Form::Run(false) => grant.run = true,
                Form::Run(true) => taken.run = true,
                Form::Outbound(false) => grant.outbound = true,
                Form::Outbound(true) => taken.outbound = true,
                Form::Read | Form::Records | Form::Proposal => {}
            }
        }
    }
    p.grants = if only {
        Grants::READ_ONLY
    } else {
        Grants {
            write: grant.write && !taken.write,
            run: grant.run && !taken.run,
            outbound: grant.outbound && !taken.outbound,
        }
    };
    p
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Role {
    pub name: String,
    pub file: Option<String>,
    pub text: Option<String>,
    pub parsed: Parsed,
    #[serde(default)]
    pub rank: Rank,
    #[serde(default)]
    pub base: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duty: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<Side>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub persona: Vec<(String, String)>,
}

impl Role {
    pub fn review_may_check(&self) -> bool {
        self.file.is_some() && (self.base || self.rank == Rank::Lead)
    }

    pub fn shown(&self) -> &str {
        self.title.as_deref().unwrap_or(&self.name)
    }

    pub fn dir(&self) -> Option<&str> {
        self.file
            .as_deref()?
            .strip_prefix(ROLES_DIR)?
            .strip_prefix('/')?
            .strip_suffix("/role.md")
    }

    pub fn rank_text(&self) -> String {
        self.rank_text_in(crate::lang::ui())
    }

    pub fn rank_text_in(&self, l: crate::lang::Lang) -> String {
        if self.base {
            crate::t_in!(l, "{rank}, 기본 역할", rank = self.rank.name_in(l))
        } else {
            self.rank.name_in(l).to_string()
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Rank {
    #[default]
    Member,
    Lead,
}

impl Rank {
    pub fn name(self) -> &'static str {
        self.name_in(crate::lang::ui())
    }

    pub fn name_in(self, l: crate::lang::Lang) -> &'static str {
        match self {
            Rank::Lead => crate::t_in!(l, "팀장"),
            Rank::Member => crate::t_in!(l, "팀원"),
        }
    }
}

pub const RANK_FIELD: &str = "급";
pub const RANK_FIELD_EN: &str = "Rank";
pub const PERM_FIELD: (&str, &str) = ("권한", "Permissions");
pub const DUTY_FIELD: (&str, &str) = ("담당", "Duty");
pub const PERSONA_FIELDS: [(&str, &str); 4] = [
    ("책임", "Responsible for"),
    ("좋은 결과", "Good work"),
    ("받고 넘기기", "Hand-offs"),
    ("넘기기 전 확인", "Checks before handing over"),
];

pub fn persona_of(l: Lang, content: &str) -> Vec<(String, String)> {
    PERSONA_FIELDS
        .iter()
        .filter_map(|names| {
            let v = head_field(l, content, *names).filter(|v| !v.is_empty())?;
            let name = if l == Lang::En { names.1 } else { names.0 };
            Some((name.to_string(), v.to_string()))
        })
        .collect()
}

pub fn grants_of(l: Lang, content: &str) -> Grants {
    match perm_value(l, content) {
        Ok(f) => parse(l, f.as_deref()).grants,
        Err(_) => Grants::READ_ONLY,
    }
}

pub const AGENT_FIELD: (&str, &str) = ("에이전트", "Agent");

pub const BASE_ROLES: [&str; 3] = ["secretary", "curator", "hr"];

pub fn rank_of(l: Lang, content: &str) -> Rank {
    match (l, head_field(l, content, (RANK_FIELD, RANK_FIELD_EN))) {
        (Lang::Ko, Some("팀장")) => Rank::Lead,
        (Lang::En, Some(v)) if v.eq_ignore_ascii_case("lead") => Rank::Lead,
        _ => Rank::Member,
    }
}

fn head_field<'a>(l: Lang, content: &'a str, names: (&str, &str)) -> Option<&'a str> {
    let mut in_head = true;
    let mut found = None;
    for line in content.lines() {
        let t = line.trim_start();
        in_head &= !t.starts_with("## ");
        if let Some((en, v)) = field_line_value(t, names) {
            if found.is_some() || !in_head || en != (l == Lang::En) {
                return None;
            }
            found = Some(v.trim());
        }
    }
    found
}

pub fn agent_of(l: Lang, content: &str) -> Option<Side> {
    head_field(l, content, AGENT_FIELD).and_then(Side::parse)
}

pub fn field_line_value<'a>(t: &'a str, names: (&str, &str)) -> Option<(bool, &'a str)> {
    let rest = t.strip_prefix("- ")?;
    if let Some(v) = rest.strip_prefix(names.0).and_then(|r| r.strip_prefix(':')) {
        return Some((false, v));
    }
    let n = names.1.len();
    if rest.len() > n
        && rest.is_char_boundary(n)
        && rest[..n].eq_ignore_ascii_case(names.1)
        && let Some(v) = rest[n..].strip_prefix(':')
    {
        return Some((true, v));
    }
    None
}

fn squash(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn field_value(content: &str, names: (&str, &str)) -> Option<String> {
    content
        .lines()
        .find_map(|l| field_line_value(l.trim_start(), names).map(|(_, v)| v.trim().to_string()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PermSkip {
    Mixed,
    OtherLang,
}

fn perm_value(l: Lang, content: &str) -> Result<Option<String>, PermSkip> {
    let mut ko = false;
    let mut en = false;
    let mut first = None;
    for l in content.lines() {
        if let Some((is_en, v)) = field_line_value(l.trim_start(), PERM_FIELD) {
            if is_en {
                en = true;
            } else {
                ko = true;
            }
            first.get_or_insert_with(|| v.trim().to_string());
        }
    }
    match (ko, en, l) {
        (true, true, _) => Err(PermSkip::Mixed),
        (true, false, Lang::En) | (false, true, Lang::Ko) => Err(PermSkip::OtherLang),
        _ => Ok(first),
    }
}

fn title_of(content: &str) -> Option<String> {
    content
        .lines()
        .find_map(|l| l.strip_prefix("# ").map(|t| t.trim().to_string()))
}

pub const TITLE_MAX: usize = 60;

fn shown_title(content: &str) -> Option<String> {
    title_of(content).and_then(|t| plain_title(&t))
}

pub fn plain_title(t: &str) -> Option<String> {
    Some(t.trim().to_string()).filter(|t| {
        !t.is_empty()
            && t.chars().count() <= TITLE_MAX
            && !t.chars().any(|c| {
                c.is_control()
                    || matches!(
                        c,
                        '\u{061C}'
                            | '\u{200B}'..='\u{200F}'
                            | '\u{2028}'..='\u{202E}'
                            | '\u{2060}'..='\u{2069}'
                            | '\u{FEFF}'
                    )
            })
    })
}

pub fn role_dirs(repo: &Path) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(repo.join(ROLES_DIR))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| !n.starts_with('.') && !n.starts_with('_'))
        .collect();
    out.sort();
    out
}

pub fn builds_on(repo: &Path, dir: &str, l: Lang) -> Option<String> {
    let text = read_role(repo, dir)?;
    head_field(l, &text, crate::personal::team::BUILDS_ON)
        .filter(|v| !v.is_empty() && !v.starts_with('<'))
        .map(str::to_string)
}

fn read_role(repo: &Path, dir: &str) -> Option<String> {
    let p = repo.join(ROLES_DIR).join(dir).join("role.md");
    let m = std::fs::symlink_metadata(&p).ok()?;
    if !m.is_file() || m.len() > ROLE_MAX {
        return None;
    }
    std::fs::read_to_string(p).ok()
}

pub fn role(repo: &Path, name: &str) -> Role {
    let key = squash(name);
    let dirs = role_dirs(repo);
    let l = crate::lang::repo(repo);
    let found = |dir: &str, text: &str| {
        let (field, parsed) = match perm_value(l, text) {
            Ok(f) => {
                let p = parse(l, f.as_deref());
                (f, p)
            }
            Err(why) => {
                let mut p = Parsed::default();
                p.unknown.push(match why {
                    PermSkip::Mixed => crate::t!(
                        "권한 칸이 두 말(권한, Permissions)로 함께 있어 읽지 않음(가장 좁게: 읽기만)"
                    )
                    .to_string(),
                    PermSkip::OtherLang => crate::t!(
                        "권한 칸이 지식 저장소 말이 아니라 읽지 않음(가장 좁게: 읽기만)"
                    )
                    .to_string(),
                });
                (None, p)
            }
        };
        Role {
            name: name.to_string(),
            file: Some(format!("{ROLES_DIR}/{dir}/role.md")),
            parsed,
            text: field,
            rank: rank_of(l, text),
            base: BASE_ROLES.contains(&dir.to_lowercase().as_str()),
            duty: field_value(text, DUTY_FIELD),
            title: shown_title(text),
            agent: agent_of(l, text),
            persona: persona_of(l, text),
        }
    };
    let narrow = |why: String| {
        let mut parsed = Parsed::default();
        parsed.unknown.push(why);
        Role {
            name: name.to_string(),
            file: None,
            text: None,
            parsed,
            rank: Rank::Member,
            base: false,
            duty: None,
            title: None,
            agent: None,
            persona: Vec::new(),
        }
    };
    if let Some(dir) = dirs.iter().find(|d| squash(d) == key) {
        return match read_role(repo, dir) {
            Some(text) => found(dir, &text),
            None => narrow(crate::t!(
                "역할 파일을 읽지 못함: {roles}/{dir}/role.md",
                roles = ROLES_DIR,
                dir = dir
            )),
        };
    }
    let hits: Vec<(String, String)> = dirs
        .iter()
        .filter_map(|d| read_role(repo, d).map(|t| (d.clone(), t)))
        .filter(|(_, t)| title_of(t).is_some_and(|t| squash(&t) == key))
        .collect();
    match hits.as_slice() {
        [(dir, text)] => found(dir, text),
        [] => narrow(crate::t!("역할 파일을 찾지 못함: {name}", name = name)),
        many => narrow(crate::t!(
            "제목이 같은 역할 파일이 여럿이라 고르지 않음: {files}",
            files = many
                .iter()
                .map(|(d, _)| format!("{ROLES_DIR}/{d}/role.md"))
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

pub fn role_in_dir(repo: &Path, dir: &str) -> Role {
    let r = role(repo, dir);
    if r.file.is_none() || r.dir() == Some(dir) {
        return r;
    }
    let mut parsed = Parsed::default();
    parsed.unknown.push(crate::t!(
        "역할 폴더가 없음: {roles}/{dir} (제목으로 다시 찾지 않음)",
        roles = ROLES_DIR,
        dir = dir
    ));
    Role {
        name: dir.to_string(),
        file: None,
        text: None,
        parsed,
        rank: Rank::Member,
        base: false,
        duty: None,
        title: None,
        agent: None,
        persona: Vec::new(),
    }
}

pub const NO_ROLE_NAME: &str = crate::ko!("역할 없음(기본: 작업 폴더 쓰기만)");

pub const REVIEW_NAME: &str = crate::ko!("검토 세션(읽기만)");

pub const CLOSED_NAME: &str = crate::ko!("읽지 못함(가장 좁게: 읽기만)");

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NodeLaw {
    pub roles: Vec<Role>,
    pub grants: Grants,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reviewer: Option<Role>,
}

impl NodeLaw {
    pub fn of(repo: &Path, names: &[String]) -> Option<NodeLaw> {
        if names.is_empty() {
            return None;
        }
        let roles: Vec<Role> = names.iter().map(|n| role(repo, n)).collect();
        let grants = roles.iter().fold(
            Grants {
                write: true,
                run: true,
                outbound: true,
            },
            |g, r| g.and(r.parsed.grants),
        );
        Some(NodeLaw {
            roles,
            grants,
            reviewer: None,
        })
    }

    pub fn no_role() -> NodeLaw {
        let mut parsed = Parsed {
            grants: Grants::NO_ROLE,
            ..Parsed::default()
        };
        parsed
            .forms
            .push(crate::t!("역할 없음: 읽기와 작업 폴더 쓰기").into());
        NodeLaw {
            roles: vec![Role {
                name: NO_ROLE_NAME.into(),
                file: None,
                text: None,
                parsed,
                rank: Rank::Member,
                base: false,
                duty: None,
                title: None,
                agent: None,
                persona: Vec::new(),
            }],
            grants: Grants::NO_ROLE,
            reviewer: None,
        }
    }

    pub fn review() -> NodeLaw {
        NodeLaw::review_as(None)
    }

    pub fn review_as(reviewer: Option<Role>) -> NodeLaw {
        let mut parsed = Parsed::default();
        parsed
            .forms
            .push(crate::t!("검토 세션: 읽기만(검토 결과는 Dendra 도구로 적는다)").into());
        NodeLaw {
            roles: vec![Role {
                name: REVIEW_NAME.into(),
                file: None,
                text: None,
                parsed,
                rank: Rank::Member,
                base: false,
                duty: None,
                title: None,
                agent: None,
                persona: Vec::new(),
            }],
            grants: Grants::READ_ONLY,
            reviewer,
        }
    }

    pub fn closed(why: &str) -> NodeLaw {
        let mut parsed = Parsed::default();
        parsed.unknown.push(why.to_string());
        NodeLaw {
            roles: vec![Role {
                name: CLOSED_NAME.into(),
                file: None,
                text: None,
                parsed,
                rank: Rank::Member,
                base: false,
                duty: None,
                title: None,
                agent: None,
                persona: Vec::new(),
            }],
            grants: Grants::READ_ONLY,
            reviewer: None,
        }
    }

    pub fn agent(&self) -> Option<(String, Side)> {
        let mut set = self
            .reviewer
            .iter()
            .chain(&self.roles)
            .filter_map(|r| r.agent.map(|s| (r.shown().to_string(), s)));
        let first = set.next()?;
        set.all(|(_, s)| s == first.1).then_some(first)
    }

    pub fn review_may_check(&self) -> bool {
        self.reviewer.as_ref().is_some_and(Role::review_may_check)
    }

    pub fn is_review(&self) -> bool {
        self.reviewer.is_some()
            || matches!(self.roles.as_slice(), [r] if r.file.is_none() && r.name == REVIEW_NAME)
    }

    pub fn label(&self) -> String {
        self.label_in(crate::lang::ui())
    }

    pub fn label_in(&self, l: crate::lang::Lang) -> String {
        self.label_by(l, |r| r.name.as_str())
    }

    pub fn shown_label(&self) -> String {
        self.label_by(crate::lang::ui(), Role::shown)
    }

    fn label_by(&self, l: crate::lang::Lang, name: impl Fn(&Role) -> &str) -> String {
        let review = crate::lang::text(l, REVIEW_NAME);
        if let Some(r) = &self.reviewer {
            return crate::t_in!(
                l,
                "{review}, 역할 {role}({rank})",
                review = review,
                role = r.shown(),
                rank = r.rank_text_in(l)
            );
        }
        match self.roles.as_slice() {
            [r] if r.file.is_none()
                && (r.name == NO_ROLE_NAME || r.name == CLOSED_NAME || r.name == REVIEW_NAME) =>
            {
                crate::lang::text_of(l, &r.name)
            }
            _ => crate::t_in!(
                l,
                "역할 {names}",
                names = self.roles.iter().map(&name).collect::<Vec<_>>().join(", ")
            ),
        }
    }

    pub fn names(&self) -> String {
        self.roles
            .iter()
            .map(|r| r.name.as_str())
            .collect::<Vec<_>>()
            .join(", ")
    }
}

// ---- Claude Code -----------------------------------------------------------------------------

pub const DENDRA_MCP: &str = "dendra";

pub const DENDRA_TOOL: &str = "mcp__dendra__dndr";

pub fn mcp_deny(servers: &[String]) -> Vec<String> {
    let mut out: Vec<String> = ["mcp__claude_ai_*", "mcp__plugin_*", "mcp__ide__*"]
        .into_iter()
        .map(String::from)
        .chain(BUILTIN_MCP.iter().map(|s| format!("mcp__{s}__*")))
        .collect();
    for s in servers {
        let n = mcp_name(s);
        if n.is_empty() || n == DENDRA_MCP {
            continue;
        }
        let r = format!("mcp__{n}__*");
        if !out.contains(&r) {
            out.push(r);
        }
    }
    out
}

pub const BUILTIN_MCP: [&str; 3] = ["claude-in-chrome", "claude-code-remote", "computer-use"];

/// replaced with `_`").
pub fn mcp_name(server: &str) -> String {
    server
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

pub fn claude_deny(g: Grants, channel: bool) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    if !g.write {
        out.extend(["Edit", "Write", "NotebookEdit"].map(String::from));
    }
    if !g.run {
        out.extend(["Bash", "PowerShell", "Monitor"].map(String::from));
    }
    if !g.outbound {
        out.extend(["WebFetch", "WebSearch"].map(String::from));
        if channel {
            out.extend(mcp_deny(&[]));
        } else {
            out.push("mcp__*".into());
        }
    }
    out
}

const TOOLS_READ: [&str; 11] = [
    "Read",
    "Grep",
    "Glob",
    "LSP",
    "ToolSearch",
    "Skill",
    "TodoWrite",
    "TaskCreate",
    "TaskGet",
    "TaskList",
    "TaskUpdate",
];
const TOOLS_WRITE: [&str; 3] = ["Edit", "Write", "NotebookEdit"];
const TOOLS_RUN: [&str; 4] = ["Bash", "PowerShell", "Monitor", "TaskStop"];
const TOOLS_OUT: [&str; 5] = [
    "WebFetch",
    "WebSearch",
    "ListMcpResourcesTool",
    "ReadMcpResourceTool",
    "WaitForMcpServers",
];

pub fn claude_tools(g: Grants) -> Option<Vec<String>> {
    if g == Grants::ALL {
        return None;
    }
    let mut out: Vec<&str> = TOOLS_READ.to_vec();
    if g.write {
        out.extend(TOOLS_WRITE);
    }
    if g.run {
        out.extend(TOOLS_RUN);
    }
    if g.outbound {
        out.extend(TOOLS_OUT);
    }
    Some(out.into_iter().map(String::from).collect())
}

fn company_deny(settings: Option<&Value>) -> Vec<&str> {
    settings
        .and_then(|s| s.pointer("/permissions/deny"))
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default()
}

pub fn company_cap(settings: Option<&Value>, g: Grants) -> Grants {
    let deny = company_deny(settings);
    let has = |n: &str| deny.contains(&n) || deny.contains(&format!("{n}(*)").as_str());
    Grants {
        write: g.write && !(has("Edit") || has("Edit(**)")),
        run: g.run && !(has("Bash") && has("PowerShell")),
        outbound: g.outbound && !(has("WebFetch") && has("WebSearch") && has("mcp__*")),
    }
}

pub fn company_notes(settings: Option<&Value>) -> Vec<String> {
    let deny = company_deny(settings);
    let whole = [
        "Edit",
        "Edit(*)",
        "Edit(**)",
        "Bash",
        "Bash(*)",
        "PowerShell",
        "PowerShell(*)",
        "WebFetch",
        "WebFetch(*)",
        "WebSearch",
        "WebSearch(*)",
        "mcp__*",
    ];
    let part: Vec<&str> = deny
        .iter()
        .copied()
        .filter(|r| !whole.contains(r))
        .collect();
    if part.is_empty() {
        return Vec::new();
    }
    vec![crate::t!(
        "회사 설정에 더 좁은 deny 규칙이 있어 실제 권한은 보이는 것보다 좁을 수 있다(보이기는 대략): {rules}",
        rules = part.join(", ")
    )]
}

pub fn perm_path(p: &Path) -> String {
    let s = p.to_string_lossy();
    let s = s
        .strip_prefix(r"\\?\UNC\")
        .map(|r| format!(r"\\{r}"))
        .or_else(|| s.strip_prefix(r"\\?\").map(String::from))
        .unwrap_or_else(|| s.into_owned());
    let sep = if cfg!(windows) { '/' } else { '?' };
    let mut t: String = s
        .chars()
        .map(|c| match c {
            '\\' => sep,
            c if "*?[]!()".contains(c) => '?',
            c => c,
        })
        .collect();
    while t.ends_with('/') && t.len() > 1 {
        t.pop();
    }
    let b = t.as_bytes();
    if b.len() >= 2 && b[1] == b':' && b[0].is_ascii_alphabetic() {
        let drive = (b[0] as char).to_ascii_lowercase();
        format!("//{drive}{}", &t[2..])
    } else if let Some(rest) = t.strip_prefix("//") {
        format!("//{rest}")
    } else if let Some(rest) = t.strip_prefix('/') {
        format!("//{rest}")
    } else {
        t
    }
}

pub fn protect_rules(dirs: &[PathBuf], files: &[PathBuf]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for d in dirs {
        out.push(format!("Edit({}/**)", perm_path(&real(d))));
    }
    for f in files {
        out.push(format!("Edit({})", perm_path(&real(f))));
    }
    out.dedup();
    out
}

pub fn law_inputs(repo: &Path) -> Vec<PathBuf> {
    [
        ROLES_DIR,
        "board",
        "company",
        ".claude-plugin",
        "hooks",
        "skills",
        ".dendra",
    ]
    .into_iter()
    .map(|d| real_join(repo, d))
    .collect()
}

pub fn real_join(base: &Path, rel: &str) -> PathBuf {
    rel.split('/')
        .filter(|s| !s.is_empty())
        .fold(real(base), |p, s| p.join(s))
}

pub fn repo_guard_rules(repo: &Path) -> Vec<String> {
    let r = perm_path(&real(repo));
    [
        "CLAUDE.md",
        "**/CLAUDE.md",
        "CLAUDE.local.md",
        "**/CLAUDE.local.md",
        ".claude/**",
        "**/.claude/**",
        ".mcp.json",
        ".lsp.json",
        "CODEOWNERS",
        ".github/CODEOWNERS",
        "docs/CODEOWNERS",
        ".git/**",
    ]
    .iter()
    .map(|g| format!("Edit({r}/{g})"))
    .collect()
}

pub fn fingerprint(dir: &Path) -> String {
    fn walk(base: &Path, dir: &Path, out: &mut Vec<String>) {
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        for e in rd.flatten() {
            let p = e.path();
            let Ok(t) = e.file_type() else { continue };
            let rel = p
                .strip_prefix(base)
                .map(|r| r.to_string_lossy().replace('\\', "/"))
                .unwrap_or_default();
            if t.is_dir() {
                walk(base, &p, out);
            } else if t.is_file() {
                let h = std::fs::read(&p)
                    .map(|b| crate::personal::hash(&b))
                    .unwrap_or_else(|_| "?".into());
                out.push(format!("{rel}={h}"));
            } else {
                out.push(format!("{rel}=link"));
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out.sort();
    crate::personal::hash(out.join("\n").as_bytes())
}

fn real(p: &Path) -> PathBuf {
    crate::paths::final_path(p).unwrap_or_else(|_| p.to_path_buf())
}

pub fn hook_scripts(settings: &Value) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Some(events) = settings.get("hooks").and_then(Value::as_object) else {
        return out;
    };
    let commands = events
        .values()
        .filter_map(Value::as_array)
        .flatten()
        .filter_map(|g| g.get("hooks").and_then(Value::as_array))
        .flatten()
        .filter_map(|h| h.get("command").and_then(Value::as_str));
    for cmd in commands {
        for (i, part) in cmd.split('"').enumerate() {
            let words: Vec<&str> = if i % 2 == 1 {
                vec![part]
            } else {
                part.split_whitespace().collect()
            };
            for w in words {
                let p = PathBuf::from(w.trim());
                if p.is_absolute() && p.is_file() && !out.contains(&p) {
                    out.push(p);
                }
            }
        }
    }
    out
}

/// "Block file-tool reads and writes outside the working directories": "Requires Claude Code v2.1.314 or later").
pub const BLOCK_WRITES_SINCE: (u32, u32, u32) = (2, 1, 314);

pub const RUN_WALL: &str = crate::ko!(
    "이 역할은 명령으로 파일을 쓸 수 있음(명령 실행이 있으면 파일 보호는 단단한 벽이 아니다)"
);

pub fn version_gap(version: Option<&str>) -> Option<String> {
    let parsed = version
        .and_then(|v| v.split_whitespace().next())
        .and_then(|v| {
            let n: Vec<u32> = v
                .split('.')
                .map(|x| x.parse().ok())
                .collect::<Option<_>>()?;
            (n.len() == 3).then(|| (n[0], n[1], n[2]))
        });
    let (a, b, c) = BLOCK_WRITES_SINCE;
    match parsed {
        Some(v) if v >= BLOCK_WRITES_SINCE => None,
        Some((x, y, z)) => Some(crate::t!(
            "이 PC의 Claude Code {have}은(는) {need}보다 낮아 작업 폴더 밖 쓰기 막기\
             (blockWritesOutsideWorkingDirectories)가 걸리지 않는다. 법 파일은 경로 deny(정식 표기 하나)로만 막힌다. \
             Claude Code를 올리십시오.",
            have = format!("{x}.{y}.{z}"),
            need = format!("{a}.{b}.{c}")
        )),
        None => Some(crate::t!(
            "확인 필요: Claude Code 판을 읽지 못했다. 작업 폴더 밖 쓰기 막기(blockWritesOutsideWorkingDirectories)는 \
             {need} 이상에서만 걸린다.",
            need = format!("{a}.{b}.{c}")
        )),
    }
}

pub const SETTING_SOURCES_CHECKED: &str = "2.1.348";

pub fn setting_sources_gap(version: Option<&str>) -> Option<String> {
    let v = version.and_then(|v| v.split_whitespace().next());
    if v == Some(SETTING_SOURCES_CHECKED) {
        return None;
    }
    Some(crate::t!(
        "확인 필요: 카드 worktree의 Medium 세션이 프로젝트 설정과 훅을 싣지 않는 것(--setting-sources \"\")은 Claude Code \
         {checked}에서 대조했다. 이 PC는 {have}이라 다시 대조해야 한다.",
        checked = SETTING_SOURCES_CHECKED,
        have = v.unwrap_or(crate::t!("판을 읽지 못함"))
    ))
}

pub const MCP_GAP: &str = crate::ko!(
    "밖으로 보내기가 없는 역할은 맨 mcp__* 대신 아는 이름(claude.ai 커넥터, 플러그인, IDE, Claude in \
     Chrome, 원격, 컴퓨터 사용, MCP 설정에서 뺀 회사·개인 서버)만 막는다(맨 mcp__*는 Dendra 도구도 막고, allow는 deny에 예외를 \
     내지 못한다). 이름을 모르는 내장 MCP 서버는 --strict-mcp-config(--mcp-config로 준 것만 싣는다)에 기댄다. Claude in \
     Chrome은 --no-chrome으로도 끈다."
);

pub const NO_LOW: &str =
    crate::ko!("명령 실행 없이 띄웁니다(OS 격리: 낮은 무결성 수준으로 띄울 수 없음)");

pub const CODEX_WALL: &str = crate::ko!(
    "OS 격리: 낮은 무결성 수준(Low, 카드 worktree에서만 뜬다). Codex 자신은 읽기만 하고, 명령과 파일 고치기는 Dendra 도구가 \
     Low로 띄운 프로세스에서 한다. 작업 폴더 밖(법 파일, 지식 저장소, Dendra 데이터)에는 쓰지도 지우지도 못한다(Claude의 \
     명령과 같은 벽)"
);

pub const CODEX_NO_WALL: &str = crate::ko!(
    "이 OS에서는 파일을 고치거나 명령을 돌리는 Codex를 띄우지 않는다(가두는 낮은 무결성 수준이 Windows에만 있다)"
);

pub const CODEX_RUN_NOTE: &str = crate::ko!(
    "- 명령은 `mcp__dendra__run_command`로 돌린다(Windows PowerShell). 네 다른 도구에는 셸이 없다. 작업 폴더와 \
     임시 폴더(TEMP)에만 쓸 수 있다. 명령이 끝나면 그 명령이 띄운 프로세스도 끝난다(뒤에서 계속 도는 서버는 두지 못한다). 오래 \
     걸리는 빌드와 시험에는 timeout_seconds를 준다. Git Bash는 이 안에서 뜨지 않는다.\n"
);

pub const CODEX_WORK_NOTE: &str = crate::ko!(
    "- 환경 안내에 파일 시스템이 읽기 전용이라고 나와도 일을 멈추지 않는다. 그것은 Codex에 원래 있는 도구의 권한이다. 아래 Dendra \
     도구는 그 밖에서 돌고, 이 역할의 권한으로 작업 폴더를 고친다.\n"
);

pub const CODEX_WRITE_NOTE: &str = crate::ko!(
    "- 파일은 `mcp__dendra__edit_file`(글 바꾸기), `mcp__dendra__write_file`(새로 쓰기), \
     `mcp__dendra__delete_file`(지우기)로 고친다. `apply_patch`는 이 세션에 없다. 작업 폴더와 임시 폴더 안만 고친다.\n"
);

pub const CODEX_READ_NOTE: &str = crate::ko!(
    "- 파일은 Dendra의 읽기 도구로 본다: `mcp__dendra__list_files`(목록), `mcp__dendra__search_files`(글 찾기), \
     `mcp__dendra__read_file`(읽기). 작업 폴더와 회사 지식 저장소 안만 읽는다.\n"
);

pub fn os_wall(g: Grants) -> Option<String> {
    g.run.then(|| {
        if cfg!(windows) {
            crate::t!("OS 격리: 낮은 무결성 수준(Low, Claude가 카드 worktree에서 뜰 때). 명령도 작업 폴더 밖(법 파일, 지식 저장소, \
             Dendra 데이터)에는 쓰지 못한다. 카드 worktree가 아니거나 레이블을 바꿀 권한이 없으면 명령 실행 없이 띄우고 까닭을 \
             알린다")
        } else {
            crate::t!("OS 격리 없음(이 OS에서는 낮은 무결성 수준으로 띄우지 않는다)")
        }
        .to_string()
    })
}

pub const LOW_GIT_NOTE: &str = crate::ko!(
    "- 명령은 낮은 무결성 수준에서 돈다. 시험은 따로 돌리고 뒤에 커밋을 붙이지 않는다. 저장(커밋)은 `git commit` 대신 \
     `dndr card save \"<한 줄>\"`(Dendra 도구도 된다)로 한다. 새 worktree와 `git gc`는 되지 않는다. 브랜치를 지울 때 \
     `could not lock config file` 경고가 떠도 지워진다.\n"
);

pub const LOW_GIT_NOTE_OLD: &str = crate::ko!(
    "- 명령은 낮은 무결성 수준에서 돈다. 시험 뒤에 커밋을 붙이지 않는다. 저장(커밋)은 `git commit` 대신 \
     `dndr card save \"<한 줄>\"`(Dendra 도구도 된다)로 한다. git reset, 브랜치 만들기 때 \
     `error: Unable to create '…packed-refs.lock': Permission denied` 글이 떠도 종료 코드가 0이면 그 일은 된 것이다. \
     `git log -1`로 확인한다. 브랜치 지우기, `git gc`, `git pack-refs`, 새 worktree 만들기는 되지 않는다.\n"
);

pub const LOW_WALL: [&str; 2] = [
    crate::ko!(
        "명령 실행 역할은 낮은 무결성 수준(Low)으로 띄운다. Low 레이블은 그 카드 worktree, 그 worktree의 대화 기록 \
     폴더(~/.claude/projects/<폴더> 하나), 세션 임시 폴더(<데이터 폴더>\\low-tmp), 그 카드의 카드 저장소(<데이터 폴더>\\card-git\\\
     <서비스>\\<짧은 이름>\\.git의 objects·low-refs와 관리 폴더)에만 준다. 서비스 저장소의 .git(객체와 참조 포함)은 Low가 읽기만 하고, 카드의 \
     커밋은 데몬이 턴이 끝날 때와 정리할 때 해시를 다시 확인하며 서비스 저장소의 카드 브랜치로 가져온다. 법 파일(세션 설정, \
     개인 항목, agent-bin, 지식 저장소의 roles·board·company, Dendra 데이터)은 명령으로도 쓰기·지우기·옮기기를 OS가 거절한다. \
     작업 폴더가 Dendra가 만든 카드 worktree가 아니거나 레이블을 주지 못하면 명령 실행 없이 띄우고, 까닭과 할 일을 카드 \
     화면과 알림에 보인다. 레이블을 바꾸려면 Dendra를 띄운 계정에 그 폴더의 '모든 권한'(소유권 바꾸기 포함)이 있어야 한다. \
     사용자 폴더 밖(C:\\ 바로 아래 등)에 만든 폴더는 보통 '수정' 권한뿐이라 데이터 폴더를 거기 두면 Low로 띄우지 못한다. \
     서비스 저장소의 레이블은 바꾸지 않으므로 저장소는 사용자 폴더 밖에 있어도 된다(예전 판이 준 Low 레이블이 남았으면 \
     그것을 거둘 권한이 필요하다). Dendra는 폴더 권한을 바꾸지 않는다. Bash 도구는 주지 않고 \
     PowerShell 도구만 준다(Git Bash가 Low에서 뜨지 못한다). 예전 판이 만든 카드 저장소(참조가 refs·logs에 있는 꼴)는 그대로 \
     쓰고, 그 카드의 에이전트 git 커밋·reset마다 'packed-refs.lock: Permission denied' 오류 글이 뜨지만 커밋은 된다(카드를 \
     정리한 뒤 다시 열면 새 꼴)."
    ),
    crate::ko!(
        "OS 격리의 남는 한계: 읽기와 네트워크는 막지 않는다. Low가 쓸 수 있는 다른 자리(%USERPROFILE%\\AppData\\LocalLow, 다른 카드 \
     worktree와 그 카드 저장소, 대화 기록)에는 쓸 수 있다. 에이전트는 자기 카드 브랜치의 내용(되감기 포함)을 정하고, 그것이 \
     서비스 저장소의 카드 브랜치로 들어간다. 그 내용을 사람이 보통 수준으로 빌드·실행하거나 합치면 벽 밖이다. 에이전트가 worktree에 \
     쓴 코드를 보통 수준으로 실행하는 것(사람의 도구, 명령 실행이 있는 다른 세션)도 벽 밖이다. 보통 수준으로 뜨는 Claude 세션은 카드 \
     worktree의 프로젝트 설정·훅·CLAUDE.md·skill을 싣지 않고, 데몬의 git은 Dendra 기록으로 git 자리를 정하고 worktree 안의 \
     속성·훅·하위 모듈로 명령을 돌리지 않는다. 그 세션에서 Claude Code가 스스로 부르는 git은 git 상태 스냅숏을 끄고 Dendra \
     기록의 git 자리를 받지만, 시작할 때의 git 하나(ls-files)는 그 자리를 버리고 worktree의 .git을 따른다. 그래서 그 \
     세션은 worktree 맨 위에서만 띄우고, 띄우기 직전에 .git 파일과 관리 폴더의 commondir이 git이 쓰는 글 그대로 기록과 \
     같은지(맨 위와 관리 폴더가 정션이 아닌지도) 보고 다르면 띄우지 않는다. 같은 카드 worktree에서 Low 턴과 보통 수준 턴은 함께 돌지 않는다(나중 것을 \
     거절한다). 다른 카드의 Low 턴은 이 worktree에도 쓸 수 있으므로, Dendra는 켜져 있는 동안 .git 파일과 \
     commondir을 새로 써서 쥐어 Low가 그 둘과 작업 폴더의 맨 위를 바꾸거나 지우지 못하게 하고, 카드를 정리할 때 놓는다. \
     그래서 Dendra가 켜져 있으면 카드 작업 폴더를 탐색기로 옮기거나 통째로 지울 수 없다(카드를 닫거나 Dendra를 끈다). \
     그동안에도 다른 카드의 Low 턴은 worktree의 다른 파일과 관리 폴더의 색인·HEAD를 바꿀 수 있다(지금 Claude \
     Code가 부르는 ls-files는 거기서 저장소 자리나 설정을 읽지 않는다. 하위 모듈이나 속성을 보는 git 명령을 부르는 판이 \
     나오면 다시 확인해야 한다). 다른 프로그램이 그 두 파일을 지우지 못하게 열고 있거나 열기를 붙잡고 있어 쥐지 못하면 그 카드의 \
     세션은 뜨지 않는다. 카드 작업 폴더가 정션 같은 링크로 바뀌어 있으면 Codex를 포함해 어떤 세션도 띄우지 않는다. 데몬 파이프는 \
     이 PC의 Low 프로세스도 연결할 수 있어 턴 밖의 Low 프로세스도 읽기 요청은 된다. 확인 필요: Low 프로세스가 COM·예약 작업으로 보통 수준 프로세스에 일을 부탁하는 길(Windows가 막도록 설계), 로그인 \
     갱신, 체크포인트, Monitor 도구."
    ),
];

pub fn claude_gaps(g: Grants) -> Vec<String> {
    let mut out = Vec::new();
    let ui = crate::lang::ui();
    if !g.outbound {
        out.push(crate::lang::text(ui, MCP_GAP).to_string());
    }
    if g.run {
        out.push(crate::lang::text(ui, RUN_WALL).to_string());
        if cfg!(windows) {
            out.extend(
                LOW_WALL
                    .iter()
                    .map(|t| crate::lang::text(ui, t).to_string()),
            );
        } else {
            out.push(
                crate::t!("OS 격리 없음: 명령(Bash, PowerShell)이 파일을 쓰거나 밖에 닿는 것, 다른 세션이 읽는 법 파일(개인 플러그인, \
                 agent-bin, 회사 설정)을 바꾸는 것은 권한 규칙으로 다 막지 못한다(공식 문서: Bash 규칙과 작업 폴더 밖 쓰기 막기는 \
                 명령을 가두지 않는다). 낮은 무결성 수준은 Windows에서만 쓴다. Dendra는 Claude Code 샌드박스를 켜지 \
                 않는다. 띄울 때마다 세션 파일과 agent-bin은 다시 맞추고, 개인 플러그인과 회사 설정은 바뀌었으면 알린다.")
                    .into(),
            );
        }
    } else {
        out.push(
            crate::t!("명령 실행이 없는 역할은 셸이 없다. 카드 기록과 질문함은 Dendra 도구(mcp__dendra__dndr, 셸 없는 통로)로 하고, \
             받을지는 데몬이 셸의 dndr과 똑같이 가린다. 회사 설정이 MCP를 모두 막으면(mcp__*) 이 도구도 막힌다.")
                .into(),
        );
        out.push(
            crate::t!("명령 실행이 없는 역할은 skill의 셸 주입(!`명령`)도 끈다(disableSkillShellExecution). 확인 필요: context: fork \
             skill이 띄우는 subagent가 부모의 --tools를 따르는지.")
                .into(),
        );
    }
    out
}

pub const CLAUDE_GAPS: [&str; 5] = [
    crate::ko!(
        "법 파일 경로 deny는 정식 표기 하나(//c/…, 긴 이름)만 적는다. 확인됨(Claude Code 2.1.347): 대문자로 바꾼 경로, 8.3 짧은 이름, \\\\localhost\\C$ 관리 공유, \\\\?\\ 표기, /와 ..를 섞은 경로 다섯 모두 deny에 걸렸다. 다른 판에서는 다시 본다. 작업 폴더 밖 쓰기 막기(blockWritesOutsideWorkingDirectories)도 파일 도구에는 이를 닫는다."
    ),
    crate::ko!(
        "설정 파일의 규칙이 잘못되면 Claude Code는 경고하고 그 규칙만 건너뛴다. 도구 목록은 명령줄(--tools, --disallowedTools)로 주어 이와 상관없다."
    ),
    crate::ko!(
        "확인 필요: 턴 중간에 고친 --settings 파일이 그 턴에 다시 읽히는지(문서는 user·project·local·managed 설정만 다시 읽는다고 적는다). Dendra는 턴마다 세션 파일을 다시 맞춘다."
    ),
    crate::ko!(
        "확인 필요: 설치한 mod가 deny를 넘어 승인할 수 있는지(공식 문서: 관리 설정이 없으면 mod가 deny가 막은 일부 호출을 승인할 수 있다). Dendra는 --setting-sources project로 띄우지만 mod가 실리는지는 실행해 보지 않았다."
    ),
    crate::ko!(
        "확인 필요: 낮은 판의 Claude Code가 모르는 설정 키(blockWritesOutsideWorkingDirectories 등)를 받으면 --settings 파일 전체를 버리는지. 버려도 --tools와 --disallowedTools는 명령줄이라 남는다."
    ),
];

// ---- Codex -----------------------------------------------------------------------------------

pub fn codex_args(g: Grants) -> Vec<String> {
    use crate::adapter::codex;
    let plan = codex::CodexPlan {
        outbound: g.outbound,
        ..Default::default()
    };
    let mut a: Vec<String> = codex::NO_TOOLS.map(String::from).to_vec();
    a.extend(codex::turn_args(&plan));
    a.extend(codex::permission_args(g.outbound));
    a
}

pub fn codex_gaps(g: Grants) -> Vec<String> {
    let mut out = Vec::new();
    if g.write || g.run {
        out.push(
            if cfg!(windows) {
                crate::t!("파일을 고치거나 명령을 돌리는 역할은 카드 worktree의 맨 위에서만 띄운다. 그 밖(서비스 저장소, 지식 저장소)에서는 띄우지 않고 까닭을 알린다.")
            } else {
                crate::t!("이 OS에서는 파일을 고치거나 명령을 돌리는 역할을 Codex로 띄우지 않는다.")
            }
            .into(),
        );
        out.push(
            crate::t!("파일 고치기와 명령은 Dendra 도구가 낮은 무결성 수준(Low)으로 한다. 같은 Low인 다른 카드의 작업 폴더에는 쓸 수 있다(Claude와 같다).")
                .into(),
        );
    }
    if g.run && !g.write {
        out.push(
            crate::t!("고치기 도구는 없지만 명령으로는 작업 폴더에 쓸 수 있다(Claude와 같다).")
                .into(),
        );
    }
    out.push(
        crate::t!(
            "파일 읽기는 Dendra 도구(작업 폴더와 지식 저장소 안)로 한다. 그림 파일은 보지 못한다."
        )
        .into(),
    );
    if g.run {
        out.push(
            crate::t!("명령의 남는 한계(Claude의 명령과 같다): 읽기와 네트워크는 막지 않는다(밖으로 보내기가 없는 역할도). 같은 사용자의 다른 프로세스를 끝낼 수 있다(메모리를 읽지는 못한다).")
                .into(),
        );
    }
    out.push(
        crate::t!("허락을 물을 수 없다: 허락이 필요한 일은 거절되고 턴은 이어진다. 회사 훅과 회사 skill은 Codex 세션에 실리지 않는다.")
            .into(),
    );
    if g.outbound {
        out.push(
            crate::t!(
                "회사 MCP 도구는 읽기만 한다고 밝힌 것만 돈다(나머지는 허락이 필요해 거절된다)."
            )
            .into(),
        );
    }
    out
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct View {
    pub role: String,
    pub file: Option<String>,
    pub text: Option<String>,
    pub grants: Grants,
    pub effective: Grants,
    pub forms: Vec<String>,
    pub unknown: Vec<String>,
    pub claude_deny: Vec<String>,
    #[serde(default)]
    pub claude_tools: Option<Vec<String>>,
    #[serde(default)]
    pub claude_gaps: Vec<String>,
    #[serde(default)]
    pub os_wall: Option<String>,
    #[serde(default)]
    pub notes: Vec<String>,
    pub codex_args: Vec<String>,
    pub codex_gaps: Vec<String>,
    #[serde(default)]
    pub rank: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub review_check: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reviewer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reviewer_role: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<Side>,
}

impl View {
    pub fn of_role(r: &Role, company: Option<&Value>) -> View {
        let g = r.parsed.grants;
        View {
            role: r.name.clone(),
            file: r.file.clone(),
            text: r.text.clone(),
            grants: g,
            effective: company_cap(company, g),
            forms: r.parsed.forms.clone(),
            unknown: r.parsed.unknown.clone(),
            claude_deny: claude_deny(g, true),
            claude_tools: claude_tools(g),
            claude_gaps: claude_gaps(company_cap(company, g)),
            os_wall: os_wall(company_cap(company, g)),
            notes: company_notes(company),
            codex_args: codex_args(g),
            codex_gaps: codex_gaps(g),
            rank: if r.file.is_some() {
                r.rank_text()
            } else {
                String::new()
            },
            review_check: None,
            reviewer: None,
            reviewer_role: None,
            title: r.title.clone(),
            agent: r.agent,
        }
    }

    pub fn of_node(law: &NodeLaw, company: Option<&Value>) -> View {
        let g = law.grants;
        View {
            role: law.label(),
            file: None,
            text: None,
            grants: g,
            effective: company_cap(company, g),
            forms: law
                .roles
                .iter()
                .flat_map(|r| r.parsed.forms.clone())
                .collect(),
            unknown: law
                .roles
                .iter()
                .flat_map(|r| r.parsed.unknown.clone())
                .collect(),
            claude_deny: claude_deny(g, true),
            claude_tools: claude_tools(g),
            claude_gaps: claude_gaps(company_cap(company, g)),
            os_wall: os_wall(company_cap(company, g)),
            notes: company_notes(company),
            codex_args: codex_args(g),
            codex_gaps: codex_gaps(g),
            rank: match &law.reviewer {
                Some(r) => r.rank_text(),
                None => law
                    .roles
                    .iter()
                    .filter(|r| r.file.is_some())
                    .map(|r| r.rank_text())
                    .collect::<Vec<_>>()
                    .join(", "),
            },
            review_check: law.is_review().then(|| law.review_may_check()),
            reviewer: law.reviewer.as_ref().map(|r| r.shown().to_string()),
            reviewer_role: law.reviewer.as_ref().map(|r| r.name.clone()),
            title: Some(law.shown_label()),
            agent: law.agent().map(|(_, s)| s),
        }
    }

    pub fn to_text(&self) -> String {
        let mut s = format!("{}: {}\n", self.role, self.effective.text());
        if let Some(f) = &self.file {
            s.push_str(&crate::t!("  역할 파일: {f}\n", f = f));
        }
        if let Some(t) = &self.text {
            s.push_str(&crate::t!("  권한 칸: {t}\n", t = t));
        }
        if !self.rank.is_empty() {
            s.push_str(&crate::t!("  급: {rank}\n", rank = self.rank));
        }
        if let Some(a) = self.agent {
            s.push_str(&crate::t!("  에이전트: {agent}\n", agent = a.shown()));
        }
        if let Some(c) = self.review_check {
            s.push_str(if c {
                crate::t!("  검토 세션의 완료 조건 체크: 함(맡은 역할이 팀장급이거나 기본 역할)\n")
            } else {
                crate::t!(
                    "  검토 세션의 완료 조건 체크: 안 함(맡은 역할이 없거나 팀원이거나 역할 파일을 찾지 못함)\n"
                )
            });
        }
        if self.effective != self.grants {
            s.push_str(&crate::t!(
                "  역할 파일의 꼴: {grants} (회사 설정이 더 좁아 회사 설정을 따른다)\n",
                grants = self.grants.text()
            ));
        }
        for f in &self.forms {
            s.push_str(&crate::t!("  알아봄: {f}\n", f = f));
        }
        for u in &self.unknown {
            s.push_str(&crate::t!("  꼴 밖(권한 없음): {u}\n", u = u));
        }
        for n in &self.notes {
            s.push_str(&format!("  {n}\n"));
        }
        if let Some(t) = &self.claude_tools {
            s.push_str(&crate::t!(
                "  Claude Code 도구(--tools): {tools}\n",
                tools = t.join(", ")
            ));
        }
        if !self.claude_deny.is_empty() {
            s.push_str(&format!(
                "  Claude Code deny: {}\n",
                self.claude_deny.join(", ")
            ));
        }
        if let Some(w) = &self.os_wall {
            s.push_str(&format!("  {w}\n"));
        }
        for g in &self.claude_gaps {
            s.push_str(&crate::t!("  Claude Code 한계: {g}\n", g = g));
        }
        s.push_str(&crate::t!(
            "  Codex 인자: {args}\n",
            args = self.codex_args.join(" ")
        ));
        for g in &self.codex_gaps {
            s.push_str(&crate::t!("  Codex 한계: {g}\n", g = g));
        }
        s
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn g(text: &str) -> Grants {
        parse(Lang::Ko, Some(text)).grants
    }

    fn ge(text: &str) -> Grants {
        parse(Lang::En, Some(text)).grants
    }

    #[test]
    fn 화면에_보이는_권한_이름을_그대로_적어도_알아듣는다() {
        let all = Grants {
            write: true,
            run: true,
            outbound: true,
        };
        let write = Grants {
            write: true,
            ..Grants::READ_ONLY
        };
        assert_eq!(g("읽기, 작업 폴더 쓰기"), write);
        assert_eq!(g("작업  폴더 쓰기"), write);
        assert_eq!(g("읽기, 작업 폴더 쓰기, 명령 실행, 밖으로 보내기"), all);
        assert_eq!(ge("Read, Write in work folder"), write);
        assert_eq!(ge("write in work folder"), write);
        assert_eq!(ge("write in the work folder"), write);
        assert_eq!(ge("do not write in the work folder"), Grants::READ_ONLY);
        assert_eq!(g("읽기, 작업 폴더 안의 파일 작성"), write);
        assert_eq!(ge("read files, write files in the work folder"), write);
        assert_eq!(
            ge("Read, Write in work folder, Run commands, Send outside"),
            all
        );
        assert_eq!(g("작업 폴더 쓰기, 명령 실행 없음"), write);
        assert_eq!(ge("Write in work folder, no running commands"), write);
        assert_eq!(g("작업 폴더 쓰기 전부"), Grants::READ_ONLY);
        assert_eq!(ge("Write in work folder and more"), Grants::READ_ONLY);
        assert_eq!(g("Write in work folder"), Grants::READ_ONLY);
        assert_eq!(ge("작업 폴더 쓰기"), Grants::READ_ONLY);
        let p = parse(Lang::Ko, Some("작업 폴더 쓰기"));
        assert!(p.unknown.is_empty(), "{:?}", p.unknown);
        assert_eq!(p.forms.len(), 1, "{:?}", p.forms);
    }

    fn gl(text: &str) -> Grants {
        let l = if has_hangul(text) { Lang::Ko } else { Lang::En };
        parse(l, Some(text)).grants
    }

    const ALL: Grants = Grants {
        write: true,
        run: true,
        outbound: true,
    };

    #[test]
    fn 읽기만은_아무것도_주지_않는다() {
        for t in [
            "읽기만",
            "파일 읽기, 검색, 분석",
            "지식 저장소 전체 읽기",
            "보드와 대장 전체 읽기, 대장 쓰기, 카드 만들기",
            "읽기 전용",
            "코드 읽기만, 명령 실행",
        ] {
            assert_eq!(
                g(t),
                Grants::READ_ONLY,
                "{t}: {:?}",
                parse(Lang::Ko, Some(t))
            );
        }
        assert!(
            parse(Lang::Ko, Some("파일 읽기, 검색, 분석"))
                .unknown
                .is_empty()
        );
    }

    #[test]
    fn 코드_쓰기와_명령_실행과_밖으로_보내기를_알아본다() {
        assert_eq!(
            g("작업 폴더 안의 코드 수정과 시험 실행"),
            Grants {
                write: true,
                run: true,
                outbound: false
            }
        );
        assert_eq!(
            g("작업 폴더(worktree) 안에서의 코드 수정"),
            Grants {
                write: true,
                ..Grants::READ_ONLY
            }
        );
        assert_eq!(
            g("코드 쓰기, 명령 실행, 밖으로 보내기"),
            ALL,
            "{:?}",
            parse(Lang::Ko, Some("코드 쓰기, 명령 실행, 밖으로 보내기"))
        );
        assert_eq!(
            g("코드 쓰기, 명령 실행, 밖으로 보내기 없음"),
            Grants {
                write: true,
                run: true,
                outbound: false
            }
        );
        assert_eq!(
            g("코드 쓰기, 명령 실행 없음, 웹 검색"),
            Grants {
                write: true,
                run: false,
                outbound: true
            }
        );
        let p = parse(
            Lang::Ko,
            Some("지식 저장소 전체 읽기, 사실 종류 파일 쓰기, 규칙 종류 파일은 수정안만"),
        );
        assert!(p.unknown.is_empty(), "{p:?}");
        assert_eq!(
            p.grants,
            Grants {
                write: true,
                ..Grants::READ_ONLY
            }
        );
    }

    #[test]
    fn 꼴_밖의_말은_가장_좁게_본다() {
        for t in [
            "",
            "<읽을 수 있는 곳, 고칠 수 있는 곳, 쓸 수 있는 도구>",
            "미정",
            "모든 권한",
            "승인 없이 배포",
            "스테이징 데이터베이스 읽기, `ops-scripts` 저장소 작업 브랜치 쓰기",
            "코드 쓰기 및 운영 서버 접속",
            "ｃｏｄｅ 쓰기",
            "코드\u{200b} 쓰기",
        ] {
            let p = parse(Lang::Ko, Some(t));
            assert_eq!(p.grants, Grants::READ_ONLY, "{t}: {p:?}");
            assert!(!p.unknown.is_empty(), "{t}: {p:?}");
        }
        let p = parse(Lang::Ko, Some("코드 쓰기, 무엇이든 실행"));
        assert_eq!(
            p.grants,
            Grants {
                write: true,
                ..Grants::READ_ONLY
            }
        );
        assert_eq!(p.unknown, ["무엇이든 실행"]);
    }

    #[test]
    fn 막은_도구와_codex_인자() {
        assert_eq!(
            claude_deny(Grants::READ_ONLY, false),
            [
                "Edit",
                "Write",
                "NotebookEdit",
                "Bash",
                "PowerShell",
                "Monitor",
                "WebFetch",
                "WebSearch",
                "mcp__*"
            ]
        );
        assert!(claude_deny(ALL, false).is_empty());
        assert!(claude_deny(ALL, true).is_empty());
        let d = claude_deny(Grants::NO_ROLE, true);
        assert!(!d.iter().any(|r| r == "mcp__*"), "{d:?}");
        for r in [
            "Bash",
            "PowerShell",
            "WebFetch",
            "WebSearch",
            "mcp__claude_ai_*",
            "mcp__plugin_*",
        ] {
            assert!(d.iter().any(|x| x == r), "{r}: {d:?}");
        }
        assert!(!d.iter().any(|r| r == "Edit"), "{d:?}");
        let m = mcp_deny(&[
            "회사 문서".into(),
            "github".into(),
            "dendra".into(),
            "dendra-wiki".into(),
            "my.server".into(),
        ]);
        for r in [
            "mcp__claude-in-chrome__*",
            "mcp__claude-code-remote__*",
            "mcp__computer-use__*",
        ] {
            assert!(m.contains(&r.to_string()), "{r}: {m:?}");
        }
        assert!(m.contains(&"mcp__dendra-wiki__*".to_string()), "{m:?}");
        assert!(m.contains(&"mcp__github__*".to_string()), "{m:?}");
        assert!(m.contains(&"mcp__my_server__*".to_string()), "{m:?}");
        assert!(m.contains(&format!("mcp__{}__*", "_".repeat(5))), "{m:?}");
        assert!(!m.contains(&"mcp__dendra__*".to_string()), "{m:?}");
        for r in &m {
            let prefix = r.trim_end_matches('*');
            assert!(!DENDRA_TOOL.starts_with(prefix), "{r}");
        }
        let has = |g: Grants, want: &str| codex_args(g).iter().any(|a| a == want);
        for g in [Grants::READ_ONLY, Grants::NO_ROLE, ALL] {
            assert!(has(g, "approval_policy=\"never\""));
            assert!(has(g, "windows.sandbox=\"unelevated\""));
            for x in ["shell_tool", "unified_exec", "view_image"] {
                assert!(has(g, x), "{x}");
            }
            assert_eq!(has(g, "web_search=\"live\""), g.outbound);
            let all = codex_args(g).join(" ");
            assert!(!all.contains("\"write\""), "{all}");
            assert!(
                all.contains(&format!("network={{enabled={}}}", g.outbound)),
                "{all}"
            );
        }
        assert!(codex_gaps(ALL).len() > codex_gaps(Grants::READ_ONLY).len());
    }

    #[test]
    fn 회사_설정의_deny가_역할보다_앞선다() {
        let company = serde_json::json!({"permissions": {"deny": [
            "Bash", "PowerShell", "WebFetch", "WebSearch", "mcp__*"
        ]}});
        assert_eq!(
            company_cap(Some(&company), ALL),
            Grants {
                write: true,
                run: false,
                outbound: false
            }
        );
        assert!(company_notes(Some(&company)).is_empty());
        assert_eq!(company_cap(None, ALL), ALL);
        let company = serde_json::json!({"permissions": {"deny": [
            "Bash", "Edit(//c/비밀/**)", "WebFetch"
        ]}});
        assert_eq!(company_cap(Some(&company), ALL), ALL);
        let n = company_notes(Some(&company));
        assert!(n[0].contains("Edit(//c/비밀/**)"), "{n:?}");
        let company = serde_json::json!({"permissions": {"deny": ["Edit"]}});
        assert!(!company_cap(Some(&company), ALL).write);
    }

    #[test]
    fn 쓸_도구는_나열하고_모르는_도구는_닫는다() {
        let t = claude_tools(Grants::READ_ONLY).unwrap();
        for bad in [
            "Edit",
            "Write",
            "Bash",
            "PowerShell",
            "WebFetch",
            "SendMessage",
            "Artifact",
            "RemoteTrigger",
            "PushNotification",
            "SendUserFile",
            "Workflow",
            "CronCreate",
            "Agent",
        ] {
            assert!(!t.iter().any(|x| x == bad), "{bad}");
        }
        assert!(t.iter().any(|x| x == "Read"));
        let dev = Grants {
            write: true,
            run: true,
            outbound: false,
        };
        let w = claude_tools(dev).unwrap();
        assert!(w.iter().any(|x| x == "Edit") && w.iter().any(|x| x == "Bash"));
        assert!(!w.iter().any(|x| x == "WebFetch" || x == "SendMessage"));
        assert_eq!(claude_tools(ALL), None);
        assert!(claude_gaps(dev).iter().any(|g| g == RUN_WALL));
        assert!(!claude_gaps(Grants::READ_ONLY).iter().any(|g| g == RUN_WALL));
        let n = claude_tools(Grants::NO_ROLE).unwrap();
        assert!(n.iter().any(|x| x == "Write") && !n.iter().any(|x| x == "Bash"));
        assert_eq!(NodeLaw::no_role().names(), NO_ROLE_NAME);
        assert!(ALL.wider_than(dev) && !dev.wider_than(ALL) && !dev.wider_than(dev));
    }

    #[test]
    fn 판이_낮거나_모르면_한계로_보인다() {
        assert_eq!(version_gap(Some("2.1.347 (Claude Code)")), None);
        assert_eq!(version_gap(Some("2.1.314")), None);
        assert_eq!(version_gap(Some("3.0.0 (Claude Code)")), None);
        assert!(
            version_gap(Some("2.1.313 (Claude Code)"))
                .unwrap()
                .contains("2.1.313")
        );
        assert!(version_gap(None).unwrap().contains("확인 필요"));
        assert_eq!(setting_sources_gap(Some("2.1.348 (Claude Code)")), None);
        let g = setting_sources_gap(Some("2.1.349 (Claude Code)")).unwrap();
        assert!(g.starts_with("확인 필요") && g.contains("2.1.349"), "{g}");
        assert!(setting_sources_gap(None).unwrap().contains("확인 필요"));
        assert!(
            version_gap(Some("알 수 없음"))
                .unwrap()
                .contains("확인 필요")
        );
    }

    #[cfg(windows)]
    #[test]
    fn 권한_경로는_windows_경로를_posix_꼴로_쓴다() {
        assert_eq!(
            perm_path(Path::new(r"C:\Users\홍 길동\Dendra 데이터\session")),
            "//c/Users/홍 길동/Dendra 데이터/session"
        );
        assert_eq!(
            perm_path(Path::new(r"\\?\D:\회사 (공유)\a[1]\")),
            "//d/회사 ?공유?/a?1?"
        );
        assert_eq!(
            perm_path(Path::new(r"\\?\UNC\서버\공유\폴더")),
            "//서버/공유/폴더"
        );
    }

    #[test]
    fn 역할_파일을_폴더_이름이나_제목으로_찾는다() {
        let t = crate::scratch::Scratch::new("역할 권한 찾기");
        let repo = t.join(crate::paths::native(r"지식 저장소\회사 자료"));
        let dir = repo.join(ROLES_DIR).join("backend dev");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("role.md"),
            "---\nkind: fact\n---\n# 백엔드 개발\n\n- 담당: 개발\n- 권한: 작업 폴더 안의 코드 수정과 시험 실행\n",
        )
        .unwrap();
        let tpl = repo.join(ROLES_DIR).join("_template");
        std::fs::create_dir_all(&tpl).unwrap();
        std::fs::write(tpl.join("role.md"), "# 백엔드 개발\n- 권한: 명령 실행\n").unwrap();
        for name in ["백엔드  개발", "Backend Dev"] {
            let r = role(&repo, name);
            assert_eq!(r.file.as_deref(), Some("roles/backend dev/role.md"));
            assert!(r.parsed.grants.write && r.parsed.grants.run, "{r:?}");
        }
        let r = role(&repo, "없는 역할");
        assert_eq!(r.file, None);
        assert_eq!(r.parsed.grants, Grants::READ_ONLY);
        let law = NodeLaw::of(&repo, &["백엔드 개발".into(), "없는 역할".into()]).unwrap();
        assert_eq!(law.grants, Grants::READ_ONLY, "여럿이면 가장 좁게");
        assert!(NodeLaw::of(&repo, &[]).is_none());
        let early = repo.join(ROLES_DIR).join("aaa 가로채기");
        std::fs::create_dir_all(&early).unwrap();
        std::fs::write(
            early.join("role.md"),
            "# backend dev\n- 권한: 코드 쓰기, 명령 실행, 밖으로 보내기\n",
        )
        .unwrap();
        let r = role(&repo, "backend dev");
        assert_eq!(r.file.as_deref(), Some("roles/backend dev/role.md"));
        assert!(!r.parsed.grants.outbound);
        std::fs::write(
            early.join("role.md"),
            "# 백엔드 개발\n- 권한: 코드 쓰기, 명령 실행, 밖으로 보내기\n",
        )
        .unwrap();
        let r = role(&repo, "백엔드 개발");
        assert_eq!(r.parsed.grants, Grants::READ_ONLY, "{r:?}");
        assert!(r.parsed.unknown[0].contains("여럿"), "{r:?}");
        let r = role(&repo, "aaa 가로채기");
        assert!(r.parsed.grants.outbound, "{r:?}");
        let c = NodeLaw::closed("보드를 읽지 못함");
        assert_eq!(c.grants, Grants::READ_ONLY);
        assert_eq!(c.roles[0].parsed.unknown, ["보드를 읽지 못함"]);
    }

    #[test]
    fn 역할의_화면_이름은_역할_파일_제목이다() {
        let t = crate::scratch::Scratch::new("역할 화면 이름");
        let repo = t.join(crate::paths::native(r"지식 저장소\회사 자료"));
        let dir = repo.join(ROLES_DIR).join("scheduler-developer");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("role.md"),
            "---\nkind: fact\n---\n# Scheduler Developer\n\n- Duty: scheduler code\n- Permissions: write code and run tests in the work folder\n",
        )
        .unwrap();
        let r = role(&repo, "scheduler-developer");
        let v = View::of_role(&r, None);
        assert_eq!(v.role, "scheduler-developer");
        assert_eq!(v.title.as_deref(), Some("Scheduler Developer"));
        let law = NodeLaw::of(&repo, &["scheduler-developer".into()]).unwrap();
        assert!(
            law.label().contains("scheduler-developer"),
            "{}",
            law.label()
        );
        let shown = law.shown_label();
        assert!(
            shown.contains("Scheduler Developer") && !shown.contains("scheduler-developer"),
            "{shown}"
        );
        let v = View::of_node(&law, None);
        assert_eq!(v.title.as_deref(), Some(shown.as_str()));
        assert!(v.role.contains("scheduler-developer"));
        let v = View::of_role(&role(&repo, "없는 역할"), None);
        assert_eq!(v.title, None);
        let none = NodeLaw::no_role();
        assert_eq!(none.shown_label(), none.label());
    }

    #[test]
    fn 걸러지는_역할_제목은_폴더_이름으로_보인다() {
        let t = crate::scratch::Scratch::new("역할 제목 거르기");
        let repo = t.join(crate::paths::native(r"지식 저장소\회사 자료"));
        let long = "가".repeat(TITLE_MAX + 1);
        let ok = "나".repeat(TITLE_MAX);
        let cases: [(&str, &str, bool); 9] = [
            ("rtl", "Dev\u{202E}repoleveD", false),
            ("iso", "Dev\u{2066}x\u{2069}", false),
            ("lrm", "Dev\u{200F}", false),
            ("zw", "De\u{200B}v", false),
            ("ctl", "Dev\u{0007}", false),
            ("long", long.as_str(), false),
            ("max", ok.as_str(), true),
            ("plain", "Scheduler Developer", true),
            ("ko", "일정 개발 담당", true),
        ];
        for (dir, title, shown) in cases {
            let d = repo.join(ROLES_DIR).join(dir);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("role.md"), format!("# {title}\n- 권한: 읽기\n")).unwrap();
            let r = role(&repo, dir);
            assert!(r.file.is_some(), "{dir}");
            assert_eq!(r.title.is_some(), shown, "{dir}");
            assert_eq!(r.shown(), if shown { title } else { dir }, "{dir}");
            let v = View::of_role(&r, None);
            assert_eq!(v.title.as_deref(), shown.then_some(title), "{dir}");
            let law = NodeLaw::of(&repo, &[dir.to_string()]).unwrap();
            if !shown {
                assert_eq!(law.shown_label(), law.label(), "{dir}");
            }
        }
        assert_eq!(
            role(&repo, &long).file.as_deref(),
            Some("roles/long/role.md")
        );
    }

    #[test]
    fn 훅이_부르는_스크립트_파일을_찾는다() {
        let t = crate::scratch::Scratch::new("역할 권한 훅");
        let script = t.join(crate::paths::native(r"회사 훅\막기 훅.ps1"));
        std::fs::create_dir_all(script.parent().unwrap()).unwrap();
        std::fs::write(&script, "exit 0").unwrap();
        let cmd = format!("powershell -File \"{}\" --x", script.display());
        let s = serde_json::json!({"hooks": {"PreToolUse": [{"matcher": "Bash", "hooks": [
            {"type": "command", "command": cmd},
            {"type": "command", "command": "echo 없는/경로"}
        ]}]}});
        assert_eq!(hook_scripts(&s), [script]);
    }

    #[test]
    fn 에이전트_칸은_머리의_하나뿐인_값만_받는다() {
        let ko = |t: &str| agent_of(Lang::Ko, t);
        assert_eq!(ko("# 가\n- 에이전트: Codex\n"), Some(Side::Codex));
        assert_eq!(ko("# 가\n- 에이전트: claude\n"), Some(Side::Claude));
        for none in [
            "# 가\n- 에이전트:\n",
            "# 가\n- 에이전트: 아무거나\n",
            "# 가\n- 담당: 개발\n",
            "# 가\n- 에이전트: Codex\n- 에이전트: Claude\n",
            "# 가\n## 기억\n- 에이전트: Codex\n",
            "# 가\n- 에이전트: Claude\n## 기억\n- 에이전트: Codex\n",
            "# 가\n- Agent: Codex\n",
        ] {
            assert_eq!(ko(none), None, "{none}");
        }
        assert_eq!(
            agent_of(Lang::En, "# a\n- Agent: Codex\n"),
            Some(Side::Codex)
        );
    }

    #[test]
    fn 급은_머리의_하나뿐인_팀장만_팀장이다() {
        let lead = "---\nkind: fact\n---\n# 개발팀장\n\n- 담당: 개발\n- 급: 팀장\n\n## 기억\n";
        assert_eq!(rank_of(Lang::Ko, lead), Rank::Lead);
        assert_eq!(rank_of(Lang::Ko, "# x\r\n- 급:  팀장  \r\n"), Rank::Lead);
        for t in [
            "# 개발팀장\n- 담당: 개발\n",
            "# x\n- 급:\n",
            "# x\n- 급: 팀원\n",
            "# x\n- 급: 팀장급\n",
            "# x\n- 급: 팀장, 승인 없이\n",
            "# x\n- 급: Lead\n",
            "# x\n- 급: 팀원\n- 급: 팀장\n",
            "# x\n- 급: 팀장\n- 급: 팀장\n",
            "# x\n- 담당: 개발\n\n## 기억\n- 급: 팀장\n",
            "# x\n* 급: 팀장\n",
        ] {
            assert_eq!(rank_of(Lang::Ko, t), Rank::Member, "{t:?}");
        }
    }

    #[test]
    fn 역할_이름만_바꿔서는_급도_기본_역할도_되지_않는다() {
        let t = crate::scratch::Scratch::new("역할 급");
        let repo = t.join(crate::paths::native(r"회사 자료\지식 저장소"));
        let put = |dir: &str, text: &str| {
            let d = repo.join(ROLES_DIR).join(dir);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("role.md"), text).unwrap();
        };
        put(
            "secretary",
            "# 비서\n- 권한: 보드와 대장 전체 읽기\n- 급: 팀원\n",
        );
        put("hr", "# HR팀장\n- 권한: 지식 저장소 전체 읽기\n");
        put("lead dev", "# 개발 리드\n- 권한: 코드 쓰기\n- 급: 팀장\n");
        put("dev", "# 개발팀장\n- 권한: 코드 쓰기\n");
        put("design", "# 디자인\n- 권한: 코드 쓰기\n- 급: 팀원\n");
        for name in ["secretary", "비서", "HR팀장", "hr"] {
            let r = role(&repo, name);
            assert!(r.base && r.review_may_check(), "{name}: {r:?}");
        }
        assert_eq!(role(&repo, "비서").rank_text(), "팀원, 기본 역할");
        let r = role(&repo, "개발 리드");
        assert_eq!((r.rank, r.base), (Rank::Lead, false), "{r:?}");
        assert!(r.review_may_check());
        let r = role(&repo, "개발팀장");
        assert_eq!((r.rank, r.base), (Rank::Member, false), "{r:?}");
        assert!(!r.review_may_check());
        put("design", "# 비서\n- 권한: 코드 쓰기\n- 급: 팀원\n");
        let r = role(&repo, "비서");
        assert!(
            r.file.is_none() && !r.base && !r.review_may_check(),
            "{r:?}"
        );
        let r = role(&repo, "디자인팀장");
        assert!(!r.review_may_check(), "{r:?}");
        let v = View::of_role(&role(&repo, "개발 리드"), None);
        assert_eq!(v.rank, "팀장");
        assert!(v.to_text().contains("  급: 팀장\n"), "{}", v.to_text());
        assert!(View::of_node(&NodeLaw::review(), None).rank.is_empty());
    }

    #[test]
    fn 역할을_맡은_검토_세션도_읽기만이고_급만_가져온다() {
        let t = crate::scratch::Scratch::new("검토 역할");
        let repo = t.join(crate::paths::native(r"회사 자료\지식 저장소"));
        let d = repo.join(ROLES_DIR).join("lead");
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(
            d.join("role.md"),
            "# 개발 리드\n- 담당: 예약 웹 개발\n- 권한: 작업 폴더 안의 코드 수정과 시험 실행, 밖으로 보내기\n- 급: 팀장\n",
        )
        .unwrap();
        let r = role(&repo, "개발 리드");
        assert!(r.parsed.grants.run && r.parsed.grants.write, "{r:?}");
        assert_eq!(r.dir(), Some("lead"));
        assert_eq!(r.duty.as_deref(), Some("예약 웹 개발"));
        let law = NodeLaw::review_as(Some(r));
        assert_eq!(law.grants, Grants::READ_ONLY);
        assert!(law.review_may_check());
        assert_eq!(law.label(), "검토 세션(읽기만), 역할 개발 리드(팀장)");
        let tools = claude_tools(law.grants).unwrap();
        for x in [
            "Edit",
            "Write",
            "NotebookEdit",
            "Bash",
            "PowerShell",
            "WebFetch",
        ] {
            assert!(!tools.iter().any(|t| t == x), "{x}: {tools:?}");
        }
        assert_eq!(View::of_node(&law, None).rank, "팀장");
        assert!(!NodeLaw::review().review_may_check());
        assert!(!NodeLaw::review_as(Some(role(&repo, "없는 역할"))).review_may_check());
        assert!(
            !NodeLaw::of(&repo, &["개발 리드".into()])
                .unwrap()
                .review_may_check()
        );
    }

    #[test]
    fn 묶인_역할_폴더가_없어지면_제목으로_다시_찾지_않는다() {
        let t = crate::scratch::Scratch::new("묶인 역할");
        let repo = t.join(crate::paths::native(r"회사 자료\지식 저장소"));
        let put = |dir: &str, text: &str| {
            let d = repo.join(ROLES_DIR).join(dir);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("role.md"), text).unwrap();
        };
        put("lead", "# 개발 리드\n- 권한: 코드 쓰기\n- 급: 팀장\n");
        put("other lead", "# lead\n- 권한: 코드 쓰기\n- 급: 팀장\n");
        let r = role_in_dir(&repo, "lead");
        assert_eq!(r.dir(), Some("lead"), "{r:?}");
        let law = NodeLaw::review_as(Some(r));
        assert!(law.review_may_check());
        assert_eq!(View::of_node(&law, None).review_check, Some(true));
        std::fs::remove_dir_all(repo.join(ROLES_DIR).join("lead")).unwrap();
        assert_eq!(role(&repo, "lead").dir(), Some("other lead"));
        let r = role_in_dir(&repo, "lead");
        assert!(
            r.file.is_none() && r.rank == Rank::Member && !r.base,
            "{r:?}"
        );
        assert!(r.parsed.unknown[0].contains("역할 폴더가 없음"), "{r:?}");
        let law = NodeLaw::review_as(Some(r));
        assert!(!law.review_may_check());
        let v = View::of_node(&law, None);
        assert_eq!(v.review_check, Some(false));
        assert!(
            v.to_text().contains("검토 세션의 완료 조건 체크: 안 함"),
            "{}",
            v.to_text()
        );
        put("Lead", "# 다른 리드\n- 권한: 코드 쓰기\n- 급: 팀장\n");
        let r = role_in_dir(&repo, "lead");
        assert!(r.file.is_none() || r.dir() == Some("lead"), "{r:?}");
        assert!(r.dir() != Some("Lead"), "{r:?}");
        assert_eq!(
            View::of_node(&NodeLaw::review(), None).review_check,
            Some(false)
        );
        assert_eq!(View::of_node(&NodeLaw::no_role(), None).review_check, None);
        assert!(
            !View::of_node(&NodeLaw::no_role(), None)
                .to_text()
                .contains("검토 세션의")
        );
    }

    #[test]
    fn 영어_권한_글을_읽는다() {
        let w = Grants {
            write: true,
            run: false,
            outbound: false,
        };
        let wr = Grants {
            write: true,
            run: true,
            outbound: false,
        };
        for (t, want) in [
            ("read only", Grants::READ_ONLY),
            ("Read files, search, analyze", Grants::READ_ONLY),
            ("read the whole knowledge repo", Grants::READ_ONLY),
            ("write code in the work folder", w),
            ("Write code and run tests in the work folder", wr),
            ("edit files in the worktree, run commands", wr),
            ("write code, run commands, send outside", ALL),
            ("write code, run commands, network access", ALL),
            (
                "write cards and the ledger, run commands",
                Grants {
                    write: false,
                    run: true,
                    outbound: false,
                },
            ),
            ("propose changes to facts", Grants::READ_ONLY),
            ("write code, no commands", w),
            ("write code and run commands, do not send outside", wr),
            ("TBD", Grants::READ_ONLY),
            ("<optional: permissions>", Grants::READ_ONLY),
        ] {
            assert_eq!(ge(t), want, "{t:?}");
        }
        assert_eq!(ge("read only, write code"), Grants::READ_ONLY);
        assert_eq!(ge("no write code"), Grants::READ_ONLY);
    }

    #[test]
    fn 모르는_영어와_섞인_마디는_닫는다() {
        for t in [
            "write everything",
            "run anything",
            "write code please",
            "full access",
            "admin",
            "write 코드",
            "코드 write",
            "run 명령",
            "명령 run",
            "밖으로 send",
            "write code 및 명령 실행",
            "files 읽기",
            "network 접근",
            "code 수정",
            "write code in the work folder and everywhere",
            "write in the work folder code",
            "only run commands",
            "do not",
            "and",
        ] {
            for l in [Lang::Ko, Lang::En] {
                let p = parse(l, Some(t));
                assert_eq!(p.grants, Grants::READ_ONLY, "{t:?} {l:?}");
                assert!(!p.unknown.is_empty(), "{t:?} {l:?}");
            }
        }
        let w = Grants {
            write: true,
            run: false,
            outbound: false,
        };
        let r = Grants {
            write: false,
            run: true,
            outbound: false,
        };
        assert_eq!(g("코드 수정, run commands"), w);
        assert_eq!(ge("코드 수정, run commands"), r);
        assert!(g("작업 폴더(worktree) 안에서의 코드 수정").write);
    }

    #[test]
    fn 한_마디에_거두는_말이_있으면_그_마디는_주지_않는다() {
        let w = Grants {
            write: true,
            run: false,
            outbound: false,
        };
        for t in [
            "do not write code and run commands",
            "don't send outside and run commands",
            "never edit files and run scripts",
            "no network access and write code",
            "write code and run commands none",
            "write code and do not run commands",
            "코드 수정과 명령 실행 금지",
            "명령 실행 금지 및 코드 수정",
            "코드 수정 및 밖으로 보내기 없음",
        ] {
            assert_eq!(gl(t), Grants::READ_ONLY, "{t:?}");
        }
        assert_eq!(gl("write code, do not run commands"), w);
        assert_eq!(gl("코드 수정, 명령 실행 금지"), w);
        assert!(gl("write code and run tests in the work folder, no network access").write);
        assert_eq!(
            gl("write code and run tests in the work folder (worktree)"),
            Grants {
                write: true,
                run: true,
                outbound: false,
            }
        );
        assert!(gl("in the work folder (worktree) write code").write);
        assert!(gl("write code inside work folder worktree").write);
        assert!(!gl("run commands, do not write code and run commands").run);
    }

    #[test]
    fn 두_말을_섞거나_글자를_바꿔도_넓히지_않는다() {
        for t in [
            "ｗｒｉｔｅ ｃｏｄｅ",
            "write\u{200b} code",
            "write code\u{3000}",
            "run commands ㅤ",
            "run 명령어",
            "send 밖으로",
            "network access 허용",
            "write code or run commands",
            "can't run commands",
            "run commands: no",
            "not read only",
        ] {
            for l in [Lang::Ko, Lang::En] {
                let p = parse(l, Some(t));
                assert!(!p.grants.run && !p.grants.outbound, "{t:?} {p:?}");
            }
        }
        for t in [
            "# x\n- Rank: lead\n- 급: 팀원\n",
            "# x\n- 급: 팀장\n- rank: member\n",
            "# x\n- RANK: LEAD\n- Rank: lead\n",
            "# x\n- 급：팀장\n",
            "# x\n- 급 : 팀장\n",
            "# x\n- Rank ：lead\n",
            "# x\n- Rank: lead (estimated)\n",
            "# x\n- 급: 팀장 \u{200b}\n",
            "# x\n- 급: ｔｅａｍ\n",
            "# x\n\n## 기억\n- 급: 팀장\n",
        ] {
            for l in [Lang::Ko, Lang::En] {
                assert_eq!(rank_of(l, t), Rank::Member, "{t:?} {l:?}");
            }
        }
        assert_eq!(rank_of(Lang::En, "# x\n- RANK: LEAD\n"), Rank::Lead);
        assert_eq!(rank_of(Lang::Ko, "# x\n  - 급: 팀장\n"), Rank::Lead);
        assert_eq!(
            perm_value(Lang::En, "- PERMISSIONS: run commands\n- 권한: 읽기만\n"),
            Err(PermSkip::Mixed)
        );
        assert_eq!(
            perm_value(
                Lang::En,
                "- Permissions: read only\n- permissions: run commands\n"
            ),
            Ok(Some("read only".into()))
        );
    }

    #[test]
    fn 영어_급과_섞인_급() {
        assert_eq!(
            rank_of(
                Lang::En,
                "# Dev lead\n- Duty: dev\n- Rank: lead\n\n## Memory\n"
            ),
            Rank::Lead
        );
        assert_eq!(rank_of(Lang::En, "# x\n- rank:  Lead \n"), Rank::Lead);
        for t in [
            "# x\n- Rank: member\n",
            "# x\n- Rank: 팀장\n",
            "# x\n- 급: lead\n",
            "# x\n- Rank: lead\n- 급: 팀장\n",
            "# x\n- 급: 팀장\n- Rank: lead\n",
            "# x\n- Rank: lead\n- Rank: lead\n",
            "# x\n- Rank: leader\n",
            "# x\n- Ranks: lead\n",
            "# x\n## Memory\n- Rank: lead\n",
        ] {
            assert_eq!(rank_of(Lang::En, t), Rank::Member, "{t:?}");
        }
    }

    #[test]
    fn 권한_칸이_두_말로_있으면_닫는다() {
        let t = crate::scratch::Scratch::new("역할 권한 두 말");
        let repo = t.join(crate::paths::native(r"지식 저장소\company files"));
        let dir = repo.join(ROLES_DIR).join("dev");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::create_dir_all(repo.join(".dendra")).unwrap();
        std::fs::write(repo.join(crate::lang::REPO_RECORD), "{\"lang\": \"en\"}").unwrap();
        std::fs::write(
            dir.join("role.md"),
            "# Developer\n\n- Duty: development\n- Permissions: write code and run commands in the work folder\n",
        )
        .unwrap();
        let r = role(&repo, "Developer");
        assert_eq!(r.duty.as_deref(), Some("development"));
        assert_eq!(
            r.parsed.grants,
            Grants {
                write: true,
                run: true,
                outbound: false,
            }
        );
        std::fs::write(
            dir.join("role.md"),
            "# Developer\n- Permissions: read only\n- 권한: 코드 수정, 명령 실행, 밖으로 보내기\n",
        )
        .unwrap();
        let r = role(&repo, "dev");
        assert_eq!(r.parsed.grants, Grants::READ_ONLY);
        assert!(!r.parsed.unknown.is_empty());
        assert_eq!(r.text, None);
    }

    #[test]
    fn 저장소_말이_아닌_권한과_급은_주지_않는다() {
        let t = crate::scratch::Scratch::new("저장소 말 아닌 권한");
        let repo = t.join(crate::paths::native(r"지식 저장소\회사 files"));
        let dir = repo.join(ROLES_DIR).join("dev");
        std::fs::create_dir_all(&dir).unwrap();
        let en_role = "# Developer\n\n- Rank: lead\n- Permissions: write code and run commands in the work folder\n";
        let ko_role =
            "# 개발\n\n- 급: 팀장\n- 권한: 작업 폴더(worktree) 안에서의 코드 수정, 명령 실행\n";
        let wr = Grants {
            write: true,
            run: true,
            outbound: false,
        };
        let check = |file: &str, name: &str, want: Grants, rank: Rank| {
            std::fs::write(dir.join("role.md"), file).unwrap();
            let r = role(&repo, name);
            assert_eq!(r.parsed.grants, want, "{file:?} {r:?}");
            assert_eq!(r.rank, rank, "{file:?}");
            if want == Grants::READ_ONLY {
                assert!(!r.parsed.unknown.is_empty(), "{r:?}");
            }
            r
        };
        check(ko_role, "개발", wr, Rank::Lead);
        assert_eq!(
            check(en_role, "Developer", Grants::READ_ONLY, Rank::Member).text,
            None
        );
        check(
            "# 개발\n- 권한: write code, run commands, send outside\n",
            "개발",
            Grants::READ_ONLY,
            Rank::Member,
        );
        std::fs::create_dir_all(repo.join(".dendra")).unwrap();
        std::fs::write(repo.join(crate::lang::REPO_RECORD), "{\"lang\": \"en\"}").unwrap();
        check(en_role, "Developer", wr, Rank::Lead);
        assert_eq!(
            check(ko_role, "개발", Grants::READ_ONLY, Rank::Member).text,
            None
        );
        check(
            "# Developer\n- Permissions: 코드 수정, 명령 실행, 밖으로 보내기\n",
            "Developer",
            Grants::READ_ONLY,
            Rank::Member,
        );
    }

    #[test]
    fn 보이는_글은_고른_말을_따른다() {
        let law = NodeLaw::of(Path::new("없는 저장소"), &[]);
        assert!(law.is_none());
        let g = Grants {
            write: true,
            run: false,
            outbound: false,
        };
        assert_eq!(
            g.text_in(Lang::Ko),
            "읽기, 작업 폴더 쓰기 · 막음: 명령 실행, 밖으로 보내기"
        );
        assert_eq!(
            g.text_in(Lang::En),
            "Read, Write in work folder · blocked: Run commands, Send outside"
        );
        assert_eq!(Rank::Lead.name_in(Lang::En), "lead");
        assert_eq!(Rank::Member.name_in(Lang::Ko), "팀원");
        assert_eq!(
            crate::lang::text(Lang::En, NO_ROLE_NAME),
            "No role (default: write in work folder only)"
        );
        assert_eq!(crate::lang::text(Lang::Ko, NO_ROLE_NAME), NO_ROLE_NAME);
    }
}

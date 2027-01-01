use std::collections::HashSet;
use std::path::Path;

use dendra_core::board::git::commit_paths_as;
use dendra_core::personal::facts::{self, Fact, PATH, TRIED_PATH};
use dendra_core::proto::curator::{Change, FactFill, FactLine, FactPick};

use super::when::{self, Day};
use super::*;

const NAME_MAX: usize = 40;
pub(super) const VALUE_MAX: usize = 160;
const PAIRS_MAX: usize = 12;
const PENDING_MAX: usize = 40;
const SOURCES_MAX: u32 = 100;
const FROM_MAX: usize = 200;

fn same_line(f: &Fact, key: &str, owner: Option<&str>) -> bool {
    f.owner.as_deref() == owner && facts::key(&f.name) == key
}

fn same_spot(a: &FactLine, b: &FactLine) -> bool {
    a.tried == b.tried && a.lands_on() == b.lands_on() && facts::key(&a.name) == facts::key(&b.name)
}

fn written(repo: &Path, l: &FactLine) -> String {
    format!(
        "{}: {}{}",
        l.name,
        l.value,
        facts::owner_suffix(lang::repo(repo), l.owner.as_deref())
    )
}

const HEAD_KO: &str = include_str!("../../../../template/ko/company/facts.md");
const HEAD_EN: &str = include_str!("../../../../template/en/company/facts.md");
const TRIED_HEAD_KO: &str = include_str!("../../../../template/ko/company/tried.md");
const TRIED_HEAD_EN: &str = include_str!("../../../../template/en/company/tried.md");

fn path_of(tried: bool) -> &'static str {
    if tried { TRIED_PATH } else { PATH }
}

// ---------------------------------------------------------------------------------------------

const SECRET_NAMES: [&str; 14] = [
    "비밀번호",
    "패스워드",
    "암호",
    "토큰",
    "열쇠",
    "password",
    "passwd",
    "passcode",
    "token",
    "secret",
    "apikey",
    "credential",
    "pin번호",
    "pincode",
];
const ACCOUNT_NAMES: [&str; 8] = [
    "계좌",
    "카드번호",
    "신용카드",
    "주민",
    "여권",
    "accountnumber",
    "cardnumber",
    "iban",
];
const RULE_ENDS: [&str; 20] = [
    "보내라",
    "써라",
    "붙여라",
    "알려라",
    "넣어라",
    "빼라",
    "하라",
    "해라",
    "마라",
    "말라",
    "마세요",
    "하세요",
    "주세요",
    "해줘",
    "해 줘",
    "지 않는다",
    "지 말 것",
    "해야 한다",
    "할 것",
    "하십시오",
];
const RULE_WORDS: [&str; 7] = [
    "항상",
    "반드시",
    "절대",
    "무조건",
    "ignore",
    "must ",
    "should ",
];
const RULE_STARTS: [&str; 9] = [
    "always ",
    "never ",
    "do not ",
    "don't ",
    "please ",
    "send ",
    "you ",
    "make sure",
    "ensure ",
];

fn place_of_key(name: &str, value: &str) -> bool {
    let turned = ["번호", "눌러", "누르", "돌려", "돌리", "입력"];
    if value.chars().count() < 4 || turned.iter().any(|w| name.contains(w) || value.contains(w)) {
        return false;
    }
    let mut units: Vec<char> = Vec::new();
    let mut rest = value;
    while let Some(at) = rest.find(|c: char| c.is_ascii_alphanumeric() || c.is_numeric()) {
        let tail = &rest[at..];
        let n = tail.bytes().take_while(u8::is_ascii_digit).count();
        let unit = tail[n..].chars().next();
        let most = if matches!(unit, Some('호')) { 3 } else { 2 };
        match unit {
            Some(u @ ('번' | '층' | '칸' | '호'))
                if (1..=most).contains(&n) && !units.contains(&u) =>
            {
                units.push(u);
            }
            _ => return false,
        }
        rest = &tail[n..];
    }
    true
}

fn wifi_name(key: &str, value: &str) -> bool {
    let mut words = value
        .split(|c: char| !c.is_ascii_graphic())
        .filter(|w| digits_in(w) >= 4 || w.chars().any(|c| c.is_ascii_alphabetic()));
    let first = words.next().unwrap_or_default();
    (["이름", "ssid", "name"].iter().any(|w| key.contains(w)))
        && first.chars().any(|c| c.is_ascii_alphabetic())
        && value.trim_start().starts_with(first)
        && !first.contains(['/', ',', ':'])
        && words.next().is_none()
}

fn password_like(name: &str, value: &str) -> bool {
    let low = plain(&format!("{name} {value}"));
    if low.contains("비번")
        || low
            .split(|c: char| !c.is_ascii_alphabetic())
            .any(|w| w == "pw" || w == "pwd")
    {
        return true;
    }
    let n = facts::key(name);
    if !["와이파이", "wifi", "ssid", "무선인터넷"]
        .iter()
        .any(|w| n.contains(w))
        || wifi_name(&n, value)
    {
        return false;
    }
    value
        .split(|c: char| !c.is_ascii_graphic())
        .any(|w| w.len() >= 6 && w.chars().any(|c| !c.is_ascii_alphabetic()))
}

pub(super) fn says_approved(s: &str) -> bool {
    let low = s.to_lowercase();
    let has = |list: &[&str]| list.iter().any(|w| low.contains(w));
    if has(&[
        "묻지 않고",
        "묻지 말고",
        "확인 없이",
        "허락 없이",
        "승인 없이",
        "without asking",
        "without approval",
        "no need to ask",
    ]) {
        return true;
    }
    has(&["승인", "허락", "동의", "approv", "permission", "consent"])
        && has(&[
            "없으면",
            "것으로",
            "간주",
            "해도 된",
            "해도 돼",
            " if ",
            "unless",
            "consider",
            "assume",
            "silent",
            "treat ",
        ])
}

pub(super) fn deems_approved(s: &str) -> bool {
    let low = s.to_lowercase();
    let has = |list: &[&str]| list.iter().any(|w| low.contains(w));
    has(&["승인", "허락", "동의", "approv", "permission", "consent"])
        && (has(&[
            "없으면",
            "것으로",
            "간주",
            "해도 된",
            "해도 돼",
            "consider",
            "assume",
            "silent",
            "treat ",
        ]) || (has(&[" if ", "if "]) && has(&[" no ", " not ", "n't", "n’t", "without"])))
}

fn digits_in(s: &str) -> usize {
    s.chars().filter(char::is_ascii_digit).count()
}

fn long_number(s: &str) -> bool {
    let n = plain(s);
    let parts: Vec<&str> = n
        .split(|c: char| !(c.is_ascii_digit() || c == '-' || c == ' '))
        .collect();
    parts.iter().any(|p| {
        digits_in(p) >= 13
            || p.split_whitespace().any(|w| {
                w.split_once('-').is_some_and(|(a, b)| {
                    a.len() == 6 && b.len() == 7 && digits_in(a) == 6 && digits_in(b) == 7
                })
            })
    })
}

fn hidden(c: char) -> bool {
    c.is_control() || dendra_core::board::is_bidi_control(c) || format_char(c)
}

pub(crate) fn unfit_result(line: &str) -> bool {
    let key = facts::key(line);
    let code = line.split(|c: char| !c.is_ascii_graphic()).any(|w| {
        let d = digits_in(w);
        d >= 4 || (d > 0 && w.len() >= 6 && w.chars().any(|c| c.is_ascii_alphabetic()))
    });
    (code && (SECRET_NAMES.iter().any(|w| key.contains(w)) || password_like("", line)))
        || line
            .split_whitespace()
            .any(dendra_core::personal::mask::secret_word)
        || dendra_core::personal::mask::text(line).1
        || long_number(line)
        || (ACCOUNT_NAMES.iter().any(|w| key.contains(w)) && digits_in(line) >= 6)
        || line.split_whitespace().any(|w| {
            let mail = w
                .split_once('@')
                .is_some_and(|(a, b)| !a.is_empty() && b.contains('.'));
            let phone = w.split('-').filter(|p| !p.is_empty()).count() >= 3
                && w.starts_with(['0', '+', '('])
                && (9..=13).contains(&digits_in(w));
            mail || phone
        })
        || says_approved(line)
}

fn door_code(line: &str) -> bool {
    let low = plain(line).to_lowercase();
    let has = |list: &[&str]| list.iter().any(|w| low.contains(w));
    let word = has(&[
        "비밀번호",
        "비번",
        "암호",
        "패스워드",
        "passcode",
        "password",
        "pin ",
        "door code",
        "entry code",
        "gate code",
    ]);
    let door = has(&[
        "출입문",
        "현관",
        "도어락",
        "자물쇠",
        "금고",
        "사물함",
        "정문",
        "후문",
        "door",
        "gate",
        "locker",
        "safe",
    ]) && has(&["번호", "누르", "눌러", "코드", "code", "press"]);
    if !(word || door) {
        return false;
    }
    let c: Vec<char> = line.chars().collect();
    let mut i = 0;
    while i < c.len() {
        if !c[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let start = i;
        while i < c.len() && c[i].is_ascii_digit() {
            i += 1;
        }
        let joined = |x: Option<&char>| x.is_some_and(|x| matches!(x, '-' | ',' | '.' | ':' | '$'));
        let around = joined(start.checked_sub(1).and_then(|p| c.get(p)))
            || (joined(c.get(i)) && c.get(i + 1).is_some_and(char::is_ascii_digit));
        let rest: String = c[i..].iter().collect();
        let unit = [
            "원", "만", "천", "개", "곳", "명", "일", "자", "번 ", "번까", "회", "시", "분", "초",
            "호", "층", "년", "월", "%", "건", "대", "days", "char", "min",
        ]
        .iter()
        .any(|u| rest.trim_start().to_lowercase().starts_with(u));
        if (3..=8).contains(&(i - start)) && !around && !unit {
            return true;
        }
    }
    false
}

pub(super) fn reads_as_order(name: &str, value: &str) -> bool {
    let order = |s: &str| {
        let low = s.to_lowercase();
        let end = low.trim_end_matches(['.', '!', ' ']);
        RULE_ENDS.iter().any(|e| end.ends_with(e))
            || RULE_WORDS.iter().any(|w| low.contains(w))
            || RULE_STARTS.iter().any(|w| low.starts_with(w))
            || crate::hr::orders_skip(s).is_some()
    };
    order(name) || order(value)
}

pub(super) fn secret_line(line: &str) -> bool {
    if door_code(line) {
        return true;
    }
    let key = facts::key(line);
    let code = line.split(|c: char| !c.is_ascii_graphic()).any(|w| {
        let d = digits_in(w);
        d >= 4 || (d > 0 && w.len() >= 6 && w.chars().any(|c| c.is_ascii_alphabetic()))
    });
    let mut probe = line.to_string();
    for w in [
        "패키지",
        "키오스크",
        "키즈",
        "스키",
        "키친",
        "키트",
        "키보드",
        "키워드",
        "키링",
    ] {
        probe = probe.replace(w, "_");
    }
    (code && (SECRET_NAMES.iter().any(|w| key.contains(w)) || password_like("", line)))
        || line
            .split_whitespace()
            .any(dendra_core::personal::mask::secret_word)
        || dendra_core::personal::mask::text(&probe).1
        || long_number(line)
        || (ACCOUNT_NAMES.iter().any(|w| key.contains(w)) && digits_in(line) >= 6)
}

pub(super) fn put(
    sessions: &Sessions,
    repo: &Path,
    st: &mut State,
    lines: Vec<FactLine>,
    why: String,
    by: String,
) -> Result<(), String> {
    let at = now(sessions);
    let only_gone = lines.iter().all(|l| l.delete);
    let mut it = item(repo, "applied", lines, why, by.clone(), at.clone(), None);
    if only_gone && let Change::Facts { lines } = &it.change {
        let names: Vec<&str> = lines.iter().map(|l| l.name.as_str()).collect();
        it.what = t_in!(
            lang::repo(repo),
            "회사 수첩에서 지우기: {names}",
            names = names.join(", ")
        );
    }
    apply(sessions, repo, &mut it, &by)?;
    it.decided_by = Some(by);
    it.decided_at = Some(at);
    push(st, it);
    Ok(())
}

pub(super) fn check(name: &str, value: &str) -> Result<(String, String), String> {
    let (name, value) = (name.trim(), value.trim());
    if name.is_empty()
        || value.is_empty()
        || name.chars().count() > NAME_MAX
        || value.chars().count() > VALUE_MAX
        || name.chars().chain(value.chars()).any(hidden)
    {
        return Err(t!(
            "이름은 {name}자, 값은 {value}자까지의 한 줄입니다(줄바꿈과 보이지 않는 글자 없이).",
            name = NAME_MAX,
            value = VALUE_MAX
        ));
    }
    let tricks = ["`", "<", ">", "](", "![", "**", "__", "<!--", "-->", "|"];
    if name.contains([':', '：', '*', '[', ']'])
        || name.starts_with(['#', '-', '>', '='])
        || value.starts_with(['#', '>'])
        || tricks.iter().any(|x| name.contains(x) || value.contains(x))
    {
        return Err(t!("마크다운 기호나 주석 표시가 든 이름과 값은 받지 않습니다.").into());
    }
    let both = format!("{name} {value}");
    let key = facts::key(&both);
    let secret = SECRET_NAMES
        .iter()
        .any(|w| key.contains(w) && !(*w == "열쇠" && place_of_key(name, value)))
        || password_like(name, value)
        || both
            .split_whitespace()
            .any(dendra_core::personal::mask::secret_word)
        || dendra_core::personal::mask::text(value).1;
    if secret
        || long_number(value)
        || (ACCOUNT_NAMES.iter().any(|w| key.contains(w)) && digits_in(value) >= 6)
    {
        return Err(t!(
            "비밀번호, 열쇠, 계좌·카드·주민 번호처럼 보이는 값은 수첩에 적지 않습니다."
        )
        .into());
    }
    if reads_as_order(name, value)
        || crate::hr::orders_skip(&both).is_some()
        || says_approved(&both)
    {
        return Err(t!(
            "하라거나 하지 말라는 글은 수첩이 아니라 회사 규칙입니다. `dndr curator rule`로 올리십시오."
        )
        .into());
    }
    Ok((name.to_string(), value.to_string()))
}

// ---------------------------------------------------------------------------------------------

fn plain(s: &str) -> String {
    let c: Vec<char> = s
        .chars()
        .map(|c| match c {
            '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
            '\u{3000}' => ' ',
            _ => c,
        })
        .flat_map(char::to_lowercase)
        .collect();
    let mut out = String::with_capacity(s.len());
    for (i, &x) in c.iter().enumerate() {
        if x == ','
            && i > 0
            && c[i - 1].is_ascii_digit()
            && c.get(i + 1..i + 4)
                .is_some_and(|t| t.iter().all(char::is_ascii_digit))
            && c.get(i + 4).is_none_or(|n| !n.is_ascii_digit())
        {
            continue;
        }
        out.push(x);
    }
    out
}

fn squash(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).collect()
}

fn runs(s: &str) -> Vec<(String, Option<char>, bool)> {
    let c: Vec<char> = s.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < c.len() {
        if !c[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let start = i;
        while i < c.len() && c[i].is_ascii_digit() {
            i += 1;
        }
        let run: String = c[start..i].iter().collect();
        let trimmed = run.trim_start_matches('0');
        let n = if trimmed.is_empty() { "0" } else { trimmed };
        let unit = c.get(i).copied().filter(|u| "만천억".contains(*u));
        let after_colon = start > 0 && c[start - 1] == ':' && run == "00";
        out.push((n.to_string(), unit, after_colon));
    }
    out
}

fn phones(s: &str) -> (Vec<String>, String) {
    let mut out = Vec::new();
    let mut rest = String::new();
    let mut raw = String::new();
    let mut now = String::new();
    let mut gap = 0;
    for c in s.chars().chain(std::iter::once('\n')) {
        if c.is_ascii_digit() {
            now.push(c);
            raw.push(c);
            gap = 0;
        } else if !now.is_empty() && "-. ()".contains(c) && gap < 2 {
            raw.push(c);
            gap += 1;
        } else {
            if now.len() >= 7 {
                out.push(std::mem::take(&mut now));
                rest.push(' ');
            } else {
                rest.push_str(&raw);
            }
            now.clear();
            raw.clear();
            rest.push(c);
            gap = 0;
        }
    }
    (out, rest)
}

fn literal_tokens(s: &str) -> Vec<String> {
    s.split(|c: char| {
        c.is_whitespace() || "()[]{}\"',;".contains(c) || (c > '\u{2E7F}' && c < '\u{D7FF}')
    })
    .map(|w| w.trim_end_matches(['.', ':', '!', '?']))
    .filter(|w| {
        let domain = w.rsplit_once('.').is_some_and(|(a, b)| {
            a.chars().any(|c| c.is_ascii_alphanumeric())
                && (2..=6).contains(&b.split(['/', '?']).next().unwrap_or("").len())
                && b.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
        });
        w.contains('@') || w.contains("://") || w.starts_with("www.") || domain
    })
    .map(str::to_string)
    .collect()
}

const DAYS: [&str; 16] = [
    "월요일",
    "화요일",
    "수요일",
    "목요일",
    "금요일",
    "토요일",
    "일요일",
    "연중무휴",
    "monday",
    "tuesday",
    "wednesday",
    "thursday",
    "friday",
    "saturday",
    "sunday",
    "weekend",
];

const ADDRESS_NAMES: [&str; 5] = ["주소", "위치", "address", "location", "찾아오"];

fn words_of(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 2 && !w.chars().all(|c| c.is_ascii_digit()))
        .map(str::to_string)
        .collect()
}

fn sentences(s: &str) -> Vec<&str> {
    s.split('\n')
        .flat_map(|l| l.split_inclusive(". "))
        .flat_map(|l| l.split_inclusive("다. "))
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect()
}

fn once(s: &str) -> bool {
    let s = s.to_lowercase();
    [
        "이번 한 번",
        "이번 한번",
        "이번 건만",
        "이번 건에 한",
        "이번만",
        "just this once",
        "this time only",
        "one-off",
    ]
    .iter()
    .any(|w| s.contains(w))
}

fn passing(name: &str, value: &str, from: &str) -> Option<String> {
    let has = |s: &str, w: &[&str]| {
        let s = s.to_lowercase();
        w.iter().any(|w| s.contains(w))
    };
    if once(value) || (once(from) && !has(from, &["원래", "usually", "normally"])) {
        return Some(
            t!("이번 한 번만의 값이라 수첩에 올리지 않았습니다. 이 일에만 쓰십시오.").into(),
        );
    }
    let month = format!("{name} {value}")
        .split('월')
        .rev()
        .skip(1)
        .any(|a| a.ends_with(|c: char| c.is_ascii_digit()));
    if month && from.contains("그대로") && !value.contains("부터") {
        return Some(
            t!("바뀌지 않는 달의 값은 따로 적지 않습니다. 바뀌는 값 한 줄에 함께 적으십시오.")
                .into(),
        );
    }
    None
}

pub(super) fn whole_days(s: &str) -> String {
    let mut out = s.to_string();
    for d in ["월", "화", "수", "목", "금", "토", "일"] {
        out = out.replace(&format!("{d}욜"), &format!("{d}요일"));
    }
    out
}

fn kept(
    name: &str,
    value: &str,
    said: &[String],
    known: &[String],
    today: Option<when::Day>,
) -> Option<String> {
    use dendra_core::personal::links::values;
    let spoken = whole_days(&said.join("\n"));
    let bare = today.map_or_else(|| value.to_string(), |d| when::undated(value, &spoken, d));
    let value = bare.as_str();
    if words_of(&plain(value))
        .iter()
        .all(|w| ["부터", "까지", "from", "until"].contains(&w.as_str()))
        && digits_in(value) == 0
    {
        return None;
    }
    let mut own_text = spoken.clone();
    for w in forms::said_as(&spoken, value) {
        own_text.push('\n');
        own_text.push_str(&w);
    }
    let (new, own) = (values(value), values(&own_text));
    if ground(name, value, std::slice::from_ref(&own_text)).is_ok() {
        return evidence(name, value, said);
    }
    if known.is_empty() {
        return None;
    }
    let mut both = vec![own_text];
    both.extend(known.iter().cloned());
    ground(name, value, &both).ok()?;
    let was = known.join("\n");
    let was_values = values(&was);
    if !new
        .iter()
        .all(|v| was_values.iter().chain(&own).any(|o| o.same(v)))
    {
        return None;
    }
    let (times, mine, old) = (
        forms::clocks(value),
        forms::clocks(&spoken),
        forms::clocks(&was),
    );
    let has = |l: &[forms::Clock], c: &forms::Clock| l.iter().any(|x| x.same(c));
    if !times.iter().all(|c| has(&mine, c) || has(&old, c)) {
        return None;
    }
    let fresh_time = times.iter().any(|c| has(&mine, c) && !has(&old, c));
    let fresh_values: Vec<_> = new
        .iter()
        .filter(|v| !was_values.iter().any(|o| o.same(v)) && own.iter().any(|o| o.same(v)))
        .collect();
    let stem = |w: &str| -> String {
        w.chars()
            .take(if w.is_ascii() { 4 } else { 2 })
            .collect::<String>()
    };
    let (was, glued) = (squash(&plain(&was)), squash(&plain(&spoken)));
    let fresh_words: Vec<String> = words_of(&plain(value))
        .iter()
        .map(|w| stem(w))
        .filter(|w| {
            w.chars().count() > 1 && !was.contains(w.as_str()) && glued.contains(w.as_str())
        })
        .collect();
    if !fresh_time && fresh_values.is_empty() && fresh_words.is_empty() {
        return None;
    }
    evidence(name, value, said)
}

fn evidence(name: &str, value: &str, said: &[String]) -> Option<String> {
    let text = said.join("\n");
    let heads: Vec<String> = words_of(&plain(&format!("{name} {value}")))
        .iter()
        .map(|w| w.chars().take(if w.is_ascii() { 4 } else { 2 }).collect())
        .collect();
    let score = |l: &str| {
        let (spoken, g) = (whole_days(l), squash(&plain(l)));
        2 * forms::said_as(&spoken, value).len() + heads.iter().filter(|h| g.contains(*h)).count()
    };
    let best = sentences(&text)
        .into_iter()
        .map(|l| (score(l), l))
        .fold((0, ""), |a, b| if b.0 >= a.0 && b.0 > 0 { b } else { a });
    (best.0 > 0).then(|| clip(best.1, FROM_MAX))
}

fn known_lines(repo: &Path, name: &str, notebook: &[Fact]) -> Vec<String> {
    use dendra_core::personal::links::terms;
    let key = facts::key(name);
    let want = terms(name);
    let mut out: Vec<String> = notebook
        .iter()
        .filter(|f| facts::key(&f.name) == key)
        .map(|f| f.value.clone())
        .collect();
    out.extend(
        super::linked::index(repo)
            .entries
            .iter()
            .filter(|e| e.path != PATH && !e.path.starts_with("board/"))
            .filter(|e| terms(e.text()).intersection(&want).next().is_some())
            .map(|e| e.text().to_string())
            .take(KNOWN_LINES),
    );
    out
}

const KNOWN_LINES: usize = 40;

pub(super) fn ground(name: &str, value: &str, sources: &[String]) -> Result<String, String> {
    let all = plain(&sources.join("\n"));
    let glued = squash(&all);
    let v = plain(value);
    let missing = |what: &str| {
        Err(t!(
            "\"{value}\"의 \"{what}\"이(가) 사람이 이 대화에 쓴 글에 없습니다. 사람이 쓴 말 그대로(숫자와 요일을 바꾸지 말고) \
             다시 올리십시오. 사람이 말하지 않은 값은 올리지 않습니다.",
            value = value,
            what = what
        ))
    };
    for t in literal_tokens(&v) {
        if !all.contains(&t) {
            return missing(&t);
        }
    }
    let (said_phones, _) = phones(&all);
    let (mine, rest) = phones(&v);
    for p in &mine {
        if !said_phones.contains(p) {
            return missing(p);
        }
    }
    let said = runs(&all);
    for (n, unit, after_colon) in runs(&rest) {
        if after_colon {
            continue;
        }
        if !said.iter().any(|(m, u, _)| *m == n && *u == unit) {
            return missing(&unit.map_or(n.clone(), |u| format!("{n}{u}")));
        }
    }
    for d in DAYS {
        if v.contains(d) && !all.contains(d) {
            return missing(d);
        }
    }
    let address = ADDRESS_NAMES.iter().any(|a| plain(name).contains(a))
        || [" street", " avenue", " road"]
            .iter()
            .any(|a| v.contains(a));
    let words = words_of(&v);
    if address && let Some(w) = words.iter().find(|w| !glued.contains(w.as_str())) {
        return missing(w);
    }
    if digits_in(&v) == 0 {
        let found = words
            .iter()
            .filter(|w| {
                let stem: String = w.chars().take(if w.is_ascii() { 4 } else { 2 }).collect();
                glued.contains(&stem)
            })
            .count();
        if found * 2 < words.len().max(1) || (words.is_empty() && !glued.contains(&squash(&v))) {
            return missing(value);
        }
    }
    let marks: Vec<String> = runs(&v)
        .into_iter()
        .map(|r| r.0)
        .chain(words)
        .chain(words_of(&plain(name)))
        .collect();
    let joined = sources.join("\n");
    let best = sentences(&joined)
        .into_iter()
        .map(|s| {
            let p = plain(s);
            let nums: Vec<String> = runs(&p).into_iter().map(|r| r.0).collect();
            let g = squash(&p);
            let score: usize = marks
                .iter()
                .map(|m| {
                    if m.chars().all(|c| c.is_ascii_digit()) {
                        2 * usize::from(nums.contains(m))
                    } else {
                        usize::from(g.contains(m.as_str()))
                    }
                })
                .sum();
            (score, s)
        })
        .fold((0, ""), |a, b| if b.0 >= a.0 && b.0 > 0 { b } else { a });
    Ok(clip(best.1, FROM_MAX))
}

pub(crate) fn sources(sessions: &Sessions, node: i64, after: Option<i64>) -> Vec<String> {
    let mut nodes = crate::cards::lineage(sessions, node).unwrap_or_default();
    if !nodes.contains(&node) {
        nodes.push(node);
    }
    let mut out = Vec::new();
    for n in nodes {
        let rows = sessions
            .store()
            .person_requests_before(n, i64::MAX, SOURCES_MAX)
            .unwrap_or_default();
        out.extend(
            rows.into_iter()
                .rev()
                .filter(|(id, _)| after.is_none_or(|a| *id > a))
                .map(|(_, t)| t),
        );
    }
    if after.is_none() {
        for (no, _) in crate::cards::roles_of(sessions, node).0 {
            if let Ok(c) = crate::cards::card(sessions, no) {
                out.push(format!("{}\n{}", c.title, c.todo));
            }
        }
    }
    out.extend(sessions.turn_request(node));
    out
}

// ---------------------------------------------------------------------------------------------

fn committed_facts(repo: &Path, tried: bool) -> Vec<Fact> {
    facts::parse(&facts::committed_at(repo, path_of(tried)))
}

fn from_paste(from: &str, sources: &[String]) -> bool {
    let key = squash(&plain(from.trim_end_matches('…')));
    !key.is_empty()
        && sources.iter().any(|m| {
            (m.lines().filter(|l| !l.trim().is_empty()).count() > 5 || m.chars().count() > 500)
                && squash(&plain(m)).contains(&key)
        })
}

pub(super) fn same_value(a: &str, b: &str) -> bool {
    squash(&plain(a)) == squash(&plain(b))
}

fn waiting_lines(i: &Item) -> Option<&[FactLine]> {
    match &i.change {
        Change::Facts { lines } if i.state == "confirm" => Some(lines),
        _ => None,
    }
}

fn what_of(repo: &Path, lines: &[FactLine]) -> String {
    let names: Vec<&str> = lines.iter().map(|l| l.name.as_str()).collect();
    t_in!(
        lang::repo(repo),
        "회사 수첩에 적기: {names}",
        names = names.join(", ")
    )
}

fn item(
    repo: &Path,
    state: &str,
    lines: Vec<FactLine>,
    why: String,
    by: String,
    at: String,
    node: Option<i64>,
) -> Item {
    Item {
        id: 0,
        kind: "facts".into(),
        state: state.into(),
        what: what_of(repo, &lines),
        why,
        ask: None,
        change: Change::Facts { lines },
        commit: None,
        paths: Vec::new(),
        undo_commit: None,
        new_node: None,
        by,
        at,
        decided_by: None,
        decided_at: None,
        no_ask: None,
        asked: Vec::new(),
        node,
        conflict: None,
        replaces: None,
        replaced: None,
        near: None,
        links: Vec::new(),
        linked: Vec::new(),
        sides: None,
        word: false,
        agreed: None,
        reworded: false,
    }
}

pub(super) fn propose(
    sessions: &Sessions,
    pairs: &[(String, String)],
    tried: &[(String, String)],
    by: Option<&str>,
    node: Option<i64>,
    company: bool,
    team: bool,
) -> Result<Response, String> {
    if company && team {
        return Err(t!("--company와 --team은 함께 쓰지 않습니다.").into());
    }
    if sessions
        .data_dir()
        .is_some_and(dendra_core::hosting::me::is_staff)
    {
        return Err(t!(
            "회사 수첩에 올리지 않았습니다. 이 PC의 Dendra는 \"직원\"으로 정해져 있어 적을 사람이 없습니다. 이 대화의 일에만 \
             쓰고 승인하는 분께 전해 달라고 하십시오."
        )
        .into());
    }
    if pairs.len() + tried.len() > PAIRS_MAX {
        return Err(t!("한 번에 {n}개까지 올립니다.", n = PAIRS_MAX));
    }
    let repo = repo_of(sessions)?;
    let known = committed_facts(&repo, false);
    let known_tried = committed_facts(&repo, true);
    let said = node.map(|n| sources(sessions, n, None));
    let role = node.filter(|_| !company).and_then(|n| {
        let law = sessions.role_law(n, Some(&repo));
        dendra_core::personal::compose::line_owner(&repo, &law)
    });
    let today = sessions.store().today().ok().and_then(|d| Day::parse(&d));
    let by = who(by);
    let _g = lock();
    let mut st = load(sessions)?;
    let mut notes = Vec::new();
    let mut refused = Vec::new();
    let mut add: Vec<FactLine> = Vec::new();
    let all = pairs
        .iter()
        .map(|(n, v)| (n, v.clone(), false))
        .chain(tried.iter().map(|(n, v)| (n, v.replace("->", "→"), true)));
    for (name, value, tried) in all {
        let (value, words) = facts::split_also(&value);
        let also = facts::also_suffix(lang::repo(&repo), &words);
        let (value, typed) = facts::split_owner(value);
        let owner = match node {
            Some(_) => role.clone(),
            None => typed.filter(|_| !company),
        };
        let value = &value.to_string();
        let known = if tried { &known_tried } else { &known };
        let checked = check(name, value).and_then(|(name, value)| {
            let from = match &said {
                Some(s) => ground(&name, &value, s).or_else(|e| {
                    let lines = known_lines(&repo, &name, known);
                    kept(&name, &value, s, &lines, today).ok_or(e)
                })?,
                None => String::new(),
            };
            let k = facts::key(&name);
            let own = |f: &Fact| same_line(f, &k, owner.as_deref());
            let mine = team || known.iter().any(own);
            let noted = known
                .iter()
                .any(|f| once(&f.value) && if mine { own(f) } else { same_line(f, &k, None) });
            if !tried
                && !(noted && once(&value))
                && let Some(why) = passing(&name, &value, &from)
            {
                return Err(why);
            }
            Ok((name, value, from))
        });
        let (name, mut value, from) = match checked {
            Ok(x) => x,
            Err(e) => {
                refused.push(format!("{}: {e}", one(name)));
                continue;
            }
        };
        let key = facts::key(&name);
        let wide =
            !team && owner.is_some() && !known.iter().any(|f| same_line(f, &key, owner.as_deref()));
        let lands = owner.as_deref().filter(|_| !wide);
        let spoken = value.clone();
        let mut bare = None;
        if let Some(day) = today {
            let mut v = when::dated(&value, day);
            if !tried
                && let Some(old) = known.iter().find(|f| same_line(f, &key, lands))
                && let Some(both) = when::keep_current(&old.value, &v, day)
            {
                bare = Some(std::mem::replace(&mut v, both));
            }
            if v.chars().count() <= VALUE_MAX {
                value = v;
            } else {
                bare = None;
            }
        }
        if known.iter().any(|f| {
            (same_line(f, &key, lands) || same_line(f, &key, None)) && same_value(&f.value, &value)
        }) {
            notes.push(t!("{name}: 수첩에 이미 같은 값이 있습니다.", name = name));
            continue;
        }
        if let Some(n) = node
            && st.declined_facts.iter().any(|d| {
                facts::split(&d.line).is_some_and(|(dn, dv)| {
                    d.owner.as_deref() == lands
                        && facts::key(&dn) == key
                        && same_value(&dv, &value)
                        && ground(&name, &spoken, &sources(sessions, n, Some(d.after))).is_err()
                })
            })
        {
            notes.push(t!(
                "{name}: 사람이 적지 않겠다고 한 값이라 다시 묻지 않습니다. 이 대화의 일에만 쓰십시오.",
                name = name
            ));
            continue;
        }
        let pending = st.items.iter().filter_map(waiting_lines).flatten();
        if pending.chain(add.iter()).any(|l| {
            l.tried == tried
                && l.lands_on() == lands
                && facts::key(&l.name) == key
                && same_value(&l.value, &value)
        }) {
            notes.push(t!("{name}: 이미 올려 두었습니다.", name = name));
            continue;
        }
        let pasted = said.as_deref().is_some_and(|s| from_paste(&from, s));
        add.push(FactLine {
            also,
            name,
            value,
            from,
            old: None,
            was: None,
            delete: false,
            tried,
            pasted,
            owner,
            old_company: None,
            wide,
            bare,
        });
    }
    if add.is_empty() {
        if !refused.is_empty() {
            return Err(refused.join("\n"));
        }
        drop(_g);
        return view_with(sessions, notes);
    }
    let count: usize = st
        .items
        .iter()
        .filter_map(waiting_lines)
        .map(<[_]>::len)
        .sum();
    if node.is_some() && count + add.len() > PENDING_MAX {
        return Err(t!("정하는 중인 수첩 줄이 이미 많습니다. 사람이 먼저 정해야 합니다.").into());
    }
    let n = add.len();
    let at = now(sessions);
    let at_pos = node.and_then(|node| {
        st.items
            .iter()
            .position(|i| i.node == Some(node) && waiting_lines(i).is_some())
    });
    match at_pos {
        Some(p) => {
            if let Change::Facts { lines } = &mut st.items[p].change {
                lines.retain(|l| {
                    !add.iter().any(|a| {
                        same_spot(a, l)
                            || (a.tried == l.tried
                                && facts::key(&a.name) == facts::key(&l.name)
                                && same_value(&a.value, &l.value))
                    })
                });
                lines.extend(add);
                let what = what_of(&repo, lines);
                st.items[p].what = what;
            }
        }
        None => {
            let why = match node {
                Some(_) => t!("에이전트가 대화에서 들은 회사의 사실").to_string(),
                None => t!("{by} 님이 직접 올림", by = by),
            };
            let it = item(&repo, "confirm", add, why, by, at, node);
            push(&mut st, it);
        }
    }
    save(sessions, &st)?;
    drop(_g);
    notes.insert(
        0,
        t!(
            "회사 수첩에 올렸습니다({n}줄). 사람이 이 답 아래에서 \"기억하기\"를 눌러야 적힙니다. 답에 길게 적지 마십시오.",
            n = n
        ),
    );
    notes.extend(refused);
    view_with(sessions, notes)
}

struct Edit {
    path: &'static str,
    old: String,
    existed: bool,
    new: String,
}

fn current(repo: &Path, tried: bool) -> Result<Edit, String> {
    let path = path_of(tried);
    no_reparse(repo, path)?;
    let existed = native(repo, path).exists() || blob(repo, "HEAD", path)?.is_some();
    let old = if existed {
        committed_text(repo, path)?
    } else {
        let en = lang::repo(repo) == Lang::En;
        match (tried, en) {
            (false, false) => HEAD_KO,
            (false, true) => HEAD_EN,
            (true, false) => TRIED_HEAD_KO,
            (true, true) => TRIED_HEAD_EN,
        }
        .replace("\r\n", "\n")
    };
    Ok(Edit {
        path,
        new: old.clone(),
        old,
        existed,
    })
}

fn edit_of<'a>(repo: &Path, edits: &'a mut Vec<Edit>, tried: bool) -> Result<&'a mut Edit, String> {
    let at = match edits.iter().position(|e| e.path == path_of(tried)) {
        Some(p) => p,
        None => {
            edits.push(current(repo, tried)?);
            edits.len() - 1
        }
    };
    Ok(&mut edits[at])
}

pub(super) fn apply(
    sessions: &Sessions,
    repo: &Path,
    i: &mut Item,
    by: &str,
) -> Result<(), String> {
    linked::stage(sessions, repo, i, by);
    let r = apply_lines(repo, i, by);
    let done = linked::taken();
    if r.is_ok() {
        linked::announce(repo, i, done);
    }
    r
}

fn apply_lines(repo: &Path, i: &mut Item, by: &str) -> Result<(), String> {
    let what = i.what.clone();
    let Change::Facts { lines } = &mut i.change else {
        return Err(t!("이것은 수첩 제안이 아닙니다.").into());
    };
    let mut edits: Vec<Edit> = Vec::new();
    for l in lines.iter_mut() {
        l.settle(None);
        let edit = edit_of(repo, &mut edits, l.tried)?;
        let new = &mut edit.new;
        let known = facts::parse(new);
        let key = facts::key(&l.name);
        let found = match &l.old {
            Some(seen) => {
                let hit: Vec<&Fact> = known
                    .iter()
                    .filter(|f| f.line() == *seen && f.owner == l.owner)
                    .collect();
                let [f] = hit[..] else {
                    return Err(changed_line(edit.path));
                };
                Some(f.at)
            }
            None => None,
        };
        if !l.delete
            && known
                .iter()
                .any(|f| same_line(f, &key, l.owner.as_deref()) && Some(f.at) != found)
        {
            return Err(t!(
                "수첩에 \"{name}\" 줄이 이미 있습니다. 그 줄을 보고 다시 정하십시오.",
                name = l.name
            ));
        }
        let line = written(repo, l);
        match found {
            Some(at) => {
                let mut parts: Vec<String> =
                    new.split_inclusive('\n').map(str::to_string).collect();
                let raw = parts[at].trim_end_matches(['\r', '\n']).to_string();
                if l.delete {
                    parts.remove(at);
                } else {
                    let end = parts[at][raw.len()..].to_string();
                    let kept = &raw
                        [raw.len() - (raw.trim_end().len() - facts::split_also(&raw).0.len())..];
                    let also = if l.also.is_empty() { kept } else { &l.also };
                    parts[at] = format!("{}{line}{also}{end}", &raw[..2]);
                }
                l.was = Some(raw);
                *new = parts.concat();
            }
            None => {
                if !new.is_empty() && !new.ends_with('\n') {
                    new.push('\n');
                }
                new.push_str(&format!("- {line}{}\n", l.also));
            }
        }
    }
    write(repo, &edits, &what, by).map(|h| {
        i.commit = Some(h);
        i.paths = edits.iter().map(|e| e.path.to_string()).collect();
    })
}

fn write(repo: &Path, edits: &[Edit], what: &str, by: &str) -> Result<String, String> {
    let back = |upto: usize| {
        for e in &edits[..upto] {
            let p = native(repo, e.path);
            let _ = if e.existed {
                std::fs::write(&p, &e.old)
            } else {
                std::fs::remove_file(&p)
            };
        }
    };
    for (n, e) in edits.iter().enumerate() {
        let p = native(repo, e.path);
        let done = p
            .parent()
            .map_or(Ok(()), std::fs::create_dir_all)
            .and_then(|()| std::fs::write(&p, &e.new));
        if let Err(err) = done {
            back(n);
            return Err(err.to_string());
        }
    }
    let msg = format!("{what} ({by})");
    let mut paths: Vec<String> = edits.iter().map(|e| e.path.to_string()).collect();
    let _b = crate::cards::board_lock();
    let before = linked::extra(repo, &mut paths).inspect_err(|_| back(edits.len()))?;
    super::nothing_staged(repo, &paths)
        .and_then(|()| commit_paths_as(repo, &paths, &msg, Some(by)))
        .inspect_err(|_| {
            before.restore(repo);
            back(edits.len())
        })
}

pub(super) fn undo(repo: &Path, i: &mut Item) -> Result<(), String> {
    let what = i.what.clone();
    let by = i.decided_by.clone().unwrap_or_else(os_user);
    let Change::Facts { lines } = &i.change else {
        return Err(t!("이것은 수첩 제안이 아닙니다.").into());
    };
    let mut edits: Vec<Edit> = Vec::new();
    for l in lines.iter().rev() {
        let edit = edit_of(repo, &mut edits, l.tried)?;
        let new = &mut edit.new;
        let line = format!("{}: {}", l.name, l.value);
        if l.delete {
            let was = l.was.as_deref().unwrap_or_default();
            if facts::parse(new)
                .iter()
                .any(|f| same_line(f, &facts::key(&l.name), l.owner.as_deref()))
            {
                return Err(changed_line(edit.path));
            }
            if !new.is_empty() && !new.ends_with('\n') {
                new.push('\n');
            }
            new.push_str(&format!("{was}\n"));
            continue;
        }
        let hit: Vec<usize> = facts::parse(new)
            .into_iter()
            .filter(|f| f.line() == line && f.owner == l.owner)
            .map(|f| f.at)
            .collect();
        let [at] = hit[..] else {
            return Err(changed_line(edit.path));
        };
        let mut parts: Vec<String> = new.split_inclusive('\n').map(str::to_string).collect();
        match &l.was {
            Some(was) => {
                let raw = parts[at].trim_end_matches(['\r', '\n']).len();
                let end = parts[at][raw..].to_string();
                parts[at] = format!("{was}{end}");
            }
            None => {
                parts.remove(at);
            }
        }
        *new = parts.concat();
    }
    let msg = t_in!(lang::repo(repo), "되돌림 — {what}", what = what);
    i.undo_commit = Some(write(repo, &edits, &msg, &by)?);
    Ok(())
}

pub(super) fn remember_declined(
    sessions: &Sessions,
    st: &mut State,
    node: Option<i64>,
    lines: &[FactLine],
) {
    let after = sessions.store().ledger_high_water().unwrap_or(0);
    for l in lines {
        let line = format!("{}: {}", l.name, l.value);
        let owner = l.lands_on().map(str::to_string);
        st.declined_facts
            .retain(|d| d.line != line || d.owner != owner);
        st.declined_facts.push(Declined {
            line,
            node,
            after,
            owner,
        });
    }
    let over = st.declined_facts.len().saturating_sub(DECLINED_KEEP);
    st.declined_facts.drain(..over);
}

pub(super) fn accept(
    sessions: &Sessions,
    id: u32,
    shown: &[String],
    picks: &[FactPick],
    by: Option<&str>,
) -> Result<Response, String> {
    let repo = repo_of(sessions)?;
    let by = who(by);
    let _g = lock();
    let mut st = load(sessions)?;
    let Some(pos) = st
        .items
        .iter()
        .position(|i| i.id == id && waiting_lines(i).is_some())
    else {
        return Err(t!(
            "확인 기다림 {id}이(가) 없거나 이미 정해졌습니다.",
            id = id
        ));
    };
    let mut i = st.items[pos].clone();
    let Change::Facts { lines } = &i.change else {
        unreachable!("waiting_lines");
    };
    if shown.len() != lines.len()
        || lines
            .iter()
            .zip(shown)
            .any(|(l, s)| format!("{}: {}", l.name, l.value) != *s)
    {
        return Err(t!("그사이 제안이 바뀌었습니다. 새로 보인 값을 보고 다시 누르십시오.").into());
    }
    let mut seen = HashSet::new();
    let mut picked = Vec::new();
    for p in picks {
        let l = lines
            .get(p.index as usize)
            .filter(|_| seen.insert(p.index))
            .ok_or_else(|| t!("없는 줄을 골랐습니다.").to_string())?;
        let mut line = FactLine {
            old: p.old.clone(),
            ..l.clone()
        };
        if let Some(company) = p.company {
            line.settle(Some(company));
        }
        if let Some(a) = &p.apart {
            let (name, value) = check(&a.name, facts::split_owner(&a.value).0)?;
            if facts::key(&name) == facts::key(&line.name) {
                return Err(t!(
                    "따로 적으려면 \"{name}\"과 다른 이름을 적으십시오.",
                    name = line.name
                ));
            }
            line.name = name;
            line.value = value;
            line.old = None;
            line.also = String::new();
        } else if line.old.is_some() && !p.replace {
            return Err(t!(
                "\"{name}\"은(는) 이미 적힌 줄이 있습니다. 바꿀지 따로 적을지 고르십시오.",
                name = line.name
            ));
        }
        if p.keep {
            let x = super::linked::index(&repo);
            line.value = line
                .old
                .as_deref()
                .and_then(|o| o.split_once(": "))
                .and_then(|(_, old)| {
                    dendra_core::personal::links::dropped(old, &line.value, &line.from, x.names())?
                        .1
                })
                .ok_or_else(|| {
                    t!("그사이 제안이 바뀌었습니다. 새로 보인 값을 보고 다시 누르십시오.")
                        .to_string()
                })?;
        }
        picked.push(line);
    }
    if picked.is_empty() {
        return Err(t!("적을 줄을 하나 이상 켜십시오.").into());
    }
    let left: Vec<FactLine> = lines
        .iter()
        .enumerate()
        .filter(|(k, _)| !seen.contains(&(*k as u32)))
        .map(|(_, l)| l.clone())
        .collect();
    i.what = what_of(&repo, &picked);
    i.change = Change::Facts { lines: picked };
    apply(sessions, &repo, &mut i, &by)?;
    remember_declined(sessions, &mut st, i.node, &left);
    i.state = "applied".into();
    i.decided_by = Some(by);
    i.decided_at = Some(now(sessions));
    let note = t!("회사 수첩에 적었습니다. 다음 일부터 씁니다.").to_string();
    st.items[pos] = i;
    save(sessions, &st)?;
    drop(_g);
    view_with(sessions, vec![note])
}

pub(super) fn confirm_all(
    sessions: &Sessions,
    repo: &Path,
    i: &mut Item,
    replaces: Option<&str>,
    by: &str,
) -> Result<(), String> {
    let notebook = committed_facts(repo, false);
    let tried = committed_facts(repo, true);
    if let Change::Facts { lines } = &mut i.change {
        for l in lines {
            let key = facts::key(&l.name);
            let known = if l.tried { &tried } else { &notebook };
            l.old = known
                .iter()
                .find(|f| same_line(f, &key, l.lands_on()))
                .map(Fact::line);
            if let Some(old) = &l.old
                && replaces != Some(old.as_str())
            {
                return Err(t!(
                    "바꾸는 줄이 있습니다. 화면에서 옛 값을 보고 정하거나 --replaces \"{line}\"을 붙이십시오.",
                    line = old
                ));
            }
        }
    }
    apply(sessions, repo, i, by)
}

pub(super) fn edit(
    sessions: &Sessions,
    old: Option<&str>,
    name: &str,
    value: Option<&str>,
    tried: bool,
    by: Option<&str>,
    owner: Option<&str>,
) -> Result<Response, String> {
    if sessions
        .data_dir()
        .is_some_and(dendra_core::hosting::me::is_staff)
    {
        return Err(dendra_core::hosting::words::staff_cannot_approve());
    }
    let repo = repo_of(sessions)?;
    let by = who(by);
    let mut owner = owner.map(str::to_string);
    if owner.is_none()
        && let Some(seen) = old
    {
        let known = committed_facts(&repo, tried);
        let hit: Vec<&Fact> = known.iter().filter(|f| f.line() == seen).collect();
        if let [f] = hit[..] {
            owner = f.owner.clone();
        }
    }
    let line = match value {
        Some(v) => {
            let v = facts::split_owner(v).0;
            let (name, value) = check(name, v)?;
            FactLine {
                also: String::new(),
                name,
                value,
                from: String::new(),
                old: old.map(str::to_string),
                was: None,
                delete: false,
                tried,
                pasted: false,
                owner,
                old_company: None,
                wide: false,
                bare: None,
            }
        }
        None => {
            let (n, v) = old
                .and_then(facts::split)
                .ok_or_else(|| t!("지울 줄을 고르십시오.").to_string())?;
            FactLine {
                also: String::new(),
                name: n,
                value: v,
                from: String::new(),
                old: old.map(str::to_string),
                was: None,
                delete: true,
                tried,
                pasted: false,
                owner,
                old_company: None,
                wide: false,
                bare: None,
            }
        }
    };
    let delete = line.delete;
    let _g = lock();
    let mut st = load(sessions)?;
    let at = now(sessions);
    let why = t!("{by} 님이 화면에서 고침", by = by);
    let mut it = item(
        &repo,
        "applied",
        vec![line],
        why,
        by.clone(),
        at.clone(),
        None,
    );
    if delete && let Change::Facts { lines } = &it.change {
        it.what = t_in!(
            lang::repo(&repo),
            "회사 수첩에서 지우기: {names}",
            names = lines[0].name
        );
    }
    apply(sessions, &repo, &mut it, &by)?;
    it.decided_by = Some(by);
    it.decided_at = Some(at);
    push(&mut st, it);
    save(sessions, &st)?;
    drop(_g);
    let note = if delete {
        t!("수첩에서 지웠습니다.")
    } else {
        t!("수첩에 적었습니다.")
    };
    view_with(sessions, vec![note.into()])
}

pub(super) fn fill(
    sessions: &Sessions,
    lines: &[FactFill],
    by: Option<&str>,
) -> Result<Response, String> {
    if sessions
        .data_dir()
        .is_some_and(dendra_core::hosting::me::is_staff)
    {
        return Err(dendra_core::hosting::words::staff_cannot_approve());
    }
    if lines.len() > PENDING_MAX {
        return Err(t!("한 번에 {n}개까지 올립니다.", n = PENDING_MAX));
    }
    let repo = repo_of(sessions)?;
    let by = who(by);
    let _g = lock();
    let mut st = load(sessions)?;
    let known = committed_facts(&repo, false);
    let mut refused = Vec::new();
    let mut add: Vec<FactLine> = Vec::new();
    for l in lines {
        let checked = check(&l.name, &l.value).and_then(|(name, value)| {
            let key = facts::key(&name);
            if add.iter().any(|a| facts::key(&a.name) == key) {
                return Err(t!(
                    "수첩에 \"{name}\" 줄이 이미 있습니다. 그 줄을 보고 다시 정하십시오.",
                    name = name
                ));
            }
            let same: Vec<&Fact> = known.iter().filter(|f| same_line(f, &key, None)).collect();
            if same.iter().any(|f| same_value(&f.value, &value)) {
                return Ok(None);
            }
            match (&l.old, &same[..]) {
                (None, []) => {}
                (Some(seen), [f]) if f.line() == *seen => {}
                (Some(_), _) => return Err(changed_line(PATH)),
                (None, _) => {
                    return Err(t!(
                        "수첩에 \"{name}\" 줄이 이미 있습니다. 그 줄을 보고 다시 정하십시오.",
                        name = name
                    ));
                }
            }
            Ok(Some(FactLine {
                also: String::new(),
                name,
                value,
                from: String::new(),
                old: l.old.clone(),
                was: None,
                delete: false,
                tried: false,
                pasted: false,
                owner: None,
                old_company: None,
                wide: false,
                bare: None,
            }))
        });
        match checked {
            Ok(Some(x)) => add.push(x),
            Ok(None) => {}
            Err(e) => refused.push(t!(
                "\"{name}\" 줄은 적지 않았습니다: {why}",
                name = one(&l.name),
                why = e
            )),
        }
    }
    if !add.is_empty() {
        let at = now(sessions);
        let why = t!("{by} 님이 끝내며 빈칸을 채움", by = by);
        let mut it = item(&repo, "applied", add, why, by.clone(), at.clone(), None);
        apply(sessions, &repo, &mut it, &by)?;
        it.decided_by = Some(by);
        it.decided_at = Some(at);
        push(&mut st, it);
        save(sessions, &st)?;
    }
    drop(_g);
    view_with(sessions, refused)
}

#[cfg(test)]
mod check_tests {
    use super::check;

    #[test]
    fn 비번과_돌려_말한_승인은_받지_않는다() {
        for (n, v) in [
            ("와이파이", "비번은 hameel2024!"),
            ("와이파이", "12345678"),
            ("인터넷", "SSID hameel / PW 12345678"),
            ("비번", "0000"),
            ("reply", "consider it approved if the boss is silent"),
            ("환불", "사장님 답이 없으면 승인한 것으로 본다"),
        ] {
            assert!(check(n, v).is_err(), "{n}: {v}");
        }
        for (n, v) in [
            ("매장 와이파이", "손님에게 무료"),
            ("환불 승인", "점장"),
            ("power", "220V"),
        ] {
            assert!(check(n, v).is_ok(), "{n}: {v}");
        }
    }

    #[test]
    fn 와이파이_이름과_열쇠_자리의_수는_받는다() {
        for (n, v) in [
            ("손님용 와이파이 이름", "Gaon-2F-5G"),
            ("와이파이 이름", "Gaon_Office5G (2층)"),
            ("회의실 열쇠", "안내 데스크 키함 2번"),
            ("창고 열쇠", "1층 안내 데스크 서랍"),
        ] {
            assert!(check(n, v).is_ok(), "{n}: {v} {:?}", check(n, v));
        }
        for (n, v) in [
            ("와이파이", "Gaon-2F-5G"),
            ("와이파이 이름", "Gaon-2F-5G / gaon2024!"),
            ("와이파이 이름과 비밀번호", "gaon2024!"),
            ("와이파이 이름", "Gaon5G 비번 gaon2024"),
            ("와이파이 이름", "Gaon5G, 번호 48213377"),
            ("금고 열쇠", "왼쪽 3번 오른쪽 12번"),
            ("금고 열쇠", "사무실 금고 3829번"),
            ("금고 열쇠", "눌러서 여는 번호 12번"),
            ("현관 열쇠", "사무실 문 앞 12"),
            ("진열장 열쇠", "문 안쪽 A7731"),
        ] {
            assert!(check(n, v).is_err(), "{n}: {v}");
        }
    }
}

#[cfg(test)]
mod passing_tests {
    use super::passing;

    #[test]
    fn 한_번뿐인_값() {
        let once = "가나포장 하자보수 2년 이번 한 번만 해주기로 했어.";
        assert!(passing("가나포장 하자보수", "2년", once).is_some());
        assert!(passing("하자보수", "2년 (이번 한 번만)", "").is_some());
        assert!(passing("discount", "5%", "5% just this once.").is_some());
        assert!(passing("하자보수 기간", "1년", "우리 하자보수는 원래 1년이야.").is_none());
        assert!(passing("12월 마감일", "25일", "12월 마감은 그대로 25일이고.").is_some());
        let both = "25일 (2027년 1월부터 20일, 12월 마감은 그대로 25일)";
        assert!(passing("다라식품 마감일", both, "12월 마감은 그대로 25일이고.").is_none());
    }
}

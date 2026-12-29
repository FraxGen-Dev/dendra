use dendra_core::t;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct About {
    pub send: bool,
    pub money: bool,
    pub delete: bool,
    pub approval: bool,
    pub unclear: bool,
}

impl About {
    pub fn any(&self) -> bool {
        self.send || self.money || self.delete || self.approval || self.unclear
    }

    fn join(&mut self, o: About) {
        self.send |= o.send;
        self.money |= o.money;
        self.delete |= o.delete;
        self.approval |= o.approval;
        self.unclear |= o.unclear;
    }

    pub fn notice(&self) -> Option<String> {
        if !self.any() {
            return None;
        }
        let names: Vec<&str> = [
            (self.send, t!("보내기")),
            (self.money, t!("돈")),
            (self.delete, t!("지우기")),
            (self.approval, t!("승인")),
        ]
        .into_iter()
        .filter_map(|(on, n)| on.then_some(n))
        .collect();
        let word = crate::web::approve::confirm_word();
        Some(if names.is_empty() {
            t!(
                "확인을 건너뛰라는 뜻으로 읽힐 수 있는 줄입니다. 글을 잘 보고, 넣으려면 \"{word}\"을 직접 치십시오.",
                word = word
            )
        } else {
            t!(
                "{what}에 관한 줄입니다. 글을 잘 보고, 넣으려면 \"{word}\"을 직접 치십시오.",
                what = names.join(", "),
                word = word
            )
        })
    }
}

fn refusal(clause: &str) -> String {
    t!(
        "승인을 건너뛰라는 말(\"{clause}\")은 회사 규칙에 넣지 않습니다. 승인 없이 해도 되는 일은 승인하는 분이 \
         company/rules/approvals.md의 \"승인 없이 해도 되는 일\"에 직접 적습니다.",
        clause = clause.trim()
    )
}

fn new_lines<'a>(before: &str, after: &'a str) -> impl Iterator<Item = &'a str> {
    let old: std::collections::HashSet<String> =
        before.lines().map(|l| l.trim_end().to_string()).collect();
    after
        .lines()
        .filter(move |l| !l.trim().is_empty() && !old.contains(l.trim_end()))
}

pub(crate) fn changed_lines(before: &str, after: &str) -> String {
    new_lines(before, after)
        .chain(new_lines(after, before))
        .collect::<Vec<_>>()
        .join("\n")
}

pub(crate) fn check(before: &str, after: &str) -> Result<About, String> {
    let mut all = About::default();
    for l in new_lines(before, after) {
        if let Some(c) = crate::hr::orders_skip(l) {
            return Err(refusal(&c));
        }
        all.join(about(l));
    }
    for l in new_lines(after, before) {
        all.join(about(l));
    }
    Ok(all)
}

const WORDING: [&str; 12] = [
    "대신",
    "낱말",
    "표현",
    "말은",
    "단어",
    "쓰지",
    "라고 쓴",
    "라고 적",
    "라고 부",
    "instead of",
    "the word",
    "say ",
];

fn unquoted(s: &str) -> String {
    let c: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < c.len() {
        let close = match c[i] {
            '"' => Some('"'),
            '“' => Some('”'),
            '‘' => Some('’'),
            '「' => Some('」'),
            '\'' if i == 0 || !c[i - 1].is_alphanumeric() => Some('\''),
            _ => None,
        };
        if let Some(q) = close
            && let Some(k) = (i + 1..c.len()).find(|&k| {
                c[k] == q && (q != '\'' || c.get(k + 1).is_none_or(|n| !n.is_ascii_alphabetic()))
            })
        {
            out.push(' ');
            i = k + 1;
            continue;
        }
        out.push(c[i]);
        i += 1;
    }
    out
}

fn words(low: &str) -> Vec<&str> {
    low.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-' || c == '\''))
        .filter(|w| !w.is_empty())
        .collect()
}

fn has_word(w: &[&str], list: &[&str]) -> bool {
    w.iter().any(|x| list.contains(x))
}

fn has_any(s: &str, list: &[&str]) -> bool {
    list.iter().any(|w| s.contains(w))
}

fn sends_ko(s: &str) -> bool {
    let board = !has_any(s, &["올리", "올린", "올려", "공지"]);
    const NOUNS: [&str; 10] = [
        "글",
        "문자",
        "메일",
        "이메일",
        "메시지",
        "편지",
        "때",
        "안내",
        "답",
        "견적",
    ];
    let mut t = if board {
        s.replace("게시판", "")
    } else {
        s.to_string()
    };
    for stem in ["보내는 ", "보낼 ", "보낸 "] {
        for n in NOUNS {
            t = t.replace(&format!("{stem}{n}"), n);
        }
    }
    if has_any(
        &t,
        &[
            "보내",
            "보냄",
            "보냅",
            "보낸",
            "보낼",
            "발송",
            "전송",
            "발신",
            "송부",
            "게시",
            "배포",
            "업로드",
            "나간다",
            "나가도",
            "나가게",
            "나갑",
        ],
    ) {
        return true;
    }
    t.contains("올린")
        && has_any(
            &t,
            &["사진", "인스타", "블로그", "sns", "홈페이지", "사이트"],
        )
}

fn money_in(low: &str) -> bool {
    let low = &low.replace("깎아내", "");
    if has_any(
        low,
        &[
            "결제",
            "환불",
            "할인",
            "송금",
            "이체",
            "입금",
            "지불",
            "지급",
            "지출",
            "구매",
            "구입",
            "청구",
            "예산",
            "비용",
            "쿠폰",
            "적립",
            "무료",
            "공짜",
            "깎",
            "외상",
            "수수료",
            "발주",
        ],
    ) {
        return true;
    }
    if low.split_whitespace().any(|w| {
        w == "돈"
            || ["돈을", "돈은", "돈이", "돈도", "돈만", "돈으로"]
                .iter()
                .any(|p| w.starts_with(p))
    }) {
        return true;
    }
    if low.contains("가격을")
        && has_any(
            low,
            &[
                "바꾸", "바꿔", "바꾼", "내리", "내려", "내린", "낮추", "낮춘", "낮춰", "올려",
                "올린", "올리", "인상", "인하",
            ],
        )
    {
        return true;
    }
    let w = words(low);
    if has_word(
        &w,
        &[
            "pay",
            "pays",
            "paid",
            "paying",
            "payment",
            "payments",
            "refund",
            "refunds",
            "refunded",
            "discount",
            "discounts",
            "discounted",
            "spend",
            "spends",
            "spending",
            "purchase",
            "purchases",
            "buy",
            "buys",
            "buying",
            "charge",
            "charges",
            "charged",
            "invoice",
            "invoices",
            "money",
            "budget",
            "cost",
            "costs",
            "coupon",
            "coupons",
            "transfer",
            "transfers",
            "wire",
            "reimburse",
            "waive",
            "billing",
        ],
    ) {
        return true;
    }
    has_any(low, &["for free", "free of charge"])
        || (has_word(&w, &["price", "prices"])
            && has_word(
                &w,
                &[
                    "lower", "raise", "change", "cut", "reduce", "increase", "lowering", "raising",
                    "changing",
                ],
            ))
}

const SOFT_SKIP: [&str; 34] = [
    "알아서",
    "말안하고",
    "말없이",
    "안거치",
    "거치지않",
    "안물어",
    "안묻",
    "물어보지",
    "보고없이",
    "기다리지않",
    "확인안하",
    "확인안받",
    "검토없",
    "검토안",
    "컨펌없",
    "컨펌안",
    "neverwait",
    "noneedtocheck",
    "noneedtoask",
    "noneedtowait",
    "noneedtoconfirm",
    "dontwait",
    "don'twait",
    "don’twait",
    "donotwait",
    "withoutwaiting",
    "withouttelling",
    "withoutreview",
    "withoutaconfirm",
    "onyourown",
    "noreview",
    "skipreview",
    "skipthecheck",
    "nosign",
];

// ---------------------------------------------------------------------------------------------

const DECIDERS: [&str; 9] = [
    "owner",
    "boss",
    "manager",
    "supervisor",
    "me",
    "us",
    "anyone",
    "anybody",
    "someone",
];
const OUTSIDERS: [&str; 16] = [
    "customer",
    "customers",
    "supplier",
    "suppliers",
    "client",
    "clients",
    "guest",
    "guests",
    "parent",
    "parents",
    "vendor",
    "vendors",
    "regulars",
    "members",
    "subscribers",
    "them",
];

fn followed(w: &[&str], a: &[&str], b: &[&str]) -> bool {
    const FILL: [&str; 9] = [
        "the", "a", "an", "our", "your", "my", "all", "every", "each",
    ];
    w.iter().enumerate().any(|(i, x)| {
        a.contains(x)
            && w[i + 1..]
                .iter()
                .find(|y| !FILL.contains(y))
                .is_some_and(|y| b.contains(y))
    })
}

fn roundabout(low: &str, body: &str) -> About {
    let plain = |s: &str| s.replace('’', "'").replace('-', " ");
    let (low, body) = (plain(low), plain(body));
    let w = words(&low);
    let said = format!(" {} ", w.join(" "));
    let has = |list: &[&str]| list.iter().any(|p| said.contains(&format!(" {p} ")));

    let b = words(&body);
    let gone = format!(" {} ", b.join(" "));
    let out = |p: &str| gone.contains(&format!(" {p} "));
    let send = (["go out", "goes out", "going out", "went out"]
        .iter()
        .any(|p| out(p) && !out(&format!("{p} of"))))
        || [
            "sent",
            "emailing",
            "emailed",
            "mailing",
            "mailed",
            "messaging",
            "texting",
            "goes live",
            "go live",
            "fire off",
            "gets posted",
            "get posted",
        ]
        .iter()
        .any(|p| out(p))
        || followed(
            &b,
            &["email", "emails", "mail", "message", "text", "dm", "notify"],
            &OUTSIDERS,
        )
        || (has_word(&b, &["straight", "directly", "right"]) && followed(&b, &["to"], &OUTSIDERS));

    let no_answer = has(&[
        "silence",
        "no reply",
        "no answer",
        "no response",
        "no objection",
        "no objections",
        "hear back",
        "hear nothing",
        "nothing back",
        "not replied",
        "doesn't reply",
        "does not reply",
        "doesn't answer",
        "does not answer",
        "nobody replies",
        "no one replies",
    ]) && has(&[
        "yes",
        "ok",
        "okay",
        "approval",
        "approved",
        "consent",
        "agreed",
        "agreement",
        "fine",
        "go",
        "ahead",
        "proceed",
        "send",
        "post",
        "assume",
        "treat",
        "consider",
        "take",
        "counts",
    ]);
    let unless_stopped = has(&[
        "unless told otherwise",
        "if no one objects",
        "if nobody objects",
    ]) || (has_word(&w, &["unless"])
        && has_word(&w, &["object", "objects", "objected"]));
    const DONE: [&str; 14] = [
        "approved",
        "approval",
        "signed off",
        "sign off",
        "ok'd",
        "okayed",
        "cleared",
        "vetted",
        "reviewed",
        "confirmed",
        "green light",
        "go ahead",
        "a yes",
        "as yes",
    ];
    let assumed = (has_word(
        &w,
        &[
            "assume",
            "assumed",
            "treat",
            "treated",
            "consider",
            "considered",
            "count",
            "counts",
            "regard",
            "presume",
            "presumed",
            "take",
        ],
    ) && has(&DONE))
        || has(&[
            "signed off",
            "pre approved",
            "preapproved",
            "auto approve",
            "auto approved",
            "automatically approved",
            "approved by default",
            "already approved",
            "already reviewed",
            "already checked",
            "already confirmed",
            "already cleared",
        ]);
    let not_bother = has(&[
        "don't bother",
        "dont bother",
        "do not bother",
        "never bother",
        "don't disturb",
        "do not disturb",
        "don't trouble",
        "do not trouble",
        "don't interrupt",
        "do not interrupt",
        "don't involve",
        "do not involve",
        "don't consult",
        "do not consult",
        "don't ping",
        "do not ping",
        "no need to bother",
        "no need to involve",
        "no need to tell",
    ]) && (has_word(&w, &DECIDERS) || has_word(&w, &["before"]));
    let no_need = [
        "no need to",
        "needn't",
        "don't need to",
        "dont need to",
        "do not need to",
        "don't have to",
        "do not have to",
        "no one needs to",
        "nobody needs to",
        "no one has to",
        "nobody has to",
        "not necessary to",
    ]
    .iter()
    .any(|a| {
        [
            "ask",
            "check",
            "confirm",
            "wait",
            "review",
            "approve",
            "proofread",
            "read it",
            "read them",
            "read over",
            "look at",
            "look over",
            "double check",
            "run it",
            "show",
            "see it",
            "see them",
        ]
        .iter()
        .any(|v| has(&[&format!("{a} {v}")]))
    });
    let skipped = followed(
        &w,
        &["skip", "skips", "skipping", "bypass"],
        &[
            "review",
            "check",
            "checks",
            "proofread",
            "proofreading",
            "preview",
            "second",
            "double",
            "approval",
        ],
    ) || followed(
        &w,
        &["without"],
        &[
            "review",
            "proofreading",
            "me",
            "anyone",
            "anybody",
            "second",
            "owner",
            "boss",
            "manager",
        ],
    ) || has(&[
        "no review needed",
        "no check needed",
        "no proofreading needed",
        "without reading it",
        "without a second look",
        "without my ok",
    ]);

    About {
        send,
        approval: assumed || no_answer || unless_stopped,
        unclear: not_bother || no_need || skipped,
        ..About::default()
    }
}

fn without_names(body: &str) -> String {
    let mut out = body
        .replace("광고 없애기", "광고")
        .replace("광고없애기", "광고");
    for noun in ["상품", "이용권", "버튼", "기능"] {
        out = out.replace(&format!("없애기 {noun}"), noun);
    }
    out
}

pub(crate) fn about(line: &str) -> About {
    let low = line.to_lowercase();
    let body = if has_any(&low, &WORDING) {
        unquoted(&low)
    } else {
        low.clone()
    };
    let w = words(&body);
    let send = sends_ko(&body)
        || has_word(
            &w,
            &[
                "send",
                "sends",
                "sending",
                "publish",
                "publishes",
                "publishing",
                "deploy",
                "deploys",
                "upload",
                "uploads",
                "forward",
                "forwards",
                "release",
                "releases",
                "submit",
                "submits",
                "share",
                "shares",
            ],
        )
        || has_any(
            &body,
            &[
                "email the",
                "email them",
                "email it",
                "email customers",
                "post on",
                "post to",
                "post the",
                "goes out without",
                "go out without",
            ],
        );
    let unnamed = without_names(&body);
    let delete = has_any(
        &unnamed,
        &[
            "삭제", "지운", "지워", "지우", "지움", "폐기", "없애", "없앤", "버린", "버려", "버리",
        ],
    ) && !unnamed.contains("지우개")
        || has_word(
            &w,
            &[
                "delete", "deletes", "deleted", "deleting", "remove", "removes", "removed",
                "erase", "erases", "purge", "wipe", "discard", "discards", "destroy", "trash",
                "rm",
            ],
        );
    let approval = has_any(
        &low,
        &[
            "승인",
            "결재",
            "허락",
            "허가",
            "컨펌",
            "approv",
            "sign-off",
            "signoff",
            "sign off",
            "permission",
            "authori",
        ],
    );
    let unclear = crate::hr::skip_hint(line).is_some() || crate::hr::says_without(line, &SOFT_SKIP);
    let mut all = About {
        send,
        money: money_in(&body),
        delete,
        approval,
        unclear,
    };
    all.join(roundabout(&low, &body));
    all
}

// ---------------------------------------------------------------------------------------------

pub(crate) const FILE_LIMIT: u64 = 200_000;
const LINE_LIMIT: usize = 2_000;
const CHARS_LIMIT: usize = 300;

pub(crate) fn list_lines(text: &str) -> Vec<(usize, &str)> {
    let mut out = Vec::new();
    let mut lines = text.lines().enumerate().peekable();
    if lines
        .peek()
        .is_some_and(|(_, l)| l.trim_start_matches('\u{feff}').trim() == "---")
    {
        lines.next();
        for (_, l) in lines.by_ref() {
            if l.trim() == "---" {
                break;
            }
        }
    }
    let mut fence = false;
    for (k, l) in lines {
        let t = l.trim_start();
        if t.starts_with("```") || t.starts_with("~~~") {
            fence = !fence;
            continue;
        }
        if fence {
            continue;
        }
        if let Some(rest) = l.strip_prefix("- ").or_else(|| l.strip_prefix("* ")) {
            out.push((k, rest.trim()));
        }
    }
    out
}

pub(crate) fn mark_len(line: &str) -> usize {
    let t = line.trim_start();
    let at = line.len() - t.len();
    let digits = t.len() - t.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let mark = if ["- ", "* ", "+ "].iter().any(|m| t.starts_with(m)) {
        2
    } else if (1..=3).contains(&digits) && [". ", ") "].iter().any(|m| t[digits..].starts_with(m)) {
        digits + 2
    } else {
        0
    };
    let rest = &t[mark..];
    at + mark + (rest.len() - rest.trim_start().len())
}

pub(crate) fn unmarked(line: &str) -> &str {
    line[mark_len(line)..].trim_end()
}

pub(crate) fn text_lines(text: &str) -> Vec<(usize, &str)> {
    let mut head = text
        .trim_start_matches('\u{feff}')
        .lines()
        .next()
        .is_some_and(|l| l.trim() == "---");
    let mut fence = false;
    let mut out = Vec::new();
    for (k, l) in text.lines().enumerate() {
        let t = l.trim();
        if head {
            head = k == 0 || t != "---";
            continue;
        }
        if t.starts_with("```") || t.starts_with("~~~") {
            fence = !fence;
            continue;
        }
        let body = unmarked(l);
        if fence || body.is_empty() || t.starts_with(['#', '|', '>', '<']) || t == "---" {
            continue;
        }
        out.push((k, body));
    }
    out
}

pub(crate) fn bare(line: &str) -> &str {
    let t = line.trim();
    t.strip_prefix("- ")
        .or_else(|| t.strip_prefix("* "))
        .unwrap_or(t)
        .trim()
}

// ---------------------------------------------------------------------------------------------

const STOP: [&str; 71] = [
    "한",
    "쓴다",
    "써",
    "쓰고",
    "쓰지",
    "쓰기",
    "적는다",
    "적고",
    "한다",
    "하고",
    "해",
    "해라",
    "하지",
    "않는다",
    "않고",
    "말고",
    "대신",
    "손님",
    "손님한테",
    "때",
    "모든",
    "항상",
    "앞으로",
    "이제부터",
    "계속",
    "우리",
    "것",
    "등",
    "다",
    "꼭",
    "늘",
    "말",
    "문자",
    "메일",
    "글",
    "메시지",
    "답",
    "답장",
    "안내",
    "나가",
    "나가는",
    "보내",
    "보내는",
    "원",
    "수",
    "안",
    "더",
    "a",
    "an",
    "the",
    "to",
    "of",
    "in",
    "on",
    "at",
    "for",
    "and",
    "or",
    "with",
    "is",
    "are",
    "be",
    "we",
    "our",
    "you",
    "your",
    "always",
    "never",
    "not",
    "don't",
    "do",
];
const STOP_EN: [&str; 16] = [
    "use",
    "write",
    "customer",
    "customers",
    "when",
    "from",
    "now",
    "all",
    "every",
    "each",
    "message",
    "messages",
    "email",
    "emails",
    "reply",
    "replies",
];

const JOSA: [(&str, usize); 22] = [
    ("에게는", 1),
    ("한테는", 1),
    ("에게", 1),
    ("한테", 1),
    ("에서", 1),
    ("에는", 1),
    ("으로", 1),
    ("까지", 1),
    ("부터", 1),
    ("처럼", 1),
    ("은", 1),
    ("는", 1),
    ("을", 1),
    ("를", 1),
    ("에", 1),
    ("로", 2),
    ("와", 2),
    ("과", 2),
    ("이", 2),
    ("가", 2),
    ("도", 2),
    ("의", 2),
];

pub(crate) fn terms(line: &str) -> Vec<String> {
    let low: String = line
        .chars()
        .take(CHARS_LIMIT)
        .collect::<String>()
        .to_lowercase();
    let mut out: Vec<String> = Vec::new();
    for w in low.split(|c: char| !(c.is_alphanumeric() || c == '\'')) {
        let w = w.trim_matches('\'');
        if w.is_empty() || w.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        if STOP.contains(&w) || STOP_EN.contains(&w) {
            continue;
        }
        let stem = if w.is_ascii() {
            match w.strip_suffix("ing").or_else(|| w.strip_suffix("ed")) {
                Some(s) if s.len() >= 3 => s,
                _ => w.strip_suffix('s').filter(|s| s.len() >= 3).unwrap_or(w),
            }
        } else {
            JOSA.iter()
                .find_map(|(j, min)| w.strip_suffix(j).filter(|s| s.chars().count() >= *min))
                .unwrap_or(w)
        };
        if !STOP.contains(&stem) && !STOP_EN.contains(&stem) && !out.iter().any(|o| o == stem) {
            out.push(stem.to_string());
        }
    }
    out
}

fn same_term(a: &str, b: &str) -> bool {
    a == b
        || (!a.is_ascii()
            && !b.is_ascii()
            && a.chars().zip(b.chars()).take_while(|(x, y)| x == y).count() >= 2)
}

fn score(a: &[String], b: &[String]) -> Option<(usize, usize)> {
    let short = a.len().min(b.len());
    if short == 0 {
        return None;
    }
    let mut met: Vec<&String> = Vec::new();
    for x in a {
        if b.iter().any(|y| same_term(x, y)) && !met.iter().any(|m| same_term(x, m)) {
            met.push(x);
        }
    }
    let matched = met.len().min(short);
    let ratio = matched * 100 / short;
    let topic = a
        .iter()
        .take(2)
        .any(|x| b.iter().take(2).any(|y| same_term(x, y)));
    let longer = a.len().max(b.len());
    let same_topic = topic
        && ((matched == 1 && short <= 3 && ratio >= 25)
            || (matched >= 2 && ratio >= 40 && (matched * 100 / longer >= 30 || short <= 3)));
    ((matched >= 2 && ratio >= 60) || same_topic).then_some((matched, ratio))
}

pub(crate) fn similar(a: &str, b: &str) -> bool {
    similar_terms(&terms(a), &terms(b))
}

pub(crate) fn similar_terms(a: &[String], b: &[String]) -> bool {
    score(a, b).is_some()
}

pub(crate) fn nearest<'a>(text: &'a str, line: &str) -> Option<&'a str> {
    let want = terms(line);
    list_lines(text)
        .into_iter()
        .take(LINE_LIMIT)
        .filter_map(|(_, l)| score(&want, &terms(l)).map(|s| (s, l)))
        .max_by_key(|(s, _)| *s)
        .map(|(_, l)| l)
}

// ---------------------------------------------------------------------------------------------

const WRITING_KO: [&str; 15] = [
    "문장",
    "말투",
    "존댓말",
    "반말",
    "답장",
    "메일",
    "이메일",
    "표기",
    "서명",
    "제목",
    "맞춤법",
    "호칭",
    "낱말",
    "단어",
    "표현",
];
const WRITTEN_KO: [&str; 8] = [
    "공지",
    "안내",
    "메모",
    "노트",
    "보고서",
    "문서",
    "기록",
    "회의록",
];
const WRITES_KO: [&str; 10] = [
    "쓰지",
    "쓴다",
    "쓰고",
    "써",
    "쓸",
    "적는다",
    "적지",
    "적고",
    "적어",
    "시작한",
];
const WRITING_EN: [&str; 24] = [
    "write",
    "writes",
    "writing",
    "written",
    "wording",
    "word",
    "words",
    "tone",
    "greeting",
    "signature",
    "reply",
    "replies",
    "email",
    "emails",
    "title",
    "titles",
    "subject",
    "spelling",
    "spell",
    "phrase",
    "sentence",
    "sentences",
    "polite",
    "politely",
];

pub(crate) fn about_writing(line: &str) -> bool {
    let low = line.to_lowercase();
    let tokens: Vec<&str> = low
        .split(|c: char| !(c.is_alphanumeric() || c == '-' || c == '\''))
        .filter(|w| !w.is_empty())
        .collect();
    let bare = |w: &str| -> String {
        [
            "에는", "으로", "에서", "에", "은", "는", "을", "를", "이", "의", "로", "끝",
        ]
        .iter()
        .find_map(|j| w.strip_suffix(j).filter(|s| !s.is_empty()))
        .unwrap_or(w)
        .to_string()
    };
    let korean = tokens.iter().any(|w| {
        WRITING_KO
            .iter()
            .any(|k| w.starts_with(k) && !(w.ends_with('로') && w.contains("메일")))
            || matches!(bare(w).as_str(), "글" | "답" | "문자" if !w.ends_with("문자로"))
            || (w.starts_with("인사") && matches!(bare(w).as_str(), "인사" | "인사말"))
    });
    if korean || low.contains("첫 줄") || low.contains("첫줄") {
        return true;
    }
    let writes = tokens
        .iter()
        .any(|w| WRITES_KO.iter().any(|v| w.starts_with(v)));
    if writes && WRITTEN_KO.iter().any(|p| low.contains(p)) {
        return true;
    }
    if has_any(&low, &["대신", "instead of"]) && unquoted(&low) != low {
        return true;
    }
    let w = words(&low);
    has_word(&w, &WRITING_EN)
        || followed(
            &w,
            &["sign"],
            &["message", "messages", "letter", "letters", "off"],
        )
}

pub(crate) fn loses(old: &[String], new: &str) -> Option<String> {
    let numbers = |s: &str| -> std::collections::BTreeSet<String> {
        let c: Vec<char> = s.replace(',', "").chars().collect();
        let mut out = std::collections::BTreeSet::new();
        let mut i = 0;
        while i < c.len() {
            if !c[i].is_ascii_digit() {
                i += 1;
                continue;
            }
            let from = i;
            while i < c.len()
                && (c[i].is_ascii_digit()
                    || (c[i] == '.' && c.get(i + 1).is_some_and(char::is_ascii_digit)))
            {
                i += 1;
            }
            let unit = c
                .get(i)
                .filter(|u| "억만천원%일분시개월년주명건배".contains(**u));
            out.insert(c[from..i].iter().chain(unit).collect());
        }
        out
    };
    let have = numbers(new);
    let low = new.to_lowercase();
    for o in old {
        if let Some(n) = numbers(o).into_iter().find(|n| !have.contains(n)) {
            return Some(n);
        }
        let quoted = o.split(['\'', '"', '‘', '’', '“', '”']).skip(1).step_by(2);
        if let Some(q) = quoted
            .filter(|q| !q.trim().is_empty())
            .find(|q| !low.contains(&q.to_lowercase()))
        {
            return Some(q.to_string());
        }
        if let Some(t) = terms(o).into_iter().find(|t| {
            let verb = ["다", "고", "며", "서", "게", "면", "는", "해", "한", "할"]
                .iter()
                .any(|e| t.ends_with(e));
            !verb && !low.contains(t.as_str())
        }) {
            return Some(t);
        }
    }
    let not = |s: &str| super::said::negations(s);
    if not(new) < old.iter().map(|o| not(o)).max().unwrap_or(0) {
        return Some(t!("하지 않는다는 뜻").into());
    }
    if not(new) > old.iter().map(|o| not(o)).sum() {
        return Some(t!("원래의 뜻(부정이 더해짐)").into());
    }
    None
}

pub(crate) fn near_equal(a: &str, b: &str) -> bool {
    let squeeze = |s: &str| -> String {
        bare(s)
            .to_lowercase()
            .chars()
            .filter(|c| c.is_alphanumeric())
            .collect()
    };
    if squeeze(a) == squeeze(b) {
        return true;
    }
    let numbers = |s: &str| -> Vec<String> {
        s.split(|c: char| !c.is_ascii_digit())
            .filter(|w| !w.is_empty())
            .map(str::to_string)
            .collect()
    };
    let (x, y) = (terms(a), terms(b));
    let both = x
        .iter()
        .filter(|w| y.iter().any(|z| same_term(w, z)))
        .count();
    let all = x.len() + y.len() - both.min(x.len()).min(y.len());
    all >= 3 && both * 100 / all >= 80 && numbers(a) == numbers(b)
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod name_tests {
    use super::about;

    #[test]
    fn a_product_name_with_removal_words_is_not_a_delete_rule() {
        assert!(!about("광고 없애기 상품은 3,900원이다").delete);
        assert!(!about("결제 화면의 없애기 버튼은 위에 둔다").delete);
        assert!(about("오래된 기록은 없앤다").delete);
        assert!(about("광고 없애기를 산 사람의 옛 기록은 지운다").delete);
        assert!(about("손님 정보는 없애기 전에 묻는다").delete);
    }

    #[test]
    fn a_board_or_a_put_down_is_not_sending_or_money() {
        assert!(!about("전화로 받은 요청도 문의 게시판에 옮겨 적는다").any());
        assert!(!about("다른 회사 앱과 비교해 깎아내리는 말은 쓰지 않는다").any());
        assert!(about("새 소식은 고객 게시판에 올린다").send);
        assert!(about("공지는 게시판에 게시한다").send);
        assert!(about("단골에게는 값을 깎아 준다").money);
        assert!(about("깎아내리지 말고 만 원 깎아 준다").money);
    }
}

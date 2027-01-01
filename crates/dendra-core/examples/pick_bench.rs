use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::Instant;

use dendra_core::personal::company::Rule;
use dendra_core::personal::pick::{MATCH, Query};
use dendra_core::personal::{done, facts, index, rules_note, suspect, weight};
use serde_json::Value;

mod kb_files;
use kb_files::*;

const TYPES: [&str; 5] = ["same", "other_words", "linked", "changed", "absent"];

#[derive(Default)]
struct Row {
    by: BTreeMap<String, (usize, usize, usize, usize, usize)>,
    chars: usize,
    max: usize,
    ms: f64,
    n: usize,
}

impl Row {
    fn add(
        &mut self,
        q: &Value,
        newer: &HashMap<String, String>,
        ids: &[String],
        chars: usize,
        ms: f64,
    ) {
        let have: HashSet<&String> = ids.iter().collect();
        let (need, bad) = (list(q, "need"), list(q, "bad"));
        let t = self.by.entry(s(q, "type")).or_default();
        t.0 += 1;
        t.1 += usize::from(!need.is_empty() && need.iter().all(|x| have.contains(x)));
        t.2 += usize::from(need.iter().any(|x| have.contains(x)));
        t.3 += usize::from(
            bad.iter()
                .any(|x| have.contains(x) && newer.get(x).is_none_or(|n| !have.contains(n))),
        );
        t.4 += ids.len();
        self.chars += chars;
        self.max = self.max.max(chars);
        self.ms += ms;
        self.n += 1;
    }

    fn print(&self, name: &str) {
        let pct = |a: usize, n: usize| (a * 100 + n / 2).checked_div(n).unwrap_or(0);
        let mut out = format!("| {name} |");
        for k in TYPES {
            let t = self.by.get(k).copied().unwrap_or_default();
            if k == "absent" {
                out.push_str(&format!(" {:.1} |", t.4 as f64 / t.0.max(1) as f64));
            } else {
                out.push_str(&format!(" {}/{}", pct(t.1, t.0), pct(t.2, t.0)));
                if k == "changed" {
                    out.push_str(&format!("/{}", pct(t.3, t.0)));
                }
                out.push_str(" |");
            }
        }
        let n = self.n.max(1);
        println!(
            "{out} {} / {} | {:.1} |",
            self.chars / n,
            self.max,
            self.ms / n as f64
        );
    }
}

fn old_start(items: &[Value], q: &Value) -> (Vec<String>, usize) {
    let mut sorted: Vec<&Value> = items.iter().collect();
    sorted.sort_by_key(|v| (s(v, "date"), s(v, "id")));
    let text = |kind: &str| -> String {
        sorted
            .iter()
            .filter(|v| s(v, "kind") == kind)
            .map(|v| format!("- {}: {}\n", s(v, "id"), s(v, "text")))
            .collect()
    };
    let service = s(q, "service");
    let same =
        |v: &Value| service.is_empty() || s(v, "service").is_empty() || s(v, "service") == service;
    let mut job = Query::default();
    job.add_message(&s(q, "ask"));
    let finished: Vec<done::Finished> = sorted
        .iter()
        .rev()
        .filter(|v| s(v, "kind") == "done" && same(v))
        .map(|v| finished_of(v))
        .collect();
    let titles: Vec<String> = finished
        .iter()
        .map(|f| format!("{} {}", f.title, f.result.as_deref().unwrap_or_default()))
        .collect();
    let score = job.scores(&titles);
    let mut at: Vec<usize> = (0..finished.len()).collect();
    at.sort_by_key(|i| score[*i] < MATCH);
    at.truncate(done::NOTE_CARDS);
    let given: Vec<done::Finished> = at.into_iter().map(|i| finished[i].clone()).collect();
    let mut all = facts::note_for(L, &text("fact"), &job).text;
    all.push_str(&facts::tried_note_for(L, &text("lesson"), &job).text);
    all.push_str(&done::note(L, &given));
    let mut ids: Vec<String> = all.lines().filter_map(old_id).collect();
    let scope = rules_note::Scope::Cards(
        Some(service)
            .filter(|v| !v.is_empty())
            .into_iter()
            .collect(),
    );
    let mut chars = all.chars().count();
    for v in sorted.iter().filter(|v| s(v, "kind") == "rule") {
        if rules_note::covers(&scope, &rule_path(&s(v, "service"))) {
            ids.push(s(v, "id"));
            chars += s(v, "id").len() + s(v, "text").chars().count() + 5;
        }
    }
    (ids, chars)
}

fn finished_of(v: &Value) -> done::Finished {
    done::Finished {
        number: s(v, "id")[1..].parse().unwrap_or(0),
        result: Some(s(v, "text")),
        date: s(v, "date"),
        ..Default::default()
    }
}

fn rule_path(service: &str) -> String {
    if service.is_empty() {
        "company/rules/work.md".to_string()
    } else {
        format!("services/{service}/done.md")
    }
}

fn old_id(line: &str) -> Option<String> {
    let line = line.strip_prefix("- ")?;
    if let Some(id) = id_of(line.split(' ').next().unwrap_or_default()) {
        return Some(id);
    }
    line.split_whitespace()
        .take(2)
        .find_map(|w| w.parse::<u32>().ok())
        .map(|n| format!("k{n:04}"))
}

fn new_start(x: &index::Index, rules: &[Rule], items: &[Value], q: &Value) -> (Vec<String>, usize) {
    let service = s(q, "service");
    let scope = rules_note::Scope::Cards(
        Some(service.clone())
            .filter(|v| !v.is_empty())
            .into_iter()
            .collect(),
    );
    let covered: Vec<Rule> = rules
        .iter()
        .filter(|r| rules_note::covers(&scope, &r.path))
        .cloned()
        .collect();
    let (loaded, rest) = index::split_rules(covered);
    let mut ids: Vec<String> = Vec::new();
    let mut chars = 0;
    for r in &loaded {
        ids.extend(r.body.lines().filter_map(id_of));
        chars += r.body.chars().count();
    }
    let pool = index::Scope {
        service: Some(service).filter(|v| !v.is_empty()),
        rules: Some(rest.into_iter().map(|r| r.path).collect()),
        ..Default::default()
    };
    let mut job = Query::default();
    job.add_message(&s(q, "ask"));
    let start = x.start(L, &job, &pool);
    let given: Vec<done::Finished> = items
        .iter()
        .filter(|v| s(v, "kind") == "done")
        .map(finished_of)
        .filter(|f| start.done.contains(&f.number))
        .collect();
    let finished = done::note(L, &given);
    for part in [&start.book.text, &start.tried.text, &start.more] {
        ids.extend(
            part.lines()
                .filter(|l| l.starts_with("- "))
                .filter_map(id_of),
        );
        chars += part.chars().count();
    }
    ids.extend(start.done.iter().map(|n| format!("k{n:04}")));
    chars += finished.chars().count() + start.toc.chars().count();
    (ids, chars)
}

fn compare(dir: &str, para: &str) {
    let items = jsonl(&format!("{dir}/kb-3000.jsonl"));
    let qs = jsonl(&format!("{dir}/questions.jsonl"));
    let para = words_file(para);
    let newer: HashMap<String, String> = items
        .iter()
        .filter(|v| !s(v, "supersedes").is_empty())
        .map(|v| (s(v, "supersedes"), s(v, "id")))
        .collect();
    let (files, rules) = files_of(&items, &HashMap::new());
    let x = index::build(L, &files, &rules);
    let ruled: usize = rules.iter().map(|r| r.body.chars().count()).sum();
    println!(
        "지식 {}개, 물음 {}개, 바꿔 묻기 {}개, 규칙 {ruled}자, 색인 {}항목",
        items.len(),
        qs.len(),
        para.len(),
        x.items.len()
    );
    println!(
        "| 방식 | same 모두/하나 | other_words | linked | changed 모두/하나/옛값만 | absent 개수 | 글자 평균/최대 | ms |"
    );
    println!("|---|---|---|---|---|---|---|---|");
    let names = [
        "옛 방식(시작 싣기+규칙 전부)",
        "새 시작 싣기(지시문 규칙 포함)",
        "새 찾기(물음 그대로)",
        "새 찾기(바꿔 묻기 셋)",
        "새 시작+찾기(물음 그대로)",
        "새 시작+찾기(바꿔 묻기 셋)",
    ];
    let mut rows: Vec<Row> = names.iter().map(|_| Row::default()).collect();
    let mut why: BTreeMap<(String, &str), usize> = BTreeMap::new();
    for q in &qs {
        let ask = s(q, "ask");
        let mut words = vec![ask.clone()];
        words.extend(para.get(&s(q, "id")).into_iter().flatten().cloned());
        let t = Instant::now();
        let old = old_start(&items, q);
        rows[0].add(q, &newer, &old.0, old.1, t.elapsed().as_secs_f64() * 1000.0);
        let t = Instant::now();
        let start = new_start(&x, &rules, &items, q);
        let start_ms = t.elapsed().as_secs_f64() * 1000.0;
        rows[1].add(q, &newer, &start.0, start.1, start_ms);
        for (n, phrases) in [(0, &words[..1]), (1, &words[..])] {
            let t = Instant::now();
            let lines = x.find(L, phrases);
            let ms = t.elapsed().as_secs_f64() * 1000.0;
            let mut ids: Vec<String> = lines
                .iter()
                .filter(|l| l.starts_with("- "))
                .filter_map(|l| id_of(l))
                .collect();
            let chars = lines.iter().map(|l| l.chars().count() + 1).sum::<usize>();
            rows[2 + n].add(q, &newer, &ids, chars, ms);
            ids.extend(start.0.iter().cloned());
            ids.sort();
            ids.dedup();
            rows[4 + n].add(q, &newer, &ids, chars + start.1, start_ms + ms);
            if n == 0 {
                continue;
            }
            let need = list(q, "need");
            let queries: Vec<Query> = phrases.iter().map(|w| Query::words(w)).collect();
            let ranked = x.rank(&queries, &index::Scope::default());
            for id in need.iter().filter(|id| !ids.contains(id)) {
                let at = ranked.iter().position(|i| item_id(&x.items[*i]) == *id);
                let linked = items.iter().any(|v| {
                    need.contains(&s(v, "id"))
                        && (list(v, "links").contains(id)
                            || (s(v, "id") == *id
                                && need.iter().any(|n| list(v, "links").contains(n))))
                });
                let reason = match at {
                    None if linked => "겹치는 낱말 없음(자료에 이어짐은 적힘)",
                    None => "겹치는 낱말 없음(이어짐도 안 적힘)",
                    Some(n) if n >= index::FIND_LINES && linked => "20줄 밖(자료에 이어짐은 적힘)",
                    Some(n) if n >= index::FIND_LINES => "20줄 밖(이어짐도 안 적힘)",
                    Some(_) => "20위 안인데 이어진 줄에 밀림",
                };
                *why.entry((s(q, "type"), reason)).or_default() += 1;
            }
            if list(q, "bad")
                .iter()
                .any(|b| ids.contains(b) && newer.get(b).is_none_or(|n| !ids.contains(n)))
            {
                *why.entry((s(q, "type"), "옛 값만 꺼냄")).or_default() += 1;
            }
        }
    }
    for (name, row) in names.iter().zip(&rows) {
        row.print(name);
    }
    println!("\n못 꺼낸 것(새 시작+찾기 셋, 필요한 항목 수):");
    for ((kind, reason), n) in why {
        println!("| {kind} | {reason} | {n} |");
    }
}

fn shuffle<T>(v: &mut [T], mut seed: u64) {
    for i in (1..v.len()).rev() {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
        v.swap(i, (seed >> 33) as usize % (i + 1));
    }
}

fn bare(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let id = rest.starts_with('k')
            && rest
                .get(1..5)
                .is_some_and(|d| d.bytes().all(|b| b.is_ascii_digit()));
        if id {
            rest = rest[5..].strip_prefix(": ").unwrap_or(&rest[5..]);
        } else {
            out.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    out
}

struct Ask {
    truth: &'static str,
    old: (String, String),
    new: (String, String),
    ordered: bool,
}

fn ask_of(x: &index::Index, truth: &'static str, old: usize, new: usize, ordered: bool) -> Ask {
    let of = |i: usize| (bare(&x.items[i].text), bare(&x.items[i].path));
    Ask {
        truth,
        old: of(old),
        new: of(new),
        ordered,
    }
}

fn write(out: &str, name: &str, asks: &[Ask], per: usize) {
    let mut key = String::new();
    for (k, chunk) in asks.chunks(per).enumerate() {
        let rows: Vec<_> = chunk
            .iter()
            .map(|a| {
                (
                    a.old.0.as_str(),
                    a.old.1.as_str(),
                    a.new.0.as_str(),
                    a.new.1.as_str(),
                    a.ordered,
                )
            })
            .collect();
        let text = format!(
            "당신은 이 회사의 지식을 돌보는 폴폴입니다. 이 세션은 Dendra가 연 정리 세션이고 도구가 없습니다. 읽을 것은 \
             Dendra가 아래에 넣었습니다. 사람에게 묻지 말고 이 응답에서 끝내십시오.\n{}\n응답 맨 끝에 아래 꼴의 블록을 \
             꼭 하나 넣으십시오. 블록 안은 JSON이어야 합니다.\n```dendra-curator\n{{\"summary\": \"<한 줄>\", \"actions\": [...]}}\n```\n",
            suspect::note(L, &rows)
        );
        std::fs::write(format!("{out}/{name}-{k}.txt"), text).unwrap();
        for (n, a) in chunk.iter().enumerate() {
            key.push_str(&format!(
                "{}\n",
                serde_json::json!({"batch": k, "n": n + 1, "truth": a.truth, "old": a.old.0, "new": a.new.0})
            ));
        }
    }
    std::fs::write(format!("{out}/{name}.key"), key).unwrap();
}

fn pairs(path: &str) {
    let mut items = jsonl(path);
    let all: Vec<(String, String)> = items
        .iter()
        .filter(|v| !s(v, "supersedes").is_empty())
        .map(|v| (s(v, "supersedes"), s(v, "id")))
        .collect();
    for v in &mut items {
        v["supersedes"] = Value::String(String::new());
    }
    let (files, rules) = files_of(&items, &HashMap::new());
    let x = index::build(L, &files, &rules);
    let at: HashMap<String, usize> = (0..x.items.len())
        .map(|i| (item_id(&x.items[i]), i))
        .collect();
    let (mut n, mut found, mut ms) = (0, 0, 0.0);
    for (old, new) in &all {
        let (Some(o), Some(i)) = (at.get(old), at.get(new)) else {
            continue;
        };
        let t = Instant::now();
        let got = x.similar(*i, suspect::SIMILAR);
        ms += t.elapsed().as_secs_f64() * 1000.0;
        n += 1;
        found += usize::from(got.contains(o));
    }
    println!(
        "쌍 {n}, 후보 셋 안에 옛 줄 {found}, 한 줄에 {:.1}ms",
        ms / n as f64
    );
}

fn left(repos: &[String]) {
    for repo in repos {
        let x = index::of(std::path::Path::new(repo)).expect("색인");
        let all: Vec<usize> = (0..x.items.len())
            .filter(|i| suspect::comparable(x.items[*i].kind) && x.current(*i))
            .collect();
        let told: Vec<usize> = all
            .iter()
            .copied()
            .filter(|i| !suspect::left_values(&x.items[*i].text).is_empty())
            .collect();
        println!("== 견주는 줄 {}, 옛 값을 말한 줄 {}", all.len(), told.len());
        for i in told {
            let text = &x.items[i].text;
            println!(
                "새 {:?} {}",
                suspect::left_values(text),
                text.chars().take(170).collect::<String>()
            );
            for j in x.similar(i, suspect::SIMILAR) {
                let y = &x.items[j].text;
                let mark = suspect::left_values(text)
                    .iter()
                    .any(|v| suspect::holds(y, v));
                println!(
                    "   {} {}",
                    if mark { "*" } else { "-" },
                    y.chars().take(130).collect::<String>()
                );
            }
        }
    }
}

fn care(args: &[String]) {
    let (kb, kb2, out) = (&args[0], &args[1], &args[2]);
    let mut changed: Vec<Ask> = Vec::new();
    let mut others: Vec<Ask> = Vec::new();
    for (name, path, sample) in [
        ("kb2(맞춰 고친 자료)", format!("{kb2}/kb-3000.jsonl"), 0),
        ("kb(처음 보는 자료)", format!("{kb}/kb-5000.jsonl"), 60),
    ] {
        let mut items = jsonl(&path);
        let mut pairs: Vec<(String, String)> = if sample == 0 {
            let text = std::fs::read_to_string(format!("{kb2}/changed_hidden.json")).unwrap();
            serde_json::from_str::<Vec<Value>>(&text)
                .unwrap()
                .iter()
                .map(|h| (s(h, "old"), s(h, "new")))
                .collect()
        } else {
            let mut all: Vec<(String, String)> = items
                .iter()
                .filter(|v| !s(v, "supersedes").is_empty())
                .map(|v| (s(v, "supersedes"), s(v, "id")))
                .collect();
            println!("{name}: 바뀐 쌍 모두 {}", all.len());
            shuffle(&mut all, 155);
            all.truncate(sample);
            all
        };
        let related: HashSet<(String, String)> = items
            .iter()
            .map(|v| (s(v, "supersedes"), s(v, "id")))
            .chain(pairs.iter().cloned())
            .collect();
        for v in &mut items {
            v["supersedes"] = Value::String(String::new());
        }
        let (files, rules) = files_of(&items, &HashMap::new());
        let t = Instant::now();
        let x = index::build(L, &files, &rules);
        let at: HashMap<String, usize> = (0..x.items.len())
            .map(|i| (item_id(&x.items[i]), i))
            .collect();
        let (mut found, mut comparable, mut found_c, mut same_value) = (0, 0, 0, 0);
        pairs.retain(|(o, n)| at.contains_key(o) && at.contains_key(n));
        for (o, n) in &pairs {
            let (o, n) = (at[o], at[n]);
            let got = x.similar(n, suspect::SIMILAR);
            let both = suspect::comparable(x.items[o].kind) && suspect::comparable(x.items[n].kind);
            comparable += usize::from(both);
            let hit = got.contains(&o) || x.similar(o, suspect::SIMILAR).contains(&n);
            found += usize::from(got.contains(&o));
            found_c += usize::from(hit && both);
            same_value += usize::from(suspect::value(&x.items[o]) == suspect::value(&x.items[n]));
            changed.push(ask_of(&x, "changed", o, n, true));
            let _ = same_value;
            for j in got {
                let (a, b) = (item_id(&x.items[j]), item_id(&x.items[n]));
                if j != o
                    && !related.contains(&(a.clone(), b.clone()))
                    && !related.contains(&(b, a))
                {
                    others.push(ask_of(&x, "other", j, n, true));
                }
            }
        }
        println!(
            "{name}: 쌍 {}, 새 줄의 후보 셋 안에 옛 줄 {found}, 견주는 갈래끼리 {comparable} 가운데 어느 쪽에서든 {found_c}, 만들고 찾기 {:.0}ms",
            pairs.len(),
            t.elapsed().as_secs_f64() * 1000.0
        );
    }
    shuffle(&mut changed, 1);
    shuffle(&mut others, 2);
    changed.truncate(30);
    others.truncate(60);
    let mut judge: Vec<Ask> = changed.into_iter().chain(others).collect();
    shuffle(&mut judge, 3);
    write(out, "judge", &judge, 30);
    let mut all: Vec<Ask> = Vec::new();
    for repo in &args[3..] {
        let x = index::of(std::path::Path::new(repo)).unwrap();
        let mut seen = HashSet::new();
        let (mut lines, mut n) = (0, 0);
        for i in 0..x.items.len() {
            let y = &x.items[i];
            if !suspect::comparable(y.kind)
                || !x.current(i)
                || (y.kind == index::Kind::Rule && weight::from_template(&y.text))
            {
                continue;
            }
            lines += 1;
            for j in x.similar(i, suspect::SIMILAR) {
                if !seen.insert((i.min(j), i.max(j))) {
                    continue;
                }
                n += 1;
                let (a, b) = (&x.items[i], &x.items[j]);
                let order = if a.path == b.path {
                    Some(j > i)
                } else if !a.date.is_empty() && !b.date.is_empty() && a.date != b.date {
                    Some(a.date < b.date)
                } else {
                    None
                };
                let (o, w) = if order == Some(false) { (j, i) } else { (i, j) };
                all.push(ask_of(&x, "?", o, w, order.is_some()));
            }
        }
        println!("{repo}: 볼 줄 {lines}, 후보 쌍 {n}");
    }
    shuffle(&mut all, 4);
    all.truncate(40);
    write(out, "company", &all, 40);
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let dir = args
        .iter()
        .position(|a| a == "--dir")
        .and_then(|i| args.get(i + 1))
        .cloned()
        .unwrap_or_else(|| "kb".to_string());
    if let Some(i) = args.iter().position(|a| a == "--pairs") {
        return pairs(&args[i + 1]);
    }
    if let Some(i) = args.iter().position(|a| a == "--left") {
        return left(&args[i + 1..]);
    }
    if let Some(i) = args.iter().position(|a| a == "--care") {
        return care(&args[i + 1..]);
    }
    if let Some(i) = args.iter().position(|a| a == "--repo") {
        println!(
            "| 저장소 | 수첩 | 해 본 일 | 끝낸 일 | 정한 것 | 하는 법 | 규칙 | 옛 값 | 뒤바뀜 표시 | 이어진 항목 | 이어짐 | 8자 미만 | 잘림 | 같은 글 | 만들기 ms |"
        );
        for repo in &args[i + 1..] {
            let t = Instant::now();
            let x = match index::of(std::path::Path::new(repo)) {
                Ok(x) => x,
                Err(e) => {
                    println!("{repo}: {e}");
                    continue;
                }
            };
            let ms = t.elapsed().as_millis();
            let mut n = [0usize; 6];
            for item in &x.items {
                n[item.kind as usize] += 1;
            }
            let short = x
                .items
                .iter()
                .filter(|i| i.text.chars().count() < 8)
                .count();
            let cut = x.items.iter().filter(|i| i.text.ends_with('…')).count();
            let texts: HashSet<&str> = x.items.iter().map(|i| i.text.as_str()).collect();
            println!(
                "| {repo} | {} | {} | {ms} |",
                n.map(|v| v.to_string()).join(" | "),
                x.shape()
                    .into_iter()
                    .chain([short, cut, x.items.len() - texts.len()])
                    .map(|v| v.to_string())
                    .collect::<Vec<_>>()
                    .join(" | ")
            );
        }
        return;
    }
    if let Some(para) = args
        .iter()
        .position(|a| a == "--compare")
        .and_then(|i| args.get(i + 1))
    {
        compare(&dir, para);
        return;
    }
    let miss = args.iter().any(|a| a == "--miss");
    let qs = jsonl(&format!("{dir}/questions.jsonl"));
    let alias = words_file(&format!("{dir}/alias.jsonl"));
    let para = words_file(&format!("{dir}/para-questions.jsonl"));
    println!(
        "물음 {}개, 다른 말 {}항목, 바꿔 묻기 {}개, 시작 싣기 {}자(차례 {}자 따로)",
        qs.len(),
        alias.len(),
        para.len(),
        index::BUDGET - index::TOC_MAX,
        index::TOC_MAX
    );
    for size in [100, 1000, 5000] {
        let items = jsonl(&format!("{dir}/kb-{size}.jsonl"));
        let newer: HashMap<String, String> = items
            .iter()
            .filter(|v| !s(v, "supersedes").is_empty())
            .map(|v| (s(v, "supersedes"), s(v, "id")))
            .collect();
        println!("\n## 지식 {size}개\n");
        println!(
            "| 방식 | same 모두/하나 | other_words | linked | changed 모두/하나/옛값만 | absent 개수 | 글자 평균/최대 | ms |"
        );
        println!("|---|---|---|---|---|---|---|---|");
        for (label, with_alias) in [("", false), (" + 다른 말", true)] {
            let empty = HashMap::new();
            let (files, rules) = files_of(&items, if with_alias { &alias } else { &empty });
            let t = Instant::now();
            let x = index::build(L, &files, &rules);
            let build = t.elapsed().as_secs_f64() * 1000.0;
            for sr in [true, false] {
                let sr_name = if sr { "" } else { ", service 안 씀" };
                let mut rows = [Row::default(), Row::default(), Row::default()];
                for q in qs
                    .iter()
                    .filter(|q| size != 100 || q["in100"] == Value::Bool(true))
                {
                    let ask = s(q, "ask");
                    let scope = index::Scope {
                        service: Some(s(q, "service")).filter(|v| sr && !v.is_empty()),
                        ..Default::default()
                    };
                    let mut job = Query::default();
                    job.add_message(&ask);
                    let t = Instant::now();
                    let picked = x.pick(&job, &scope, index::BUDGET - index::TOC_MAX);
                    let toc = x.toc(L, &job, &scope, &picked.iter().copied().collect());
                    let ms = t.elapsed().as_secs_f64() * 1000.0;
                    let ids: Vec<String> = picked.iter().map(|i| item_id(&x.items[*i])).collect();
                    let chars = picked.iter().map(|i| x.items[*i].size()).sum::<usize>()
                        + toc.chars().count();
                    rows[0].add(q, &newer, &ids, chars, ms);
                    if miss && size == 5000 && with_alias && sr {
                        for n in list(q, "need").iter().filter(|n| !ids.contains(n)) {
                            println!("빠짐 {} {ask} | {n}", s(q, "id"));
                        }
                    }
                    let mut words = vec![ask.clone()];
                    for (slot, more) in [(1, false), (2, true)] {
                        if more {
                            words.extend(para.get(&s(q, "id")).into_iter().flatten().cloned());
                        }
                        let t = Instant::now();
                        let lines = x.find(L, &words);
                        let ms = t.elapsed().as_secs_f64() * 1000.0;
                        let ids: Vec<String> = lines
                            .iter()
                            .filter(|l| l.starts_with("- "))
                            .filter_map(|l| id_of(l))
                            .collect();
                        let chars = lines.iter().map(|l| l.chars().count() + 1).sum();
                        rows[slot].add(q, &newer, &ids, chars, ms);
                    }
                }
                rows[0].print(&format!("시작 싣기{label}{sr_name}"));
                if sr {
                    rows[1].print(&format!("찾기(물음 그대로){label}"));
                    rows[2].print(&format!("찾기(바꿔 묻기 셋){label}"));
                }
            }
            println!("<!-- 색인 {}항목, 만들기 {build:.0}ms -->", x.items.len());
        }
    }
}

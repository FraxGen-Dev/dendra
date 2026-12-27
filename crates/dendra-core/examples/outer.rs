use std::alloc::{GlobalAlloc, Layout, System};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
use std::time::Instant;

use dendra_core::personal::index::{self, Outer, Scope};
use dendra_core::personal::pick::Query;

mod kb_files;
use kb_files::*;

const START: usize = index::BUDGET - index::TOC_MAX;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let get = |name: &str| {
        let at = args.iter().position(|a| a == name)?;
        args.get(at + 1).cloned()
    };
    let items = jsonl(&get("--kb").expect("--kb"));
    let asks = jsonl(&get("--asks").expect("--asks"));
    let para = get("--para").map(|p| words_file(&p)).unwrap_or_default();
    let alias = get("--alias").map(|p| words_file(&p)).unwrap_or_default();
    let (files, rules) = files_of(&items, &alias);
    if let Some(dir) = get("--out") {
        let bare = |text: &str| -> String {
            text.split_inclusive('\n')
                .map(|l| match l.find(": ") {
                    Some(at)
                        if l[..at]
                            .trim_start_matches("- ")
                            .trim_start_matches("description: ")
                            .strip_prefix('k')
                            .is_some_and(|n| {
                                !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())
                            }) =>
                    {
                        let head = l[..at].rfind('k').expect("번호");
                        format!("{}{}", &l[..head], &l[at + 2..])
                    }
                    _ => l.to_string(),
                })
                .collect()
        };
        let rules = rules
            .iter()
            .map(|r| (r.path.clone(), format!("# 규칙\n\n{}", r.body)));
        for (path, text) in files.iter().cloned().chain(rules) {
            let to = std::path::Path::new(&dir).join(&path);
            std::fs::create_dir_all(to.parent().expect("폴더")).expect("폴더");
            std::fs::write(&to, bare(&text)).expect("파일");
        }
        return println!("{dir}: 파일 {}", files.len());
    }
    if args.iter().any(|a| a == "--time") {
        return time(&files, &rules, &asks);
    }
    let mut x = index::build(L, &files, &rules);
    let ids: Vec<String> = x.items.iter().map(item_id).collect();
    for (item, id) in x.items.iter_mut().zip(&ids) {
        let cut = match item.card {
            Some(_) => " ".to_string(),
            None => format!("{id}: "),
        };
        if let Some((_, bare)) = item.text.split_once(&cut) {
            item.text = bare.trim_start_matches(": ").to_string();
        }
    }
    let at: HashMap<&str, usize> = ids.iter().enumerate().map(|(i, d)| (&d[..], i)).collect();
    type Ranks = HashMap<String, [Vec<usize>; 2]>;
    let mut lists: Vec<(String, Ranks)> = Vec::new();
    for part in get("--lists").unwrap_or_default().split(',') {
        let Some((name, path)) = part.split_once('=') else {
            continue;
        };
        let mut unknown = 0;
        let mut ranks = Ranks::new();
        for v in jsonl(path) {
            let side = |key: &str| {
                let all = list(&v, if v.get("ids").is_some() { "ids" } else { key });
                let known: Vec<usize> =
                    all.iter().filter_map(|i| at.get(&i[..]).copied()).collect();
                (all.len() - known.len(), known)
            };
            let (start, find) = (side("start"), side("find"));
            unknown += start.0 + find.0;
            ranks.insert(s(&v, "id"), [start.1, find.1]);
        }
        println!("목록 {name}: 물음 {}, 모르는 번호 {unknown}", ranks.len());
        lists.push((name.to_string(), ranks));
    }
    let query = |ask: &str| {
        let mut q = Query::default();
        q.add_message(ask);
        q
    };
    let rule = |id: &String| {
        at.get(&id[..])
            .is_some_and(|i| x.items[*i].kind == index::Kind::Rule)
    };
    let asks: Vec<(&serde_json::Value, HashSet<usize>)> = asks
        .iter()
        .filter_map(|q| {
            let need = list(q, "need");
            let left: Vec<&String> = need.iter().filter(|n| !rule(n)).collect();
            let need = left
                .iter()
                .map(|n| at.get(&n[..]).copied().unwrap_or(usize::MAX));
            (!left.is_empty()).then(|| (q, need.collect()))
        })
        .collect();
    if let Some(path) = get("--meant") {
        let mut out = String::new();
        for (q, _) in &asks {
            let id = s(q, "id");
            let scope = |service: String| Scope {
                service: Some(service).filter(|v| !v.is_empty()),
                ..Default::default()
            };
            let mut words = vec![s(q, "ask")];
            words.extend(para.get(&id).into_iter().flatten().cloned());
            let phrases: Vec<Query> = words.iter().map(|w| Query::words(w)).collect();
            let named = |v: Vec<usize>| v.into_iter().map(|i| &ids[i][..]).collect::<Vec<_>>();
            let start = named(x.by_meaning(&[query(&words[0])], &scope(s(q, "service"))));
            let find = named(x.by_meaning(&phrases, &scope(String::new())));
            let line = serde_json::json!({ "id": id, "start": start, "find": find });
            out.push_str(&format!("{line}\n"));
        }
        std::fs::write(&path, out).unwrap_or_else(|e| panic!("{path}: {e}"));
        let kb: String = x
            .items
            .iter()
            .zip(&ids)
            .map(|(i, id)| {
                serde_json::json!({ "id": id, "text": i.text, "service": i.service }).to_string()
                    + "\n"
            })
            .collect();
        std::fs::write(format!("{path}.kb"), kb).unwrap_or_else(|e| panic!("{path}.kb: {e}"));
    }
    let parts = args.iter().any(|a| a == "--parts");
    let whole: usize = get("--whole").map_or(1, |w| w.parse().expect("--whole"));
    let commas: usize = get("--commas").map_or(0, |w| w.parse().expect("--commas"));
    let least: usize = get("--least").map_or(2, |w| w.parse().expect("--least"));
    let fair = args.iter().any(|a| a == "--fair");
    let chars = |v: &[usize]| {
        v.iter()
            .map(|i| x.items[*i].text.chars().count() + 3)
            .sum::<usize>()
    };
    let loaded = std::cell::RefCell::new(Vec::new());
    let run = |use_lists: &[usize], weight: f32, hold: usize, product: bool| -> Vec<[bool; 3]> {
        loaded.borrow_mut().clear();
        asks.iter()
            .map(|(q, need)| {
                let id = s(q, "id");
                let scope = |service: String| Scope {
                    service: Some(service).filter(|v| !v.is_empty()),
                    rules: Some(HashSet::new()),
                    ..Default::default()
                };
                let mut words = vec![s(q, "ask")];
                words.extend(para.get(&id).into_iter().flatten().cloned());
                let mut got: [HashSet<usize>; 2] = Default::default();
                for (side, got) in got.iter_mut().enumerate() {
                    let outer: Vec<&[usize]> = use_lists
                        .iter()
                        .filter_map(|n| lists[*n].1.get(&id).map(|r| &r[side][..]))
                        .collect();
                    let outer = Outer {
                        lists: &outer,
                        weight,
                        hold,
                    };
                    if side == 0 {
                        let scope = scope(s(q, "service"));
                        let job = query(&words[0]);
                        let picked = if product && parts {
                            shared(&x, &words[0], &scope, whole, least, commas)
                        } else if product {
                            x.pick(&job, &scope, START)
                        } else if fair {
                            let mut left = chars(&x.pick(&job, &scope, START));
                            let mut all = x.pick_with(&job, &outer, &scope, START);
                            all.retain(|i| {
                                let one = chars(&[*i]);
                                let fits = one <= left;
                                left -= if fits { one } else { 0 };
                                fits
                            });
                            all
                        } else {
                            x.pick_with(&job, &outer, &scope, START)
                        };
                        loaded.borrow_mut().push((picked.len(), chars(&picked)));
                        got.extend(picked);
                    } else {
                        let scope = scope(String::new());
                        let words: Vec<Query> = words.iter().map(|w| Query::words(w)).collect();
                        let ranked = if product {
                            x.rank(&words, &scope)
                        } else {
                            x.rank_with(&words, &outer, &scope)
                        };
                        let ranked = x.follow(&ranked, &scope);
                        got.extend(ranked.into_iter().take(index::find_lines(words.len())));
                    }
                }
                let both: HashSet<usize> = got[0].union(&got[1]).copied().collect();
                [&got[0], &got[1], &both].map(|g| need.is_subset(g))
            })
            .collect()
    };
    if parts {
        let one = run(&[], 0.0, 0, true);
        let miss =
            |n: usize| 100.0 * one.iter().filter(|r| !r[n]).count() as f64 / one.len() as f64;
        let v = loaded.borrow();
        let size: usize = v.iter().map(|x| x.1).sum::<usize>() / v.len().max(1);
        println!(
            "문장마다(통째 {whole}): 시작 {:.1} 찾기 {:.1} 둘 {:.1} | {size}자",
            miss(0),
            miss(1),
            miss(2)
        );
        return;
    }
    if args.iter().any(|a| a == "--shown") {
        let mut miss = [[0usize; 2]; 3];
        let (mut took, mut size) = (0.0, [0usize; 3]);
        for (q, need) in &asks {
            let mut words = vec![s(q, "ask")];
            words.extend(para.get(&s(q, "id")).into_iter().flatten().cloned());
            let words: Vec<Query> = words.iter().map(|w| Query::words(w)).collect();
            let scope = |v: String| Scope {
                service: Some(v).filter(|v| !v.is_empty()),
                rules: Some(HashSet::new()),
                ..Default::default()
            };
            let all = scope(String::new());
            let hits = x.follow(&x.rank(&words, &all), &all);
            let start = x.pick(&query(&s(q, "ask")), &scope(s(q, "service")), START);
            let n = index::find_lines(words.len());
            let at = Instant::now();
            let shown = x.shown(&hits, n);
            took += at.elapsed().as_secs_f64() * 1000.0;
            let first = |n: usize| hits.iter().copied().take(n).collect::<Vec<_>>();
            for (k, v) in [first(n), first(n + 8), shown].into_iter().enumerate() {
                size[k] += chars(&v);
                miss[k][0] += usize::from(!need.iter().all(|i| v.contains(i)));
                let both = need.iter().all(|i| v.contains(i) || start.contains(i));
                miss[k][1] += usize::from(!both);
            }
        }
        for (k, name) in ["그대로", "8줄 더", "제품"].into_iter().enumerate() {
            println!(
                "{name}: {}개 가운데 찾기 놓침 {}, 시작 + 찾기 놓침 {}, 한 번에 {}자",
                asks.len(),
                miss[k][0],
                miss[k][1],
                size[k] / asks.len().max(1)
            );
        }
        println!("더 고르는 시간 {:.2}ms", took / asks.len().max(1) as f64);
        return;
    }
    if let Some(path) = get("--picked") {
        let out: String = asks
            .iter()
            .map(|(q, _)| {
                let scope = Scope {
                    service: Some(s(q, "service")).filter(|v| !v.is_empty()),
                    rules: Some(HashSet::new()),
                    ..Default::default()
                };
                let start: Vec<&str> = x
                    .pick(&query(&s(q, "ask")), &scope, START)
                    .iter()
                    .map(|i| &ids[*i][..])
                    .collect();
                serde_json::json!({ "id": s(q, "id"), "start": start }).to_string() + "\n"
            })
            .collect();
        return std::fs::write(&path, out).expect("--picked");
    }
    let miss = |v: &[[bool; 3]], n: usize| {
        100.0 * v.iter().filter(|r| !r[n]).count() as f64 / v.len().max(1) as f64
    };
    let mean = || {
        let v = loaded.borrow();
        let n = v.len().max(1);
        let (a, b) = v.iter().fold((0, 0), |(a, b), (x, y)| (a + x, b + y));
        format!("시작에 {}줄 {}자", a / n, b / n)
    };
    let base = run(&[], 0.0, 0, false);
    println!("물음 {}개. 놓침 % (나아짐/나빠짐)", asks.len());
    println!(
        "| 목록 | 무게 | 지킴 | 시작 {START}자 | 찾기 {}줄 | 시작 + 찾기 | 시작에서 바뀐 갈래 | 시작 + 찾기에서 바뀐 갈래 |\n|---|---|---|---|---|---|---|---|",
        index::FIND_LINES
    );
    let own: Vec<String> = (0..3).map(|n| format!("{:.1}", miss(&base, n))).collect();
    println!("| 글자만 | | | {} | | |", own.join(" | "));
    let product = run(&[], 0.0, 0, true);
    let cells: Vec<String> = (0..3)
        .map(|n| {
            let turned = |to: bool| {
                (0..product.len())
                    .filter(|i| product[*i][n] == to && base[*i][n] != to)
                    .count()
            };
            let (up, down) = (turned(true), turned(false));
            format!("{:.1} ({up}/{down})", miss(&product, n))
        })
        .collect();
    println!("| 제품 + 뜻 | | | {} | {} | |", cells.join(" | "), mean());
    let tries: Vec<(f32, usize)> = get("--tries")
        .unwrap_or_else(|| "0.25:3,0.5:3,0.25:0,0.5:0".into())
        .split(',')
        .map(|t| {
            let (w, h) = t.split_once(':').expect("무게:지킴");
            (w.parse().expect("무게"), h.parse().expect("지킴"))
        })
        .collect();
    let mut combos: Vec<Vec<usize>> = (0..lists.len()).map(|n| vec![n]).collect();
    if lists.len() > 1 {
        combos.push((0..lists.len()).collect());
    }
    for combo in combos {
        for (weight, hold) in tries.iter().copied() {
            let got = run(&combo, weight, hold, false);
            let turned = |n: usize, to: bool| {
                (0..got.len())
                    .filter(|i| got[*i][n] == to && base[*i][n] != to)
                    .collect::<Vec<usize>>()
            };
            let cells: Vec<String> = (0..3)
                .map(|n| {
                    let (up, down) = (turned(n, true).len(), turned(n, false).len());
                    format!("{:.1} ({up}/{down})", miss(&got, n))
                })
                .collect();
            let kinds = |n: usize| {
                let mut kinds: BTreeMap<String, [usize; 2]> = BTreeMap::new();
                for (side, to) in [(0, true), (1, false)] {
                    for i in turned(n, to) {
                        kinds.entry(s(asks[i].0, "type")).or_default()[side] += 1;
                    }
                }
                let kinds: Vec<String> = kinds
                    .iter()
                    .map(|(k, [a, b])| format!("{k} {a}/{b}"))
                    .collect();
                kinds.join(", ")
            };
            let names: Vec<&str> = combo.iter().map(|n| &lists[*n].0[..]).collect();
            println!("{}", mean());
            println!(
                "| {} | {weight} | {hold} | {} | {} | {} |",
                names.join("+"),
                cells.join(" | "),
                kinds(0),
                kinds(2)
            );
        }
    }
}

fn time(
    files: &[(String, String)],
    rules: &[dendra_core::personal::company::Rule],
    asks: &[serde_json::Value],
) {
    let ms = |at: Instant| at.elapsed().as_secs_f64() * 1000.0;
    let mb = |n: &AtomicUsize| n.load(SeqCst) as f64 / 1e6;
    let empty = mb(&LIVE);
    let at = Instant::now();
    let x = index::build(L, files, rules);
    let built = ms(at);
    let index_mb = mb(&LIVE) - empty;
    let scope = Scope {
        rules: Some(HashSet::new()),
        ..Default::default()
    };
    let jobs: Vec<Query> = asks
        .iter()
        .take(21)
        .map(|q| {
            let mut job = Query::default();
            job.add_message(&s(q, "ask"));
            job
        })
        .collect();
    let median = |f: &dyn Fn(&Query)| {
        let mut v: Vec<f64> = jobs
            .iter()
            .map(|job| {
                let at = Instant::now();
                f(job);
                ms(at)
            })
            .collect();
        v.sort_by(f64::total_cmp);
        v[v.len() / 2]
    };
    let before = median(&|job| {
        x.pick_with(job, &Outer::default(), &scope, START);
    });
    let held = mb(&LIVE);
    PEAK.store(LIVE.load(SeqCst), SeqCst);
    let at = Instant::now();
    x.pick(&jobs[0], &scope, START);
    let first = ms(at);
    let (kept, peak) = (mb(&LIVE) - held, mb(&PEAK) - held);
    let after = median(&|job| {
        x.pick(job, &scope, START);
    });
    let start = median(&|job| {
        x.start(L, job, &scope);
    });
    println!(
        "항목 {}: 색인 {built:.0}ms {index_mb:.1}MB, 고르기 글자만 {before:.1}ms, 뜻까지 처음 {first:.0}ms, 다음부터 {after:.1}ms, \
         시작 싣기 {start:.1}ms, 뜻이 더 잡는 메모리 {kept:.1}MB(세는 동안 {peak:.1}MB)",
        x.items.len()
    );
}

struct Counted;
static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Counted {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let now = LIVE.fetch_add(layout.size(), SeqCst) + layout.size();
        PEAK.fetch_max(now, SeqCst);
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size(), SeqCst);
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static COUNTED: Counted = Counted;

fn shared(
    x: &index::Index,
    ask: &str,
    scope: &Scope,
    whole: usize,
    least: usize,
    commas: usize,
) -> Vec<usize> {
    let mut parts: Vec<String> = Vec::new();
    let marks = if commas > 0 { ".!?\n;,，" } else { ".!?\n;" };
    let short = if commas > 0 { commas } else { 12 };
    let joined = ask.replace(" 그리고 ", ", ").replace(" 참 ", ", ");
    let ask_parts = if commas > 0 { &joined[..] } else { ask };
    for p in ask_parts.split_inclusive(|c| marks.contains(c)) {
        match parts.last_mut() {
            Some(last) if last.trim().chars().count() < short => last.push_str(p),
            _ => parts.push(p.to_string()),
        }
    }
    let all = x.pick(&message(ask), scope, START);
    if parts.len() < least {
        return all;
    }
    let limit: usize = START;
    let mut lists: Vec<std::vec::IntoIter<usize>> = vec![all.into_iter()];
    lists.extend(
        parts
            .iter()
            .map(|p| x.pick(&message(p), scope, START).into_iter()),
    );
    let (mut used, mut got) = (0, Vec::new());
    loop {
        let before = got.len();
        let mut any = false;
        for (n, l) in lists.iter_mut().enumerate() {
            for i in l.by_ref().take(if n == 0 { whole } else { 1 }) {
                any = true;
                let size = x.items[i].size();
                if !got.contains(&i) && used + size <= limit {
                    used += size;
                    got.push(i);
                }
            }
        }
        if !any || (before == got.len() && used + 20 > limit) {
            return got;
        }
    }
}

fn message(ask: &str) -> Query {
    let mut q = Query::default();
    q.add_message(ask);
    q
}

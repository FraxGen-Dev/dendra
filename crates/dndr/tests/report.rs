#[path = "../../dendra-core/src/scratch.rs"]
mod scratch;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::Value;

struct Daemon(Child, PathBuf);

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
        dendra_core::ipc::remove_socket_file(&self.1);
    }
}

struct TempRoot(PathBuf);

impl Drop for TempRoot {
    fn drop(&mut self) {
        crate::scratch::clean(&self.0);
    }
}

fn temp_root(name: &str) -> TempRoot {
    let n = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    TempRoot(std::env::temp_dir().join(format!("dendra 시험 {name} {}-{n}", std::process::id())))
}

fn dndr(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_dndr"))
        .arg("--data-dir")
        .arg(dir)
        .arg("--no-start")
        .args(args)
        .output()
        .expect("dndr 실행")
}

fn ok(dir: &Path, args: &[&str]) -> String {
    let out = dndr(dir, args);
    assert!(
        out.status.success(),
        "dndr {args:?} 실패 {:?}: {}",
        out.status.code(),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).expect("UTF-8 출력")
}

fn json(dir: &Path, args: &[&str]) -> Value {
    serde_json::from_str(&ok(dir, args)).expect("JSON 출력")
}

fn start(dir: &Path, appdata: &Path) -> Daemon {
    let d = Daemon(
        Command::new(env!("CARGO_BIN_EXE_dndr"))
            .arg("--data-dir")
            .arg(dir)
            .args(["daemon", "run"])
            .env("APPDATA", appdata)
            .env(
                dendra_core::adapter::claude::ENV_EXE,
                appdata.join("claude"),
            )
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("dndr daemon run 실행"),
        dir.to_path_buf(),
    );
    let deadline = Instant::now() + Duration::from_secs(60);
    while !dndr(dir, &["status"]).status.success() {
        assert!(Instant::now() < deadline, "데몬이 준비되지 않았습니다");
        std::thread::sleep(Duration::from_millis(50));
    }
    d
}

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .args(["-c", "core.quotepath=false"])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        if e.file_type().unwrap().is_dir() {
            copy_dir(&e.path(), &to.join(e.file_name()));
        } else {
            std::fs::copy(e.path(), to.join(e.file_name())).unwrap();
        }
    }
}

fn knowledge_repo(root: &Path) -> PathBuf {
    let repo = root.join(dendra_core::paths::native(r"회사 자료\지식 저장소"));
    copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("template")
            .join("ko"),
        &repo,
    );
    git(&repo, &["init", "-q"]);
    git(&repo, &["config", "user.name", "시험 사용자"]);
    git(&repo, &["config", "user.email", "test@example.invalid"]);
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", "뼈대"]);
    repo
}

#[derive(Debug, Default, Clone)]
struct Group {
    cards: u64,
    states: BTreeMap<String, u64>,
    passed: u64,
    passed_closed: u64,
    moved_cards: u64,
    events: u64,
}

impl Group {
    fn st(&self, k: &str) -> u64 {
        self.states.get(k).copied().unwrap_or(0)
    }
}

#[derive(Debug, Default)]
struct Files {
    groups: BTreeMap<Option<String>, Group>,
    node_service: BTreeMap<i64, Option<String>>,
    blocked: Vec<u64>,
    review: Vec<u64>,
}

fn field<'a>(header: &[&'a str], key: &str) -> Option<&'a str> {
    header.iter().find_map(|l| {
        let t = l.trim().strip_prefix(['-', '*', '+'])?.trim();
        let i = t.find([':', '：'])?;
        let k: String = t[..i].chars().filter(|c| !c.is_whitespace()).collect();
        (k == key).then(|| t[i..].trim_start_matches([':', '：']).trim())
    })
}

fn count_files(repo: &Path, since: &str, until: &str, only: Option<&str>) -> Files {
    let mut out = Files::default();
    let mut paths: Vec<PathBuf> =
        std::fs::read_dir(repo.join(dendra_core::paths::native(r"board\cards")))
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.extension().is_some_and(|x| x == "md"))
            .collect();
    paths.sort();
    for p in paths {
        let Ok(text) = String::from_utf8(std::fs::read(&p).unwrap()) else {
            continue;
        };
        let number: u64 = p.file_name().unwrap().to_str().unwrap()[..3]
            .parse()
            .unwrap();
        let text = text.trim_start_matches('\u{feff}');
        let lines: Vec<&str> = text.split('\n').map(|l| l.trim_end_matches('\r')).collect();
        let head_end = lines
            .iter()
            .position(|l| l.starts_with("## "))
            .unwrap_or(lines.len());
        let header = &lines[..head_end];
        let service = field(header, "서비스/기능")
            .filter(|v| !v.is_empty() && !v.starts_with('<'))
            .map(|v| v.split('/').next().unwrap().trim().to_string());
        if only.is_some_and(|o| service.as_deref() != Some(o)) {
            continue;
        }
        let state = field(header, "상태")
            .and_then(|v| v.split([' ', '(']).next())
            .unwrap_or("")
            .to_string();
        let section = |name: &str| -> Vec<&str> {
            let Some(i) = lines.iter().position(|l| l.trim() == format!("## {name}")) else {
                return Vec::new();
            };
            lines[i + 1..]
                .iter()
                .take_while(|l| !l.starts_with("## "))
                .copied()
                .collect()
        };
        let conds: Vec<bool> = section("완료 조건")
            .iter()
            .filter_map(|l| {
                let t = l.trim().strip_prefix("- [")?;
                (!t.get(3..)?.trim().starts_with('<')).then(|| t.starts_with(['x', 'X']))
            })
            .collect();
        let events = section("기록")
            .iter()
            .filter(|l| {
                let Some(d) = l.strip_prefix("- ").and_then(|t| t.get(..10)) else {
                    return false;
                };
                let rest = &l[12..];
                d >= since
                    && d <= until
                    && (rest.starts_with(": 상태 ") || rest.starts_with(": 만들었다"))
            })
            .count() as u64;
        let g = out.groups.entry(service.clone()).or_default();
        g.cards += 1;
        *g.states.entry(state.clone()).or_default() += 1;
        if !conds.is_empty() && conds.iter().all(|c| *c) {
            match state.as_str() {
                "취소" | "종료" => g.passed_closed += 1,
                "대기" | "진행" | "검토" | "막힘" | "완료" => g.passed += 1,
                _ => {}
            }
        }
        g.moved_cards += u64::from(events > 0);
        g.events += events;
        if let Some(n) = field(header, "노드").and_then(|v| v.split('@').next()?.parse().ok()) {
            out.node_service.entry(n).or_insert(service.clone());
        }
        match state.as_str() {
            "막힘" => out.blocked.push(number),
            "검토" => out.review.push(number),
            _ => {}
        }
    }
    out
}

#[derive(Debug, Default, Clone, Copy)]
struct Sum {
    requests: u64,
    no_usage: u64,
    tokens: i64,
    cost: f64,
}

struct Ledger {
    total: Sum,
    by_type: BTreeMap<String, Sum>,
    by_service: BTreeMap<String, Sum>,
}

fn count_ledger(
    db: &Path,
    node_service: &BTreeMap<i64, Option<String>>,
    keep: &dyn Fn(&str) -> bool,
    only: Option<&str>,
) -> Ledger {
    let c = rusqlite::Connection::open(db).unwrap();
    let parents: BTreeMap<i64, Option<i64>> = c
        .prepare("SELECT id, parent_id FROM node")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    type Row = (
        String,
        i64,
        Option<String>,
        Option<i64>,
        Option<i64>,
        Option<i64>,
        Option<i64>,
        Option<f64>,
    );
    let rows: Vec<Row> = c
        .prepare(
            "SELECT requested_at, node_id, request_type, input_tokens, output_tokens,
                    cache_creation_tokens, cache_read_tokens, cost_usd FROM ledger",
        )
        .unwrap()
        .query_map([], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get(2)?,
                r.get(3)?,
                r.get(4)?,
                r.get(5)?,
                r.get(6)?,
                r.get(7)?,
            ))
        })
        .unwrap()
        .map(Result::unwrap)
        .collect();
    let mut out = Ledger {
        total: Sum::default(),
        by_type: BTreeMap::new(),
        by_service: BTreeMap::new(),
    };
    for (at, node, ty, i, o, cw, cr, cost) in rows {
        if !keep(&at) {
            continue;
        }
        let mut cur = Some(node);
        let (mut svc, mut group) = (None, "(카드에 잇지 못한 요청)".to_string());
        while let Some(id) = cur {
            if let Some(s) = node_service.get(&id) {
                svc = s.clone();
                group = s.clone().unwrap_or_else(|| "(서비스 없는 카드)".into());
                break;
            }
            cur = parents.get(&id).copied().flatten();
        }
        if only.is_some_and(|o| svc.as_deref() != Some(o)) {
            continue;
        }
        let ty = ty.unwrap_or_else(|| "미분류".into());
        for s in [
            &mut out.total,
            out.by_type.entry(ty).or_default(),
            out.by_service.entry(group).or_default(),
        ] {
            s.requests += 1;
            if i.is_none() && o.is_none() && cw.is_none() && cr.is_none() {
                s.no_usage += 1;
            }
            s.tokens += i.unwrap_or(0) + o.unwrap_or(0) + cw.unwrap_or(0) + cr.unwrap_or(0);
            s.cost += cost.unwrap_or(0.0);
        }
    }
    out
}

fn ledger_fingerprint(db: &Path) -> (i64, i64, String) {
    let c = rusqlite::Connection::open(db).unwrap();
    c.query_row(
        "SELECT count(*), coalesce(max(id), 0), group_concat(id || ':' || coalesce(request_type, '-'))
         FROM ledger",
        [],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )
    .unwrap()
}

fn block<'a>(text: &'a str, name: &str) -> Vec<&'a str> {
    let lines: Vec<&str> = text.lines().collect();
    let i = lines
        .iter()
        .position(|l| *l == format!("## {name}"))
        .unwrap_or_else(|| panic!("묶음 {name}이 없다:\n{text}"));
    lines[i + 1..]
        .iter()
        .take_while(|l| !l.starts_with("## ") && !l.starts_with("- 기능 단계"))
        .copied()
        .collect()
}

fn check(text: &str, j: &Value, files: &Files, ledger: &Ledger) {
    for s in [text.to_string(), j.to_string()] {
        assert!(!s.contains('%'), "{s}");
        assert!(!s.contains("퍼센트") && !s.contains("비율"), "{s}");
    }
    let lower = j.to_string().to_lowercase();
    for k in ["ratio", "percent", "rate", "pct", "share"] {
        assert!(!lower.contains(k), "{k}: {j}");
    }

    let services = j["services"].as_array().unwrap();
    assert_eq!(services.len(), files.groups.len(), "{text}");
    for (svc, g) in &files.groups {
        let p = services
            .iter()
            .find(|p| p["service"].as_str() == svc.as_deref())
            .unwrap_or_else(|| panic!("{svc:?} 묶음이 없다: {j}"));
        let c = &p["counts"];
        for (k, s) in [
            ("waiting", "대기"),
            ("doing", "진행"),
            ("review", "검토"),
            ("blocked", "막힘"),
            ("done", "완료"),
            ("cancelled", "취소"),
            ("ended", "종료"),
        ] {
            assert_eq!(c[k].as_u64(), Some(g.st(s)), "{svc:?} {k}");
        }
        let unknown: u64 = g
            .states
            .iter()
            .filter(|(k, _)| {
                !["대기", "진행", "검토", "막힘", "완료", "취소", "종료"].contains(&k.as_str())
            })
            .map(|(_, v)| v)
            .sum();
        assert_eq!(c["unknown"].as_u64(), Some(unknown));
        assert_eq!(p["cards"].as_u64(), Some(g.cards));
        assert_eq!(p["conditions_passed"].as_u64(), Some(g.passed));
        assert_eq!(
            p["conditions_passed_cancelled_ended"].as_u64(),
            Some(g.passed_closed)
        );
        assert_eq!(p["moved_cards"].as_u64(), Some(g.moved_cards));
        assert_eq!(p["moves"].as_array().unwrap().len() as u64, g.events);

        let lines = block(text, svc.as_deref().unwrap_or("(서비스 없음)"));
        let mut want = format!(
            "- 카드 {}개: 대기 {}, 진행 {}, 검토 {}, 막힘 {}, 완료 {}, 취소 {}, 종료 {}",
            g.cards,
            g.st("대기"),
            g.st("진행"),
            g.st("검토"),
            g.st("막힘"),
            g.st("완료"),
            g.st("취소"),
            g.st("종료")
        );
        if unknown > 0 {
            want.push_str(&format!(", 상태 모름 {unknown}"));
        }
        assert_eq!(lines[0], want, "{text}");
        assert_eq!(
            lines[1],
            format!(
                "- 완료 조건을 모두 통과한 카드 {}개 (열린 카드와 완료 카드)",
                g.passed
            )
        );
        let lines: Vec<&str> = if g.passed_closed > 0 {
            assert_eq!(
                lines[2],
                format!(
                    "- 취소·종료 카드 중 완료 조건을 모두 통과한 카드 {}개 (위에 세지 않았다)",
                    g.passed_closed
                )
            );
            [&lines[..2], &lines[3..]].concat()
        } else {
            lines
        };
        assert_eq!(
            lines[2],
            format!(
                "- 기간 안에 만들었거나 상태가 바뀐 카드 {}개 (일 {}건)",
                g.moved_cards, g.events
            )
        );
    }
    let nums = |v: &Value| -> Vec<u64> {
        v.as_array()
            .unwrap()
            .iter()
            .map(|b| b["card"]["number"].as_u64().unwrap())
            .collect()
    };
    assert_eq!(nums(&j["decisions"]["blocked"]), files.blocked);
    assert_eq!(nums(&j["decisions"]["review"]), files.review);
    assert!(text.contains(&format!("- 막힌 카드 {}개", files.blocked.len())));
    assert!(text.contains(&format!(
        "- 확인을 기다리는 검토 카드 {}개",
        files.review.len()
    )));

    let t = &j["cost"]["total"];
    let total = ledger.total;
    assert_eq!(t["requests"].as_u64(), Some(total.requests));
    assert_eq!(t["no_usage"].as_u64(), Some(total.no_usage));
    assert_eq!(t["tokens"].as_i64(), Some(total.tokens));
    assert!((t["cost_usd"].as_f64().unwrap() - total.cost).abs() < 1e-9);
    assert!(text.contains(&format!(
        "- 요청 {}건 (토큰 기록 없는 요청 {}건)",
        total.requests, total.no_usage
    )));
    assert!(
        text.contains(&format!("- 토큰 {}: ", total.tokens)),
        "{text}"
    );
    assert!(text.contains(&format!("- 비용 ${:.4}", total.cost)));
    for (key, want) in [
        ("by_type", &ledger.by_type),
        ("by_service", &ledger.by_service),
    ] {
        let got = j["cost"][key].as_array().unwrap();
        assert_eq!(got.len(), want.len(), "{key}: {j}");
        for (label, s) in want {
            let u = got
                .iter()
                .find(|u| u["label"].as_str() == Some(label))
                .unwrap_or_else(|| panic!("{key} {label}: {j}"));
            assert_eq!(u["usage"]["requests"].as_u64(), Some(s.requests));
            assert_eq!(u["usage"]["tokens"].as_i64(), Some(s.tokens));
            assert!(text.contains(&format!(
                "  - {label}: 요청 {}건, 토큰 {}, 비용 ${:.4}",
                s.requests, s.tokens, s.cost
            )));
        }
    }
}

const WAITING: &str = "보안팀의 검토 의견. 옮긴 쪽 표시와. 사유: 표시가 든 글";

#[test]
fn 진척_보고의_숫자는_파일과_대장을_직접_센_값과_같다() {
    let root = temp_root("진척 보고");
    let data = root
        .0
        .join(dendra_core::paths::native(r"데몬 데이터\노드 저장소"));
    let appdata = root
        .0
        .join(dendra_core::paths::native(r"빈 AppData\Roaming"));
    std::fs::create_dir_all(&appdata).unwrap();
    let repo = knowledge_repo(&root.0);
    let db = data.join("dendra.db");
    let _d = start(&data, &appdata);

    let out = dndr(&data, &["report"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).contains("dndr connect"));
    ok(&data, &["connect", repo.to_str().unwrap()]);

    let new = |title: &str, svc: Option<&str>| {
        let mut a = vec!["card", "new", "--title", title, "--condition", "하나"];
        if let Some(s) = svc {
            a.extend(["--service", s]);
        }
        ok(&data, &a);
    };
    new("로그인 오류", Some("인증"));
    ok(&data, &["card", "move", "1", "진행", "--by", "김 개발"]);
    ok(&data, &["card", "check", "1", "1"]);
    ok(&data, &["card", "move", "1", "검토"]);
    ok(&data, &["card", "move", "1", "완료", "--by", "박 검토"]);
    new("비밀번호 찾기", Some("인증"));
    ok(&data, &["card", "move", "2", "진행", "--by", "김 개발"]);
    ok(
        &data,
        &[
            "card",
            "move",
            "2",
            "막힘",
            "--waiting",
            WAITING,
            "--reason",
            "보안 점검",
        ],
    );
    new("토큰 갱신", Some("인증"));
    ok(&data, &["card", "move", "3", "진행", "--by", "김 개발"]);
    ok(&data, &["card", "check", "3", "1"]);
    ok(&data, &["card", "move", "3", "검토"]);
    new("가입 화면", Some("가입"));
    new("약관 동의", Some("가입"));
    ok(&data, &["card", "move", "5", "진행", "--by", "이 개발"]);
    ok(&data, &["svc", "end", "가입", "--by", "대표", "--yes"]);
    new("주간 회의록", None);
    ok(&data, &["card", "check", "6", "1"]);
    ok(
        &data,
        &[
            "card", "move", "6", "취소", "--reason", "중복", "--by", "대표",
        ],
    );
    new("견적서", None);
    let node7: i64 = ok(&data, &["card", "open", "7"]).trim().parse().unwrap();
    for _ in 0..2 {
        let out = dndr(&data, &["session", "send", &node7.to_string(), "안녕"]);
        assert!(!out.status.success(), "모델을 부를 수 없어야 한다");
    }
    ok(
        &data,
        &[
            "node",
            "add",
            "--kind",
            "request",
            "--title",
            "카드 없는 요청",
        ],
    );
    let free: i64 = json(&data, &["node", "list", "--json"])
        .as_array()
        .unwrap()
        .iter()
        .find(|n| n["title"] == "카드 없는 요청")
        .unwrap()["id"]
        .as_i64()
        .unwrap();

    {
        let c = rusqlite::Connection::open(&db).unwrap();
        let put = |at: &str, node: i64, ty: Option<&str>, t: [i64; 4], cost: f64| {
            c.execute(
                &format!(
                    "INSERT INTO ledger (requested_at, recorded_at, request, requester, node_id,
                        request_type, wall_ms, input_tokens, output_tokens, cache_creation_tokens,
                        cache_read_tokens, cost_usd, files, git_checked, outcome, is_error, result_text)
                     VALUES ({at}, {at}, '시험 요청', '시험', ?1, ?2, 10, ?3, ?4, ?5, ?6, ?7, '[]', 0,
                             'completed', 0, '끝')"
                ),
                rusqlite::params![node, ty, t[0], t[1], t[2], t[3], cost],
            )
            .unwrap();
        };
        let now = "strftime('%Y-%m-%dT%H:%M:%fZ', 'now')";
        put(now, node7, Some("견적"), [10, 20, 30, 40], 0.5);
        put(now, node7, None, [1, 2, 3, 4], 0.125);
        put(now, free, Some("문의"), [1, 1, 1, 1], 0.25);
        put("'2020-01-01T12:00:00.000Z'", node7, None, [5, 5, 5, 5], 1.0);
    }

    let cards = repo.join(dendra_core::paths::native(r"board\cards"));
    let p7 = std::fs::read_dir(&cards)
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.file_name().unwrap().to_str().unwrap().starts_with("007-"))
        .unwrap();
    let t7 = std::fs::read_to_string(&p7).unwrap();
    std::fs::write(
        &p7,
        t7.replacen("- 상태: 대기", "- 상태: 진행", 1)
            .replace("## 할 일", "사람이 덧붙인 글.\n\n## 할 일"),
    )
    .unwrap();
    std::fs::write(
        cards.join("008-손 카드.md"),
        "\u{feff}# 008 손 카드\r\n\r\n* 서비스/기능: 인증 / 세션\r\n* 상태: 대기\r\n\r\n## 완료 조건\r\n\
         - [X] 하나\r\n\r\n## 기록\r\n- 2020-01-01: 만들었다. 요청자 손.\r\n",
    )
    .unwrap();
    std::fs::write(cards.join("009-깨진.md"), [0xff, 0xfe]).unwrap();

    let fp_before = ledger_fingerprint(&db);
    let commits_before = git(&repo, &["rev-list", "--count", "HEAD"]);
    let status_before = git(&repo, &["status", "--porcelain"]);

    let text = ok(&data, &["report"]);
    let j = json(&data, &["report", "--json"]);
    let (since, until) = (
        j["since"].as_str().unwrap().to_string(),
        j["until"].as_str().unwrap().to_string(),
    );
    assert!(text.starts_with(&format!("진척 보고: {since} ~ {until} (모든 서비스)")));
    let files = count_files(&repo, &since, &until, None);
    let ledger = count_ledger(&db, &files.node_service, &|t| !t.starts_with("2020-"), None);
    check(&text, &j, &files, &ledger);
    assert_eq!(files.groups.len(), 3);
    assert_eq!(ledger.total.requests, 5);
    assert_eq!(ledger.total.no_usage, 2);
    assert_eq!(ledger.by_service.len(), 2);
    assert_eq!(j["decisions"]["file_problems"].as_array().unwrap().len(), 1);
    let unlogged: Vec<u64> = j["services"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|g| g["unlogged"].as_array().unwrap().clone())
        .map(|u| u["number"].as_u64().unwrap())
        .collect();
    assert_eq!(unlogged, [7]);
    assert!(text.contains(&format!("기다림 {WAITING}")), "{text}");
    assert_eq!(j["decisions"]["blocked"][0]["waiting"], WAITING);
    let none_group = j["services"]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["service"].is_null())
        .unwrap();
    assert_eq!(none_group["conditions_passed_cancelled_ended"], 1);
    assert!(text.contains("3. 비용"), "{text}");

    let args = ["report", "--since", "2020-01-01", "--until", "2020-01-01"];
    let text = ok(&data, &args);
    let mut a = args.to_vec();
    a.push("--json");
    let j = json(&data, &a);
    let files = count_files(&repo, "2020-01-01", "2020-01-01", None);
    let ledger = count_ledger(&db, &files.node_service, &|t| t.starts_with("2020-"), None);
    check(&text, &j, &files, &ledger);
    assert_eq!((ledger.total.requests, ledger.total.tokens), (1, 20));
    assert_eq!(files.groups[&Some("인증".to_string())].events, 1);

    let text = ok(&data, &["report", "--service", "인증"]);
    let j = json(&data, &["report", "--service", "인증", "--json"]);
    let all = count_files(&repo, &since, &until, None);
    let files = count_files(&repo, &since, &until, Some("인증"));
    let ledger = count_ledger(
        &db,
        &all.node_service,
        &|t| !t.starts_with("2020-"),
        Some("인증"),
    );
    check(&text, &j, &files, &ledger);
    assert!(text.contains("(서비스 인증)"));
    assert_eq!(ledger.total.requests, 0);

    assert_eq!(ledger_fingerprint(&db), fp_before);
    assert_eq!(git(&repo, &["rev-list", "--count", "HEAD"]), commits_before);
    assert_eq!(git(&repo, &["status", "--porcelain"]), status_before);

    for (args, code) in [
        (vec!["report", "--since"], 2),
        (vec!["report", "--모름"], 2),
        (vec!["report", "--since", "2026-02-30"], 1),
        (
            vec!["report", "--since", "2026-12-14", "--until", "2026-12-13"],
            1,
        ),
    ] {
        let out = dndr(&data, &args);
        assert_eq!(out.status.code(), Some(code), "{args:?}");
    }
    let out = dndr(&data, &["report", "--service", "인증팀"]);
    assert_eq!(out.status.code(), Some(1));
    let e = String::from_utf8_lossy(&out.stderr);
    assert!(
        e.contains("서비스 '인증팀'") && e.contains("있는 서비스: 가입, 인증"),
        "{e}"
    );
    assert_eq!(ledger_fingerprint(&db), fp_before);
}

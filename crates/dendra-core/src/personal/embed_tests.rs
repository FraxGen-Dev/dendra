use super::*;

struct Fake(&'static [&'static [&'static str]]);

impl Model for Fake {
    fn embed(&self, texts: &[String], _: Duration) -> Result<Vec<Vec<f32>>, String> {
        Ok(texts
            .iter()
            .map(|t| {
                let mut v = vec![0.0; DIMS];
                v[DIMS - 1] = 0.1;
                for (i, words) in self.0.iter().enumerate() {
                    if words.iter().any(|w| t.contains(w)) {
                        v[i] = 1.0;
                    }
                }
                v
            })
            .collect())
    }
}

fn near(e: &Embed, x: &[Item], ask: &str, most: usize, open: &dyn Fn(usize) -> bool) -> Vec<usize> {
    e.rank(&keys(x), count(e, ask), most, open)
}

struct Dead;
impl Model for Dead {
    fn embed(&self, _: &[String], _: Duration) -> Result<Vec<Vec<f32>>, String> {
        Err("죽음".into())
    }
}

const MEANS: &[&[&str]] = &[&["돈을 돌려", "환불"], &["휴가", "쉬는 날"]];

fn item(kind: Kind, text: &str) -> Item {
    Item {
        kind,
        name: String::new(),
        head: String::new(),
        text: text.into(),
        also: String::new(),
        service: None,
        date: String::new(),
        path: String::new(),
        card: None,
        mark: None,
        owner: None,
    }
}

fn place(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("dndr 뜻 {name} {}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir.join("셈.bin")
}

#[test]
fn only_new_lines_are_counted_and_kept_across_a_restart() {
    let file = place("이음");
    let mut items = vec![
        item(Kind::Fact, "환불은 14일"),
        item(Kind::Rule, "휴가는 15일"),
        item(Kind::Log, "본문은 세지 않는다"),
    ];
    let e = Embed::open(Box::new(Fake(MEANS)), file.clone());
    assert_eq!(e.fill(&items, &|| true), Ok(2));
    assert_eq!(near(&e, &items, "돈을 돌려 달래", 1, &|_| true), [0]);
    assert_eq!(near(&e, &items, "돈을 돌려 달래", 9, &|i| i != 0), [1]);
    let e = Embed::open(Box::new(Fake(MEANS)), file.clone());
    assert_eq!(e.fill(&items, &|| true), Ok(0));
    items[1].text = "휴가는 20일".into();
    assert_eq!(e.fill(&items, &|| true), Ok(1));
    let all = std::fs::read(&file).unwrap();
    std::fs::write(&file, &all[..all.len() - 3]).unwrap();
    let e = Embed::open(Box::new(Fake(MEANS)), file.clone());
    assert!(near(&e, &items, "쉬는 날", 9, &|_| true).is_empty());
    assert_eq!(e.fill(&items, &|| true), Ok(2));
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
}

#[test]
fn a_dead_or_unready_model_adds_nothing() {
    let file = place("죽음");
    let items = vec![item(Kind::Fact, "환불은 14일"), item(Kind::Fact, "휴가")];
    let e = Embed::open(Box::new(Fake(MEANS)), file.clone());
    assert!(near(&e, &items, "환불", 9, &|_| true).is_empty());
    let ready = |e: &Embed| e.ready.load(Ordering::Relaxed);
    assert_eq!(e.fill(&items, &|| false), Ok(0));
    assert!(!ready(&e), "덜 세었으면 물음을 보내지 않는다");
    assert_eq!(e.fill(&items, &|| true), Ok(2));
    assert!(ready(&e));
    let e = Embed::open(Box::new(Fake(MEANS)), file.clone());
    assert!(!ready(&e));
    assert_eq!(e.fill(&items, &|| true), Ok(0));
    assert!(ready(&e));
    let e = Embed::open(Box::new(Dead), file.clone());
    assert!(near(&e, &items, "환불", 9, &|_| true).is_empty());
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
}

#[test]
fn a_silent_server_is_not_waited_for() {
    let l = std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
    let m = Local::new(l.local_addr().unwrap().port(), "열쇠".into());
    let t = Instant::now();
    assert!(m.embed(&["환불".into()], ASK_MOST).is_err());
    assert!(t.elapsed() < Duration::from_secs(2));
}

#[test]
fn only_a_whole_answer_is_read() {
    let ok = b"HTTP/1.1 200 OK\r\nA: b\r\n\r\n{\"data\":[{\"index\":1,\"embedding\":[2]},{\"index\":0,\"embedding\":[1]}]}";
    assert_eq!(read(ok, 2), Some(vec![vec![1.0], vec![2.0]]));
    assert_eq!(read(ok, 3), None);
    assert_eq!(read(&ok[..ok.len() - 4], 2), None);
    assert_eq!(read(b"HTTP/1.1 401 X\r\n\r\n{\"data\":[]}", 0), None);
}

#[test]
fn a_rule_is_counted_with_its_heading_and_nothing_twice() {
    let mut x = item(Kind::Rule, "14일 안에만 받는다");
    x.path = "company/rules/work.md".into();
    x.name = "14일 안에만".into();
    x.head = "환불".into();
    let of = |x: &Item| said(x).unwrap();
    assert_eq!(of(&x), "title: 환불 | text: 14일 안에만 받는다");
    x.head = String::new();
    assert_eq!(of(&x), "title: work | text: 14일 안에만 받는다");
    let mut x = item(Kind::Decision, "환불: 14일");
    x.name = "환불".into();
    assert_eq!(of(&x), "title: 환불 | text: 14일");
}

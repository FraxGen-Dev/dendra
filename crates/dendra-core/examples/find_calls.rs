use dendra_core::lang::Lang;
use dendra_core::personal::{embed, index};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let x = index::of(std::path::Path::new(&args[0])).expect("저장소");
    if args[1] == "--lines" {
        for (i, t) in x.items.iter().enumerate().filter(|(i, _)| x.current(*i)) {
            let row = serde_json::json!({"i": i, "kind": format!("{:?}", t.kind), "path": t.path, "also": t.also, "text": t.text});
            println!("{row}");
        }
        return;
    }
    if let Ok(at) = std::env::var("DENDRA_EMBED") {
        let part: Vec<&str> = at.splitn(3, ',').collect();
        let model = embed::Local::new(part[0].parse().expect("포트"), part[1].into());
        let model = embed::Embed::open(Box::new(model), part[2].into());
        let t = std::time::Instant::now();
        let n = model.fill(&x.items, &|| true).expect("준비");
        eprintln!("새로 센 줄 {n}, {:.1}초", t.elapsed().as_secs_f32());
        embed::set(Some(std::sync::Arc::new(model)));
    }
    for line in std::fs::read_to_string(&args[1]).expect("목록").lines() {
        let words: Vec<String> = serde_json::from_str(line).expect("말");
        let t = std::time::Instant::now();
        let found = x.find(Lang::Ko, &words).join("\n");
        if std::env::var_os("DENDRA_EMBED").is_some() {
            eprintln!("{} ms", t.elapsed().as_millis());
        }
        println!("{}", serde_json::Value::String(found));
    }
}

use dendra_core::lang::Lang;
use dendra_core::personal::papers;

fn main() {
    let path = std::env::args().nth(1).expect("물음 파일");
    let arg = |n: usize| std::env::args().nth(n);
    let tune = (
        arg(2).map_or(papers::SHARE, |s| s.parse().expect("문턱")),
        arg(3).map_or(papers::SHOWN, |s| s.parse().expect("문서 수")),
    );
    let text = std::fs::read_to_string(path).expect("읽기");
    for l in text.lines() {
        let v: serde_json::Value = serde_json::from_str(l).expect("JSON");
        let list = |k: &str| -> Vec<String> {
            let v = v[k].as_array().cloned().unwrap_or_default();
            v.iter()
                .filter_map(|x| x.as_str().map(String::from))
                .collect()
        };
        let services: Vec<(String, std::path::PathBuf)> = v["services"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .iter()
            .filter_map(|s| Some((s[0].as_str()?.to_string(), s[1].as_str()?.into())))
            .collect();
        let t = std::time::Instant::now();
        let x = papers::of(Lang::Ko, &services);
        let made = t.elapsed().as_micros();
        let t = std::time::Instant::now();
        let found = papers::find_with(&x, &list("words"), |_, _| true, tune);
        let took = t.elapsed().as_micros();
        let shown: Vec<_> = found
            .iter()
            .map(|p| serde_json::json!({"path": p.path, "lines": p.lines}))
            .collect();
        println!(
            "{}",
            serde_json::json!({"id": v["id"], "lines": x.items.len(), "made": made, "took": took, "shown": shown})
        );
    }
}

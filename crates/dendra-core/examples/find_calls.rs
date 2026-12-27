use dendra_core::lang::Lang;
use dendra_core::personal::index;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let x = index::of(std::path::Path::new(&args[0])).expect("저장소");
    for line in std::fs::read_to_string(&args[1]).expect("목록").lines() {
        let words: Vec<String> = serde_json::from_str(line).expect("말");
        let found = x.find(Lang::Ko, &words).join("\n");
        println!("{}", serde_json::Value::String(found));
    }
}

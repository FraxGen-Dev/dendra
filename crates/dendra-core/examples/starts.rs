use dendra_core::personal::index::{self, Scope};
use dendra_core::personal::pick::Query;
use serde_json::{Value, json};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let x = index::of(std::path::Path::new(&args[0])).expect("저장소");
    let items: Vec<Value> = x
        .items
        .iter()
        .map(|i| json!([format!("{:?}", i.kind), i.path, i.card, i.size(), i.line()]))
        .collect();
    println!("{}", Value::Array(items));
    let scope = Scope::default();
    for line in std::fs::read_to_string(&args[1]).expect("물음").lines() {
        let v: Value = serde_json::from_str(line).expect("줄");
        let q = v["q"].as_str().expect("q");
        let mut job = Query::default();
        job.add(q, 1.0);
        job.add_message(q);
        let picked = x.pick(&job, &scope, index::NEAR_MAX);
        let mut order = x.follow(&x.rank(std::slice::from_ref(&job), &scope), &scope);
        order.truncate(200);
        println!(
            "{}",
            json!({"id": v["id"], "picked": picked, "order": order})
        );
    }
}

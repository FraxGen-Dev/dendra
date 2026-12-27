use dendra_core::personal::index;
use std::time::Instant;

fn main() {
    let repo = std::path::PathBuf::from(std::env::args().nth(1).expect("저장소"));
    let words = ["환불 기한".to_string(), "취소".to_string()];
    for n in 0..4 {
        if n > 0 {
            let p = repo.join("company/facts.md");
            let mut s = std::fs::read_to_string(&p).expect("수첩");
            s.push_str(&format!("- 다시 {n}: 값 {n}\n"));
            std::fs::write(&p, s).expect("쓰기");
            for a in [
                &["add", "company/facts.md"][..],
                &[
                    "-c",
                    "user.name=t",
                    "-c",
                    "user.email=t@example.com",
                    "commit",
                    "-qm",
                    "again",
                ][..],
            ] {
                assert!(
                    std::process::Command::new("git")
                        .arg("-C")
                        .arg(&repo)
                        .args(a)
                        .status()
                        .expect("git")
                        .success()
                );
            }
        }
        let t = Instant::now();
        let x = index::of(&repo).expect("색인");
        let a = t.elapsed();
        x.find(dendra_core::lang::repo(&repo), &words);
        let b = t.elapsed();
        x.find(dendra_core::lang::repo(&repo), &words);
        eprintln!(
            "== {n}: 색인 {a:?}, 첫 찾기까지 {b:?}, 다음 찾기 {:?}, 줄 {}",
            t.elapsed() - b,
            x.items.len()
        );
    }
}

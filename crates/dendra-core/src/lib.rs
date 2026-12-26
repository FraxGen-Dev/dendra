pub mod adapter;
pub mod agent;
pub mod board;
pub mod clock;
pub mod git;
pub mod hosting;
pub mod ipc;
pub mod isolate;
pub mod lang;
pub mod law;
#[cfg(test)]
mod law_real;
pub mod logfile;
pub mod low_run;
pub mod paths;
pub mod personal;
pub mod proc;
pub mod proto;
pub mod reading;
pub mod report;
#[cfg(test)]
mod scratch;
pub mod store;
pub mod table;
pub mod textfile;
pub mod worktree;

#[cfg(all(test, windows))]
mod plain_token;

#[cfg(test)]
mod scratch_tests {
    use crate::scratch::Scratch;

    #[test]
    fn 시험_폴더는_버릴_때_지워지고_이름에_머리가_붙는다() {
        let t = Scratch::new("도우미 성공");
        std::fs::create_dir_all(t.join("안쪽 폴더")).unwrap();
        std::fs::write(t.join("안쪽 폴더").join("파일.txt"), "가").unwrap();
        let p = t.to_path_buf();
        let name = p.file_name().unwrap().to_string_lossy().into_owned();
        assert!(name.starts_with("dendra 시험 도우미 성공 "), "{name}");
        drop(t);
        assert!(!p.exists(), "{}", p.display());
    }

    #[test]
    fn 시험이_실패해_풀려도_폴더를_지운다() {
        let (tx, rx) = std::sync::mpsc::channel();
        let r = std::thread::spawn(move || {
            let t = Scratch::new("도우미 실패");
            std::fs::write(t.join("파일.txt"), "가").unwrap();
            tx.send(t.to_path_buf()).unwrap();
            panic!("일부러 실패한다");
        })
        .join();
        assert!(r.is_err());
        let p = rx.recv().unwrap();
        assert!(!p.exists(), "{}", p.display());
    }
}

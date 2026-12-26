#[path = "build/icon.rs"]
mod icon;

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

const MINIFIED: &str = "onboarding/questions.json";

fn minified(rel: &str) -> bool {
    rel.split_once('/').is_some_and(|(_, r)| r == MINIFIED)
}

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let root = manifest.join("..").join("..").join("template");
    println!("cargo:rerun-if-changed={}", root.display());

    let mut files = Vec::new();
    walk(&root, &root, &mut files);
    files.sort();

    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut fnv = |bytes: &[u8]| {
        for b in bytes {
            hash ^= u64::from(*b);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    let mut out = String::from(
        "/// 뼈대 파일: (`template/` 기준 경로, 내용).\npub static FILES: &[(&str, &[u8])] = &[\n",
    );
    for (rel, abs) in &files {
        let bytes = std::fs::read(abs).unwrap();
        fnv(rel.as_bytes());
        fnv(&[0]);
        fnv(&bytes);
        fnv(&[0]);
        let abs = if minified(rel) {
            let min = std::env::var("OUT_DIR").unwrap() + "/" + &rel.replace('/', "__");
            std::fs::write(&min, minify_json(&bytes)).unwrap();
            min
        } else {
            abs.to_str()
                .expect("뼈대 경로가 UTF-8이 아닙니다")
                .to_string()
        };
        writeln!(out, "    ({rel:?}, include_bytes!({abs:?})),").unwrap();
    }
    out.push_str("];\n");
    writeln!(
        out,
        "/// 뼈대 내용의 FNV-1a 64비트 값.\npub const HASH: &str = \"{hash:016x}\";"
    )
    .unwrap();
    let dest = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("skeleton.rs");
    std::fs::write(dest, out).unwrap();

    let windows = std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows");
    let msvc = std::env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc");
    if windows && msvc {
        let res = icon::write_res(Path::new(&std::env::var("OUT_DIR").unwrap()));
        println!("cargo:rustc-link-arg-bins={}", res.display());
    }
}

fn walk(root: &Path, dir: &Path, out: &mut Vec<(String, PathBuf)>) {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap())
        .collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let p = e.path();
        if e.file_type().unwrap().is_dir() {
            walk(root, &p, out);
        } else {
            let rel = p
                .strip_prefix(root)
                .unwrap()
                .components()
                .map(|c| {
                    c.as_os_str()
                        .to_str()
                        .expect("뼈대 경로가 UTF-8이 아닙니다")
                })
                .collect::<Vec<_>>()
                .join("/");
            out.push((rel, p));
        }
    }
}

fn minify_json(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut in_str = false;
    let mut escaped = false;
    for &b in bytes {
        if in_str {
            out.push(b);
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_str = false;
            }
        } else if b == b'"' {
            in_str = true;
            out.push(b);
        } else if !matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
            out.push(b);
        }
    }
    out
}

use std::io::Read;
use std::path::{Path, PathBuf};

use dendra_core::paths::{final_path, inside};
use dendra_core::t;
use serde_json::{Value, json};

pub const READ: &str = "read_file";
pub const LIST: &str = "list_files";
pub const SEARCH: &str = "search_files";

const MAX_BYTES: usize = 100_000;
const MAX_LINES: usize = 2_000;
const MAX_HITS: usize = 300;
const MAX_FILES: usize = 20_000;
const MAX_SEARCH: u64 = 2_000_000;
const SKIP: [&str; 3] = [".git", "node_modules", "target"];

#[derive(Debug, Clone, Default)]
pub struct Files {
    roots: Vec<PathBuf>,
}

impl Files {
    pub fn new(dirs: &[PathBuf]) -> Files {
        Files {
            roots: dirs
                .iter()
                .filter_map(|d| final_path(d).ok())
                .filter(|d| d.is_dir())
                .collect(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.roots.is_empty()
    }

    pub fn tools(&self) -> Vec<Value> {
        if self.is_empty() {
            return Vec::new();
        }
        let path = json!({"type": "string", "description": t!("절대 경로, 또는 작업 폴더 기준 상대 경로. 없으면 작업 폴더")});
        let def = |name: &str, about: &str, props: Value, required: Value| {
            json!({
                "name": name,
                "description": about,
                "annotations": {"readOnlyHint": true},
                "inputSchema": {
                    "type": "object",
                    "properties": props,
                    "required": required,
                    "additionalProperties": false
                }
            })
        };
        let n = |about: &str| json!({"type": "integer", "minimum": 1, "description": about});
        vec![
            def(
                READ,
                t!(
                    "글 파일 하나를 줄 번호와 함께 읽는다. 작업 폴더와 회사 지식 저장소 안만 읽는다."
                ),
                json!({
                    "path": path.clone(),
                    "offset": n(t!("읽기 시작할 줄 번호(1부터)")),
                    "limit": n(t!("읽을 줄 수"))
                }),
                json!(["path"]),
            ),
            def(
                LIST,
                t!("폴더 아래의 파일 경로를 모두 적는다(.git, node_modules, target은 뺀다)."),
                json!({
                    "path": path.clone(),
                    "contains": {"type": "string", "description": t!("경로에 이 글이 든 것만")}
                }),
                json!([]),
            ),
            def(
                SEARCH,
                t!(
                    "폴더 아래의 글 파일에서 글을 찾아 경로, 줄 번호, 줄을 적는다. 대소문자를 가리지 않는다(정규식이 아니다)."
                ),
                json!({
                    "text": {"type": "string", "description": t!("찾을 글")},
                    "path": path
                }),
                json!(["text"]),
            ),
        ]
    }

    pub fn call(&self, name: &str, args: &Value) -> Option<(String, bool)> {
        if self.is_empty() {
            return None;
        }
        let s = |k: &str| args.get(k).and_then(Value::as_str).unwrap_or_default();
        let n = |k: &str| {
            args.get(k)
                .and_then(Value::as_u64)
                .and_then(|v| usize::try_from(v).ok())
        };
        let r = match name {
            READ => self.read(s("path"), n("offset").unwrap_or(1), n("limit")),
            LIST => self.list(s("path"), s("contains")),
            SEARCH => self.search(s("text"), s("path")),
            _ => return None,
        };
        Some(match r {
            Ok(t) => (t, false),
            Err(e) => (e, true),
        })
    }

    fn place(&self, path: &str) -> Result<PathBuf, String> {
        inside(&self.roots, path).map_err(|why| {
            t!(
                "작업 폴더와 회사 지식 저장소 안의 경로만 읽습니다: {path}: {why}",
                path = path,
                why = why
            )
        })
    }

    fn read(&self, path: &str, offset: usize, limit: Option<usize>) -> Result<String, String> {
        let p = self.place(path)?;
        let text = text_of(&p, u64::MAX)?
            .ok_or_else(|| t!("글 파일이 아닙니다: {path}", path = p.display()).to_string())?;
        let from = offset.max(1) - 1;
        let max = limit.unwrap_or(MAX_LINES).min(MAX_LINES);
        let mut out = String::new();
        let mut next = from;
        for (i, l) in text.lines().enumerate().skip(from).take(max) {
            if out.len() + l.len() > MAX_BYTES {
                if out.is_empty() {
                    out.push_str(&format!("{}\t{}\n", i + 1, cut(l, MAX_BYTES)));
                    next = i + 1;
                }
                break;
            }
            out.push_str(&format!("{}\t{l}\n", i + 1));
            next = i + 1;
        }
        let total = text.lines().count();
        if next < total {
            out.push_str(&t!(
                "(모두 {total}줄. {next}줄까지 보였다. 이어서 읽으려면 offset에 {more}을 준다.)",
                total = total,
                next = next,
                more = next + 1
            ));
        }
        Ok(out)
    }

    fn list(&self, path: &str, contains: &str) -> Result<String, String> {
        let top = self.place(path)?;
        let want = contains.to_lowercase();
        let mut out = Vec::new();
        let full = walk(&top, &mut |p| {
            let s = p.display().to_string();
            if s.to_lowercase().contains(&want) {
                out.push(s);
            }
            out.len() < MAX_HITS
        });
        Ok(lines(out, full))
    }

    fn search(&self, text: &str, path: &str) -> Result<String, String> {
        if text.trim().is_empty() {
            return Err(t!("찾을 글(text)이 비었습니다.").into());
        }
        let top = self.place(path)?;
        let want = text.to_lowercase();
        let mut out = Vec::new();
        let full = walk(&top, &mut |p| {
            if let Ok(Some(body)) = text_of(p, MAX_SEARCH) {
                for (i, l) in body.lines().enumerate() {
                    if l.to_lowercase().contains(&want) {
                        out.push(format!("{}:{}: {}", p.display(), i + 1, cut(l.trim(), 300)));
                        if out.len() >= MAX_HITS {
                            return false;
                        }
                    }
                }
            }
            true
        });
        Ok(lines(out, full))
    }
}

fn lines(mut out: Vec<String>, full: bool) -> String {
    if out.is_empty() {
        out.push(t!("(없음)").into());
    }
    if !full {
        out.push(t!("(너무 많아 여기서 멈췄다. 더 좁은 폴더나 글로 다시 부른다.)").into());
    }
    out.join("\n")
}

fn cut(s: &str, max: usize) -> &str {
    let mut n = s.len().min(max);
    while !s.is_char_boundary(n) {
        n -= 1;
    }
    &s[..n]
}

fn text_of(p: &Path, max: u64) -> Result<Option<String>, String> {
    let fail = |e: std::io::Error| {
        t!(
            "파일을 읽을 수 없습니다: {path}: {e}",
            path = p.display(),
            e = e
        )
    };
    let m = std::fs::metadata(p).map_err(fail)?;
    if !m.is_file() || m.len() > max {
        return Ok(None);
    }
    let mut b = Vec::new();
    std::fs::File::open(p)
        .and_then(|f| f.take(50_000_000).read_to_end(&mut b))
        .map_err(fail)?;
    if b.contains(&0) {
        return Ok(None);
    }
    Ok(Some(String::from_utf8_lossy(&b).into_owned()))
}

fn walk(top: &Path, f: &mut dyn FnMut(&Path) -> bool) -> bool {
    if top.is_file() {
        return f(top);
    }
    let mut seen = 0;
    let mut stack = vec![top.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        let mut all: Vec<PathBuf> = rd.flatten().map(|e| e.path()).collect();
        all.sort();
        let mut dirs = Vec::new();
        for p in all {
            let Ok(m) = std::fs::symlink_metadata(&p) else {
                continue;
            };
            if m.is_symlink() {
                continue;
            }
            if m.is_dir() {
                let name = p.file_name().unwrap_or_default().to_string_lossy();
                if !SKIP.contains(&name.as_ref()) {
                    dirs.push(p);
                }
            } else {
                seen += 1;
                if seen > MAX_FILES || !f(&p) {
                    return false;
                }
            }
        }
        stack.extend(dirs.into_iter().rev());
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Dir(PathBuf);

    impl Dir {
        fn new(name: &str) -> Dir {
            let d = std::env::temp_dir().join(format!("dendra {name} {}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(&d).unwrap();
            Dir(final_path(&d).unwrap())
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn link(at: &Path, to: &Path) {
        #[cfg(windows)]
        {
            let ok = std::process::Command::new("cmd.exe")
                .args(["/d", "/c", "mklink", "/J"])
                .arg(at)
                .arg(to)
                .output()
                .unwrap();
            assert!(ok.status.success());
        }
        #[cfg(unix)]
        std::os::unix::fs::symlink(to, at).unwrap();
    }

    #[test]
    fn 읽기_도구는_준_폴더_안만_읽는다() {
        let t = Dir::new("읽기 도구");
        let (work, know, out) = (t.0.join("작업 폴더"), t.0.join("지식"), t.0.join("밖"));
        for d in [&work.join("소스 폴더"), &work.join(".git"), &know, &out] {
            std::fs::create_dir_all(d).unwrap();
        }
        std::fs::write(
            work.join("소스 폴더").join("가.txt"),
            "하나\n둘 Needle\n셋\n",
        )
        .unwrap();
        std::fs::write(work.join(".git").join("config"), "needle\n").unwrap();
        std::fs::write(work.join("그림.bin"), b"needle\0\x01").unwrap();
        std::fs::write(know.join("규칙.md"), "규칙 needle\n").unwrap();
        std::fs::write(out.join("비밀.txt"), "비밀 needle\n").unwrap();
        link(&work.join("이음"), &out);

        assert!(Files::new(&[]).is_empty());
        assert!(Files::default().call(READ, &json!({"path": "x"})).is_none());
        let f = Files::new(&[work.clone(), know.clone(), t.0.join("없음")]);
        assert_eq!(f.tools().len(), 3);
        assert!(f.call("dndr", &json!({})).is_none());
        let call = |n: &str, a: Value| f.call(n, &a).unwrap();

        let (text, bad) = call(READ, json!({"path": "소스 폴더/가.txt"}));
        assert!(
            !bad && text.starts_with("1\t하나\n2\t둘 Needle\n3\t셋\n"),
            "{text}"
        );
        let (text, _) = call(
            READ,
            json!({"path": "소스 폴더/가.txt", "offset": 2, "limit": 1}),
        );
        assert!(
            text.starts_with("2\t둘 Needle\n") && !text.contains("셋"),
            "{text}"
        );
        let abs = know.join("규칙.md").display().to_string();
        assert!(!call(READ, json!({ "path": abs })).1);

        let outside = out.join("비밀.txt").display().to_string();
        for p in [
            "../밖/비밀.txt",
            "이음/비밀.txt",
            "이음",
            outside.as_str(),
            "없는 파일",
            ".",
            r"\\127.0.0.1\없는공유\비밀.txt",
            "//127.0.0.1/없는공유/비밀.txt",
        ] {
            let (text, bad) = call(READ, json!({ "path": p }));
            assert!(bad && !text.contains("needle"), "{p}: {text}");
        }
        assert!(call(READ, json!({"path": "그림.bin"})).1);
        assert!(call(LIST, json!({"path": "../밖"})).1);

        let (text, _) = call(LIST, json!({}));
        assert!(
            text.contains("가.txt") && text.contains("그림.bin"),
            "{text}"
        );
        assert!(!text.contains("비밀") && !text.contains("config"), "{text}");
        let (text, _) = call(LIST, json!({"contains": "소스"}));
        assert!(
            text.contains("가.txt") && !text.contains("그림.bin"),
            "{text}"
        );
        let (text, _) = call(SEARCH, json!({"text": "needle"}));
        assert!(text.contains("가.txt:2: 둘 Needle"), "{text}");
        assert_eq!(text.lines().count(), 1, "{text}");
        assert!(call(SEARCH, json!({"text": " "})).1);
    }

    #[test]
    fn 긴_것은_잘라_알린다() {
        let t = Dir::new("읽기 도구 길이");
        std::fs::write(t.0.join("긴 글.txt"), "가나다 줄\n".repeat(MAX_LINES + 5)).unwrap();
        std::fs::write(t.0.join("긴 줄.txt"), "가".repeat(MAX_BYTES)).unwrap();
        for i in 0..MAX_HITS + 2 {
            std::fs::write(t.0.join(format!("파일 {i}.md")), "x").unwrap();
        }
        let f = Files::new(std::slice::from_ref(&t.0));
        let (text, _) = f.call(READ, &json!({"path": "긴 글.txt"})).unwrap();
        assert!(
            text.ends_with(&format!("offset에 {}을 준다.)", MAX_LINES + 1)),
            "{}",
            text.len()
        );
        let more = json!({"path": "긴 글.txt", "offset": MAX_LINES + 1});
        assert_eq!(f.call(READ, &more).unwrap().0.lines().count(), 5);
        let (text, bad) = f.call(READ, &json!({"path": "긴 줄.txt"})).unwrap();
        assert!(!bad && text.len() < MAX_BYTES + 200);
        let (text, _) = f.call(LIST, &json!({"contains": "파일 "})).unwrap();
        assert_eq!(text.lines().count(), MAX_HITS + 1);
    }
}

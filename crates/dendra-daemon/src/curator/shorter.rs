use std::path::Path;

use dendra_core::personal::facts::version;
use dendra_core::personal::{company, shorter};
use dendra_core::proto::Response;
use dendra_core::proto::curator::{Change, Item, Shorter, ShorterFile};
use dendra_core::{t, t_in};

use super::{committed_text, load, lock, native, now, push, repo_of, save, view_with, who};
use crate::session::Sessions;

pub(super) fn offer(repo: &Path, decided: &[String]) -> Option<Shorter> {
    let mut files = Vec::new();
    let (mut was, mut now) = (0usize, 0usize);
    let mut shown = String::new();
    for path in shorter::paths() {
        let maybe = std::fs::read_to_string(native(repo, path))
            .ok()
            .and_then(|t| shorter::newer(path, &t))
            .is_some_and(|new| !decided.contains(&version(&new)));
        if !maybe {
            continue;
        }
        let Ok(old) = committed_text(repo, path) else {
            continue;
        };
        let Some(new) = shorter::newer(path, &old).filter(|n| !decided.contains(&version(n)))
        else {
            continue;
        };
        let old = old.replace("\r\n", "\n");
        let later = company::front(&old).is_some_and(|(head, _)| {
            company::on_demand(head).is_some() && !company::always_loaded(path)
        });
        if !later {
            was += old.len();
            now += new.len();
        }
        shown.push_str(&format!("{path} {} {}\n", version(&old), version(&new)));
        files.push(ShorterFile {
            path: path.into(),
            old,
            new,
        });
    }
    let tokens = u32::try_from(was.saturating_sub(now) / 3).unwrap_or(u32::MAX);
    (!files.is_empty()).then(|| Shorter {
        shown: version(&shown),
        tokens,
        files,
    })
}

pub(super) fn decide(
    sessions: &Sessions,
    approve: bool,
    shown: &str,
    confirm: Option<&str>,
    by: Option<&str>,
) -> Result<Response, String> {
    let repo = repo_of(sessions)?;
    let by = who(by);
    let _g = lock();
    let mut st = load(sessions)?;
    let Some(o) = offer(&repo, &st.shortened).filter(|o| o.shown == shown) else {
        return Err(t!("그 사이 바뀌어 손대지 않았습니다. 화면을 다시 읽고 보십시오.").into());
    };
    let note = if approve {
        if confirm != Some(crate::web::approve::confirm_word()) {
            return Err(t!("\"수락\"을 직접 쳐야 바꿉니다.").into());
        }
        let what = t_in!(
            dendra_core::lang::repo(&repo),
            "기본 규칙을 새 글로 바꿈({n}개 파일)",
            n = o.files.len()
        )
        .to_string();
        let paths: Vec<String> = o.files.iter().map(|f| f.path.clone()).collect();
        let commit = write(&repo, &o.files, &what)?;
        let mut item = Item {
            id: 0,
            kind: "shorten".into(),
            state: "applied".into(),
            what,
            why: t!("고친 적 없는 기본 규칙 파일을 Dendra의 지금 글로 바꿨습니다.").to_string(),
            ask: None,
            change: Change::Shorten {
                files: paths.clone(),
            },
            commit: None,
            paths: Vec::new(),
            undo_commit: None,
            new_node: None,
            by: by.clone(),
            at: now(sessions),
            decided_by: Some(by),
            decided_at: Some(now(sessions)),
            no_ask: None,
            asked: Vec::new(),
            node: None,
            conflict: None,
            replaces: None,
            replaced: None,
            near: None,
            links: Vec::new(),
            linked: Vec::new(),
            sides: None,
            word: false,
            agreed: None,
            reworded: false,
        };
        item.commit = Some(commit);
        item.paths = paths;
        push(&mut st, item);
        t!("기본 규칙을 바꿨습니다.")
    } else {
        t!("그대로 둡니다. 다시 묻지 않습니다.")
    };
    st.shortened.extend(o.files.iter().map(|f| version(&f.new)));
    save(sessions, &st)?;
    drop(_g);
    view_with(sessions, vec![note.to_string()])
}

fn write(repo: &Path, files: &[ShorterFile], what: &str) -> Result<String, String> {
    let mut was: Vec<(std::path::PathBuf, Vec<u8>)> = Vec::new();
    let back = |was: &[(std::path::PathBuf, Vec<u8>)]| {
        for (p, b) in was {
            let _ = std::fs::write(p, b);
        }
    };
    for f in files {
        let at = native(repo, &f.path);
        let cur = match committed_text(repo, &f.path) {
            Ok(c) if c.replace("\r\n", "\n") == f.old => c,
            _ => {
                back(&was);
                return Err(
                    t!("그 사이 바뀌어 손대지 않았습니다. 화면을 다시 읽고 보십시오.").into(),
                );
            }
        };
        let new = if cur.contains("\r\n") {
            f.new.replace('\n', "\r\n")
        } else {
            f.new.clone()
        };
        was.push((at.clone(), cur.into_bytes()));
        if let Err(e) = std::fs::write(&at, new) {
            back(&was);
            return Err(format!("{}: {e}", f.path));
        }
    }
    let paths: Vec<String> = files.iter().map(|f| f.path.clone()).collect();
    super::commit(repo, &paths, what).inspect_err(|_| back(&was))
}

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::{Board, Change, git, sync};
use crate::git::{self as vcs, Opts};

const FILE: &str = "dendra-unrecorded.json";

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Entry {
    pub files: Vec<(String, String)>,
    pub action: String,
    pub number: u32,
    pub op: Option<sync::Op>,
}

fn admin_dir(place: &Path) -> Option<PathBuf> {
    let dot = place.join(".git");
    if dot.is_dir() {
        return Some(dot);
    }
    let text = std::fs::read_to_string(&dot).ok()?;
    let dir = text.trim().strip_prefix("gitdir:")?.trim();
    Some(place.join(dir))
}

pub(super) fn load(place: &Path) -> Vec<Entry> {
    admin_dir(place)
        .and_then(|d| std::fs::read(d.join(FILE)).ok())
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

pub(super) fn save(place: &Path, entries: &[Entry]) {
    let Some(path) = admin_dir(place).map(|d| d.join(FILE)) else {
        return;
    };
    let r = if entries.is_empty() {
        match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        }
    } else {
        serde_json::to_vec(entries)
            .map_err(|e| e.to_string())
            .and_then(|b| std::fs::write(&path, b).map_err(|e| e.to_string()))
    };
    if let Err(e) = r {
        eprintln!("dndr daemon: {}: {e}", path.display());
    }
}

pub(super) fn read(place: &Path, file: &str) -> Option<String> {
    std::fs::read_to_string(place.join(crate::paths::native(file))).ok()
}

fn clean(place: &Path, files: &[(String, String)]) -> bool {
    let specs: Vec<String> = files
        .iter()
        .map(|(p, _)| format!(":(literal){p}"))
        .collect();
    let mut args = vec!["status", "--porcelain", "--untracked-files=all", "--"];
    args.extend(specs.iter().map(String::as_str));
    vcs::text(place, &args, &Opts::new(git::GIT_TIMEOUT).read_only())
        .is_ok_and(|s| s.trim().is_empty())
}

impl Board {
    pub(super) fn record_late(&self, e: &Entry, commit: &str) {
        if let (Some(r), Some(op)) = (&self.recorder, &e.op) {
            let ch = Change {
                commit: Some(commit.to_string()),
                ..Change::none()
            };
            r(e.number, op, &ch);
        }
    }

    pub(super) fn retry_entries(&self, entries: Vec<Entry>, skip: &[String]) -> Vec<Entry> {
        let mut left = Vec::new();
        let mut done: Vec<(String, String)> = Vec::new();
        for e in entries {
            if e.files.iter().any(|(p, _)| skip.contains(p)) {
                left.push(e);
                continue;
            }
            if let Some((_, hash)) = done
                .iter()
                .find(|(f, _)| e.files.iter().all(|(p, _)| p == f))
            {
                self.record_late(&e, hash);
                continue;
            }
            if clean(&self.place, &e.files) {
                continue;
            }
            let ours = e
                .files
                .iter()
                .all(|(p, text)| read(&self.place, p).as_ref() == Some(text));
            if !ours {
                left.push(e);
                continue;
            }
            let paths: Vec<String> = e.files.iter().map(|(p, _)| p.clone()).collect();
            let author = self.author.as_ref().map(|a| a());
            match git::commit_paths_as(&self.place, &paths, &e.action, author.as_deref()) {
                Ok(hash) => {
                    self.record_late(&e, &hash);
                    done.extend(paths.into_iter().map(|p| (p, hash.clone())));
                }
                Err(_) => left.push(e),
            }
        }
        left
    }

    pub fn retry_unrecorded(&self) -> usize {
        let entries = load(&self.place);
        if entries.is_empty() {
            return 0;
        }
        let left = self.retry_entries(entries, &[]);
        save(&self.place, &left);
        count(&left)
    }

    pub fn unrecorded(&self) -> usize {
        let entries = load(&self.place);
        if entries.is_empty() {
            return 0;
        }
        count(
            &entries
                .into_iter()
                .filter(|e| !clean(&self.place, &e.files))
                .collect::<Vec<_>>(),
        )
    }
}

fn count(entries: &[Entry]) -> usize {
    entries
        .iter()
        .flat_map(|e| e.files.iter())
        .map(|(p, _)| {
            p.strip_prefix("board/comments/")
                .and_then(|r| r.split('/').next())
                .and_then(|n| n.parse::<u32>().ok())
                .or_else(|| super::number_of(p.rsplit('/').next().unwrap_or(p)))
                .map_or_else(|| p.clone(), |n| n.to_string())
        })
        .collect::<BTreeSet<_>>()
        .len()
}

use std::fs::{self, File};
use std::io;
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;

use dendra_core::adapter::{Adapter, TranscriptPlace};
use dendra_core::t;

#[derive(Debug, PartialEq, Eq)]
pub enum Saved {
    Copied(PathBuf),
    NoOriginal,
    Unsupported,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Ensured {
    Present,
    Restored(PathBuf),
    Missing,
    Unsupported,
}

pub struct Backup {
    dir: PathBuf,
}

impl Backup {
    pub fn new(dir: PathBuf) -> Self {
        Backup { dir }
    }

    fn copy_path(&self, adapter: &dyn Adapter, place: &TranscriptPlace) -> Result<PathBuf, String> {
        let name = place.home.file_name().ok_or_else(|| {
            t!(
                "대화 기록 파일 이름이 없습니다: {path}",
                path = place.home.display()
            )
        })?;
        Ok(self.dir.join(adapter.provider()).join(name))
    }

    pub fn copy_of(&self, provider: &str, session_id: &str) -> PathBuf {
        self.dir.join(provider).join(format!("{session_id}.jsonl"))
    }

    pub fn save(
        &self,
        adapter: &dyn Adapter,
        session_id: &str,
        cwd: &Path,
    ) -> Result<Saved, String> {
        let Some(place) = adapter.transcript(session_id, cwd)? else {
            return Ok(Saved::Unsupported);
        };
        let Some(found) = &place.found else {
            return Ok(Saved::NoOriginal);
        };
        let copy = self.copy_path(adapter, &place)?;
        let src = place.root.join(found);
        replace_with_copy(&src, &copy, false).map_err(|e| {
            t!(
                "대화 기록 사본을 만들 수 없습니다: {src} → {copy}: {e}",
                src = src.display(),
                copy = copy.display(),
                e = e
            )
        })?;
        let origin = origin_path(&copy);
        let rel = found.to_str().ok_or_else(|| {
            t!(
                "대화 기록 경로가 UTF-8이 아닙니다: {path}",
                path = found.display()
            )
        })?;
        if fs::read_to_string(&origin).ok().as_deref() != Some(rel) {
            fs::write(&origin, rel).map_err(|e| {
                t!(
                    "대화 기록 출처를 적을 수 없습니다: {path}: {e}",
                    path = origin.display(),
                    e = e
                )
            })?;
        }
        Ok(Saved::Copied(copy))
    }

    pub fn ensure(
        &self,
        adapter: &dyn Adapter,
        session_id: &str,
        cwd: &Path,
    ) -> Result<Ensured, String> {
        let Some(place) = adapter.transcript(session_id, cwd)? else {
            return Ok(Ensured::Unsupported);
        };
        if place.found.is_some() {
            return Ok(Ensured::Present);
        }
        let copy = self.copy_path(adapter, &place)?;
        if !copy.is_file() {
            return Ok(Ensured::Missing);
        }
        let rel = fs::read_to_string(origin_path(&copy))
            .ok()
            .map(PathBuf::from)
            .filter(|p| is_plain_relative(p))
            .unwrap_or_else(|| place.home.clone());
        let target = place.root.join(&rel);
        replace_with_copy(&copy, &target, true).map_err(|e| {
            t!(
                "대화 기록 사본을 되돌릴 수 없습니다: {copy} → {target}: {e}",
                copy = copy.display(),
                target = target.display(),
                e = e
            )
        })?;
        Ok(Ensured::Restored(target))
    }
}

fn origin_path(copy: &Path) -> PathBuf {
    let mut s = copy.as_os_str().to_os_string();
    s.push(".origin");
    PathBuf::from(s)
}

fn is_plain_relative(p: &Path) -> bool {
    p.components().count() > 0 && p.components().all(|c| matches!(c, Component::Normal(_)))
}

fn replace_with_copy(src: &Path, dst: &Path, touch: bool) -> io::Result<()> {
    let dir = dst
        .parent()
        .ok_or_else(|| io::Error::other(t!("대상 폴더가 없습니다")))?;
    fs::create_dir_all(dir)?;
    let tmp = dendra_core::personal::store::tmp_beside(dst);
    let result = (|| {
        fs::copy(src, &tmp)?;
        if touch {
            File::options()
                .write(true)
                .open(&tmp)?
                .set_modified(SystemTime::now())?;
        }
        fs::rename(&tmp, dst)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use dendra_core::adapter::{OpenRequest, Opened};
    use std::time::Duration;

    struct Fake {
        root: PathBuf,
    }

    impl Adapter for Fake {
        fn provider(&self) -> &'static str {
            "claude"
        }
        fn fixes_session_id(&self) -> bool {
            true
        }
        fn open(&self, _req: &OpenRequest<'_>) -> Result<Opened, String> {
            Err("시험에서는 띄우지 않는다".into())
        }
        fn transcript(&self, sid: &str, cwd: &Path) -> Result<Option<TranscriptPlace>, String> {
            let file = format!("{sid}.jsonl");
            let home = PathBuf::from(cwd.file_name().unwrap()).join(&file);
            let found = fs::read_dir(&self.root)
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| PathBuf::from(e.file_name()).join(&file))
                .find(|rel| self.root.join(rel).is_file());
            Ok(Some(TranscriptPlace {
                root: self.root.clone(),
                found,
                home,
            }))
        }
    }

    struct NoTranscripts;
    impl Adapter for NoTranscripts {
        fn provider(&self) -> &'static str {
            "codex"
        }
        fn fixes_session_id(&self) -> bool {
            false
        }
        fn open(&self, _req: &OpenRequest<'_>) -> Result<Opened, String> {
            Err("시험에서는 띄우지 않는다".into())
        }
    }

    fn temp(name: &str) -> crate::scratch::Scratch {
        crate::scratch::Scratch::new(name)
    }

    fn age(p: &Path) -> Duration {
        SystemTime::now()
            .duration_since(fs::metadata(p).unwrap().modified().unwrap())
            .unwrap_or_default()
    }

    #[test]
    fn 턴이_끝나면_사본을_만들고_원본이_없으면_제자리에_되돌린다() {
        let t = temp("기록 사본");
        let root = t.join(dendra_core::paths::native(r"에이전트 홈\projects"));
        let backup = Backup::new(t.join(dendra_core::paths::native(r"회사 데이터\transcripts")));
        let fake = Fake { root: root.clone() };
        let cwd = &PathBuf::from(dendra_core::paths::native(r"C:\작업 폴더\서비스 가"));
        let sid = "S1";

        assert_eq!(backup.save(&fake, sid, cwd).unwrap(), Saved::NoOriginal);
        assert_eq!(backup.ensure(&fake, sid, cwd).unwrap(), Ensured::Missing);

        let original = root.join(dendra_core::paths::native(r"다른 프로젝트\S1.jsonl"));
        fs::create_dir_all(original.parent().unwrap()).unwrap();
        fs::write(&original, "첫 줄\n").unwrap();
        let Saved::Copied(copy) = backup.save(&fake, sid, cwd).unwrap() else {
            panic!("사본을 만들지 않았다");
        };
        assert_eq!(
            copy,
            t.join(dendra_core::paths::native(
                r"회사 데이터\transcripts\claude\S1.jsonl"
            ))
        );
        assert_eq!(fs::read_to_string(&copy).unwrap(), "첫 줄\n");
        assert_eq!(
            fs::read_to_string(origin_path(&copy)).unwrap(),
            dendra_core::paths::native(r"다른 프로젝트\S1.jsonl")
        );

        assert_eq!(backup.ensure(&fake, sid, cwd).unwrap(), Ensured::Present);
        fs::write(&original, "첫 줄\n둘째 줄\n").unwrap();
        backup.save(&fake, sid, cwd).unwrap();
        assert_eq!(fs::read_to_string(&copy).unwrap(), "첫 줄\n둘째 줄\n");

        let old = SystemTime::now() - Duration::from_secs(40 * 24 * 3600);
        File::options()
            .write(true)
            .open(&copy)
            .unwrap()
            .set_modified(old)
            .unwrap();

        fs::remove_dir_all(original.parent().unwrap()).unwrap();
        assert_eq!(
            backup.ensure(&fake, sid, cwd).unwrap(),
            Ensured::Restored(original.clone())
        );
        assert_eq!(fs::read_to_string(&original).unwrap(), "첫 줄\n둘째 줄\n");
        assert!(
            age(&original) < Duration::from_secs(60),
            "시각이 지금이 아니다"
        );
        assert!(copy.is_file());
        let leftovers: Vec<_> = fs::read_dir(original.parent().unwrap())
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .collect();
        assert_eq!(leftovers, vec![std::ffi::OsString::from("S1.jsonl")]);
    }

    #[test]
    fn 출처가_없거나_뿌리_밖이면_작업_폴더_자리로_되돌린다() {
        let t = temp("기록 출처");
        let root = t.join("projects");
        let backup = Backup::new(t.join("transcripts"));
        let fake = Fake { root: root.clone() };
        let cwd = &PathBuf::from(dendra_core::paths::native(r"C:\작업 폴더\서비스 나"));
        let copy = t.join(dendra_core::paths::native(r"transcripts\claude\S2.jsonl"));
        fs::create_dir_all(copy.parent().unwrap()).unwrap();
        fs::write(&copy, "기록\n").unwrap();
        let home = root.join(dendra_core::paths::native(r"서비스 나\S2.jsonl"));

        let absolute = if cfg!(windows) {
            r"C:\밖\S2.jsonl"
        } else {
            "/밖/S2.jsonl"
        };
        let up = dendra_core::paths::native(r"..\..\밖\S2.jsonl");
        for origin in [None, Some(up.as_str()), Some(absolute), Some("")] {
            match origin {
                Some(o) => fs::write(origin_path(&copy), o).unwrap(),
                None => {
                    let _ = fs::remove_file(origin_path(&copy));
                }
            }
            assert_eq!(
                backup.ensure(&fake, "S2", cwd).unwrap(),
                Ensured::Restored(home.clone()),
                "출처 {origin:?}"
            );
            assert_eq!(fs::read_to_string(&home).unwrap(), "기록\n");
            fs::remove_file(&home).unwrap();
        }
        assert!(!t.join("밖").exists());
    }

    #[test]
    fn 지원하지_않는_어댑터는_아무것도_하지_않는다() {
        let t = temp("기록 미지원");
        let backup = Backup::new(t.join("transcripts"));
        let cwd = Path::new(r"C:\작업");
        assert_eq!(
            backup.save(&NoTranscripts, "S", cwd).unwrap(),
            Saved::Unsupported
        );
        assert_eq!(
            backup.ensure(&NoTranscripts, "S", cwd).unwrap(),
            Ensured::Unsupported
        );
        assert!(fs::read_dir(&t).unwrap().next().is_none());
    }
}

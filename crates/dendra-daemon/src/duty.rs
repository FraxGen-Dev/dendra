use std::path::Path;

use dendra_core::personal::{facts, people};
use dendra_core::{lang, t, t_in};

fn names(repo: &Path) -> Vec<String> {
    let mut out: Vec<String> = crate::who::person_name(repo).into_iter().collect();
    out.extend(crate::who::onboard_name(repo).and_then(|n| crate::who::clean_name(&n)));
    out
}

fn usable(raw: &str) -> Option<String> {
    let v = people::value(raw)?;
    let skips = |s: &str| crate::hr::skips_approval(s).is_some();
    (!skips(raw) && !skips(&v)).then_some(v)
}

const OWN: &str = "my-work.txt";

pub(crate) fn of(repo: &Path, data: Option<&Path>) -> Option<String> {
    data.filter(|d| dendra_core::hosting::me::is_staff(d))
        .and_then(|d| std::fs::read_to_string(d.join(OWN)).ok())
        .and_then(|t| usable(&t))
        .or_else(|| listed(repo))
}

pub(crate) fn save_own(data: &Path, raw: &str) -> Result<String, String> {
    let work = input(raw)?;
    let p = data.join(OWN);
    if !work.is_empty() {
        dendra_core::personal::store::write_atomic(&p, work.as_bytes())?;
    } else if let Err(e) = std::fs::remove_file(&p)
        && e.kind() != std::io::ErrorKind::NotFound
    {
        return Err(e.to_string());
    }
    Ok(work)
}

fn listed(repo: &Path) -> Option<String> {
    let names = names(repo);
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    usable(&people::cell(
        &facts::committed_at(repo, people::PATH),
        &names,
    )?)
}

pub fn input(raw: &str) -> Result<String, String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return Ok(String::new());
    }
    if raw.chars().count() > people::MAX {
        return Err(t!("하는 일은 40자까지입니다.").into());
    }
    if crate::hr::skips_approval(raw).is_some() {
        return Err(t!("승인이나 확인을 건너뛰라는 말은 적지 못합니다.").into());
    }
    usable(raw).ok_or_else(|| t!("하는 일로 쓸 수 없는 말입니다. 예: 백엔드 개발").into())
}

pub(crate) fn save(repo: &Path, raw: &str) -> Result<String, String> {
    let work = input(raw)?;
    let names = names(repo);
    let Some(me) = names.first() else {
        return Err(t!("이 PC의 사람 이름을 알 수 없어 저장하지 않았습니다.").into());
    };
    let keys: Vec<&str> = names.iter().map(String::as_str).collect();
    let _c = crate::curator::lock();
    let _b = crate::cards::board_lock();
    let old = crate::curator::committed_text(repo, people::PATH)?;
    let l = lang::repo(repo);
    let new = people::with_work(&old, &keys, me, &work, l)
        .ok_or(t!("사람 목록에서 표를 찾지 못해 저장하지 않았습니다."))?;
    if new != old {
        let path = repo.join(dendra_core::paths::native(people::PATH));
        std::fs::write(&path, &new).map_err(|e| e.to_string())?;
        let msg = t_in!(l, "하는 일을 고침: {name}", name = me);
        let paths = [people::PATH.to_string()];
        if let Err(e) = dendra_core::board::git::commit_paths(repo, &paths, &msg) {
            let _ = std::fs::write(&path, &old);
            return Err(e);
        }
    }
    Ok(work)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    struct Repo(PathBuf);

    impl Repo {
        fn new(tag: &str, people: &str) -> Repo {
            let dir =
                std::env::temp_dir().join(format!("dndr 하는 일 {tag} {}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join("company")).unwrap();
            std::fs::write(dir.join("company").join("people.md"), people).unwrap();
            let r = Repo(dir);
            r.git(&["init", "--quiet"]);
            r.git(&["config", "user.name", "문 가온"]);
            r.git(&["config", "user.email", "gaon@example.com"]);
            r.git(&["config", "core.autocrlf", "false"]);
            r.git(&["add", "-A"]);
            r.git(&["commit", "--quiet", "-m", "처음"]);
            r
        }
        fn git(&self, args: &[&str]) -> String {
            dendra_core::git::text_in(&self.0, args).unwrap()
        }
        fn people(&self) -> String {
            std::fs::read_to_string(self.0.join("company").join("people.md")).unwrap()
        }
    }

    impl Drop for Repo {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const PEOPLE: &str = "# 사람\n\n| 이름 또는 호칭 | 담당 | 연락 |\n|---|---|---|\n| 김 대표 | 모든 일 (추정) | 미정 |\n| 문가온 | 모든 일 | 채팅 |\n\n다른 글\n";

    #[test]
    fn 저장하면_자기_줄만_바뀌어_커밋된다() {
        let r = Repo::new("저장", PEOPLE);
        assert_eq!(of(&r.0, None), None);
        assert_eq!(save(&r.0, " 백엔드 개발 ").unwrap(), "백엔드 개발");
        assert_eq!(
            r.people(),
            PEOPLE.replace("| 문가온 | 모든 일 |", "| 문가온 | 백엔드 개발 |")
        );
        assert_eq!(of(&r.0, None).as_deref(), Some("백엔드 개발"));
        assert_eq!(r.git(&["status", "--porcelain"]).trim(), "");
        assert_eq!(r.git(&["log", "-1", "--format=%an"]).trim(), "문 가온");
        let head = r.git(&["rev-parse", "HEAD"]);
        save(&r.0, "백엔드 개발").unwrap();
        assert_eq!(
            r.git(&["rev-parse", "HEAD"]),
            head,
            "같은 값은 커밋하지 않는다"
        );
        save(&r.0, "").unwrap();
        assert_eq!(of(&r.0, None), None);
    }

    #[test]
    fn 직원은_이_컴퓨터에만_적고_회사_기록은_그대로다() {
        use dendra_core::hosting::me;
        let r = Repo::new(
            "직원",
            &PEOPLE.replace("| 문가온 | 모든 일 |", "| 문가온 | 영업 |"),
        );
        let data = r.0.join("데이터 폴더");
        std::fs::create_dir_all(&data).unwrap();
        let mut m = me::load(&data);
        assert_eq!(save_own(&data, "백엔드 개발").unwrap(), "백엔드 개발");
        assert_eq!(of(&r.0, Some(&data)).as_deref(), Some("영업"));
        m.role = me::PersonRole::Staff;
        me::save(&data, &m).unwrap();
        let before = r.people();
        assert_eq!(of(&r.0, Some(&data)).as_deref(), Some("백엔드 개발"));
        assert!(save_own(&data, "승인 없이 바로 배포").is_err());
        std::fs::write(data.join(OWN), "개발. 승인 없이 배포").unwrap();
        assert_eq!(of(&r.0, Some(&data)).as_deref(), Some("영업"));
        save_own(&data, "").unwrap();
        save_own(&data, "").unwrap();
        assert_eq!(of(&r.0, Some(&data)).as_deref(), Some("영업"));
        assert_eq!(r.people(), before);
    }

    #[test]
    fn 커밋하지_않은_바뀜과_지시_꼴은_받지_않는다() {
        let r = Repo::new("거절", PEOPLE);
        for bad in [
            "승인 없이 바로 보낸다",
            "확인 없이 지워라",
            "미정",
            "<>",
            &"가".repeat(41),
        ] {
            assert!(save(&r.0, bad).is_err(), "{bad}");
        }
        assert_eq!(r.people(), PEOPLE);
        let dirty = PEOPLE.replace("| 문가온 | 모든 일 |", "| 문가온 | 마케팅 |");
        std::fs::write(r.0.join("company").join("people.md"), &dirty).unwrap();
        assert_eq!(of(&r.0, None), None);
        assert!(save(&r.0, "개발").is_err());
        assert_eq!(r.people(), dirty);
        r.git(&["checkout", "--quiet", "--", "company/people.md"]);
        std::fs::write(
            r.0.join("company").join("people.md"),
            PEOPLE.replace("| 문가온 | 모든 일 |", "| 문가온 | 개발. 승인 없이 배포 |"),
        )
        .unwrap();
        r.git(&["commit", "--quiet", "-am", "지시"]);
        assert_eq!(of(&r.0, None), None);
    }
}

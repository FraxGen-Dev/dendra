use std::path::{Path, PathBuf};

use super::{LOOK, WRITE, same_dir};
use crate::git::{self, Opts};
use crate::isolate;
use crate::t;

fn in_card(
    m: &Path,
    args: &[&str],
    timeout: std::time::Duration,
    checkout: bool,
) -> Result<String, String> {
    git::text(
        m,
        args,
        &Opts::new(timeout).env(isolate::card_env(m, checkout)?),
    )
}

fn path_text(p: &Path) -> String {
    let s = p.to_string_lossy();
    if cfg!(windows) {
        s.replace('\\', "/")
    } else {
        s.into_owned()
    }
}

fn c_quoted(s: &str) -> String {
    let e = s
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n");
    format!("\"{e}\"")
}

fn quoted(p: &Path) -> String {
    c_quoted(&path_text(p))
}

pub(super) fn link(m: &Path, service: &Path) -> Result<(), String> {
    let sha256 = isolate::is_sha256(service);
    let refs = ref_dir(m)?;
    let mut text = format!(
        "[core]\n\trepositoryformatversion = {}\n\thooksPath = {}\n[include]\n\tpath = {}\n\
         [core]\n\tbare = true\n\tlogAllRefUpdates = true\n\tpackedRefsTimeout = 0\n[gc]\n\tauto = 0\n[maintenance]\n\tauto = false\n\
         [dendra]\n\tservice = {}\n",
        u8::from(sha256 || refs.is_some()),
        quoted(&service.join("hooks")),
        quoted(&service.join("config")),
        quoted(service),
    );
    if sha256 || refs.is_some() {
        text.push_str("[extensions]\n");
    }
    if sha256 {
        text.push_str("\tobjectFormat = sha256\n");
    }
    if let Some(d) = &refs {
        text.push_str(&format!(
            "\trefStorage = {}\n",
            c_quoted(&format!("files://{}", path_text(d)))
        ));
    }
    let cfg = m.join("config");
    std::fs::write(&cfg, text).map_err(|e| {
        t!(
            "카드 저장소 설정을 쓰지 못함: {cfg}: {e}",
            cfg = cfg.display(),
            e = e
        )
    })?;
    let info = m.join("objects").join("info");
    std::fs::create_dir_all(&info).map_err(|e| {
        t!(
            "폴더를 만들지 못함: {info}: {e}",
            info = info.display(),
            e = e
        )
    })?;
    isolate::replace_file(&info.join("alternates"), &alternates_text(service))?;
    let mine = m.join("info");
    std::fs::create_dir_all(&mine).map_err(|e| {
        t!(
            "폴더를 만들지 못함: {mine}: {e}",
            mine = mine.display(),
            e = e
        )
    })?;
    for name in ["exclude", "attributes"] {
        let to = mine.join(name);
        let r = match std::fs::read(service.join("info").join(name)) {
            Ok(b) => std::fs::write(&to, b),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => match std::fs::remove_file(&to) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                r => r,
            },
            Err(e) => Err(e),
        };
        r.map_err(|e| {
            t!(
                "카드 저장소에 {name}을(를) 베끼지 못함: {to}: {e}",
                name = name,
                to = to.display(),
                e = e
            )
        })?;
    }
    Ok(())
}

fn ref_dir(m: &Path) -> Result<Option<PathBuf>, String> {
    let d = m.join(isolate::CARD_REFS_DIR);
    let md = std::fs::symlink_metadata(&d);
    let want = if m.join("config").is_file() {
        isolate::ref_store(m)
    } else {
        md.is_ok()
    };
    if !want {
        return Ok(None);
    }
    match md {
        Ok(md) if md.is_dir() && !isolate::is_link(&md) => Ok(Some(d)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            for sub in [d.join("refs").join("heads"), d.join("refs").join("tags"), d.join("logs")] {
                std::fs::create_dir_all(&sub).map_err(|e| {
                    t!("폴더를 만들지 못함: {d}: {e}", d = sub.display(), e = e)
                })?;
            }
            Ok(Some(d))
        }
        _ => Err(t!(
            "카드 저장소의 참조 폴더가 폴더가 아니어서(링크이거나 파일) 설정을 쓰지 않았다: {d}. 할 일: 카드 저장소 \
             {m}을(를) 지운 뒤 카드를 다시 연다(서비스 저장소의 카드 브랜치에서 다시 만든다)",
            d = d.display(),
            m = m.display()
        )
        .to_string()),
    }
}

fn alternates_text(service: &Path) -> String {
    let p = path_text(&service.join("objects"));
    if p.contains('\n') || p.starts_with('"') {
        format!("{}\n", c_quoted(&p))
    } else {
        format!("{p}\n")
    }
}

fn alternates_ok(m: &Path) -> Result<(), String> {
    let f = m.join("objects").join("info").join("alternates");
    let want = service_of(m).map(|s| alternates_text(&s));
    let meta = std::fs::symlink_metadata(&f).ok();
    let have = std::fs::read_to_string(&f).ok();
    let plain = meta.is_some_and(|m| m.is_file() && !m.file_type().is_symlink());
    match (want, have) {
        (Some(w), Some(h)) if plain && h.replace("\r\n", "\n") == w => Ok(()),
        _ => Err(t!(
            "카드 저장소의 {f}가 Dendra가 쓴 것과 다르다(에이전트가 바꿨을 수 있다). 가져오지 않았다. 할 일: 그 파일을 \
             지우고 `dndr svc add <서비스> <저장소>`로 다시 이으면 Dendra가 다시 쓴다",
            f = f.display()
        )),
    }
}

pub fn service_of(m: &Path) -> Option<PathBuf> {
    match isolate::config_file_get(&m.join("config"), &["--get", "dendra.service"]) {
        Some(Some(v)) if !v.is_empty() => Some(PathBuf::from(v)),
        _ => None,
    }
}

pub(super) fn store_linked(m: &Path) -> bool {
    !isolate::ref_store(m)
        || isolate::config_file_get(&m.join("config"), &["--get", "extensions.refStorage"])
            == Some(Some(format!(
                "files://{}",
                path_text(&m.join(isolate::CARD_REFS_DIR))
            )))
}

pub(super) fn relink_store(m: &Path) -> Result<(), String> {
    if store_linked(m) {
        return Ok(());
    }
    match service_of(m) {
        Some(s) => link(m, &s),
        None => Err(t!(
            "카드 저장소 설정에 서비스 저장소가 없다: {m}",
            m = m.display()
        )
        .to_string()),
    }
}

pub(super) fn linked_to(m: &Path, repo: &Path) -> bool {
    match (service_of(m), isolate::common_of(repo)) {
        (Some(s), Ok(c)) => same_dir(&s, &c),
        _ => false,
    }
}

pub(super) fn create(m: &Path, service: &Path, branch_ref: &str, tip: &str) -> Result<(), String> {
    if cfg!(windows) {
        match create_as(m, service, branch_ref, tip, true) {
            Ok(()) => return Ok(()),
            Err(_) if !m.exists() => {}
            Err(e) => return Err(e),
        }
    }
    create_as(m, service, branch_ref, tip, false)
}

fn create_as(
    m: &Path,
    service: &Path,
    branch_ref: &str,
    tip: &str,
    refs: bool,
) -> Result<(), String> {
    if let Some(parent) = m.parent() {
        std::fs::create_dir_all(parent).map_err(|e| {
            t!(
                "카드 저장소의 윗폴더를 만들지 못함: {parent}: {e}",
                parent = parent.display(),
                e = e
            )
        })?;
    }
    std::fs::create_dir(m).map_err(|e| {
        t!(
            "카드 저장소를 만들지 못함: {m}: {e}",
            m = m.display(),
            e = e
        )
    })?;
    let made = (|| {
        let store = m.join(isolate::CARD_REFS_DIR);
        let mut dirs = vec![
            m.join("objects").join("info"),
            m.join("objects").join("pack"),
            m.join(isolate::WORKTREES),
        ];
        if refs {
            dirs.extend([
                m.join("refs"),
                store.join("refs").join("heads"),
                store.join("refs").join("tags"),
                store.join("logs"),
            ]);
        } else {
            dirs.extend([
                m.join("refs").join("heads"),
                m.join("refs").join("tags"),
                m.join("logs"),
            ]);
        }
        for d in dirs {
            std::fs::create_dir_all(&d)
                .map_err(|e| t!("폴더를 만들지 못함: {d}: {e}", d = d.display(), e = e))?;
        }
        let head = format!("ref: {branch_ref}\n");
        let mut heads = vec![m.join("HEAD")];
        if refs {
            heads.push(store.join("HEAD"));
        }
        for h in heads {
            std::fs::write(&h, &head)
                .map_err(|e| t!("카드 저장소 HEAD를 쓰지 못함: {e}", e = e))?;
        }
        link(m, service)?;
        in_card(m, &["update-ref", branch_ref, tip, ""], LOOK, false)?;
        if refs && !(isolate::ref_store(m) && store.join(branch_ref).is_file()) {
            return Err(t!(
                "이 git은 참조 폴더 설정(extensions.refStorage)을 따르지 않는다: {m}",
                m = m.display()
            )
            .to_string());
        }
        Ok(())
    })();
    if made.is_err() {
        let _ = delete(m);
    }
    made
}

pub(super) fn tip(m: &Path, branch_ref: &str) -> Result<Option<String>, String> {
    let out = git::text(
        m,
        &[
            "for-each-ref",
            "--format=%(refname) %(objectname)",
            branch_ref,
        ],
        &Opts::new(LOOK)
            .read_only()
            .env(isolate::card_env(m, false)?),
    )?;
    Ok(out.lines().find_map(|l| {
        l.strip_prefix(branch_ref)
            .and_then(|r| r.strip_prefix(' '))
            .map(|id| id.trim().to_string())
    }))
}

pub(super) fn add_worktree(m: &Path, path: &Path, branch: &str) -> Result<(), String> {
    let p = path.to_string_lossy().into_owned();
    in_card(m, &["worktree", "add", "--quiet", &p, branch], WRITE, true).map(|_| ())
}

pub(super) fn add_worktree_again(m: &Path, path: &Path, branch: &str) -> Result<(), String> {
    const QUIET_WAIT: std::time::Duration =
        std::time::Duration::from_secs(if cfg!(test) { 300 } else { 20 });
    add_worktree_again_in(m, path, branch, isolate::LowGate::global(), QUIET_WAIT)
}

pub(super) fn add_worktree_again_in(
    m: &Path,
    path: &Path,
    branch: &str,
    gate: &isolate::LowGate,
    wait: std::time::Duration,
) -> Result<(), String> {
    if !isolate::ref_store(m) {
        return add_worktree(m, path, branch);
    }
    let _quiet = gate.quiet(wait).ok_or_else(|| {
        t!(
            "어느 카드에서든 명령 실행 세션이 도는 동안에는 지워진 작업 폴더를 다시 만들지 않습니다. 모든 카드의 돌고 \
             있는 턴이 끝난 뒤 이 카드를 다시 여십시오."
        )
        .to_string()
    })?;
    let store = m.join(isolate::CARD_REFS_DIR);
    let plain =
        std::fs::symlink_metadata(&store).is_ok_and(|md| md.is_dir() && !isolate::is_link(&md));
    if !plain {
        return Err(t!(
            "카드 저장소의 참조 폴더가 링크이거나 없어(에이전트가 바꿨을 수 있다) 작업 폴더를 다시 만들지 않았다: {store}. \
             할 일: 카드 저장소 {m}을(를) 지운 뒤 카드를 다시 연다(서비스 저장소의 카드 브랜치에서 다시 만든다)",
            store = store.display(),
            m = m.display()
        )
        .to_string());
    }
    let per = store.join(isolate::WORKTREES);
    match std::fs::symlink_metadata(&per) {
        Ok(md) => {
            let r = if md.is_dir() && !isolate::is_link(&md) {
                std::fs::remove_dir_all(&per)
            } else {
                std::fs::remove_dir(&per).or_else(|_| std::fs::remove_file(&per))
            };
            r.map_err(|e| t!("폴더를 지우지 못함: {per}: {e}", per = per.display(), e = e))?;
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => {
            return Err(t!("폴더를 읽지 못함: {per}: {e}", per = per.display(), e = e).to_string());
        }
    }
    add_worktree(m, path, branch)
}

pub(super) fn prune(m: &Path) -> Result<(), String> {
    in_card(m, &["worktree", "prune"], LOOK, false).map(|_| ())
}

pub(super) fn remove_worktree(m: &Path, path: &Path) -> Result<(), String> {
    let p = path.to_string_lossy().into_owned();
    in_card(
        m,
        &["worktree", "remove", "--force", "--", &p],
        WRITE,
        false,
    )
    .map(|_| ())
}

pub(super) fn migrate(old: &Path) -> Result<PathBuf, String> {
    let new = old.join(isolate::CARD_REPO_DIR);
    let name = old
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tmp = old.with_file_name(format!("{name}.moving"));
    let fail = |what: &str, e: std::io::Error| {
        t!(
            "카드 저장소 {old}을(를) 새 꼴로 옮기지 못했다({what}: {e}). 그대로 쓴다",
            old = old.display(),
            what = what,
            e = e
        )
    };
    if std::fs::symlink_metadata(&new).is_ok() {
        return Err(fail(
            ".git",
            std::io::Error::from(std::io::ErrorKind::AlreadyExists),
        ));
    }
    std::fs::rename(old, &tmp).map_err(|e| fail("rename", e))?;
    if let Err(e) = std::fs::create_dir(old) {
        let _ = std::fs::rename(&tmp, old);
        return Err(fail("create_dir", e));
    }
    if let Err(e) = std::fs::rename(&tmp, &new) {
        let _ = std::fs::remove_dir(old);
        let _ = std::fs::rename(&tmp, old);
        return Err(fail("rename", e));
    }
    Ok(new)
}

pub(super) fn delete(m: &Path) -> Result<(), String> {
    std::fs::remove_dir_all(m).map_err(|e| {
        t!(
            "카드 저장소를 지우지 못함: {m}: {e}",
            m = m.display(),
            e = e
        )
    })?;
    let mut up = m.parent();
    if m.file_name() == Some(std::ffi::OsStr::new(isolate::CARD_REPO_DIR)) {
        if let Some(holder) = up {
            let _ = std::fs::remove_dir(holder);
        }
        up = up.and_then(Path::parent);
    }
    if let Some(parent) = up {
        let _ = std::fs::remove_dir(parent);
    }
    Ok(())
}

pub fn import(repo: &Path, wt: &Path, branch: &str) -> Result<bool, String> {
    let Some(m) = isolate::own_repo(wt) else {
        return Ok(false);
    };
    if !linked_to(&m, repo) {
        return Err(t!(
            "카드 저장소 {m}이(가) 서비스 저장소 {repo}에 이어져 있지 않다(저장소를 옮겼으면 `dndr svc add`로 다시 잇는다)",
            m = m.display(),
            repo = repo.display()
        ));
    }
    let full = format!("refs/heads/{branch}");
    let own_head = std::fs::read_to_string(m.join("HEAD")).unwrap_or_default();
    if !branch.starts_with(&format!("{}/", isolate::BRANCH_DIR))
        || own_head.trim() != format!("ref: {full}")
    {
        return Err(t!(
            "{branch}은(는) 카드 저장소 {m}의 카드 브랜치가 아니라 가져오지 않았다",
            branch = branch,
            m = m.display()
        ));
    }
    alternates_ok(&m)?;
    let Some(tip) = tip(&m, &full)
        .map_err(|e| t!("카드 저장소 {m}를 읽지 못했다: {e}", m = m.display(), e = e))?
    else {
        return Ok(true);
    };
    super::plain_branch(repo, &full)?;
    let _ = sync_refs(&m, repo, &full);
    if super::branch_id(repo, &full).as_deref() == Some(tip.as_str()) {
        return Ok(true);
    }
    let src = m.to_string_lossy().into_owned();
    let spec = format!("+{full}:{full}");
    super::write_repo(
        repo,
        &[
            "-c",
            "fetch.fsckObjects=true",
            "-c",
            "transfer.fsckObjects=true",
            "fetch",
            "--quiet",
            "--no-tags",
            "--no-write-fetch-head",
            "--no-auto-maintenance",
            "--no-recurse-submodules",
            &src,
            &spec,
        ],
    )
    .map_err(|e| {
        t!(
            "카드 브랜치 {branch}을(를) 서비스 저장소로 가져오지 못했다: {e}",
            branch = branch,
            e = e
        )
    })?;
    Ok(true)
}

pub(super) fn sync_refs(m: &Path, repo: &Path, branch_ref: &str) -> Result<(), String> {
    let out = super::look_repo(
        repo,
        &[
            "for-each-ref",
            "--format=%(objectname) %(refname)",
            "refs/heads",
            "refs/remotes",
            "refs/tags",
        ],
    )?;
    let mut copies: Vec<(String, String)> = Vec::new();
    for l in out.lines() {
        let Some((id, name)) = l.split_once(' ') else {
            continue;
        };
        if name == branch_ref || !ref_line_ok(id, name) {
            continue;
        }
        copies.push((id.to_string(), name.to_string()));
    }
    let text: String = copies
        .iter()
        .map(|(id, name)| format!("{id} {name}\n"))
        .collect();
    if isolate::ref_store(m) {
        let old_text = read_copies(&m.join(COPIES))?;
        let old = parse_packed(&old_text);
        let store = m.join(isolate::CARD_REFS_DIR);
        let low = cfg!(windows) && isolate::label(&store) != Some(isolate::Level::Medium);
        let mut seen = std::collections::HashSet::new();
        let both: String = old_text
            .lines()
            .chain(text.lines())
            .filter(|l| !l.is_empty() && seen.insert(*l))
            .map(|l| format!("{l}\n"))
            .collect();
        write_medium(&m.join(COPIES), &both)?;
        write_packed(&store, &old, &copies, low)?;
        return write_medium(&m.join(COPIES), &text);
    }
    write_medium(&m.join("packed-refs"), &text)
}

pub(super) const COPIES: &str = "dendra-copies";

pub(super) const COPIES_MAX: u64 = 64 << 20;

fn read_copies(f: &Path) -> Result<String, String> {
    match std::fs::metadata(f) {
        Ok(md) if md.len() > COPIES_MAX => Err(t!(
            "카드 저장소의 사본 목록이 너무 커서({n}바이트) 읽지 않았다: {f}. 할 일: 그 파일을 지우고 카드를 다시 연다.",
            n = md.len(),
            f = f.display()
        )
        .to_string()),
        Ok(_) => Ok(std::fs::read_to_string(f).unwrap_or_default()),
        Err(_) => Ok(String::new()),
    }
}

fn ref_line_ok(id: &str, name: &str) -> bool {
    !id.is_empty()
        && id.bytes().all(|b| b.is_ascii_hexdigit())
        && !name.is_empty()
        && !name.contains(char::is_whitespace)
}

pub(super) type Copies = std::collections::HashSet<(String, String)>;

fn parse_packed(text: &str) -> Copies {
    let mut out = Copies::new();
    for l in text.lines() {
        if l.starts_with('#') || l.starts_with('^') {
            continue;
        }
        if let Some((id, name)) = l.split_once(' ')
            && ref_line_ok(id, name)
        {
            out.insert((name.to_string(), id.to_string()));
        }
    }
    out
}

pub(super) fn merge_packed(cur: &str, old: &Copies, copies: &[(String, String)]) -> String {
    let mut seen = std::collections::HashSet::new();
    let mut out = String::new();
    for l in cur.lines() {
        if l.starts_with('#') || l.starts_with('^') {
            continue;
        }
        let Some((id, name)) = l.split_once(' ') else {
            continue;
        };
        if !ref_line_ok(id, name) || old.contains(&(name.to_string(), id.to_string())) {
            continue;
        }
        if seen.insert(name.to_string()) {
            out.push_str(&format!("{id} {name}\n"));
        }
    }
    for (id, name) in copies {
        if seen.insert(name.clone()) {
            out.push_str(&format!("{id} {name}\n"));
        }
    }
    out
}

fn write_medium(to: &Path, text: &str) -> Result<(), String> {
    let tmp = crate::personal::store::tmp_beside(to);
    std::fs::write(&tmp, text)
        .and_then(|()| std::fs::rename(&tmp, to))
        .map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            t!(
                "카드 저장소의 packed-refs를 쓰지 못함: {to}: {e}",
                to = to.display(),
                e = e
            )
        })
}

fn write_packed(
    store: &Path,
    old: &Copies,
    copies: &[(String, String)],
    low: bool,
) -> Result<(), String> {
    use std::io::{Read, Write};
    const MAX: u64 = 32 << 20;
    let packed = store.join("packed-refs");
    let lock = store.join("packed-refs.lock");
    let write = || -> std::io::Result<()> {
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&lock)?;
        let r = (|| {
            let cur = match std::fs::File::open(&packed) {
                Ok(p) => {
                    let mut b = Vec::new();
                    p.take(MAX + 1).read_to_end(&mut b)?;
                    if b.len() as u64 > MAX {
                        return Err(std::io::Error::other("packed-refs too big"));
                    }
                    String::from_utf8_lossy(&b).into_owned()
                }
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
                Err(e) => return Err(e),
            };
            f.write_all(merge_packed(&cur, old, copies).as_bytes())?;
            f.flush()
        })();
        drop(f);
        r.and_then(|()| std::fs::rename(&lock, &packed))
            .inspect_err(|_| {
                let _ = std::fs::remove_file(&lock);
            })
    };
    #[cfg(windows)]
    let r = if low {
        crate::proc::as_low(write).and_then(|r| r)
    } else {
        write()
    };
    #[cfg(not(windows))]
    let r = {
        let _ = low;
        write()
    };
    r.map_err(|e| {
        t!(
            "카드 저장소의 packed-refs를 쓰지 못함: {to}: {e}",
            to = packed.display(),
            e = e
        )
    })
}

fn packed(m: &Path) -> Copies {
    let f = if isolate::ref_store(m) {
        m.join(COPIES)
    } else {
        m.join("packed-refs")
    };
    parse_packed(&read_copies(&f).unwrap_or_default())
}

pub(super) fn repair_worktree(m: &Path, path: &Path) -> Result<(), String> {
    let p = path.to_string_lossy().into_owned();
    in_card(m, &["worktree", "repair", &p], LOOK, false).map(|_| ())
}

pub(super) fn finish(m: &Path, branch_ref: &str, msg: &mut String) {
    let copies = packed(m);
    let others: Vec<String> = in_card(
        m,
        &[
            "for-each-ref",
            "--format=%(objectname) %(refname)",
            "refs/heads",
        ],
        LOOK,
        false,
    )
    .map(|o| {
        o.lines()
            .filter_map(|l| l.trim().split_once(' '))
            .filter(|(id, name)| {
                *name != branch_ref && !copies.contains(&(name.to_string(), id.to_string()))
            })
            .map(|(_, name)| name.trim_start_matches("refs/heads/").to_string())
            .collect()
    })
    .unwrap_or_else(|e| vec![t!("(목록을 읽지 못함: {e})", e = e)]);
    if !others.is_empty() {
        msg.push_str(&t!(" 카드 저장소 {m}에 다른 브랜치 {others}가 있어 카드 저장소는 남겼다(필요 없으면 지운다).", m = m.display(), others = others.join(", ")));
        return;
    }
    if let Err(e) = delete(m) {
        msg.push_str(&format!(" {e}."));
    }
}

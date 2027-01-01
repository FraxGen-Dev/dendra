use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use dendra_core::board::doc::Doc;
use dendra_core::git::{self, Opts};
use dendra_core::{t, t_in};
use serde::{Deserialize, Serialize};

use super::fill::{self, Edit, Loc, table_cells};
use super::flow::{Answers, Ctx, Scope, Val, render};
use super::spec::{Form, Spec};

pub const RECORD: &str = ".dendra/onboarding.json";
const DENDRA_ONLY: &str = "onboarding/";

/// `.dendra/onboarding.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Record {
    pub skeleton: String,
    pub skeleton_hash: String,
    pub dendra: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lang: Option<String>,
    pub created: String,
    #[serde(default)]
    pub updated: Option<String>,
    pub repo_path: String,
    pub answers: Answers,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub who: BTreeMap<String, Stamp>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pending: Vec<Proposal>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub pending_seq: u32,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stamp {
    pub by: String,
    pub at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Proposal {
    pub no: u32,
    pub id: String,
    pub value: String,
    pub by: String,
    pub at: String,
}

#[derive(Debug, Clone)]
pub struct Created {
    pub repo: PathBuf,
    pub commit: String,
    pub service_repos: Vec<(String, String)>,
    pub notes: Vec<String>,
}

pub fn check_target(repo: &Path) -> Result<(), String> {
    if !repo.is_absolute() {
        return Err(t!(
            "지식 저장소 위치는 절대 경로여야 합니다: {path}",
            path = repo.display()
        ));
    }
    if cfg!(windows)
        && repo.components().any(|c| {
            matches!(c, std::path::Component::Normal(n)
                if n.to_string_lossy().contains(['<', '>', ':', '"', '|', '?', '*']))
        })
    {
        return Err(t!(
            "폴더 이름에는 < > : \" | ? * 를 쓸 수 없습니다: {path}",
            path = repo.display()
        ));
    }
    if repo.is_file() {
        return Err(t!(
            "같은 이름의 파일이 있습니다: {path}",
            path = repo.display()
        ));
    }
    if repo.is_dir() {
        let mut it = std::fs::read_dir(repo).map_err(|e| {
            t!(
                "폴더를 읽을 수 없습니다: {path}: {e}",
                path = repo.display(),
                e = e
            )
        })?;
        if it.next().is_some() {
            let known = repo.join(".git").exists() && repo.join("company").is_dir();
            return Err(t!(
                "비어 있지 않은 폴더입니다: {path}. 새 지식 저장소는 빈 폴더나 없는 폴더에만 만듭니다.{more}",
                path = repo.display(),
                more = if known {
                    t!(
                        " 이미 지식 저장소로 보입니다. 만들지 말고 연결하십시오(온보딩의 '이미 있는 지식 저장소 연결', \
                         또는 `dndr connect <폴더>`)."
                    )
                } else {
                    t!(" 다른 위치를 고르십시오.")
                }
            ));
        }
    }
    Ok(())
}

fn rel_path(repo: &Path, rel: &str) -> PathBuf {
    let mut p = repo.to_path_buf();
    for part in rel.split('/') {
        p.push(part);
    }
    p
}

#[derive(Default)]
struct Undo {
    files: Vec<(PathBuf, Option<Vec<u8>>)>,
    dirs: Vec<PathBuf>,
}

impl Undo {
    fn write(&mut self, repo: &Path, rel: &str, bytes: &[u8]) -> Result<(), String> {
        let p = rel_path(repo, rel);
        if let Some(d) = p.parent() {
            self.dirs.extend(missing_dirs(d));
        }
        let before = if p.exists() {
            Some(std::fs::read(&p).map_err(|e| {
                t!(
                    "파일을 읽을 수 없습니다: {path}: {e}",
                    path = p.display(),
                    e = e
                )
            })?)
        } else {
            None
        };
        self.files.push((p, before));
        write_file(repo, rel, bytes)
    }

    fn rollback(self) -> Vec<String> {
        let mut failed = Vec::new();
        for (p, before) in self.files.into_iter().rev() {
            let r = match before {
                Some(b) => std::fs::write(&p, b),
                None => match std::fs::remove_file(&p) {
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
                    r => r,
                },
            };
            if let Err(e) = r {
                failed.push(format!("{}: {e}", p.display()));
            }
        }
        remove_empty_dirs(self.dirs);
        failed
    }
}

fn missing_dirs(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut d = Some(dir);
    while let Some(x) = d {
        if x.exists() || x.as_os_str().is_empty() {
            break;
        }
        out.push(x.to_path_buf());
        d = x.parent();
    }
    out
}

fn remove_empty_dirs(mut dirs: Vec<PathBuf>) {
    dirs.sort_by_key(|d| std::cmp::Reverse(d.components().count()));
    dirs.dedup();
    for d in dirs {
        let _ = std::fs::remove_dir(&d);
    }
}

fn write_file(repo: &Path, rel: &str, bytes: &[u8]) -> Result<(), String> {
    let p = rel_path(repo, rel);
    if let Some(d) = p.parent() {
        std::fs::create_dir_all(d).map_err(|e| {
            t!(
                "폴더를 만들 수 없습니다: {path}: {e}",
                path = d.display(),
                e = e
            )
        })?;
    }
    std::fs::write(&p, bytes).map_err(|e| {
        t!(
            "파일을 쓸 수 없습니다: {path}: {e}",
            path = p.display(),
            e = e
        )
    })
}

fn read_text(repo: &Path, rel: &str) -> Result<String, String> {
    let p = rel_path(repo, rel);
    std::fs::read_to_string(&p).map_err(|e| {
        t!(
            "파일을 읽을 수 없습니다: {path}: {e}",
            path = p.display(),
            e = e
        )
    })
}

fn copy_skeleton_dir(
    spec: &Spec,
    repo: &Path,
    from: &str,
    dest: &str,
    undo: &mut Undo,
) -> Result<Vec<String>, String> {
    let prefix = format!("{from}/");
    let mut out = Vec::new();
    for (p, bytes) in super::skeleton_files(spec.lang()) {
        if let Some(rest) = p.strip_prefix(&prefix) {
            let rel = format!("{dest}/{rest}");
            if rel_path(repo, &rel).exists() {
                return Err(t!("이미 있는 파일입니다: {rel}", rel = rel));
            }
            undo.write(repo, &rel, bytes)?;
            out.push(rel);
        }
    }
    Ok(out)
}

fn group_dirs(spec: &Spec, answers: &Answers, ctx: &Ctx) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for q in &spec.questions {
        let (Some(from), Some(dir)) = (&q.copy, &q.dir) else {
            continue;
        };
        let Some(Val::Group(g)) = answers.get(&q.id).map(|a| &a.val) else {
            continue;
        };
        for i in &g.items {
            let label = super::flow::item_label(i);
            let sc = Scope {
                top: answers,
                item: Some(i),
                item_label: label.as_deref(),
            };
            out.push((from.clone(), render(spec, dir, &sc, ctx, false)));
        }
    }
    out
}

fn write_edits(
    repo: &Path,
    edits: &[(Edit, Option<String>)],
    undo: &mut Undo,
) -> Result<(Vec<String>, Vec<String>), String> {
    let mut by_file: BTreeMap<&str, Vec<&(Edit, Option<String>)>> = BTreeMap::new();
    for e in edits {
        by_file.entry(e.0.file.as_str()).or_default().push(e);
    }
    let mut changed = Vec::new();
    let mut kept = Vec::new();
    for (file, list) in by_file {
        let text = read_text(repo, file)?;
        let mut doc = Doc::parse(&text);
        let mut any = false;
        for (e, was) in list {
            if fill::apply(dendra_core::lang::repo(repo), &mut doc, e, was.as_deref())? {
                any = true;
            } else {
                kept.push(t!(
                    "{file}의 {field}: 손으로 고친 값이 있어 두었습니다.",
                    file = file,
                    field = loc_name(&e.loc)
                ));
            }
        }
        if any {
            let new = doc.render();
            if new != text {
                undo.write(repo, file, new.as_bytes())?;
                changed.push(file.to_string());
            }
        }
    }
    Ok((changed, kept))
}

fn loc_name(l: &Loc) -> String {
    match l {
        Loc::Item(n) | Loc::Section(n) | Loc::Rows(n) => n.clone(),
        Loc::Cell(r, c) => t!("{r} 행 {c}째 칸", r = r, c = c),
        Loc::Title => t!("제목").into(),
    }
}

fn dirty_files(repo: &Path, files: &[&str]) -> Result<Vec<String>, String> {
    if files.is_empty() {
        return Ok(Vec::new());
    }
    let lit: Vec<String> = files.iter().map(|f| format!(":(literal){f}")).collect();
    let mut args = vec![
        "status",
        "--porcelain=v1",
        "-z",
        "--untracked-files=all",
        "--no-renames",
        "--",
    ];
    args.extend(lit.iter().map(String::as_str));
    let out = git::text(repo, &args, &Opts::new(git::TIMEOUT).read_only())?;
    Ok(out
        .split('\0')
        .filter_map(|r| r.get(3..))
        .filter(|p| !p.is_empty())
        .map(str::to_string)
        .collect())
}

fn git_run(repo: &Path, args: &[&str]) -> Result<String, String> {
    git::text(repo, args, &Opts::new(git::TIMEOUT))
}

pub fn settle_approver(answers: &Answers) -> Answers {
    let mut out = answers.clone();
    if let Some(a) = out.get_mut("approver")
        && matches!(a.val, super::flow::Val::Text(_))
    {
        a.derived = false;
        a.later = false;
        a.est = false;
    }
    out
}

pub fn create(spec: &Spec, answers: &Answers, repo: &Path, today: &str) -> Result<Created, String> {
    create_as(spec, answers, repo, today, None)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Who {
    pub name: String,
    pub email: String,
}

pub fn create_as(
    spec: &Spec,
    answers: &Answers,
    repo: &Path,
    today: &str,
    who: Option<&Who>,
) -> Result<Created, String> {
    check_target(repo)?;
    let settled = settle_approver(answers);
    let answers = &settled;
    let existed = repo.is_dir();
    let parents: Vec<PathBuf> = repo.parent().map(missing_dirs).unwrap_or_default();
    if let Err(e) = std::fs::create_dir_all(repo) {
        let mut made = parents;
        if !existed {
            made.push(repo.to_path_buf());
        }
        remove_empty_dirs(made);
        return Err(t!(
            "폴더를 만들 수 없습니다: {path}: {e}",
            path = repo.display(),
            e = e
        ));
    }
    let mut undo = Undo::default();
    let mut git_made = false;
    match build(spec, answers, repo, today, who, &mut undo, &mut git_made) {
        Ok(c) => Ok(c),
        Err(e) => {
            let mut left = undo.rollback();
            let dot_git = repo.join(".git");
            if git_made && let Err(x) = std::fs::remove_dir_all(&dot_git) {
                left.push(format!("{}: {x}", dot_git.display()));
            }
            if !existed {
                let _ = std::fs::remove_dir(repo);
            }
            remove_empty_dirs(parents);
            let others = std::fs::read_dir(repo).is_ok_and(|mut d| d.next().is_some());
            Err(if !left.is_empty() {
                t!(
                    "{e} 만들던 것을 다 지우지 못했습니다({c}): {path}",
                    e = e,
                    c = left.join(", "),
                    path = repo.display()
                )
            } else if others {
                t!(
                    "{e} 만들던 것은 지웠습니다. 그사이 폴더에 들어온 다른 파일은 남겼습니다: {path}",
                    e = e,
                    path = repo.display()
                )
            } else {
                t!("{e} 만들던 것은 지웠습니다.", e = e)
            })
        }
    }
}

fn build(
    spec: &Spec,
    answers: &Answers,
    repo: &Path,
    today: &str,
    who: Option<&Who>,
    undo: &mut Undo,
    git_made: &mut bool,
) -> Result<Created, String> {
    let repo_path = repo
        .to_str()
        .ok_or(t!("지식 저장소 경로가 UTF-8이 아닙니다."))?
        .to_string();
    let ctx = Ctx {
        repo_path: repo_path.clone(),
    };
    for (p, bytes) in super::skeleton_files(spec.lang()) {
        if !p.starts_with(DENDRA_ONLY) {
            undo.write(repo, p, bytes)?;
        }
    }
    for (from, dest) in group_dirs(spec, answers, &ctx) {
        copy_skeleton_dir(spec, repo, &from, &dest, undo)?;
    }
    let edits: Vec<(Edit, Option<String>)> = fill::edits(spec, answers, &ctx)
        .into_iter()
        .map(|e| (e, None))
        .collect();
    write_edits(repo, &edits, undo)?;
    let claude = super::skeleton_file(spec.lang(), "onboarding/CLAUDE.md")
        .ok_or(t!("뼈대에 onboarding/CLAUDE.md가 없습니다."))?;
    let claude = render(
        spec,
        &String::from_utf8_lossy(claude),
        &Scope::top(answers),
        &ctx,
        false,
    );
    undo.write(repo, "CLAUDE.md", claude.as_bytes())?;
    let mut skill = false;
    for (p, bytes) in super::skeleton_files(spec.lang()) {
        if let Some(rest) = p.strip_prefix("onboarding/skills/") {
            undo.write(repo, &format!(".claude/skills/{rest}"), bytes)?;
            skill = true;
        }
    }
    if !skill {
        return Err(t!("뼈대에 검수 skill(onboarding/skills/)이 없습니다.").into());
    }
    let record = Record {
        skeleton: spec.skeleton.clone(),
        skeleton_hash: super::SKELETON_HASH.into(),
        dendra: env!("CARGO_PKG_VERSION").into(),
        lang: Some(spec.lang().code().into()),
        created: today.into(),
        updated: None,
        repo_path,
        answers: answers.clone(),
        who: BTreeMap::new(),
        pending: Vec::new(),
        pending_seq: 0,
    };
    undo.write(repo, RECORD, record_bytes(&record)?.as_bytes())?;
    // 6. git.
    *git_made = !repo.join(".git").exists();
    git_run(repo, &["init", "--quiet"])?;
    if let Some(w) = who {
        git_run(repo, &["config", "--local", "user.name", &w.name])?;
        git_run(repo, &["config", "--local", "user.email", &w.email])?;
    }
    git_run(repo, &["add", "-A"])?;
    let message = t_in!(
        spec.lang(),
        "Dendra 온보딩: 회사 지식 저장소를 만들었다(뼈대 {skeleton}판, {hash})",
        skeleton = spec.skeleton,
        hash = super::SKELETON_HASH
    );
    git_run(repo, &["commit", "--quiet", "--message", &message])
        .map_err(|e| t!("첫 커밋을 하지 못했습니다: {e}. git 사용자 이름과 메일(`git config --global user.name`, `user.email`)을 확인하십시오.", e = e))?;
    let commit = git_run(repo, &["rev-parse", "--short", "HEAD"])?
        .trim()
        .to_string();

    let mut service_repos = Vec::new();
    let mut notes = Vec::new();
    if let Some(Val::Group(g)) = answers.get("services").map(|a| &a.val) {
        for i in &g.items {
            let (Some(Val::Text(name)), Some(Val::Text(path))) =
                (i.get("name").map(|a| &a.val), i.get("repo").map(|a| &a.val))
            else {
                continue;
            };
            let p = Path::new(path);
            if p.is_absolute() && p.is_dir() {
                service_repos.push((name.clone(), path.clone()));
            } else {
                notes.push(t!(
                    "서비스 {name}의 저장소 '{path}'는 이 PC의 폴더가 아니라 Dendra에 잇지 않았습니다. \
                     로컬에 받은 뒤 `dndr svc add {name} <폴더>`로 잇습니다.",
                    name = name,
                    path = path
                ));
            }
        }
    }
    Ok(Created {
        repo: repo.to_path_buf(),
        commit,
        service_repos,
        notes,
    })
}

fn record_bytes(r: &Record) -> Result<String, String> {
    let mut s = serde_json::to_string_pretty(r).map_err(|e| e.to_string())?;
    s.push('\n');
    Ok(s)
}

pub fn read_record(repo: &Path) -> Result<Option<Record>, String> {
    let p = rel_path(repo, RECORD);
    if !p.exists() {
        return Ok(None);
    }
    let t = std::fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))?;
    serde_json::from_str(&t).map(Some).map_err(|e| {
        t!(
            "온보딩 기록을 읽을 수 없습니다: {path}: {e}",
            path = p.display(),
            e = e
        )
    })
}

// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub struct ResumeStart {
    pub repo: PathBuf,
    pub record: Record,
    pub start: Answers,
    pub asking: Vec<String>,
    pub filled_by_hand: Vec<String>,
}

fn current(doc: &Doc, loc: &Loc) -> Option<String> {
    let fenced = doc.fenced();
    let lines = || doc.lines.iter().enumerate().filter(|(i, _)| !fenced[*i]);
    match loc {
        Loc::Item(label) => lines().find_map(|(_, l)| {
            l.text
                .trim_start()
                .strip_prefix("- ")?
                .strip_prefix(label.as_str())?
                .strip_prefix(':')
                .map(|v| v.trim().to_string())
        }),
        Loc::Cell(row, col) => lines().find_map(|(_, l)| {
            let c = table_cells(&l.text)?;
            (c.first().map(|x| x.as_str()) == Some(row.as_str())).then(|| c.get(*col).cloned())?
        }),
        Loc::Title => {
            lines().find_map(|(_, l)| l.text.strip_prefix("# ").map(|t| t.trim().to_string()))
        }
        Loc::Section(name) => {
            let start = doc
                .lines
                .iter()
                .position(|l| l.text.trim() == format!("## {name}"))?;
            let body: Vec<String> = doc.lines[start + 1..]
                .iter()
                .take_while(|l| !l.text.starts_with('#'))
                .map(|l| l.text.trim().to_string())
                .filter(|t| !t.is_empty())
                .collect();
            Some(body.join("\n"))
        }
        Loc::Rows(header) => {
            let head = doc.lines.iter().position(|l| {
                table_cells(&l.text)
                    .is_some_and(|c| c.first().map(|x| x.as_str()) == Some(header.as_str()))
            })?;
            let body: Vec<String> = doc.lines[head + 2..]
                .iter()
                .take_while(|l| table_cells(&l.text).is_some())
                .map(|l| l.text.trim().to_string())
                .collect();
            Some(body.join("\n"))
        }
    }
}

fn still(repo: &Path, e: &Edit) -> bool {
    let Ok(t) = read_text(repo, &e.file) else {
        return false;
    };
    let doc = Doc::parse(&t);
    match (current(&doc, &e.loc), &e.loc) {
        (Some(c), Loc::Section(_)) => c.contains(e.value.trim()),
        (Some(c), _) => c.trim() == e.value.trim(),
        (None, _) => false,
    }
}

pub fn resume_start(spec: &Spec, repo: &Path) -> Result<ResumeStart, String> {
    let Some(record) = read_record(repo)? else {
        let blanks = scan_blanks(repo);
        let mut m = t!(
            "이 지식 저장소에는 온보딩 기록({record})이 없어 이어 물을 수 없습니다. Dendra 온보딩으로 만든 저장소가 아닙니다.",
            record = RECORD
        );
        if blanks.is_empty() {
            m.push_str(t!(
                " 필수 파일에서 빈칸(`<...>`, `미정`)을 찾지 못했습니다."
            ));
        } else {
            m.push_str(&t!(" 필수 파일의 빈칸 {n}개:", n = blanks.len()));
            for b in &blanks {
                m.push_str(&format!("\n  {b}"));
            }
        }
        m.push_str(&t!(
            "\n이 저장소에서 Claude 세션을 열고 setup-review skill(세팅 검수)로 채우십시오. 검수 skill이 없으면 Dendra 저장소의 \
             template/{lang}/onboarding/skills/setup-review/를 .claude/skills/에 복사합니다.",
            lang = dendra_core::lang::repo(repo).code()
        ));
        return Err(m);
    };
    let ctx = Ctx {
        repo_path: record.repo_path.clone(),
    };
    let old = tagged_edits(spec, &record.answers, &ctx);
    let mut start = record.answers.clone();
    let mut asking = Vec::new();
    let mut by_hand = Vec::new();
    start.retain(|_, a| !a.derived);
    for q in &spec.questions {
        if q.form == Form::Group {
            let Some(Val::Group(g)) = start.get_mut(&q.id).map(|a| &mut a.val) else {
                continue;
            };
            for (ii, item) in g.items.iter_mut().enumerate() {
                item.retain(|_, a| !a.derived);
                let undecided: Vec<String> = item
                    .iter()
                    .filter(|(_, a)| a.val == Val::Undecided)
                    .map(|(k, _)| k.clone())
                    .collect();
                for f in undecided {
                    let mine: Vec<&Edit> = old
                        .iter()
                        .filter(|(from, _)| *from == q.id || *from == format!("{}.{f}#{ii}", q.id))
                        .map(|(_, e)| e)
                        .collect();
                    let label = q
                        .fields
                        .iter()
                        .find(|x| x.id == f)
                        .map_or(f.as_str(), |x| x.field.as_str());
                    let name = format!("{label} ({} {})", q.item, ii + 1);
                    if mine.iter().all(|e| still(repo, e)) {
                        item.remove(&f);
                        asking.push(name);
                    } else {
                        by_hand.push(name);
                    }
                }
            }
            continue;
        }
        if start.get(&q.id).is_some_and(|a| a.val == Val::Undecided) {
            let mine: Vec<&Edit> = old
                .iter()
                .filter(|(from, _)| *from == q.id)
                .map(|(_, e)| e)
                .collect();
            if mine.iter().all(|e| still(repo, e)) {
                start.remove(&q.id);
                asking.push(q.field.clone());
            } else {
                by_hand.push(q.field.clone());
            }
        }
    }
    Ok(ResumeStart {
        repo: repo.to_path_buf(),
        record,
        start,
        asking,
        filled_by_hand: by_hand,
    })
}

fn tagged_edits(spec: &Spec, answers: &Answers, ctx: &Ctx) -> Vec<(String, Edit)> {
    let mut out = Vec::new();
    for q in &spec.questions {
        if q.form == Form::Group {
            let rows_only = super::spec::Question {
                fields: Vec::new(),
                ..q.clone()
            };
            for e in fill::edits_of(std::slice::from_ref(&rows_only), spec, answers, ctx) {
                out.push((q.id.clone(), e));
            }
            if let Some(Val::Group(g)) = answers.get(&q.id).map(|a| &a.val) {
                for (ii, item) in g.items.iter().enumerate() {
                    for f in &q.fields {
                        let Some(fa) = item.get(&f.id) else { continue };
                        let label = super::flow::item_label(item);
                        let sc = Scope {
                            top: answers,
                            item: Some(item),
                            item_label: label.as_deref(),
                        };
                        for t in &f.targets {
                            if let Some(e) = fill::edit_for(spec, t, &sc, ctx, fa) {
                                out.push((format!("{}.{}#{ii}", q.id, f.id), e));
                            }
                        }
                    }
                }
            }
            continue;
        }
        for e in fill::edits_of(std::slice::from_ref(q), spec, answers, ctx) {
            out.push((q.id.clone(), e));
        }
    }
    out
}

#[derive(Debug, Clone)]
pub struct Resumed {
    pub changed: Vec<String>,
    pub kept: Vec<String>,
    pub commit: Option<String>,
    pub service_repos: Vec<(String, String)>,
}

pub fn resume_finish(
    spec: &Spec,
    st: &ResumeStart,
    answers: &Answers,
    today: &str,
) -> Result<Resumed, String> {
    let mut undo = Undo::default();
    match resume_write(spec, st, answers, today, &mut undo) {
        Ok(r) => Ok(r),
        Err(e) => {
            let failed = undo.rollback();
            let index = dendra_core::board::git::INDEX_NOT_RESTORED;
            Err(if failed.is_empty() && e.contains(index) {
                t!(
                    "{e} 이번에 쓴 파일은 처음대로 되돌렸지만 색인은 되돌리지 못했습니다. \
                     `git status`로 보고 `git restore --staged <파일>`로 내리십시오.",
                    e = e
                )
            } else if failed.is_empty() {
                t!("{e} 이번에 쓴 파일은 처음대로 되돌렸습니다.", e = e)
            } else {
                t!(
                    "{e} 이번에 쓴 파일을 다 되돌리지 못했습니다: {files}",
                    e = e,
                    files = failed.join(", ")
                )
            })
        }
    }
}

fn resume_write(
    spec: &Spec,
    st: &ResumeStart,
    answers: &Answers,
    today: &str,
    undo: &mut Undo,
) -> Result<Resumed, String> {
    let now = read_record(&st.repo)?.unwrap_or_else(|| st.record.clone());
    let mut record = now.clone();
    let twice = lay_over(&st.record.answers, answers, &mut record.answers);
    record.updated = Some(today.into());
    let mut r = write_changes(spec, &st.repo, &now, &record, None, undo)?;
    for k in twice {
        let k = match spec.questions.iter().find(|q| q.id == k) {
            Some(q) if !q.field.is_empty() => q.field.clone(),
            _ => k,
        };
        r.kept.push(t!(
            "{field}: 그사이 웹에서도 답해 그 답을 두었습니다.",
            field = k
        ));
    }
    Ok(r)
}

fn lay_over(base: &Answers, mine: &Answers, now: &mut Answers) -> Vec<String> {
    let mut twice = Vec::new();
    let keys: std::collections::BTreeSet<&String> = base.keys().chain(mine.keys()).collect();
    for k in keys {
        let (b, m) = (base.get(k), mine.get(k));
        if b == m || now.get(k) == m {
            continue;
        }
        if now.get(k) != b {
            if m.is_some_and(|a| !a.derived) {
                twice.push(k.clone());
            }
            continue;
        }
        match m {
            Some(v) => now.insert(k.clone(), v.clone()),
            None => now.remove(k),
        };
    }
    twice
}

pub fn save(
    spec: &Spec,
    repo: &Path,
    old: &Record,
    new: &Record,
    message: &str,
) -> Result<Resumed, String> {
    let mut undo = Undo::default();
    match write_changes(spec, repo, old, new, Some(message), &mut undo) {
        Ok(r) => Ok(r),
        Err(e) => {
            let failed = undo.rollback();
            Err(if failed.is_empty() {
                t!("{e} 이번에 쓴 파일은 처음대로 되돌렸습니다.", e = e)
            } else {
                t!(
                    "{e} 이번에 쓴 파일을 다 되돌리지 못했습니다: {files}",
                    e = e,
                    files = failed.join(", ")
                )
            })
        }
    }
}

fn write_changes(
    spec: &Spec,
    repo: &Path,
    old_record: &Record,
    new_record: &Record,
    message: Option<&str>,
    undo: &mut Undo,
) -> Result<Resumed, String> {
    let answers = &new_record.answers;
    let ctx = Ctx {
        repo_path: old_record.repo_path.clone(),
    };
    let old = fill::edits(spec, &old_record.answers, &ctx);
    let new = fill::edits(spec, answers, &ctx);
    let old_dirs: Vec<String> = group_dirs(spec, &old_record.answers, &ctx)
        .into_iter()
        .map(|(_, d)| d)
        .collect();
    let mut todo = Vec::new();
    for e in new {
        match old.iter().find(|o| o.file == e.file && o.loc == e.loc) {
            Some(o) if o.value == e.value => {}
            Some(o) => {
                let was = o.value.clone();
                todo.push((e, Some(was)));
            }
            None => todo.push((e, None)),
        }
    }
    let mut files: Vec<&str> = todo.iter().map(|(e, _)| e.file.as_str()).collect();
    files.sort_unstable();
    files.dedup();
    let dirty = dirty_files(repo, &files)?;
    if !dirty.is_empty() {
        return Err(t!(
            "커밋하지 않은 바뀜이 있어 고치지 않습니다(에이전트가 고쳤을 수 있습니다). 사람이 확인해 커밋하거나 되돌린 뒤 \
             다시 하십시오: {files}",
            files = dirty.join(", ")
        ));
    }
    let mut created = Vec::new();
    for (from, dest) in group_dirs(spec, answers, &ctx) {
        if !old_dirs.contains(&dest) {
            created.extend(copy_skeleton_dir(spec, repo, &from, &dest, undo)?);
        }
    }
    let (mut changed, kept) = write_edits(repo, &todo, undo)?;
    for c in created {
        if !changed.contains(&c) {
            changed.push(c);
        }
    }
    let mut service_repos = Vec::new();
    if let (Some(Val::Group(ng)), og) = (
        answers.get("services").map(|a| &a.val),
        old_record.answers.get("services").map(|a| &a.val),
    ) {
        for i in &ng.items {
            let (Some(Val::Text(name)), Some(Val::Text(path))) =
                (i.get("name").map(|a| &a.val), i.get("repo").map(|a| &a.val))
            else {
                continue;
            };
            let before = match og {
                Some(Val::Group(g)) => g.items.iter().any(|x| {
                    x.get("name").map(|a| &a.val) == Some(&Val::Text(name.clone()))
                        && x.get("repo").map(|a| &a.val) == Some(&Val::Text(path.clone()))
                }),
                _ => false,
            };
            let p = Path::new(path);
            if !before && p.is_absolute() && p.is_dir() {
                service_repos.push((name.clone(), path.clone()));
            }
        }
    }
    let record_changed = record_bytes(old_record)? != record_bytes(new_record)?;
    if changed.is_empty() && (message.is_none() || !record_changed) {
        return Ok(Resumed {
            changed,
            kept,
            commit: None,
            service_repos,
        });
    }
    undo.write(repo, RECORD, record_bytes(new_record)?.as_bytes())?;
    let mut paths = changed.clone();
    paths.push(RECORD.into());
    let message = match message {
        Some(m) => m.to_string(),
        None => t_in!(
            spec.lang(),
            "Dendra 온보딩 이어 하기: 파일 {n}개의 빈칸을 채웠다",
            n = changed.len()
        ),
    };
    let commit = dendra_core::board::git::commit_paths(repo, &paths, &message)?;
    Ok(Resumed {
        changed,
        kept,
        commit: Some(commit),
        service_repos,
    })
}

pub fn scan_blanks(repo: &Path) -> Vec<String> {
    let mut files = Vec::new();
    collect_md(repo, repo, &mut files);
    files.sort();
    let mut out = Vec::new();
    for rel in files {
        if rel.contains("_template/")
            || rel.starts_with("board/card-template")
            || rel.starts_with(".")
        {
            continue;
        }
        let Ok(t) = read_text(repo, &rel) else {
            continue;
        };
        if !t.lines().take(5).any(|l| l.trim() == "required: true") {
            continue;
        }
        let doc = Doc::parse(&t);
        let fenced = doc.fenced();
        for (i, l) in doc.lines.iter().enumerate() {
            if fenced[i] {
                continue;
            }
            let s = l.text.as_str();
            let has_blank = blank_marks(s);
            if has_blank {
                out.push(format!("{rel}:{}: {}", i + 1, s.trim()));
            }
        }
    }
    out
}

fn blank_marks(s: &str) -> bool {
    let mut in_tick = false;
    for (i, c) in s.char_indices() {
        match c {
            '`' => in_tick = !in_tick,
            '<' if !in_tick => {
                let rest = &s[i..];
                if let Some(end) = rest.find('>') {
                    let inner = &rest[1..end];
                    if !(inner.starts_with("선택") || inner.starts_with("optional")) {
                        return true;
                    }
                }
            }
            _ => {}
        }
    }
    if let Some(cells) = table_cells(s) {
        return cells.iter().any(|c| has_undecided(c));
    }
    if let Some(v) = s
        .trim_start()
        .strip_prefix("- ")
        .and_then(|r| r.split_once(':'))
        .map(|(_, v)| v)
    {
        return has_undecided(v);
    }
    super::flow::is_undecided_word(s)
}

fn has_undecided(v: &str) -> bool {
    v.contains("미정") || v.contains("TBD")
}

fn collect_md(root: &Path, dir: &Path, out: &mut Vec<String>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        let name = e.file_name();
        if name.to_string_lossy().starts_with('.') {
            continue;
        }
        if p.is_dir() {
            collect_md(root, &p, out);
        } else if p.extension().is_some_and(|x| x == "md")
            && let Ok(rel) = p.strip_prefix(root)
        {
            out.push(
                rel.components()
                    .map(|c| c.as_os_str().to_string_lossy().into_owned())
                    .collect::<Vec<_>>()
                    .join("/"),
            );
        }
    }
}

pub fn value_at(repo: &Path, file: &str, loc: &Loc) -> Option<String> {
    let t = read_text(repo, file).ok()?;
    current(&Doc::parse(&t), loc)
}

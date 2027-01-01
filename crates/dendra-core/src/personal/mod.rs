mod called;
mod carry;
pub mod company;
pub mod compose;
pub mod done;
pub mod embed;
pub mod facts;
pub mod finish_hook;
pub mod index;
#[cfg(test)]
mod index_tests;
pub mod links;
pub mod mask;
mod meaning;
pub mod names;
pub mod papers;
pub mod people;
pub mod pick;
pub mod rules_note;
pub mod scan;
mod shape;
mod shipped;
pub mod shorter;
pub mod slim;
pub(crate) mod spread;
pub mod store;
pub mod suspect;
#[cfg(test)]
mod suspect_tests;
pub mod team;
pub mod tongue;
pub mod used;
pub mod weight;

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{t, t_in};
use scan::{Found, Home, Payload, Reader};
use store::{Copied, Place, State, Status};

pub use compose::{
    AGENT_BIN, LocalApi, Reply, ReviewBranch, ReviewBrief, ReviewCommit, agent_bin, codex_unfit,
    company_signs_in, compose, compose_full, compose_with, finish_guide, reply_for, reply_language,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Rule,
    Skill,
    Hook,
    Mcp,
    Permission,
}

impl Kind {
    pub fn label(self) -> &'static str {
        self.label_in(crate::lang::ui())
    }

    pub fn label_in(self, l: crate::lang::Lang) -> &'static str {
        match self {
            Kind::Rule => t_in!(l, "규칙"),
            Kind::Skill => "skill",
            Kind::Hook => t_in!(l, "훅"),
            Kind::Mcp => "MCP",
            Kind::Permission => t_in!(l, "권한"),
        }
    }

    pub fn movable(self) -> Move {
        match self {
            Kind::Rule | Kind::Skill => Move::Now,
            Kind::Hook | Kind::Mcp => Move::Approval,
            Kind::Permission => Move::Never,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Move {
    Now,
    Approval,
    Never,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Where {
    Global,
    Dendra,
    Company,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Op {
    List,
    Show { key: String },
    Copy { keys: Vec<String> },
    Off { keys: Vec<String> },
    On { keys: Vec<String> },
    Approve { nos: Vec<u32>, by: String },
    Reject { nos: Vec<u32>, by: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Row {
    pub key: String,
    pub id: String,
    #[serde(rename = "where")]
    pub place: Where,
    pub agent: String,
    pub kind: Kind,
    pub title: String,
    pub source: String,
    pub movable: Move,
    #[serde(default)]
    pub copied: bool,
    #[serde(default)]
    pub changed: bool,
    #[serde(default)]
    pub gone: bool,
    #[serde(default)]
    pub status: Option<Status>,
    #[serde(default)]
    pub no: Option<u32>,
    #[serde(default)]
    pub off: bool,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub masked: bool,
    #[serde(default)]
    pub always: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warn: Vec<String>,
}

pub const WARN_FRONT_HOOKS: &str = "머리글에 hooks가 있어 옮기면 승인 대기";
pub const WARN_FRONT_UNCLEAR: &str = "머리글을 확인할 수 없음(모르는 키나 꼴), 옮기면 승인 대기. \
     승인하면 머리글이 그대로 실림(그 안의 allowed-tools도 빼지 못함)";
pub const WARN_PENDING_AS_IS: &str = "머리글을 확인할 수 없어 그대로 옮겼음. 승인하면 머리글 전체가 세션에 \
     실림(allowed-tools 같은 권한 줄도 빼지 못한 채)";
pub const WARN_FRONT_TOOLS: &str = "머리글의 allowed-tools는 권한이라 옮길 때 뺀다";

fn front_warn(f: &Found) -> Vec<String> {
    let Some(fr) = f.front() else {
        return Vec::new();
    };
    let mut w = Vec::new();
    if fr.hooks {
        w.push(t!("머리글에 hooks가 있어 옮기면 승인 대기").to_string());
    } else if fr.unclear {
        w.push(
            t!(
                "머리글을 확인할 수 없음(모르는 키나 꼴), 옮기면 승인 대기. \
                승인하면 머리글이 그대로 실림(그 안의 allowed-tools도 빼지 못함)"
            )
            .to_string(),
        );
    }
    if fr.tools {
        w.push(t!("머리글의 allowed-tools는 권한이라 옮길 때 뺀다").to_string());
    }
    w
}

fn movable(f: &Found) -> Move {
    if f.front().is_some_and(|fr| fr.needs_approval()) {
        Move::Approval
    } else {
        f.kind.movable()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Detail {
    pub key: String,
    pub title: String,
    pub source: String,
    pub text: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct View {
    pub rows: Vec<Row>,
    #[serde(default)]
    pub done: Vec<String>,
    #[serde(default)]
    pub notes: Vec<String>,
    #[serde(default)]
    pub detail: Option<Detail>,
}

pub struct Ctx<'a> {
    pub home: &'a Home,
    pub data: &'a Path,
    pub repo: Option<&'a Path>,
    pub today: &'a str,
}

pub fn hash(bytes: &[u8]) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{h:016x}")
}

fn key(prefix: char, id: &str) -> String {
    format!("{prefix}{}", &hash(id.as_bytes())[..5])
}

struct Seen {
    found: Vec<Found>,
    company: Vec<company::Rule>,
    state: State,
    rows: Vec<Row>,
    notes: Vec<String>,
}

fn look(ctx: &Ctx, r: &mut Reader) -> Result<Seen, String> {
    let found = scan::scan(ctx.home, r);
    let state = Place::in_data(ctx.data).load()?;
    let company = ctx.repo.map(company::rules).unwrap_or_default();
    let mut rows = Vec::new();
    for f in &found {
        let c = state.copy(&f.id);
        rows.push(Row {
            key: key('g', &f.id),
            id: f.id.clone(),
            place: Where::Global,
            agent: f.agent.into(),
            kind: f.kind,
            title: f.title.clone(),
            source: f.source.clone(),
            movable: movable(f),
            copied: c.is_some(),
            changed: c.is_some_and(|c| c.hash != f.hash),
            gone: false,
            status: None,
            no: None,
            off: false,
            required: false,
            masked: f.masked,
            always: codex_always(&f.id),
            warn: front_warn(f),
        });
    }
    for c in &state.copies {
        let mut warn = Vec::new();
        if c.status == Status::Pending && c.kind == Kind::Skill && copy_unclear(ctx.data, &c.path) {
            warn.push(
                t!(
                    "머리글을 확인할 수 없어 그대로 옮겼음. 승인하면 머리글 전체가 세션에 \
                    실림(allowed-tools 같은 권한 줄도 빼지 못한 채)"
                )
                .to_string(),
            );
        }
        if c.status == Status::Pending && c.hosting.is_some() {
            warn.push(crate::hosting::words::personal_waiting().to_string());
        }
        rows.push(Row {
            key: key('d', &c.id),
            id: c.id.clone(),
            place: Where::Dendra,
            agent: c.agent.clone(),
            kind: c.kind,
            title: c.title.clone(),
            source: c.source.clone(),
            movable: c.kind.movable(),
            copied: true,
            changed: found.iter().any(|f| f.id == c.id && f.hash != c.hash),
            gone: !found.iter().any(|f| f.id == c.id),
            status: Some(c.status),
            no: c.no.filter(|_| c.status == Status::Pending),
            off: state.off.contains(&c.id),
            required: false,
            masked: false,
            always: false,
            warn,
        });
    }
    for rule in &company {
        let id = rule.id();
        rows.push(Row {
            key: key('c', &id),
            off: !rule.required && state.off.contains(&id),
            id,
            place: Where::Company,
            agent: "dendra".into(),
            kind: Kind::Rule,
            title: rule.title.clone(),
            source: rule.path.clone(),
            movable: Move::Never,
            copied: false,
            changed: false,
            gone: false,
            status: None,
            no: None,
            required: rule.required,
            masked: false,
            always: false,
            warn: Vec::new(),
        });
    }
    let notes = key_clashes(&rows);
    Ok(Seen {
        found,
        company,
        state,
        rows,
        notes,
    })
}

fn copy_unclear(data: &Path, rel: &str) -> bool {
    let p = Place::in_data(data).path(rel);
    let p = if p.is_dir() { p.join("SKILL.md") } else { p };
    std::fs::read_to_string(&p).is_ok_and(|t| scan::front(&t).unclear)
}

fn key_clashes(rows: &[Row]) -> Vec<String> {
    let mut by_key: std::collections::BTreeMap<&str, Vec<&str>> = std::collections::BTreeMap::new();
    for r in rows {
        by_key
            .entry(r.key.as_str())
            .or_default()
            .push(r.id.as_str());
    }
    by_key
        .into_iter()
        .filter(|(_, ids)| ids.len() > 1)
        .map(|(k, ids)| {
            t!("짧은 이름 {k}이(가) 여러 항목에 겹칩니다({ids}). 이 항목들은 짧은 이름 대신 id를 그대로 주십시오.", k = k, ids = ids.join(", "))
        })
        .collect()
}

fn find<'a>(rows: &'a [Row], k: &str) -> Result<&'a Row, String> {
    let k = k.trim();
    let hits: Vec<&Row> = rows.iter().filter(|r| r.key == k).collect();
    match hits.as_slice() {
        [one] => Ok(one),
        [] => rows
            .iter()
            .filter(|r| r.id == k)
            .min_by_key(|r| r.place as u8)
            .ok_or_else(|| {
                t!(
                    "목록에 {k}이(가) 없습니다. `dndr personal`로 목록을 보십시오.",
                    k = k
                )
            }),
        _ => Err(t!(
            "{k}에 맞는 항목이 여럿입니다. id를 그대로 주십시오.",
            k = k
        )),
    }
}

pub fn run(ctx: &Ctx, op: &Op) -> Result<View, String> {
    let mut r = Reader::default();
    run_with(ctx, op, &mut r)
}

pub fn run_with(ctx: &Ctx, op: &Op, r: &mut Reader) -> Result<View, String> {
    let seen = look(ctx, r)?;
    let mut done = Vec::new();
    let mut detail = None;
    match op {
        Op::List => {}
        Op::Show { key } => {
            let row = find(&seen.rows, key)?;
            let text = match row.place {
                Where::Global => seen
                    .found
                    .iter()
                    .find(|f| f.id == row.id)
                    .map(|f| f.text.clone())
                    .unwrap_or_default(),
                Where::Dendra => {
                    let c = seen.state.copy(&row.id).ok_or(t!("기록이 없습니다"))?;
                    let p = Place::in_data(ctx.data).path(&c.path);
                    let p = if p.is_dir() { p.join("SKILL.md") } else { p };
                    std::fs::read_to_string(&p).unwrap_or_default()
                }
                Where::Company => seen
                    .company
                    .iter()
                    .find(|c| c.id() == row.id)
                    .map(|c| c.body.clone())
                    .unwrap_or_default(),
            };
            detail = Some(Detail {
                key: row.key.clone(),
                title: row.title.clone(),
                source: row.source.clone(),
                text,
            });
        }
        Op::Copy { keys } => {
            let mut st = seen.state.clone();
            let mut picked: Vec<&Found> = Vec::new();
            for k in keys {
                let row = find(&seen.rows, k)?;
                if row.place == Where::Company {
                    return Err(t!("{k}은(는) 회사 규칙입니다. 옮길 것이 없습니다.", k = k));
                }
                if row.kind == Kind::Permission {
                    return Err(t!(
                        "{k}은(는) 권한 설정입니다. 권한은 Dendra로 옮기지 않습니다. \
                         필요하면 회사 세션 설정(company/session/claude-settings.json)에 승인을 받아 넣습니다.",
                        k = k
                    ));
                }
                let f = seen.found.iter().find(|f| f.id == row.id).ok_or_else(|| {
                    t!("{k}의 전역 원본이 이제 없습니다. 다시 옮길 수 없습니다(옮긴 복사본은 그대로 있습니다).", k = k)
                })?;
                if !picked.iter().any(|p| p.id == f.id) {
                    picked.push(f);
                }
            }
            let place = Place::in_data(ctx.data);
            let mut written: Vec<PathBuf> = Vec::new();
            let mut result = Ok(());
            for f in &picked {
                match copy_one(&place, &mut st, f, ctx.today, r, &mut written) {
                    Ok(d) => done.push(d),
                    Err(e) => {
                        result = Err(e);
                        break;
                    }
                }
            }
            if let Err(e) = result.and_then(|_| place.save(&st)) {
                rollback(&place, &seen.state, &picked, &written)?;
                return Err(t!("{e} (이번 요청으로 옮긴 것은 모두 되돌렸습니다)", e = e));
            }
        }
        Op::Off { keys } | Op::On { keys } => {
            let off = matches!(op, Op::Off { .. });
            let mut st = seen.state.clone();
            let place = Place::in_data(ctx.data);
            let mut ids: Vec<(String, String)> = Vec::new();
            for k in keys {
                let row = find(&seen.rows, k)?;
                match row.place {
                    Where::Company if row.required => {
                        return Err(t!(
                            "{k}({source})은(는) 회사 필수 규칙(required: true)이라 끌 수 없습니다.",
                            k = k,
                            source = row.source
                        ));
                    }
                    Where::Global if !row.copied => {
                        return Err(t!(
                            "{k}은(는) 아직 Dendra로 옮기지 않은 전역 항목입니다. Dendra 세션에는 원래 실리지 않습니다.",
                            k = k
                        ));
                    }
                    _ => ids.push((row.id.clone(), row.title.clone())),
                }
            }
            for (id, title) in ids {
                if off {
                    st.off.insert(id.clone());
                } else {
                    st.off.remove(&id);
                }
                park(&place, &mut st, &id, off)?;
                done.push(if off {
                    t!("뺌 {title}", title = title)
                } else {
                    t!("되살림 {title}", title = title)
                });
            }
            place.save(&st)?;
        }
        Op::Approve { nos, by } | Op::Reject { nos, by } => {
            let approve = matches!(op, Op::Approve { .. });
            let by = by.trim();
            if by.is_empty() {
                return Err(t!(
                    "누가 정했는지 --by <이름>으로 주십시오(승인자는 company/rules/approvals.md)."
                )
                .into());
            }
            if nos.is_empty() {
                return Err(t!(
                    "정할 번호가 없습니다. `dndr personal`로 승인 대기 번호를 보십시오."
                )
                .into());
            }
            let mut st = seen.state.clone();
            let mut to_plugin: Vec<String> = Vec::new();
            let staff = approve && crate::hosting::me::is_staff(ctx.data);
            let hosted = ctx
                .repo
                .filter(|r| staff && crate::hosting::hosted(r).is_some());
            if staff && hosted.is_none() {
                return Err(crate::hosting::words::staff_cannot_approve());
            }
            for n in nos {
                if !st
                    .copies
                    .iter()
                    .any(|c| c.no == Some(*n) && c.status == Status::Pending)
                {
                    return Err(t!("승인 대기에 {n}번이 없습니다.", n = n));
                }
            }
            for c in st.copies.iter_mut() {
                if let Some(repo) = hosted
                    && c.status == Status::Pending
                    && c.no.is_some_and(|n| nos.contains(&n))
                {
                    if c.hosting.is_some() {
                        return Err(t!(
                            "{no}번은 이미 호스팅 승인을 기다립니다. 올리기 뒤 승인자가 합치면 켜집니다.",
                            no = c.no.unwrap_or(0)
                        ));
                    }
                    c.hosting = Some(hosted_record(repo, ctx.data, c, by, ctx.today)?);
                    c.decided_by = Some(by.to_string());
                    done.push(t!(
                        "호스팅 승인 요청 {no}번 {kind} {title}({by}). {waiting}",
                        no = c.no.unwrap_or(0),
                        kind = c.kind.label(),
                        title = c.title,
                        by = by,
                        waiting = crate::hosting::words::personal_waiting()
                    ));
                    continue;
                }
                if c.status == Status::Pending && c.no.is_some_and(|n| nos.contains(&n)) {
                    c.status = if approve {
                        Status::Active
                    } else {
                        Status::Rejected
                    };
                    c.decided_by = Some(by.to_string());
                    if approve && c.kind == Kind::Skill {
                        to_plugin.push(c.id.clone());
                    }
                    let no = c.no.unwrap_or(0);
                    let kind = c.kind.label();
                    done.push(if approve {
                        t!(
                            "수락 {no}번 {kind} {title}({by})",
                            no = no,
                            kind = kind,
                            title = c.title,
                            by = by
                        )
                    } else {
                        t!(
                            "거절 {no}번 {kind} {title}({by})",
                            no = no,
                            kind = kind,
                            title = c.title,
                            by = by
                        )
                    });
                }
            }
            let place = Place::in_data(ctx.data);
            for id in to_plugin {
                if !st.off.contains(&id) {
                    park(&place, &mut st, &id, false)?;
                }
            }
            place.save(&st)?;
        }
    }
    let mut view = if matches!(op, Op::List | Op::Show { .. }) {
        View {
            rows: seen.rows,
            notes: seen.notes,
            ..View::default()
        }
    } else {
        let mut again = Reader::default();
        let after = look(ctx, &mut again)?;
        let v = View {
            rows: after.rows,
            notes: after.notes,
            ..View::default()
        };
        r.opened.extend(again.opened);
        v
    };
    view.done = done;
    view.detail = detail;
    view.notes.extend(r.notes.iter().cloned());
    view.notes.extend(ctx.home.warning.clone());
    view.notes
        .push(t!("Codex의 ~/.codex/config.toml(MCP, 승인 설정)은 아직 목록에 넣지 않는다.").into());
    if let Some(n) = codex_global_notice(ctx.home) {
        view.notes.push(n);
    }
    Ok(view)
}

pub const CODEX_ALWAYS: &str = "Codex 세션에 늘 실림, 뺄 수 없음";

fn codex_always(id: &str) -> bool {
    id.starts_with("codex:rule:AGENTS.md")
}

pub fn codex_global_notice(home: &Home) -> Option<String> {
    let p = home.codex.join("AGENTS.md");
    let shown = if home.codex.file_name().is_some_and(|n| n == ".codex") {
        format!("~{0}.codex{0}AGENTS.md", std::path::MAIN_SEPARATOR)
    } else {
        format!("CODEX_HOME{}AGENTS.md", std::path::MAIN_SEPARATOR)
    };
    p.is_file().then(|| {
        t!(
            "{p}에 적어 둔 내 지침은 Codex 대화에 늘 함께 들어갑니다(Dendra가 뺄 수 없습니다). 회사 규칙과 다르면 회사 규칙을 따릅니다.",
            p = shown
        )
    })
}

fn rollback(
    place: &Place,
    before: &State,
    picked: &[&Found],
    written: &[PathBuf],
) -> Result<(), String> {
    let mut st = before.clone();
    for p in written {
        let keep = st.copies.iter().any(|c| place.path(&c.path) == *p);
        if keep {
            continue;
        }
        if p.is_dir() {
            let _ = std::fs::remove_dir_all(p);
        } else {
            let _ = std::fs::remove_file(p);
        }
    }
    st.copies
        .retain(|c| !picked.iter().any(|f| f.id == c.id) || place.path(&c.path).exists());
    place.save(&st)
}

fn copy_one(
    place: &Place,
    st: &mut State,
    f: &Found,
    today: &str,
    r: &mut Reader,
    written: &mut Vec<PathBuf>,
) -> Result<String, String> {
    let off = st.off.contains(&f.id);
    let old = st.copy(&f.id).cloned();
    let mut tools_cut = false;
    let mut as_is = false;
    let short_hash = &f.hash[..8];
    let (path, status) = match &f.payload {
        Payload::Rule => {
            let rel = format!(
                "rules/{}-{short_hash}.md",
                store::file_safe(&format!("{} {}", f.agent, f.title))
            );
            if let Some(o) = &old {
                let _ = std::fs::remove_file(place.path(&o.path));
            }
            written.push(place.path(&rel));
            store::write_atomic(&place.path(&rel), format!("{}\n", f.text).as_bytes())?;
            (rel, Status::Active)
        }
        Payload::Skill { dir, rel, front }
        | Payload::Command {
            file: dir,
            rel,
            front,
        } => {
            let pending = front.needs_approval() || scan::front(&f.text).needs_approval();
            as_is = front.unclear || scan::front(&f.text).unclear;
            let base = if off || pending { "parked" } else { "plugin" };
            let target = format!("{base}/{rel}");
            if let Some(other) = st
                .copies
                .iter()
                .find(|c| c.id != f.id && c.path.ends_with(&format!("/{rel}")))
            {
                return Err(t!(
                    "{title}은(는) 이미 옮긴 {title2}와(과) 자리({rel})가 같아 옮길 수 없습니다. 먼저 하나를 정리하십시오.",
                    title = f.title,
                    title2 = other.title,
                    rel = rel
                ));
            }
            if let Some(o) = &old {
                let p = place.path(&o.path);
                if p.is_dir() {
                    let _ = std::fs::remove_dir_all(p);
                } else {
                    let _ = std::fs::remove_file(p);
                }
            }
            let to = place.path(&target);
            written.push(to.clone());
            if dir.is_dir() {
                store::copy_dir(r, dir, &to)?;
                let (t, _) = scan::strip_tools(&f.text);
                store::write_atomic(&to.join("SKILL.md"), t.as_bytes())?;
            } else {
                let (t, _) = scan::strip_tools(&f.text);
                store::write_atomic(&to, format!("{t}\n").as_bytes())?;
            }
            if front.tools {
                tools_cut = true;
            }
            (
                target,
                if pending {
                    Status::Pending
                } else {
                    Status::Active
                },
            )
        }
        Payload::Hook {
            event,
            matcher,
            hook,
        } => {
            let rel = format!("hooks/{}-{short_hash}.json", store::file_safe(event));
            written.push(place.path(&rel));
            let v = serde_json::json!({"event": event, "matcher": matcher, "hook": hook});
            write_json(place, &rel, &v)?;
            (rel, Status::Pending)
        }
        Payload::Mcp { name, server } => {
            let rel = format!(
                "mcp/{}-{}.json",
                store::file_safe(name),
                &hash(f.id.as_bytes())[..6]
            );
            written.push(place.path(&rel));
            let v = serde_json::json!({"name": name, "server": server});
            write_json(place, &rel, &v)?;
            (rel, Status::Pending)
        }
        Payload::Permission => return Err(t!("권한은 옮기지 않습니다.").into()),
    };
    let no = if status == Status::Pending {
        st.next_no += 1;
        Some(st.next_no)
    } else {
        None
    };
    st.copies.retain(|c| c.id != f.id);
    st.copies.push(Copied {
        id: f.id.clone(),
        agent: f.agent.into(),
        kind: f.kind,
        title: f.title.clone(),
        source: f.source.clone(),
        hash: f.hash.clone(),
        copied_at: today.into(),
        status,
        no,
        decided_by: None,
        path,
        hosting: None,
    });
    let again = if old.is_some() { t!("다시 ") } else { "" };
    let cut = if tools_cut {
        t!(" (머리글의 allowed-tools는 권한이라 빼고 옮겼다. 필요하면 회사 설정에 요청한다)")
    } else {
        ""
    };
    Ok(match no {
        Some(n) => {
            let whole = if as_is {
                t!(
                    " 머리글을 확인할 수 없어 그대로 옮겼다. 승인하면 머리글 전체가 세션에 실린다(allowed-tools 같은 \
                 권한 줄도 빼지 못한 채)."
                )
            } else {
                ""
            };
            t!(
                "{again}옮김(승인 대기 {n}번) {kind} {title}. 회사 승인자(company/rules/approvals.md)가 \
             `dndr personal approve {n} --by <이름>`으로 정할 때까지 세션에 실리지 않는다.{whole}",
                again = again,
                n = n,
                kind = f.kind.label(),
                title = f.title,
                whole = whole
            ) + cut
        }
        None => t!(
            "{again}옮김 {kind} {title}{cut}",
            again = again,
            kind = f.kind.label(),
            title = f.title,
            cut = cut
        ),
    })
}

fn write_json(place: &Place, rel: &str, v: &serde_json::Value) -> Result<(), String> {
    let t = serde_json::to_string_pretty(v).map_err(|e| e.to_string())?;
    store::write_atomic(&place.path(rel), t.as_bytes())
}

fn park(place: &Place, st: &mut State, id: &str, off: bool) -> Result<(), String> {
    let Some(c) = st.copies.iter_mut().find(|c| c.id == id) else {
        return Ok(());
    };
    if c.kind != Kind::Skill || (!off && c.status != Status::Active) {
        return Ok(());
    }
    let (from, to) = if off {
        ("plugin/", "parked/")
    } else {
        ("parked/", "plugin/")
    };
    if let Some(rest) = c.path.strip_prefix(from) {
        let target = format!("{to}{rest}");
        store::move_path(&place.path(&c.path), &place.path(&target))?;
        c.path = target;
    }
    Ok(())
}

pub const HOSTED_DIR: &str = "company/session/personal-approvals";

fn hosted_record(
    repo: &Path,
    data: &Path,
    c: &Copied,
    by: &str,
    today: &str,
) -> Result<store::HostedRecord, String> {
    let rel = format!(
        "{HOSTED_DIR}/{}-{}.md",
        match c.kind {
            Kind::Hook => "hook",
            Kind::Mcp => "mcp",
            Kind::Skill => "skill",
            Kind::Rule => "rule",
            Kind::Permission => "permission",
        },
        &hash(c.id.as_bytes())[..12]
    );
    let src = Place::in_data(data).path(&c.path);
    let mut body = String::new();
    let mut add = |p: &Path, name: &str| {
        if let Ok(t) = std::fs::read_to_string(p) {
            if !name.is_empty() {
                body.push_str(&format!("--- {name}\n"));
            }
            body.push_str(&t);
            if !t.ends_with('\n') {
                body.push('\n');
            }
        }
    };
    if src.is_dir() {
        let mut names: Vec<_> = std::fs::read_dir(&src)
            .map(|d| {
                d.flatten()
                    .map(|e| e.path())
                    .filter(|p| p.is_file())
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        for p in names {
            let n = p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            add(&p, &n);
        }
    } else {
        add(&src, "");
    }
    let body: String = body.chars().take(20_000).collect();
    let line = |s: &str| s.replace(['\r', '\n'], " ");
    let l = crate::lang::repo(repo);
    let text = format!(
        "---\nkind: record\n---\n{}{body}````\n",
        t_in!(
            l,
            "# 개인 설정 승인 요청: {kind} {title}\n\n- 누른 사람(Dendra 안, 참고): {by}\n- 날짜: {today}\n\
             - 에이전트: {agent}\n- 원본 자리: {source}\n- 원본 해시: {hash}\n\n승인자가 이 파일이 든 올리기(PR/MR)를 합치면 그 사람의 \
             Dendra에서 이 항목이 켜집니다. 승인은 호스팅 계정과 커밋 작성자로 봅니다.\n\n\
             ## 내용(비밀처럼 보이는 값은 가렸음)\n\n````text\n",
            kind = c.kind.label_in(l),
            title = line(&c.title),
            by = line(by),
            today = today,
            agent = line(&c.agent),
            source = line(&c.source),
            hash = c.hash,
        ),
    );
    store::write_atomic(
        &rel.split('/').fold(repo.to_path_buf(), |p, s| p.join(s)),
        text.as_bytes(),
    )?;
    crate::board::git::commit_paths(
        repo,
        std::slice::from_ref(&rel),
        &t_in!(
            l,
            "개인 설정 승인 요청: {kind} {title} ({by})",
            kind = c.kind.label_in(l),
            title = line(&c.title),
            by = line(by)
        ),
    )?;
    let blob = crate::git::text_in(repo, &["rev-parse", &format!("HEAD:{rel}")])?
        .trim()
        .to_string();
    Ok(store::HostedRecord { path: rel, blob })
}

pub fn promote_hosted(
    data: &Path,
    merged: &dyn Fn(&str) -> Option<String>,
) -> Result<usize, String> {
    let place = Place::in_data(data);
    let mut st = place.load()?;
    let mut n = 0;
    let mut to_plugin = Vec::new();
    for c in st.copies.iter_mut() {
        let Some(h) = &c.hosting else { continue };
        if c.status != Status::Pending {
            continue;
        }
        if merged(&h.path).as_deref() == Some(h.blob.as_str()) {
            c.status = Status::Active;
            c.decided_by = Some(t!(
                "호스팅 승인({by})",
                by = c.decided_by.clone().unwrap_or_default()
            ));
            if c.kind == Kind::Skill {
                to_plugin.push(c.id.clone());
            }
            n += 1;
        }
    }
    if n > 0 {
        for id in to_plugin {
            if !st.off.contains(&id) {
                park(&place, &mut st, &id, false)?;
            }
        }
        place.save(&st)?;
    }
    Ok(n)
}

#[cfg(test)]
mod tests;

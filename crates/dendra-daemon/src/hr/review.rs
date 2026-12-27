use std::path::Path;

use dendra_core::lang::Lang;
use dendra_core::personal::team::{self, BUILDS_ON, DEPTH, Member};
use dendra_core::{law, t, t_in};

use super::{Ctx, Item, Level, Said, again, field_value};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Scope {
    Open,
    Top,
    Lead(String),
}

impl Scope {
    pub(crate) fn parse(v: Option<&str>) -> Result<Scope, String> {
        Ok(match v {
            None => Scope::Open,
            Some(again::HR) => Scope::Top,
            Some(v) => match again::lead_of(v) {
                Some(role) if !role.is_empty() => Scope::Lead(role.to_string()),
                _ => return Err(t!("모르는 다시 보기 범위입니다.").into()),
            },
        })
    }

    pub(crate) fn to(&self) -> String {
        match self {
            Scope::Lead(role) => again::lead_to(role),
            _ => again::HR.into(),
        }
    }

    pub(crate) fn lead(&self) -> Option<&str> {
        match self {
            Scope::Lead(role) => Some(role),
            _ => None,
        }
    }
}

fn squash(s: &str) -> String {
    s.split_whitespace().collect::<String>().to_lowercase()
}

fn find<'a>(all: &'a [Member], name: &str) -> Option<&'a Member> {
    let k = squash(name);
    all.iter()
        .find(|m| squash(&m.dir) == k)
        .or_else(|| all.iter().find(|m| squash(&m.title) == k))
}

pub(super) fn outside(
    repo: &Path,
    scope: &Scope,
    item: &Item,
    before: &[Item],
    lang: Lang,
) -> Option<Said> {
    let all = team::members(repo);
    let up = |text: &str| {
        field_value(text, BUILDS_ON.0, lang).filter(|v| !v.is_empty() && !v.starts_with('<'))
    };
    let new_up = item.after.as_deref().and_then(up);
    let old_up = item.before.as_deref().and_then(up);
    let no = |why: &'static str| Some(Said::lit(why));
    match scope {
        Scope::Open => None,
        Scope::Top => {
            let below = all
                .iter()
                .any(|m| m.dir == item.role && m.parent().is_some());
            let under_lead = item.before.is_none()
                && new_up
                    .as_deref()
                    .and_then(|u| find(&all, u))
                    .is_some_and(|p| all.iter().any(|m| m.parent() == Some(p.dir.as_str())));
            (below || under_lead).then(|| {
                Said::lit(t_in!(
                    lang,
                    "아래 역할은 그 팀장이 맡습니다. 두리는 최상위 팀원만 고칩니다"
                ))
            })
        }
        Scope::Lead(lead) => {
            if item.role.eq_ignore_ascii_case(lead)
                || law::BASE_ROLES
                    .iter()
                    .any(|b| item.role.eq_ignore_ascii_case(b))
            {
                return no(t_in!(
                    lang,
                    "팀장은 자기 자신과 기본 역할을 고치지 못합니다"
                ));
            }
            let under = |m: &Member| m.dir != *lead && m.chain.contains(lead);
            let Ok(lead_text) = std::fs::read_to_string(repo.join(format!("roles/{lead}/role.md")))
            else {
                return no(t_in!(lang, "팀장에게 없는 권한은 아래에 주지 못합니다"));
            };
            if item.before.is_some() && !all.iter().any(|m| m.dir == item.role && under(m)) {
                return no(t_in!(lang, "자기 아래의 역할만 고칩니다"));
            }
            let after = item.after.as_deref()?;
            let (a, b) = (
                law::grants_of(lang, after),
                law::grants_of(lang, &lead_text),
            );
            if (a.write && !b.write) || (a.run && !b.run) || (a.outbound && !b.outbound) {
                return no(t_in!(lang, "팀장에게 없는 권한은 아래에 주지 못합니다"));
            }
            if item.before.is_some() && new_up == old_up {
                return None;
            }
            let Some(name) = new_up else {
                return no(t_in!(lang, "자기 아래의 역할만 만듭니다"));
            };
            let depth = match find(&all, &name) {
                Some(p) if p.dir == *lead || under(p) => p.chain.len(),
                Some(_) => return no(t_in!(lang, "자기 아래의 역할만 만듭니다")),
                None => match before
                    .iter()
                    .find(|i| squash(&i.role) == squash(&name) || squash(&i.title) == squash(&name))
                    .and_then(|i| i.after.as_deref())
                    .and_then(up)
                    .and_then(|u| find(&all, &u))
                {
                    Some(p) if p.dir == *lead || under(p) => p.chain.len() + 1,
                    _ => return no(t_in!(lang, "자기 아래의 역할만 만듭니다")),
                },
            };
            (depth + 1 > DEPTH).then(|| Said::lit(t_in!(lang, "회사 아래 세 층을 넘습니다")))
        }
    }
}

pub(super) fn lead_prompt(repo: &Path, ctx: &Ctx, level: Level, lead: &str) -> String {
    let lang = ctx.lang;
    let name = again::name_of(repo, lead);
    let mut s = t_in!(
        lang,
        "당신은 이 회사에서 {who}입니다. 이 세션은 Dendra가 열었고 도구가 없습니다. 위에서 당신의 소개가 바뀌었습니다. \
         자기 아래 역할만 다시 보고, 바뀐 것에 필요한 만큼만 고칩니다. 고칠 것이 없으면 `changes`를 비웁니다.\n\n\
         지킬 것:\n\
         - 자기 자신, 남의 아래, 기본 역할은 고치지 않습니다. 자기에게 없는 권한은 아래에 주지 않고, 회사 아래 세 층을 \
         넘기지 않습니다. 범위 밖의 변경은 Dendra가 버립니다.\n\
         - 새 역할은 `담당`, `권한`, `구독 범위`를 채우고 `물려받는 곳`에 자기나 자기 아래 역할의 이름을 적습니다. 권한은 \
         당신의 권한과 같은 말로만 적습니다. `구독 범위`는 저장소에 있는 경로만 씁니다(없으면 `company/profile.md`).\n\
         - 소개 네 칸(`책임`, `좋은 결과`, `받고 넘기기`, `넘기기 전 확인`)과 `담당`은 각 150자 안의 한 줄입니다. 권한, 승인, \
         보내기, 돈 이야기는 쓰지 않습니다. 회사 규칙에 있는 숫자, 요일, 시각, 기한은 옮겨 적지 않습니다(모든 역할에 이미 \
         실립니다).\n\
         - `reason`은 한 줄이고 사람이 읽습니다. 쉬운 말로 씁니다.\n\n\
         응답 맨 끝에 아래 꼴의 블록을 꼭 하나 넣으십시오.\n\
         ```dendra-hr\n\
         {{\"changes\": [{{\"kind\": \"재편\", \"role\": \"<아래 역할 폴더 이름>\", \"reason\": \"...\", \"widens\": false, \
         \"fields\": {{\"좋은 결과\": \"...\"}}}}]}}\n\
         ```\n",
        who = {
            let quoted = dendra_core::lang::quotes(lang, &format!("「{name}」"));
            if again::ends_as_lead(&name) {
                quoted
            } else {
                again::lead_said(lang, &quoted)
            }
        }
    );
    s.push_str(&t_in!(
        lang,
        "맡긴 정도: {level}. Dendra가 이 수준대로 반영하거나 승인을 받습니다.\n",
        level = level.said(lang)
    ));
    let mut files = vec![format!("roles/{lead}/role.md")];
    files.extend(
        team::members(repo)
            .into_iter()
            .filter(|m| m.dir != lead && m.chain.iter().any(|d| d == lead))
            .map(|m| format!("roles/{}/role.md", m.dir)),
    );
    files.push("company/profile.md".into());
    files.push("company/rules/work.md".into());
    files.push(team::GOALS.into());
    for f in files {
        let Ok((body, _)) = super::read_capped(&repo.join(&f), super::FILE_MAX, lang) else {
            continue;
        };
        if s.len() + body.len() > super::PROMPT_MAX {
            break;
        }
        s.push_str(&t_in!(lang, "\n===== 파일: {file} =====\n", file = f));
        s.push_str(&body);
        s.push('\n');
    }
    s
}

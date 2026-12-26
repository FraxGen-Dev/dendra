use std::path::Path;

use crate::lang::{self, Lang};
use crate::t_in;

fn base_role(l: Lang, folder: &str) -> Option<String> {
    Some(match folder {
        "curator" => t_in!(l, "폴폴").into(),
        "hr" => t_in!(l, "두리").into(),
        "secretary" => t_in!(l, "몽글").into(),
        _ => return None,
    })
}

fn heading(repo: Option<&Path>, path: &str) -> Option<String> {
    if path.contains([':', '\\']) || path.split('/').any(|s| s.is_empty() || s == "..") {
        return None;
    }
    let text = std::fs::read_to_string(repo?.join(crate::paths::native(path))).ok()?;
    let t = text
        .lines()
        .find_map(|l| l.trim_start_matches('\u{feff}').strip_prefix("# "))?
        .trim();
    (!t.is_empty()
        && t.chars().count() <= 40
        && !t.contains(['<', '>', '/', '\\'])
        && !t.contains(".md"))
    .then(|| t.to_string())
}

pub fn folder_words(line: &str) -> std::borrow::Cow<'_, str> {
    let dash = if line.starts_with("- ") { "- " } else { "" };
    let Some((path, note)) = line[dash.len()..]
        .strip_prefix('`')
        .and_then(|r| r.split_once("` ("))
    else {
        return line.into();
    };
    let absolute =
        path.starts_with(['/', '\\']) || path.get(1..3).is_some_and(|s| s == ":\\" || s == ":/");
    let Some(note) = note.strip_suffix(')').filter(|_| absolute) else {
        return line.into();
    };
    let words = match note {
        "이 지식 저장소" => "이 지식 저장소".to_string(),
        "this knowledge repo" => "This knowledge repo".to_string(),
        n => match (n.strip_prefix("서비스 "), n.strip_prefix("service ")) {
            (Some(s), _) => format!("서비스 {s}의 코드 저장소"),
            (_, Some(s)) => format!("The code repo of the {s} service"),
            _ => return line.into(),
        },
    };
    format!("{dash}{words}").into()
}

pub fn place_name(l: Lang, repo: Option<&Path>, path: &str) -> String {
    let p = path.replace('\\', "/");
    let p = p.trim_end_matches('/');
    let parts: Vec<&str> = p.split('/').collect();
    let stem = |s: &str| s.strip_suffix(".md").unwrap_or(s).to_string();
    let known = |s: &str| -> Option<String> {
        Some(match s {
            "company" => t_in!(l, "회사 지식").into(),
            "company/profile.md" => t_in!(l, "회사 소개").into(),
            "company/facts.md" => t_in!(l, "회사 수첩").into(),
            "company/tried.md" => t_in!(l, "해 본 일").into(),
            "company/people.md" => t_in!(l, "회사 사람").into(),
            "company/systems.md" => t_in!(l, "쓰는 시스템").into(),
            "company/calendar.md" => t_in!(l, "회사 일정").into(),
            "company/glossary.md" => t_in!(l, "용어집").into(),
            "company/changes.md" => t_in!(l, "바뀐 기록").into(),
            "company/index.md" => t_in!(l, "회사 안내").into(),
            "company/rules" => t_in!(l, "회사 규칙").into(),
            "company/rules/work.md" => t_in!(l, "일하는 기준").into(),
            "company/rules/approvals.md" => t_in!(l, "승인 규칙").into(),
            "company/rules/budget.md" => t_in!(l, "한도 규칙").into(),
            "company/rules/external.md" => t_in!(l, "대외 발신 규칙").into(),
            "company/rules/security.md" => t_in!(l, "보안 규칙").into(),
            "company/rules/unattended.md" => t_in!(l, "사람 없이 돌리는 규칙").into(),
            "company/rules/no-ask.md" => t_in!(l, "묻지 않고 할 것").into(),
            "company/goals.md" => t_in!(l, "우리의 목표").into(),
            "board" => t_in!(l, "보드").into(),
            "board/cards" => t_in!(l, "카드 목록").into(),
            "board/flow.md" => t_in!(l, "카드 흐름 규칙").into(),
            "board/handoff.md" => t_in!(l, "넘기기 규칙").into(),
            "roles" => t_in!(l, "역할").into(),
            "services" => t_in!(l, "서비스").into(),
            "skills" => t_in!(l, "스킬").into(),
            _ => return None,
        })
    };
    if let Some(n) = known(p) {
        return n;
    }
    match parts.as_slice() {
        ["company", "style", ..] => t_in!(l, "회사 전체의 말투와 표기").into(),
        ["company", "decisions", ..] => t_in!(l, "결정 기록").into(),
        ["company", "session", "personal-approvals", ..] => t_in!(l, "승인 기록").into(),
        ["company", "session", ..] => t_in!(l, "세션 설정").into(),
        ["company", "rules", _] => heading(repo, p)
            .map(|h| t_in!(l, "{name} 규칙", name = h.trim_end_matches(" 규칙")))
            .unwrap_or_else(|| t_in!(l, "회사 규칙").into()),
        ["services", s, "done.md"] => t_in!(l, "{name} 서비스의 규칙", name = s),
        ["services", s] | ["services", s, "overview.md"] => t_in!(l, "{name} 서비스", name = s),
        ["services", _, "skills", k, ..] => t_in!(l, "{name} 스킬", name = stem(k)),
        ["services", s, ..] => t_in!(l, "{name} 서비스 안내", name = s),
        ["roles", "_template", ..] => t_in!(l, "역할 틀").into(),
        ["roles", r, "rules.md"] => {
            let name = base_role(l, r).or_else(|| heading(repo, &format!("roles/{r}/role.md")));
            match name {
                Some(n) => t_in!(l, "{name}의 규칙", name = n),
                None => t_in!(l, "역할 규칙").into(),
            }
        }
        ["roles", r, ..] => {
            let name = base_role(l, r).or_else(|| heading(repo, &format!("roles/{r}/role.md")));
            match name {
                Some(n) => t_in!(l, "{name} 역할", name = n),
                None => t_in!(l, "역할").into(),
            }
        }
        ["skills", s, ..] => t_in!(l, "{name} 스킬", name = stem(s)),
        ["board", "cards", f, ..] => {
            let n: String = f.chars().take_while(char::is_ascii_digit).collect();
            if n.is_empty() {
                t_in!(l, "카드 목록").into()
            } else {
                t_in!(l, "카드 {n}", n = n)
            }
        }
        ["drafts", .., f] => {
            let name = heading(repo, p).unwrap_or_else(|| {
                stem(f)
                    .trim_start_matches(|c: char| c.is_ascii_digit() || c == '-')
                    .replace(['-', '_'], " ")
            });
            t_in!(l, "초안 \"{name}\"", name = name)
        }
        _ => heading(repo, p).unwrap_or_else(|| t_in!(l, "회사 안내").into()),
    }
}

const ROOTS: [&str; 5] = ["company/", "roles/", "services/", "skills/", "board/"];

fn token_len(rest: &str) -> usize {
    let spaced = rest.starts_with("services/") || rest.starts_with("skills/");
    let mut slashes = 0;
    for (i, c) in rest.char_indices().take(100) {
        if c == '/' {
            slashes += 1;
        }
        if matches!(c, '\n' | '`' | '"' | '\'' | '(' | ')' | ',' | ':' | ';')
            || (c == ' ' && !(spaced && slashes == 1))
        {
            break;
        }
        if c == '.' {
            for ext in [".md", ".json"] {
                let tail = &rest[i..];
                if tail.starts_with(ext)
                    && !tail[ext.len()..].starts_with(|c: char| c.is_ascii_alphanumeric())
                {
                    return i + ext.len();
                }
            }
        }
    }
    let plain = |s: &str| {
        s.char_indices()
            .find(|(_, c)| !(c.is_ascii_alphanumeric() || "_-/<>{}*".contains(*c)))
            .map_or(s.len(), |(i, _)| i)
    };
    let head = rest.find('/').map_or(0, |i| i + 1);
    if spaced
        && let Some(end) = rest[head..].find('/')
        && end <= 60
        && !rest[head..head + end].contains(['\n', '`', '"', '(', ')'])
    {
        let after = head + end + 1;
        return after + plain(&rest[after..]);
    }
    plain(rest)
}

pub fn said(l: Lang, repo: Option<&Path>, text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < text.len() {
        let rest = &text[i..];
        let before = text[..i].chars().next_back();
        let starts = ROOTS.iter().any(|r| rest.starts_with(r))
            && !before.is_some_and(|c| c.is_ascii_alphanumeric() || "/\\._-".contains(c));
        if !starts {
            let c = rest.chars().next().unwrap_or_default();
            out.push(c);
            i += c.len_utf8();
            continue;
        }
        let n = token_len(rest).max(1);
        let token = rest[..n].trim_end_matches(['.', '-']);
        i += token.len();
        if before == Some('`') && text[i..].starts_with('`') {
            out.pop();
            i += 1;
        }
        let start = out.len();
        out.push_str(&place_name(l, repo, token));
        if l == Lang::Ko {
            let after = &text[i..];
            let left = lang::rejoin(&mut out, start, after);
            i += after.len() - left.len();
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folders_of_this_pc_are_words() {
        for (from, to) in [
            (r"- `C:\회사\지식` (이 지식 저장소)", "- 이 지식 저장소"),
            (
                "- `/home/a/k` (this knowledge repo)",
                "- This knowledge repo",
            ),
            (
                r"`D:\a b\shop` (서비스 블록 밀기)",
                "서비스 블록 밀기의 코드 저장소",
            ),
            ("- `.env`와 `.env.*`", "- `.env`와 `.env.*`"),
            (
                "- `drafts/a.md` (이 지식 저장소)",
                "- `drafts/a.md` (이 지식 저장소)",
            ),
        ] {
            assert_eq!(folder_words(from), to);
        }
    }

    #[test]
    fn places_have_names_not_files() {
        for p in [
            "company/facts.md",
            "company/rules/work.md",
            "company/rules/unknown.md",
            "services/블록 밀기/done.md",
            "services/블록 밀기/",
            "roles/developer/role.md",
            "board/cards/031-x.md",
            "company/session/claude-settings.json",
            "somewhere/else.md",
        ] {
            let n = place_name(Lang::Ko, None, p);
            assert!(!n.contains('/') && !n.contains(".md"), "{p}: {n}");
        }
    }

    #[test]
    fn roles_are_called_by_their_title() {
        let tmp = std::env::temp_dir().join(format!("dendra-names-{}", std::process::id()));
        std::fs::create_dir_all(tmp.join("roles/developer")).unwrap();
        std::fs::write(
            tmp.join("roles/developer/role.md"),
            "---\n---\n# 개발 담당\n",
        )
        .unwrap();
        assert_eq!(
            place_name(Lang::Ko, Some(&tmp), "roles/developer/role.md"),
            "개발 담당 역할"
        );
        assert_eq!(place_name(Lang::Ko, None, "roles/hr/role.md"), "두리 역할");
        std::fs::write(tmp.join("밖.md"), "# 비밀 제목\n").unwrap();
        let repo = tmp.join("roles");
        assert_eq!(
            place_name(Lang::Ko, Some(&repo), "x/../../밖.md"),
            "회사 안내"
        );
        std::fs::remove_dir_all(&tmp).ok();
    }

    #[test]
    fn paths_in_sentences_become_names() {
        for (from, to) in [
            (
                "승인자는 company/rules/approvals.md를 따른다.",
                "승인자는 승인 규칙을 따른다.",
            ),
            (
                "규칙(`board/flow.md`)을 어겼다",
                "규칙(카드 흐름 규칙)을 어겼다",
            ),
            (
                "services/블록 밀기/done.md에 적힙니다",
                "블록 밀기 서비스의 규칙에 적힙니다",
            ),
            ("company/facts.md, company/tried.md", "회사 수첩, 해 본 일"),
            ("company/ 아래의 규칙 파일", "회사 지식 아래의 규칙 파일"),
            (
                "C:/x/company/a.md와 /api/company/name",
                "C:/x/company/a.md와 /api/company/name",
            ),
        ] {
            assert_eq!(said(Lang::Ko, None, from), to);
        }
    }
}

use super::{facts, shipped};

macro_rules! new_texts {
    ($($f:literal),*) => {
        [$(
            (
                $f,
                include_str!(concat!("../../../../template/ko/", $f)),
                include_str!(concat!("../../../../template/en/", $f)),
            ),
        )*]
    };
}

const NEW: [(&str, &str, &str); 6] = new_texts!(
    "board/flow.md",
    "board/handoff.md",
    "company/rules/no-ask.md",
    "company/rules/unattended.md",
    "company/session/README.md",
    "services/README.md"
);

pub fn paths() -> impl Iterator<Item = &'static str> {
    NEW.iter().map(|n| n.0)
}

pub fn newer(path: &str, text: &str) -> Option<String> {
    let lf = text.replace("\r\n", "\n");
    let hash = facts::version(&lf);
    let (_, en, _) = shipped::OLD_FILES
        .iter()
        .find(|(p, _, old)| *p == path && old.iter().any(|h| format!("{h:016x}") == hash))?;
    let (_, ko, english) = NEW.iter().find(|n| n.0 == path)?;
    let new = if *en { english } else { ko }.replace("\r\n", "\n");
    (new != lf).then_some(new)
}

pub fn shipped_line(line: &str) -> bool {
    let line = super::names::folder_words(line);
    u64::from_str_radix(&facts::version(&line), 16)
        .is_ok_and(|h| shipped::LINES.binary_search(&h).is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 지금_뼈대의_목록_줄은_모두_해시_목록에_있다() {
        for t in super::super::weight::TEMPLATES {
            for line in super::super::weight::bullets(t) {
                assert!(shipped_line(line), "{line}");
            }
        }
        assert!(shipped::LINES.is_sorted());
    }

    #[test]
    fn 앞_판_글_그대로인_파일만_새_글을_받는다() {
        for (path, ko, en) in NEW {
            assert_eq!(newer(path, ko), None, "{path}");
            assert_eq!(newer(path, en), None, "{path}");
            for english in [false, true] {
                assert!(
                    shipped::OLD_FILES
                        .iter()
                        .any(|(p, e, old)| *p == path && *e == english && !old.is_empty()),
                    "{path}"
                );
            }
        }
        assert_eq!(newer("company/rules/security.md", "아무 글"), None);
        assert_eq!(
            newer("board/flow.md", "# 카드 흐름\n- 홍길동이 고쳤다\n"),
            None
        );
    }
}

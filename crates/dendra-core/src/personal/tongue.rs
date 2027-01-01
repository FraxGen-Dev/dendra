use crate::lang::Lang;
use crate::t_in;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tongue {
    Korean,
    Japanese,
    Chinese,
    Cyrillic,
    Latin,
}

impl Tongue {
    pub fn name(self, l: Lang) -> &'static str {
        match self {
            Tongue::Korean => t_in!(l, "한국어"),
            Tongue::Japanese => t_in!(l, "일본어"),
            Tongue::Chinese => t_in!(l, "중국어"),
            Tongue::Cyrillic => t_in!(l, "키릴 문자(러시아어 등)"),
            Tongue::Latin => t_in!(l, "로마자(영어 등)"),
        }
    }
}

const LATIN: usize = 4;
const LATIN_WORDS: usize = 3;

pub fn of<'a>(texts: impl Iterator<Item = &'a str>) -> Option<Tongue> {
    let (mut ko, mut kana, mut han, mut ru, mut latin) = (0usize, 0usize, 0usize, 0usize, 0usize);
    for c in texts.flat_map(str::chars) {
        match c {
            '가'..='힣' => ko += 1,
            '\u{3041}'..='\u{30ff}' => kana += 1,
            '\u{4e00}'..='\u{9fff}' => han += 1,
            '\u{0400}'..='\u{04ff}' => ru += 1,
            c if c.is_alphabetic() && c < '\u{0250}' => latin += 1,
            _ => {}
        }
    }
    let ja = kana * 10 >= kana + han && kana > 0;
    let latin = latin.div_ceil(LATIN);
    let all = ko + kana + han + ru + latin;
    [
        (Tongue::Korean, ko),
        (Tongue::Japanese, if ja { kana + han } else { 0 }),
        (Tongue::Chinese, if ja { 0 } else { han }),
        (Tongue::Cyrillic, ru),
        (Tongue::Latin, latin),
    ]
    .into_iter()
    .find(|(_, n)| n * 2 > all)
    .map(|(t, _)| t)
}

pub fn differs(words: &[String], main: Option<Tongue>) -> Option<Tongue> {
    let main = main?;
    let asked: Vec<Tongue> = words
        .iter()
        .filter_map(|w| of(std::iter::once(w.as_str())))
        .collect();
    if asked.is_empty() || asked.contains(&main) {
        return None;
    }
    let n: usize = words.iter().map(|w| w.split_whitespace().count()).sum();
    if asked.iter().all(|t| *t == Tongue::Latin) && n < LATIN_WORDS {
        return None;
    }
    Some(main)
}

pub fn note(l: Lang, main: Tongue) -> String {
    t_in!(
        l,
        "회사 기록은 주로 {tongue}로 쓰였는데 찾은 말은 그 말이 아니다. 맞는 줄이 빠졌을 수 있다. 같은 물음을 {tongue}로 옮긴 \
         말 셋으로 한 번 더 찾은 뒤에 답한다. 그 전에는 적힌 것이 없다고 하지 않는다. 답은 묻는 이의 말로 한다.",
        tongue = main.name(l)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(s: &str) -> Option<Tongue> {
        of(std::iter::once(s))
    }

    #[test]
    fn 다섯_말을_글자로_가린다() {
        assert_eq!(one("Claude랑 Codex를 같이 연결하면?"), Some(Tongue::Korean));
        assert_eq!(one("作業フォルダを画面で選べる？"), Some(Tongue::Japanese));
        assert_eq!(one("可以在窗口里选择工作文件夹吗？"), Some(Tongue::Chinese));
        assert_eq!(
            one("Почему антивирус грузит процессор?"),
            Some(Tongue::Cyrillic)
        );
        assert_eq!(
            one("How much RAM does a computer need?"),
            Some(Tongue::Latin)
        );
        assert_eq!(one("123 !?"), None);
    }

    #[test]
    fn 기록의_말로도_찾았거나_이름뿐이면_알리지_않는다() {
        let v = |s: &[&str]| s.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let ko = Some(Tongue::Korean);
        assert_eq!(differs(&v(&["Can I pick a folder?"]), ko), ko);
        assert_eq!(differs(&v(&["フォルダを選べる？", "作業"]), ko), ko);
        assert_eq!(
            differs(&v(&["Can I pick a folder?", "폴더 고르기"]), ko),
            None
        );
        assert_eq!(differs(&v(&["Claude Code"]), ko), None);
        assert_eq!(
            differs(&v(&["환불 기한"]), Some(Tongue::Latin)),
            Some(Tongue::Latin)
        );
        assert_eq!(differs(&v(&["환불 기한"]), None), None);
        assert_eq!(differs(&[], ko), None);
    }
}

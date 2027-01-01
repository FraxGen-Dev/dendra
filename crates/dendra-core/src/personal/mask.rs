use serde_json::Value;

pub const MASK: &str = "****";

const SECRET_WORDS: &[&str] = &[
    "token",
    "secret",
    "password",
    "passwd",
    "pwd",
    "apikey",
    "api_key",
    "api-key",
    "access_key",
    "accesskey",
    "private_key",
    "privatekey",
    "credential",
    "authorization",
    "auth",
    "bearer",
    "cookie",
    "session_key",
    "client_secret",
    "비밀번호",
    "암호",
    "비밀",
    "토큰",
    "키",
    "인증",
    "패스워드",
];

fn secret_flag(w: &str) -> bool {
    w.starts_with('-') && !w.contains('=') && (w == "-p" || secret_key(w))
}

const WEBHOOKS: &[&str] = &[
    "hooks.slack.com/services/",
    "hooks.slack.com/workflows/",
    "discord.com/api/webhooks/",
    "discordapp.com/api/webhooks/",
];

fn user_flag(line: &str) -> (String, bool) {
    let mut out = String::with_capacity(line.len());
    let mut any = false;
    let mut after_flag = false;
    for (i, part) in line.split(' ').enumerate() {
        if i > 0 {
            out.push(' ');
        }
        let (head, value) = if after_flag {
            ("", part)
        } else if let Some(v) = part.strip_prefix("--user=") {
            ("--user=", v)
        } else {
            out.push_str(part);
            after_flag = part == "-u" || part == "--user";
            continue;
        };
        if part.is_empty() {
            continue;
        }
        after_flag = false;
        out.push_str(head);
        let quote = value.chars().next().filter(|c| *c == '"' || *c == '\'');
        let inner = quote.map_or(value, |q| value.trim_start_matches(q));
        match inner.split_once(':') {
            Some((user, pw)) if !pw.is_empty() && pw.trim_end_matches(['"', '\'']) != MASK => {
                if let Some(q) = quote {
                    out.push(q);
                }
                out.push_str(user);
                out.push(':');
                out.push_str(MASK);
                if let Some(q) = quote.filter(|q| value.len() > 1 && value.ends_with(*q)) {
                    out.push(q);
                }
                any = true;
            }
            _ => out.push_str(value),
        }
    }
    (out, any)
}

fn webhooks(line: &str) -> (String, bool) {
    let mut out = String::with_capacity(line.len());
    let mut any = false;
    let mut rest = line;
    loop {
        let hit = WEBHOOKS
            .iter()
            .filter_map(|w| rest.find(w).map(|p| (p, w.len())))
            .min();
        let Some((pos, len)) = hit else { break };
        let (head, tail) = rest.split_at(pos + len);
        out.push_str(head);
        let end = tail
            .find(|c: char| c.is_whitespace() || "\"'<>`)".contains(c))
            .unwrap_or(tail.len());
        if end > 0 {
            out.push_str(MASK);
            any = true;
        }
        rest = &tail[end..];
    }
    out.push_str(rest);
    (out, any)
}

const TOKEN_PREFIXES: &[&str] = &[
    "sk-",
    "sk_live_",
    "sk_test_",
    "rk_live_",
    "ghp_",
    "gho_",
    "ghu_",
    "ghs_",
    "github_pat_",
    "xoxb-",
    "xoxp-",
    "xoxa-",
    "xapp-",
    "glpat-",
    "akia",
    "aiza",
    "ya29.",
];

pub fn secret_key(key: &str) -> bool {
    let k = key.trim_start_matches('-').to_ascii_lowercase();
    if k.is_empty() {
        return false;
    }
    SECRET_WORDS.iter().any(|w| k.contains(w))
        || k.ends_with("key")
        || k.ends_with("_pat")
        || k == "pat"
        || k.ends_with("pass")
}

const BROAD: [&str; 3] = ["키", "인증", "비밀"];

fn plain(key: &str, value: &str) -> bool {
    let rest = BROAD.iter().fold(key.to_string(), |k, w| k.replace(w, " "));
    let strong = key.contains("비밀번호") || secret_key(&rest);
    !strong
        && !value.chars().any(|c| c.is_ascii_alphabetic())
        && value.chars().filter(char::is_ascii_digit).count() < 4
}

fn userinfo(line: &str) -> (String, bool) {
    let mut out = String::with_capacity(line.len());
    let mut any = false;
    let mut rest = line;
    while let Some(pos) = rest.find("://") {
        let (head, tail) = rest.split_at(pos + 3);
        out.push_str(head);
        let end = tail
            .find(|c: char| "/?#\"' \t<>`".contains(c))
            .unwrap_or(tail.len());
        let auth = &tail[..end];
        match auth.rfind('@') {
            Some(at) if at > 0 => {
                let info = &auth[..at];
                match info.find(':') {
                    Some(colon) if colon + 1 < info.len() => {
                        out.push_str(&info[..=colon]);
                        out.push_str(MASK);
                    }
                    Some(_) => out.push_str(info),
                    None => out.push_str(MASK),
                }
                if !(info.ends_with(':')) {
                    any = true;
                }
                out.push_str(&auth[at..]);
            }
            _ => out.push_str(auth),
        }
        rest = &tail[end..];
    }
    out.push_str(rest);
    (out, any)
}

pub fn secret_word(w: &str) -> bool {
    let lower = w.to_ascii_lowercase();
    if TOKEN_PREFIXES
        .iter()
        .any(|p| lower.starts_with(p) && w.len() >= p.len() + 8)
    {
        return true;
    }
    if base64_run(w) || mixed(w) {
        return true;
    }
    if w.len() < 32 || w.contains("://") || w.contains('\\') || w.matches('/').count() > 1 {
        return false;
    }
    let ok = w
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "_-+/=.".contains(c));
    ok && w.chars().any(|c| c.is_ascii_digit()) && w.chars().any(|c| c.is_ascii_alphabetic())
}

fn mixed(w: &str) -> bool {
    if !w
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || "_-=".contains(c))
    {
        return false;
    }
    let kinds: Vec<u8> = w
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(kind)
        .collect();
    let turns = kinds.windows(2).filter(|p| p[0] != p[1]).count();
    kinds.len() >= 12 && (0..3).all(|k| kinds.contains(&k)) && turns * 2 >= kinds.len()
}

fn kind(c: char) -> u8 {
    match c {
        'a'..='z' => 0,
        'A'..='Z' => 1,
        '0'..='9' => 2,
        _ => 3,
    }
}

fn password_like(v: &str) -> bool {
    (8..=64).contains(&v.len())
        && v.chars().all(|c| c.is_ascii_graphic())
        && !v.contains(['/', '\\', '<', '>', '(', ')', '{', '}', '[', ']', '|', '`'])
        && !v
            .split_once('@')
            .is_some_and(|(_, host)| host.contains('.'))
        && v.contains(['!', '@', '#', '$', '%', '^', '&', '*', '?', '~'])
        && (0..3).all(|k| v.chars().any(|c| kind(c) == k))
}

fn base64_run(w: &str) -> bool {
    w.len() >= 40
        && w.chars()
            .all(|c| c.is_ascii_alphanumeric() || "/+=".contains(c))
        && !w.starts_with('/')
        && w.matches('/').count() * 8 <= w.len()
        && w.chars().any(|c| c.is_ascii_digit())
        && w.chars().any(|c| c.is_ascii_uppercase())
        && w.chars().any(|c| c.is_ascii_lowercase())
}

fn token_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || "_-+/=.".contains(c)
}

pub fn text(s: &str) -> (String, bool) {
    let mut out = String::with_capacity(s.len());
    let mut any = false;
    for (i, line) in s.split('\n').enumerate() {
        if i > 0 {
            out.push('\n');
        }
        let (l, h) = webhooks(line);
        let (l, f) = user_flag(&l);
        let h = h || f;
        let (l, u) = userinfo(&l);
        let (l, a) = line_kv(&l);
        let (l, b) = words(&l);
        any |= h || u || a || b;
        out.push_str(&l);
    }
    (out, any)
}

const WIDE: [&[u8]; 2] = ["：".as_bytes(), "＝".as_bytes()];

fn line_kv(line: &str) -> (String, bool) {
    let bytes = line.as_bytes();
    let mut spans: Vec<(usize, usize)> = Vec::new();
    for (sep, &b) in bytes.iter().enumerate() {
        let wide = WIDE.iter().any(|w| bytes[sep..].starts_with(w));
        if b != b':' && b != b'=' && !wide {
            continue;
        }
        if bytes.get(sep + 1) == Some(&b'/') || (sep > 0 && b":=".contains(&bytes[sep - 1])) {
            continue;
        }
        let mut k_end = sep;
        while k_end > 0 && b"\"' ".contains(&bytes[k_end - 1]) {
            k_end -= 1;
        }
        let mut k_start = k_end;
        while k_start > 0
            && (bytes[k_start - 1].is_ascii_alphanumeric()
                || bytes[k_start - 1] >= 0x80
                || b"_-.".contains(&bytes[k_start - 1]))
            && !WIDE.iter().any(|w| bytes[..k_start].ends_with(w))
        {
            k_start -= 1;
        }
        if k_start == k_end {
            continue;
        }
        let named = secret_key(&line[k_start..k_end]);
        let mut j = sep + if wide { WIDE[0].len() } else { 1 };
        while j < bytes.len() && bytes[j] == b' ' {
            j += 1;
        }
        let quote = (j < bytes.len() && b"\"'".contains(&bytes[j])).then(|| bytes[j]);
        if quote.is_some() {
            j += 1;
        }
        let vstart = j;
        let query = bytes[sep] == b'=' && k_start > 0 && b"?&".contains(&bytes[k_start - 1]);
        let scan = |mut j: usize| {
            while j < bytes.len() {
                let c = bytes[j];
                match quote {
                    Some(q) if c == q => break,
                    None if b",\t}\"' ".contains(&c) => break,
                    None if query && (c == b'&' || c == b'#') => break,
                    _ => {}
                }
                j += 1;
            }
            j
        };
        j = scan(j);
        let scheme = line[vstart..j]
            .trim_matches(['"', '\''])
            .to_ascii_lowercase();
        if quote.is_none() && matches!(scheme.as_str(), "bearer" | "basic" | "token" | "digest") {
            while j < bytes.len() && bytes[j] == b' ' {
                j += 1;
            }
            j = scan(j);
        }
        let value = &line[vstart..j];
        if value.is_empty() || value == MASK {
            continue;
        }
        if password_like(value) || (named && !plain(&line[k_start..k_end], value)) {
            spans.push((vstart, j));
        }
    }
    if spans.is_empty() {
        return (line.to_string(), false);
    }
    spans.sort_unstable();
    let mut out = String::new();
    let mut at = 0;
    for (s, e) in spans {
        if s < at {
            continue;
        }
        out.push_str(&line[at..s]);
        out.push_str(MASK);
        at = e;
    }
    out.push_str(&line[at..]);
    (out, true)
}

fn words(line: &str) -> (String, bool) {
    let mut out = String::with_capacity(line.len());
    let mut any = false;
    let mut word = String::new();
    let mut after_bearer = false;
    let mut after_flag = false;
    let mut flush = |word: &mut String, out: &mut String| {
        if word.is_empty() {
            return;
        }
        let attached_p = word.starts_with("-p") && !word.starts_with("--") && word.len() > 2;
        if (after_bearer && word.len() >= 8) || after_flag || secret_word(word) {
            out.push_str(MASK);
            any = true;
            after_bearer = false;
            after_flag = false;
        } else if attached_p {
            out.push_str("-p");
            out.push_str(MASK);
            any = true;
        } else {
            after_bearer = word.eq_ignore_ascii_case("bearer");
            after_flag = secret_flag(word);
            out.push_str(word);
        }
        word.clear();
    };
    for c in line.chars() {
        if token_char(c) {
            word.push(c);
        } else {
            flush(&mut word, &mut out);
            out.push(c);
        }
    }
    flush(&mut word, &mut out);
    (out, any)
}

pub fn json(v: &Value) -> (Value, bool) {
    let mut any = false;
    let out = walk(v, false, &mut any);
    (out, any)
}

fn walk(v: &Value, secret: bool, any: &mut bool) -> Value {
    match v {
        Value::String(s) if secret && !s.is_empty() => {
            *any = true;
            Value::String(MASK.into())
        }
        Value::Number(_) | Value::Array(_) | Value::Object(_) if secret => {
            *any = true;
            Value::String(MASK.into())
        }
        Value::String(s) => {
            let (t, a) = text(s);
            *any |= a;
            Value::String(t)
        }
        Value::Array(items) => {
            let mut prev_flag = false;
            let mut out = Vec::with_capacity(items.len());
            for it in items {
                out.push(walk(it, prev_flag, any));
                prev_flag = matches!(it, Value::String(s) if secret_flag(s));
            }
            Value::Array(out)
        }
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(k, v)| (k.clone(), walk(v, secret_key(k), any)))
                .collect(),
        ),
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 키_값과_토큰을_가린다() {
        let (t, a) = text(
            "말투: 간결하게\nAPI_KEY=abcd1234efgh\n\"password\": \"hunter2\"\n토큰은 ghp_ABCDEFGHijklmnop1234 이다\n\
             Authorization: Bearer abcdefgh12345678\n경로 C:\\Users\\홍 길동\\작업 폴더\\a.txt",
        );
        assert!(a);
        assert!(t.contains("말투: 간결하게"), "{t}");
        assert!(t.contains("API_KEY=****"), "{t}");
        assert!(t.contains("\"password\": \"****\""), "{t}");
        assert!(t.contains("토큰은 **** 이다"), "{t}");
        assert!(!t.contains("abcdefgh12345678"), "{t}");
        assert!(!t.contains("hunter2") && !t.contains("ghp_"), "{t}");
        assert!(t.contains(r"C:\Users\홍 길동\작업 폴더\a.txt"), "{t}");
    }

    #[test]
    fn 주소의_암호와_이름이_비밀_같은_키는_길이와_상관없이_가린다() {
        let (t, a) = text(
            "args: postgresql://admin:s3cr3t-pw@db.local:5432/app\n\
             mysql://root:pw@h/db https://user:tok@예시.kr/x ftp://anon@h/ https://예시.kr/a:b@c\n\
             OPENAI_KEY=short1\nMY_PAT: abc\nDB_PASS=x\nexport DB=postgres://u:pw@h/db",
        );
        assert!(a);
        assert!(
            t.contains("postgresql://admin:****@db.local:5432/app"),
            "{t}"
        );
        assert!(t.contains("mysql://root:****@h/db"), "{t}");
        assert!(t.contains("https://user:****@예시.kr/x"), "{t}");
        assert!(t.contains("ftp://****@h/"), "{t}");
        assert!(t.contains("https://예시.kr/a:b@c"), "{t}");
        assert!(t.contains("OPENAI_KEY=****"), "{t}");
        assert!(t.contains("MY_PAT: ****"), "{t}");
        assert!(t.contains("DB_PASS=****"), "{t}");
        assert!(t.contains("postgres://u:****@h/db"), "{t}");
        for raw in ["s3cr3t-pw", ":pw@", "short1", ":tok@", "anon@"] {
            assert!(!t.contains(raw), "{raw}: {t}");
        }
        for k in [
            "OPENAI_KEY",
            "openaiKey",
            "GH_TOKEN",
            "MY_SECRET_X",
            "DB_PASSWORD",
            "PASSWD",
            "X_PAT",
            "AZURE_CREDENTIALS",
            "--api-key",
        ] {
            assert!(secret_key(k), "{k}");
        }
        for k in ["LOG_LEVEL", "URL", "name", "matcher", "command"] {
            assert!(!secret_key(k), "{k}");
        }
    }

    #[test]
    fn mcp_설정의_비밀을_가린다() {
        let v: Value = serde_json::json!({
            "command": "npx",
            "args": ["-y", "@modelcontextprotocol/server-postgres", "postgresql://admin:REVIEW-PW-1@db.local:5432/app"],
            "env": {"OPENAI_KEY": "sk-short", "DATABASE_URL": "postgres://u:REVIEW-PW-2@h/db"}
        });
        let (m, any) = json(&v);
        assert!(any);
        let t = m.to_string();
        assert!(!t.contains("REVIEW-PW") && !t.contains("sk-short"), "{t}");
        assert_eq!(m["env"]["OPENAI_KEY"], "****");
        assert_eq!(m["args"][2], "postgresql://admin:****@db.local:5432/app");
    }

    #[test]
    fn 한글_키_옵션_웹훅_긴_base64를_가린다() {
        let (t, a) = text(
            "비밀번호: hunter2\n암호=abc\n접속 토큰: t1\n\
             mysql -u root -pPW-ATTACHED-1 db\npsql --password PW-SEPARATE-2 --host h\n\
             tool --token=PW-EQ-3 --api-key PW-SEP-4 --secret PW-SEP-5 -p PW-SEP-6\n\
             curl https://hooks.slack.com/services/T000/B000/SLACKSECRET7 -d x\n\
             AWS wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY8 끝\n\
             경로 Projects/App2/src/main/java/com/Example1/foo 와 /usr/share/applications/something/longname1",
        );
        assert!(a);
        for raw in [
            "hunter2",
            "abc",
            "t1",
            "PW-ATTACHED-1",
            "PW-SEPARATE-2",
            "PW-EQ-3",
            "PW-SEP-4",
            "PW-SEP-5",
            "PW-SEP-6",
            "SLACKSECRET7",
            "T000/B000",
            "EXAMPLEKEY8",
        ] {
            assert!(!t.contains(raw), "{raw}: {t}");
        }
        assert!(t.contains("비밀번호: ****"), "{t}");
        assert!(t.contains("-p****"), "{t}");
        assert!(t.contains("--host h"), "{t}");
        assert!(
            t.contains("https://hooks.slack.com/services/**** -d x"),
            "{t}"
        );
        assert!(
            t.contains("Projects/App2/src/main/java/com/Example1/foo")
                && t.contains("/usr/share/applications/something/longname1"),
            "{t}"
        );
    }

    #[test]
    fn 사용자_옵션_인증_꼴_질의_값을_가린다() {
        let (t, _) = text(
            "curl -u admin:PW-U-1 https://예시.kr\ncurl --user 'bob:PW-U-2' x\ncurl --user=c:PW-U-3 x\n\
             Authorization: token TOKVAL-4 끝\nAuthorization: Basic QkFTSUMtNQ 끝\n\
             https://예시.kr/a?token=PW-Q-6&x=1#frag",
        );
        for raw in [
            "PW-U-1",
            "PW-U-2",
            "PW-U-3",
            "TOKVAL-4",
            "QkFTSUMtNQ",
            "PW-Q-6",
        ] {
            assert!(!t.contains(raw), "{raw}: {t}");
        }
        assert!(t.contains("-u admin:**** https://예시.kr"), "{t}");
        assert!(t.contains("--user 'bob:****' x"), "{t}");
        assert!(t.contains("--user=c:**** x"), "{t}");
        assert!(t.contains("Authorization: **** 끝"), "{t}");
        assert!(t.contains("?token=****&x=1#frag"), "{t}");
        assert_eq!(text("curl -u admin x").0, "curl -u admin x");
    }

    #[test]
    fn 닫는_따옴표는_가리지_않는다() {
        let (t, _) = text(r#"curl -H "Authorization: Bearer abcdefgh12345678" https://예시.kr"#);
        assert_eq!(t, r#"curl -H "Authorization: ****" https://예시.kr"#);
    }

    #[test]
    fn json의_비밀_키_아래는_꼴과_상관없이_가린다() {
        let v: Value = serde_json::json!({
            "password": 99999,
            "OPENAI_API_KEY": ["a1", "b2"],
            "credentials": {"user": "u", "pw": "p"},
            "비밀번호": "한글값",
            "enabled_token": true,
            "args": ["-p", "PWARG", "--db-password", "PWARG2", "--verbose", "보임"]
        });
        let (m, any) = json(&v);
        assert!(any);
        for k in ["password", "OPENAI_API_KEY", "credentials", "비밀번호"] {
            assert_eq!(m[k], "****", "{k}");
        }
        assert_eq!(m["enabled_token"], true);
        assert_eq!(m["args"][1], "****");
        assert_eq!(m["args"][3], "****");
        assert_eq!(m["args"][5], "보임");
    }

    #[test]
    fn 흔한_한글_말_뒤의_보통_값은_보인다() {
        for s in [
            "현장 키오스크: 정문 옆에 있다",
            "- 로그인 이중 인증: 설계 회고",
            "쿠키: 3월 5일까지 판다",
            "비밀 상자: 레벨 40",
        ] {
            assert_eq!(text(s), (s.to_string(), false));
        }
        for (s, hidden) in [
            ("접속 키: abcd", "abcd"),
            ("인증번호: 482913", "482913"),
            ("비밀 키=가나1234", "가나1234"),
            ("비밀번호: 하나둘셋", "하나둘셋"),
            ("관리자 암호: 봄여름", "봄여름"),
            ("토큰: 가나다", "가나다"),
            ("키패스워드: 봄", "봄"),
        ] {
            let (t, any) = text(s);
            assert!(any && !t.contains(hidden), "{s} → {t}");
        }
    }

    #[test]
    fn 비밀이_없으면_그대로다() {
        let s = "# 말투\n- 존댓말 대신 '-다' 체로 짧게 쓴다.\n- 표는 쓰지 않는다.";
        assert_eq!(text(s), (s.to_string(), false));
    }

    #[test]
    fn 이름을_몰라도_값의_꼴로_가린다() {
        for (s, hidden) in [
            ("パスワード：Tq7#mZ2w", "Tq7#mZ2w"),
            ("пароль: Tq7#mZ2w", "Tq7#mZ2w"),
            ("contraseña: Tq7#mZ2w", "Tq7#mZ2w"),
            ("비밀번호：봄날", "봄날"),
            ("新しい鍵は a7Kq2Zx9Lm4T です", "a7Kq2Zx9Lm4T"),
        ] {
            let (t, any) = text(s);
            assert!(any && !t.contains(hidden), "{s} → {t}");
        }
        for s in [
            "어댑터: ClaudeAdapterV2",
            "ライブラリ：Win32_System_IO",
            "연락: Minsu7@example.com",
            "커밋 7@ac201d4c",
            "会議：2027年1月5日 15:00",
            "주소: https://example.com/A1b2?x=C3",
        ] {
            assert_eq!(text(s), (s.to_string(), false));
        }
    }

    #[test]
    fn json의_비밀_키와_옵션_값을_가린다() {
        let v: Value = serde_json::json!({
            "command": "npx",
            "args": ["-y", "server", "--api-key", "plainvalue", "--name", "보이는 값"],
            "env": {"GITHUB_TOKEN": "x", "LOG_LEVEL": "debug", "URL": "https://예시.kr/a/b"}
        });
        let (m, any) = json(&v);
        assert!(any);
        assert_eq!(m["args"][3], "****");
        assert_eq!(m["args"][5], "보이는 값");
        assert_eq!(m["env"]["GITHUB_TOKEN"], "****");
        assert_eq!(m["env"]["LOG_LEVEL"], "debug");
        assert_eq!(m["env"]["URL"], "https://예시.kr/a/b");
    }
}

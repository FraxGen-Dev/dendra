use std::path::Path;

use dendra_core::reading::{Scope, sensitive_name};
use serde_json::{Value, json};

use crate::session::Sessions;

const LONGEST: usize = 2000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Shell {
    Bash,
    PowerShell,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Word {
    text: String,
    quoted: bool,
    list: bool,
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Sees {
    files: Vec<String>,
    folders: Vec<String>,
    deep: Vec<String>,
    patch: bool,
    git: bool,
}

pub(crate) fn only_looks(
    sessions: &Sessions,
    node: i64,
    tool: &str,
    input: &Value,
    cwd: &Path,
) -> bool {
    parse(tool, input).is_some_and(|sees| allowed(sessions, node, &sees, cwd))
}

pub(crate) fn runs_one(
    sessions: &Sessions,
    node: i64,
    tool: &str,
    input: &Value,
    cwd: &Path,
) -> Option<String> {
    let (run, sees) = one(tool, input)?;
    allowed(sessions, node, &sees, cwd).then_some(run)
}

fn one(tool: &str, input: &Value) -> Option<(String, Sees)> {
    let shell = match tool {
        "Bash" => Shell::Bash,
        "PowerShell" => Shell::PowerShell,
        _ => return None,
    };
    let ask = |command: &str| {
        let mut i = input.clone();
        i["command"] = command.into();
        crate::always::simple(tool, &i)
    };
    let command = input.get("command")?.as_str()?.trim();
    if command.chars().count() > LONGEST {
        return None;
    }
    let mut run: Option<String> = None;
    let mut sees = Sees::default();
    for line in raw(utf8_head(command, shell), shell)? {
        let (first, filters) = line.split_first()?;
        let first = first.trim();
        let ended = match shell {
            Shell::PowerShell => first
                .strip_prefix('"')
                .and_then(|t| t.strip_suffix("$LASTEXITCODE\"")),
            Shell::Bash => first
                .strip_prefix("echo \"")
                .and_then(|t| t.strip_suffix("$?\"")),
        };
        let looks = |sees: &mut Sees| {
            let lines = split(first, shell)?;
            let [pipe] = lines.as_slice() else {
                return None;
            };
            let [words] = pipe.as_slice() else {
                return None;
            };
            source(words, shell, sees)
        };
        if ended.is_some_and(|t| {
            t.chars()
                .all(|c| c.is_ascii_alphabetic() || " =:".contains(c))
        }) || first == "exit 0"
        {
        } else if looks(&mut sees).is_none() {
            let mut c = first.strip_suffix(" 2>&1").unwrap_or(first).trim_end();
            let called = c.strip_prefix("& ").filter(|_| shell == Shell::PowerShell);
            let text;
            if let Some(rest) = called {
                c = rest.trim_start();
                if let Some((path, tail)) = c.strip_prefix('"').and_then(|t| t.split_once('"'))
                    && !path.contains(' ')
                    && (tail.is_empty() || tail.starts_with(' '))
                {
                    text = format!("{path}{tail}");
                    c = &text;
                }
            }
            let c = ask(c)?;
            if run.as_ref().is_some_and(|r| *r != c) {
                return None;
            }
            run = Some(c);
        }
        for f in filters {
            let lines = split(f.trim(), shell)?;
            let [pipe] = lines.as_slice() else {
                return None;
            };
            let [words] = pipe.as_slice() else {
                return None;
            };
            filter(words, shell)?;
        }
    }
    Some((run?, sees))
}

fn raw(command: &str, shell: Shell) -> Option<Vec<Vec<String>>> {
    let mut lines = vec![vec![String::new()]];
    let mut quote: Option<char> = None;
    let mut it = command.chars().peekable();
    while let Some(c) = it.next() {
        if strange(c) && !(quote.is_none() && matches!(c, '\n' | '\r' | '\t'))
            || "`(){}@".contains(c)
            || shell == Shell::Bash && c == '\\'
        {
            return None;
        }
        let twice = it.peek() == Some(&c);
        match (quote, c) {
            (Some(q), _) if q == c => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(c),
            (None, ';' | '\n') => {
                lines.push(vec![String::new()]);
                continue;
            }
            (None, '\r') => continue,
            (None, '&' | '|') if twice => {
                if shell != Shell::Bash {
                    return None;
                }
                it.next();
                lines.push(vec![String::new()]);
                continue;
            }
            (None, '|') => {
                lines.last_mut()?.push(String::new());
                continue;
            }
            _ => {}
        }
        lines.last_mut()?.last_mut()?.push(c);
    }
    if quote.is_some() {
        return None;
    }
    lines.retain(|l| l.len() > 1 || !l[0].trim().is_empty());
    (!lines.is_empty()).then_some(lines)
}

fn allowed(sessions: &Sessions, node: i64, sees: &Sees, cwd: &Path) -> bool {
    if *sees == Sees::default() {
        return true;
    }
    let Some(mut scope) = crate::allow::company_scope(sessions, node, false) else {
        return false;
    };
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(std::path::PathBuf::from);
    scope.work = Scope::work_folder(cwd, scope.data.as_deref(), home.as_deref());
    let Some(work) = scope.work.clone() else {
        return false;
    };
    let at = |p: &String| crate::allow::real_text(sessions, p, cwd);
    !(sees.git && other_repo(&work))
        && sees.files.iter().all(|f| scope.open(&at(f), &work).is_ok())
        && sees
            .folders
            .iter()
            .all(|f| scope.check(&at(f), &work).is_ok())
        && sees.deep.iter().all(|f| {
            scope
                .tool("Glob", &json!({"pattern": "**/*", "path": at(f)}), &work)
                .is_ok()
        })
        && (!sees.patch || scope.tool("Glob", &json!({"pattern": "*"}), &work).is_ok())
}

fn other_repo(work: &Path) -> bool {
    const MOST: usize = 30_000;
    let mut seen = 0;
    let mut left = vec![work.to_path_buf()];
    while let Some(dir) = left.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            return true;
        };
        for e in entries {
            seen += 1;
            let Ok(e) = e else { return true };
            let Ok(kind) = e.file_type() else { return true };
            if seen > MOST {
                return true;
            }
            let name = e.file_name();
            let top = dir == work;
            if name.eq_ignore_ascii_case(".git") {
                if top {
                    continue;
                }
                return true;
            }
            if !top && name.eq_ignore_ascii_case("HEAD") {
                return true;
            }
            if kind.is_dir() {
                left.push(e.path());
            }
        }
    }
    false
}

fn parse(tool: &str, input: &Value) -> Option<Sees> {
    let shell = match tool {
        "Bash" => Shell::Bash,
        "PowerShell" => Shell::PowerShell,
        _ => return None,
    };
    let fields = input.as_object()?;
    if fields
        .keys()
        .any(|k| !["command", "description", "timeout"].contains(&k.as_str()))
    {
        return None;
    }
    let mut command = fields.get("command")?.as_str()?.trim();
    if command.chars().count() > LONGEST {
        return None;
    }
    command = utf8_head(command, shell);
    let lines = split(command, shell)?;
    if lines.is_empty() {
        return None;
    }
    let mut sees = Sees::default();
    for line in &lines {
        let (first, filters) = line.split_first()?;
        source(first, shell, &mut sees)?;
        for f in filters {
            filter(f, shell)?;
        }
    }
    Some(sees)
}

fn utf8_head(command: &str, shell: Shell) -> &str {
    const HEADS: [&str; 3] = [
        "[Console]::OutputEncoding=[Text.Encoding]::UTF8;",
        "$OutputEncoding=[Console]::OutputEncoding=[Text.Encoding]::UTF8;",
        "$OutputEncoding=New-Object System.Text.UTF8Encoding($false); [Console]::OutputEncoding=$OutputEncoding;",
    ];
    if shell != Shell::PowerShell {
        return command;
    }
    HEADS
        .iter()
        .find_map(|h| {
            let (head, rest) = (command.get(..h.len())?, command.get(h.len()..)?);
            head.eq_ignore_ascii_case(h).then_some(rest)
        })
        .unwrap_or(command)
}

fn split(command: &str, shell: Shell) -> Option<Vec<Vec<Vec<Word>>>> {
    let mut lines: Vec<Vec<Vec<Word>>> = Vec::new();
    let mut pipe: Vec<Vec<Word>> = Vec::new();
    let mut words: Vec<Word> = Vec::new();
    let mut word: Option<Word> = None;
    let mut it = command.chars().peekable();
    fn end(
        lines: &mut Vec<Vec<Vec<Word>>>,
        pipe: &mut Vec<Vec<Word>>,
        words: &mut Vec<Word>,
    ) -> Option<()> {
        if words.is_empty() {
            return pipe.is_empty().then_some(());
        }
        pipe.push(std::mem::take(words));
        lines.push(std::mem::take(pipe));
        Some(())
    }
    while let Some(c) = it.next() {
        match c {
            '"' | '\'' => {
                let fresh = word.is_none();
                let w = word.get_or_insert(Word {
                    text: String::new(),
                    quoted: fresh,
                    list: false,
                });
                if w.list {
                    return None;
                }
                loop {
                    let q = it.next()?;
                    if q == c {
                        break;
                    }
                    let changes = match shell {
                        // (`'a" --output=x "b'`).
                        Shell::PowerShell if q == '"' => true,
                        _ if c == '\'' => false,
                        Shell::PowerShell => matches!(q, '$' | '`'),
                        Shell::Bash => matches!(q, '$' | '`' | '\\' | '!'),
                    };
                    if changes || strange(q) {
                        return None;
                    }
                    w.text.push(q);
                }
                if w.text.ends_with('\\')
                    || !matches!(
                        it.peek(),
                        None | Some(' ' | '\t' | '\r' | '\n' | ';' | '|' | '&')
                    )
                {
                    return None;
                }
            }
            ' ' | '\t'
                if word
                    .as_ref()
                    .is_some_and(|w| w.list && w.text.ends_with(',')) => {}
            ' ' | '\t' => words.extend(word.take()),
            ',' if shell == Shell::PowerShell => {
                let w = word.as_mut().filter(|w| !w.quoted)?;
                w.list = true;
                w.text.push(',');
            }
            ';' | '\n' => {
                words.extend(word.take());
                end(&mut lines, &mut pipe, &mut words)?;
            }
            '\r' if it.peek() == Some(&'\n') => {}
            '&' | '|' if it.peek() == Some(&c) => {
                if shell != Shell::Bash {
                    return None;
                }
                it.next();
                words.extend(word.take());
                if words.is_empty() {
                    return None;
                }
                end(&mut lines, &mut pipe, &mut words)?;
            }
            '|' => {
                words.extend(word.take());
                if words.is_empty() {
                    return None;
                }
                pipe.push(std::mem::take(&mut words));
            }
            '\\' if shell == Shell::Bash => return None,
            c if strange(c) || "&<>`$(){}[]@#,*?!".contains(c) => return None,
            '~' | '%' if word.is_none() => return None,
            c => word
                .get_or_insert(Word {
                    text: String::new(),
                    quoted: false,
                    list: false,
                })
                .text
                .push(c),
        }
    }
    words.extend(word.take());
    end(&mut lines, &mut pipe, &mut words)?;
    Some(lines)
}

fn strange(c: char) -> bool {
    c.is_control()
        || (c.is_whitespace() && c != ' ')
        || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2013}'..='\u{2015}' | '\u{2018}'..='\u{201f}'
            | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}')
}

fn items(w: &Word) -> Option<Vec<&str>> {
    if !w.list {
        return Some(vec![w.text.as_str()]);
    }
    let all: Vec<&str> = w.text.split(',').collect();
    all.iter()
        .all(|s| !s.is_empty() && !s.starts_with('-'))
        .then_some(all)
}

fn number(s: &str) -> bool {
    !s.is_empty() && s.len() <= 6 && s.bytes().all(|b| b.is_ascii_digit())
}

fn is(shell: Shell, a: &str, names: &[&str]) -> bool {
    names.iter().any(|n| match shell {
        Shell::PowerShell => a.eq_ignore_ascii_case(n),
        Shell::Bash => a == *n,
    })
}

fn source(words: &[Word], shell: Shell, sees: &mut Sees) -> Option<()> {
    let (first, args) = words.split_first()?;
    if first.quoted {
        return (shell == Shell::PowerShell && args.is_empty()).then_some(());
    }
    let lists = first.list || args.iter().any(|w| w.list);
    let name = first.text.as_str();
    let plain = |a: &[Word]| a.iter().all(|w| w.quoted || !w.text.starts_with('-'));
    let (cat, list): (&[&str], &[&str]) = match shell {
        Shell::Bash => (&["cat"], &["ls"]),
        Shell::PowerShell => (
            &["Get-Content", "gc", "cat", "type"],
            &["Get-ChildItem", "gci", "ls", "dir"],
        ),
    };
    if lists && !is(shell, name, cat) && !is(shell, name, list) {
        return None;
    }
    if is(shell, name, &["git"]) {
        sees.git = true;
        return git(args, sees);
    }
    if name == "dndr" {
        let a: Vec<&str> = args.iter().map(|w| w.text.as_str()).collect();
        if a.iter().any(|t| t.starts_with('-')) {
            return None;
        }
        return match a.as_slice() {
            ["card", "show", n] if number(n) => Some(()),
            ["card", "list"] => Some(()),
            ["card", "find", ..] => Some(()),
            ["find", ..] => Some(()),
            _ => None,
        };
    }
    let echo: &[&str] = match shell {
        Shell::Bash => &["echo"],
        Shell::PowerShell => &["echo", "Write-Output"],
    };
    if is(shell, name, echo) {
        return plain(args).then_some(());
    }
    let here: &[&str] = match shell {
        Shell::Bash => &["pwd"],
        Shell::PowerShell => &["pwd", "Get-Location"],
    };
    if is(shell, name, here) {
        return args.is_empty().then_some(());
    }
    if ["node", "npm", "python"].contains(&name) && args.len() == 1 {
        return (args[0].text == "--version").then_some(());
    }
    let reads = is(shell, name, cat);
    if !reads && !is(shell, name, list) {
        return None;
    }
    let mut deep = false;
    let mut paths = Vec::new();
    let mut add = |w: &Word| -> Option<()> {
        for p in items(w)? {
            paths.push(path(p)?);
        }
        Some(())
    };
    let mut it = args.iter();
    while let Some(w) = it.next() {
        if w.quoted || !w.text.starts_with('-') {
            add(w)?;
            continue;
        }
        let f = w.text.as_str();
        match (shell, reads) {
            (Shell::Bash, true) if ["-n", "-A"].contains(&f) => {}
            (Shell::Bash, false) if ["-l", "-a", "-la", "-al", "-1", "-lh"].contains(&f) => {}
            (Shell::PowerShell, true) if is(shell, f, &["-Raw"]) => {}
            (Shell::PowerShell, true) if is(shell, f, &["-TotalCount", "-Tail"]) => {
                it.next().filter(|n| number(&n.text))?;
            }
            (Shell::PowerShell, true) if is(shell, f, &["-Encoding"]) => {
                it.next().filter(|e| is(shell, &e.text, &["UTF8"]))?;
            }
            (Shell::PowerShell, _) if is(shell, f, &["-Path", "-LiteralPath"]) => {
                add(it.next()?)?;
            }
            (Shell::PowerShell, _) if is(shell, f, &["-ErrorAction", "-EA"]) => {
                it.next()
                    .filter(|e| is(shell, &e.text, &["SilentlyContinue", "Stop"]))?;
            }
            (Shell::PowerShell, false) if is(shell, f, &["-Name", "-File", "-Directory"]) => {}
            (Shell::PowerShell, false) if is(shell, f, &["-Recurse"]) => deep = true,
            _ => return None,
        }
    }
    if reads {
        (!paths.is_empty()).then(|| sees.files.extend(paths))
    } else {
        if paths.is_empty() {
            paths.push(".".into());
        }
        if deep {
            sees.deep.extend(paths);
        } else {
            sees.folders.extend(paths);
        }
        Some(())
    }
}

fn path(s: &str) -> Option<String> {
    let after = match s.as_bytes() {
        [d, b':', ..] if d.is_ascii_alphabetic() => &s[2..],
        _ => s,
    };
    (!s.is_empty() && !s.contains(['*', '?', '[', ']', '~']) && !after.contains(':'))
        .then(|| s.to_string())
}

fn filter(words: &[Word], shell: Shell) -> Option<()> {
    let (first, args) = words.split_first()?;
    if first.quoted {
        return None;
    }
    let name = first.text.as_str();
    let texts: Vec<&str> = args.iter().map(|w| w.text.as_str()).collect();
    if first.list {
        return None;
    }
    if shell == Shell::PowerShell
        && is(shell, name, &["Select-Object", "select"])
        && let [w] = args
        && !w.quoted
        && !w.text.starts_with('-')
    {
        const SHOWN: &[&str] = &[
            "Name",
            "FullName",
            "Length",
            "LastWriteTime",
            "Mode",
            "Extension",
        ];
        return items(w)?.iter().all(|n| is(shell, n, SHOWN)).then_some(());
    }
    if args.iter().any(|w| w.list) {
        return None;
    }
    let (flags, counts, loose): (&[&str], &[&str], usize) = match shell {
        Shell::PowerShell => match name.to_ascii_lowercase().as_str() {
            "select-object" | "select" => (&["-Unique"], &["-First", "-Last", "-Skip"], 0),
            "select-string" | "sls" => (
                &["-SimpleMatch", "-CaseSensitive", "-NotMatch", "-Pattern"],
                &["-Context"],
                1,
            ),
            "measure-object" | "measure" => (&["-Line", "-Word", "-Character"], &[], 0),
            "sort-object" | "sort" => (&["-Unique", "-Descending"], &[], 0),
            "out-string" => (&[], &["-Width"], 0),
            _ => return None,
        },
        Shell::Bash => match name {
            "head" | "tail" => (&[], &["-n"], 0),
            "wc" => (&["-l", "-w", "-c"], &[], 0),
            "grep" => (&["-i", "-v", "-n", "-E", "-F", "-c", "-o"], &[], 1),
            "sort" => (&["-u", "-n", "-r"], &[], 0),
            "uniq" => (&["-c"], &[], 0),
            _ => return None,
        },
    };
    let mut left = loose;
    let mut it = args.iter().zip(texts);
    while let Some((w, t)) = it.next() {
        if !w.quoted && is(shell, t, flags) {
            continue;
        }
        if !w.quoted && is(shell, t, counts) {
            it.next().filter(|(_, n)| number(n))?;
            continue;
        }
        // `head -20`
        if shell == Shell::Bash
            && ["head", "tail"].contains(&name)
            && t.strip_prefix('-').is_some_and(number)
        {
            continue;
        }
        if t.starts_with('-') || left == 0 {
            return None;
        }
        left -= 1;
    }
    (left == 0).then_some(())
}

fn git(args: &[Word], sees: &mut Sees) -> Option<()> {
    let mut a: Vec<&str> = args.iter().map(|w| w.text.as_str()).collect();
    loop {
        match a.as_slice() {
            ["--no-pager", ..] => drop(a.drain(..1)),
            ["-c", "core.quotepath=false" | "core.quotepath=off", ..] => drop(a.drain(..2)),
            _ => break,
        }
    }
    let (sub, rest) = a.split_first()?;
    match (*sub, rest) {
        ("worktree", ["list"] | ["list", "--porcelain"]) | ("stash", ["list"]) | ("tag", []) => {
            return Some(());
        }
        ("worktree" | "stash" | "tag", _) => return None,
        _ => {}
    }
    const LOG: &[&str] = &[
        "--oneline",
        "--graph",
        "--decorate",
        "--no-decorate",
        "--all",
        "--branches",
        "--no-merges",
        "--merges",
        "--first-parent",
        "--reverse",
        "--follow",
        "--abbrev-commit",
        "--no-walk",
        "--left-right",
        "--cherry-pick",
    ];
    const DIFF: &[&str] = &[
        "--stat",
        "--numstat",
        "--shortstat",
        "--summary",
        "--name-only",
        "--name-status",
        "--no-patch",
        "-s",
        "-p",
        "--patch",
        "-w",
        "-b",
        "-M",
        "--cached",
        "--staged",
        "--word-diff",
        "--no-color",
        "--no-ext-diff",
        "--no-textconv",
    ];
    let flags: &[&[&str]] = match *sub {
        "log" | "show" => &[LOG, DIFF],
        "diff" => &[DIFF],
        "status" => &[&[
            "-s",
            "--short",
            "-b",
            "--branch",
            "-sb",
            "--porcelain",
            "--porcelain=v1",
            "-u",
            "-uno",
            "-uall",
            "--untracked-files=all",
            "--untracked-files=no",
        ]],
        "rev-parse" => &[&[
            "--abbrev-ref",
            "--short",
            "--verify",
            "--quiet",
            "-q",
            "--show-toplevel",
            "--git-dir",
            "--git-common-dir",
            "--is-inside-work-tree",
        ]],
        "rev-list" => &[LOG, &["--count"]],
        "merge-base" => &[&["--is-ancestor", "--all"]],
        "ls-files" => &[&[
            "-m",
            "-o",
            "-d",
            "-s",
            "--modified",
            "--others",
            "--deleted",
            "--exclude-standard",
        ]],
        "ls-tree" => &[&["-r", "-l", "--name-only", "--full-tree"]],
        "cat-file" => &[&["-t", "-s", "-p", "-e"]],
        "blame" => &[&["-s", "-w"]],
        "describe" => &[&["--tags", "--always", "--abbrev=0"]],
        "for-each-ref" => &[&[]],
        "branch" => &[&[
            "-a",
            "--all",
            "-r",
            "-v",
            "-vv",
            "--list",
            "--show-current",
            "--no-color",
            "--contains",
            "--merged",
            "--no-merged",
        ]],
        _ => return None,
    };
    let logs = matches!(*sub, "log" | "show" | "rev-list");
    let formats = logs || matches!(*sub, "for-each-ref" | "branch");
    let mut names: Vec<&str> = Vec::new();
    let mut it = rest.iter().copied();
    while let Some(t) = it.next() {
        if !t.starts_with('-') {
            name(t)?;
            names.push(t);
            continue;
        }
        if t == "--" || flags.iter().any(|f| f.contains(&t)) {
            continue;
        }
        if formats
            && let Some(f) = t
                .strip_prefix("--format=")
                .or_else(|| t.strip_prefix("--pretty="))
        {
            if f.contains("%G") {
                return None;
            }
            continue;
        }
        let starts = |heads: &[&str]| heads.iter().any(|h| t.starts_with(h));
        if logs {
            if t == "-n" {
                it.next().filter(|n| number(n))?;
                continue;
            }
            if number(&t[1..])
                || t.strip_prefix("-n").is_some_and(number)
                || t.strip_prefix("--max-count=").is_some_and(number)
                || starts(&[
                    "--date=",
                    "--since=",
                    "--after=",
                    "--until=",
                    "--before=",
                    "--author=",
                    "--grep=",
                    "--decorate=",
                ])
            {
                continue;
            }
        }
        if matches!(*sub, "log" | "show" | "diff")
            && (t.strip_prefix("-U").is_some_and(number) || t.starts_with("--diff-filter="))
        {
            continue;
        }
        if *sub == "for-each-ref"
            && (starts(&["--sort="]) || t.strip_prefix("--count=").is_some_and(number))
        {
            continue;
        }
        return None;
    }
    if *sub == "branch"
        && !names.is_empty()
        && !rest
            .iter()
            .any(|f| ["--list", "--contains", "--merged", "--no-merged"].contains(f))
    {
        return None;
    }
    let has = |any: &[&str]| rest.iter().any(|f| any.contains(f));
    let asked = has(&["-p", "--patch", "--word-diff"]) || rest.iter().any(|f| f.starts_with("-U"));
    let short = has(&[
        "--stat",
        "--numstat",
        "--shortstat",
        "--summary",
        "--name-only",
        "--name-status",
        "--no-patch",
        "-s",
    ]);
    sees.patch |= match *sub {
        "log" => asked,
        "show" => asked || !short && !(!names.is_empty() && names.iter().all(|n| n.contains(':'))),
        "diff" => asked || !short,
        "cat-file" => has(&["-p"]) && !names.iter().all(|n| n.contains(':')),
        _ => false,
    };
    Some(())
}

fn name(t: &str) -> Option<()> {
    let bytes = t.as_bytes();
    let bad = t.is_empty()
        || t.starts_with(['/', '\\', ':', '~'])
        || (bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
        || t.split(['/', '\\', ':'])
            .any(|p| p == ".." || sensitive_name(p));
    (!bad).then_some(())
}

#[cfg(test)]
mod tests;

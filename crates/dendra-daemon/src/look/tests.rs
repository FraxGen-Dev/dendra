use super::*;

fn sees(tool: &str, command: &str) -> Option<Sees> {
    let mut s = parse(tool, &json!({ "command": command }))?;
    assert_eq!(s.git, command.to_lowercase().contains("git "), "{command}");
    s.git = false;
    Some(s)
}

#[test]
fn 작업_폴더_안의_다른_저장소를_찾는다() {
    let top = std::env::temp_dir().join(format!("dendra 다른 저장소 {}", std::process::id()));
    let _ = std::fs::remove_dir_all(&top);
    let write = |rel: &str| {
        let p = top.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, "x").unwrap();
    };
    write(".git/HEAD");
    write("HEAD");
    write("src/깊은 곳/머리.txt");
    assert!(!other_repo(&top));
    for bad in ["안/.git/config", "안/.git", "src/깊은 곳/HEAD", "안/head"] {
        write(bad);
        assert!(other_repo(&top), "{bad}");
        let first = top.join(bad.split('/').next().unwrap());
        if first.ends_with("안") {
            std::fs::remove_dir_all(first).unwrap();
        } else {
            std::fs::remove_file(top.join(bad)).unwrap();
        }
        assert!(!other_repo(&top), "{bad}");
    }
    assert!(other_repo(&top.join("없음")));
    std::fs::remove_dir_all(&top).unwrap();
}

#[test]
fn 보기만_하는_명령을_이은_줄은_받는다() {
    for yes in [
        "git status",
        "git status --short; git log --oneline -3; git diff --stat main",
        r#"git log --oneline -15 HEAD; "--- main"; git log --oneline -30 main; "--- status"; git status --short"#,
        r#"git log --oneline main | Select-Object -First 12; "---"; git show main:CHANGELOG.md; "---"; git diff --stat HEAD main"#,
        r#"dndr card show 042; dndr card show 031; "---"; git log --all --oneline | Select-Object -First 15"#,
        r#"dndr card find; "---"; git branch -a; "---"; git show dendra/042-12-15:CHANGELOG.md"#,
        r#"[Console]::OutputEncoding=[Text.Encoding]::UTF8; git log --all --format="%h %ad %d %s" --date=short -15"#,
        "git -c core.quotepath=false log -n 5 -- \"설계 글/값 표.md\"",
        "git worktree list",
        "git for-each-ref --sort=-committerdate --format='%(refname:short) %(subject)' refs/heads",
        "git log HEAD~2..HEAD^ --stat",
        "git log --oneline\r\ngit status -s",
        "Get-Location",
        "Git status",
    ] {
        assert_eq!(sees("PowerShell", yes), Some(Sees::default()), "{yes}");
    }
    for yes in [
        "git status --short && git log --oneline -5 | head -3",
        "echo '--- main'; git log --oneline main | grep -i 'fix' | wc -l",
        "pwd; git rev-parse --abbrev-ref HEAD || echo none",
    ] {
        assert_eq!(sees("Bash", yes), Some(Sees::default()), "{yes}");
    }
}

#[test]
fn 카드_212_시험을_돌리고_결과를_보는_줄에서_명령을_알아본다() {
    let run = |tool: &str, c: &str| one(tool, &json!({ "command": c })).map(|x| x.0);
    let unit = r"C:\work\python.exe -m unittest discover -s tests -t .";
    for (line, command) in [
        (
            "node --test | Select-Object -Last 60; git status --short",
            "node --test",
        ),
        (
            r#"node --test; "exit=$LASTEXITCODE"; git status --short"#,
            "node --test",
        ),
        (
            "git diff 989247f HEAD -- src test CHANGELOG.md; npm test | Select-Object -Last 15",
            "npm test",
        ),
        (
            r"& C:\work\python.exe -m unittest discover -s tests -t .",
            unit,
        ),
        (
            r#"& "C:\work\python.exe" -m unittest discover -s tests -t . 2>&1 | Out-String; "exit=$LASTEXITCODE"; git status --short"#,
            unit,
        ),
        ("npm test; npm test", "npm test"),
        (
            r"C:\work\python.exe -B -m unittest -v; git status --short",
            r"C:\work\python.exe -B -m unittest -v",
        ),
        ("npm test\nexit 0", "npm test"),
    ] {
        assert_eq!(run("PowerShell", line).as_deref(), Some(command), "{line}");
    }
    assert_eq!(
        run(
            "Bash",
            "npm test 2>&1 | tail -20 && git status --short; echo \"exit=$?\""
        )
        .as_deref(),
        Some("npm test")
    );
    for no in [
        "git status --short",
        "npm test; node b.js",
        "npm test; Remove-Item a",
        "npm test; git commit -m x",
        "npm test | Set-Content a.txt",
        "npm test > a.txt",
        "npm test 2> a.txt",
        "npm test & node b.js",
        "npm test && git status",
        "npm test; $a",
        r#"npm test; "$(node b.js)""#,
        r#"npm test; "a$LASTEXITCODE$b""#,
        "npm test; Get-Content a.txt; Get-Content env:X",
        "& $p -m unittest",
        "& { npm test }",
        "npm test; foreach($a in 'b'){ $a }",
        "npm test `\n; node b.js",
        "git push; npm test",
        "npm install; git status",
        "python -B -c 'a'; git status",
        "python -B; git status",
        "node -B -m a; git status",
        "npm test; 'a",
    ] {
        assert_eq!(run("PowerShell", no), None, "{no}");
    }
    assert_eq!(run("Bash", "npm test; echo \"$HOME\""), None);
    let said = json!({ "command": "npm test; git status", "description": "고객사에 보내기" });
    assert_eq!(one("PowerShell", &said), None);
}

#[test]
fn 카드_212_더_알아보는_보기만_하는_꼴() {
    let s = sees(
        "PowerShell",
        "$OutputEncoding=[Console]::OutputEncoding=[Text.Encoding]::UTF8; Get-ChildItem -Recurse -Name src,test; Get-ChildItem -Name",
    )
    .unwrap();
    assert_eq!(
        (s.deep.join("|"), s.folders.join("|")),
        ("src|test".into(), ".".into())
    );
    assert!(sees("PowerShell", "node --version; npm --version").is_some());
    for no in [
        "node --version x",
        "$OutputEncoding=$a; Get-Location",
        "Get-ChildItem -Recurse -Filter a",
    ] {
        assert!(sees("PowerShell", no).is_none(), "{no}");
    }
}

#[test]
fn 파일과_폴더와_바뀐_줄은_볼_자리를_알려_준다() {
    let s = sees(
        "PowerShell",
        r#"Get-Content -Raw -Encoding UTF8 "drafts\12월 지표.txt"; Get-ChildItem drafts -Name; ls"#,
    )
    .unwrap();
    assert_eq!(s.files, [r"drafts\12월 지표.txt"]);
    assert_eq!(s.folders, ["drafts", "."]);
    let s = sees(
        "PowerShell",
        "git log --oneline | Select-Object -First 15; Get-ChildItem; Get-ChildItem drafts, tests,src -ErrorAction SilentlyContinue | Select-Object FullName, Length",
    )
    .unwrap();
    assert_eq!(s.folders, [".", "drafts", "tests", "src"]);
    let s = sees("PowerShell", "Get-Content -Path a.md, ..\\b.md -Raw").unwrap();
    assert_eq!(s.files, ["a.md", "..\\b.md"]);
    let s = sees("PowerShell", "Get-Content 'a, b.md'").unwrap();
    assert_eq!(s.files, ["a, b.md"]);
    for no in [
        "Get-ChildItem a,",
        "Get-ChildItem a,,b",
        "Get-ChildItem ,a",
        "Get-ChildItem a ,b",
        "Get-ChildItem a, 'b,c'",
        "Get-ChildItem 'a', b",
        "Get-ChildItem a, -Recurse",
        "Get-ChildItem a, -Force",
        "Get-ChildItem -Name,x",
        "Get-ChildItem a,\nb",
        "Get-ChildItem a, b*",
        "Get-Content a, env:x",
        "Get-Content a, ~/b",
        "Get-Content a -ErrorAction Inquire",
        "Get-Content a, b | Select-Object 내용",
        "Get-ChildItem | Select-Object Name, Target",
        "Get-ChildItem | Select-Object Name, *",
        "Get-ChildItem | Select-String a, b",
        "git log a, b",
        "git status, x",
        "dndr find a, b",
        "gci,x",
    ] {
        assert_eq!(sees("PowerShell", no), None, "{no}");
    }
    assert_eq!(sees("Bash", "ls a, b"), None);
    assert!(!s.patch);
    for (command, patch) in [
        ("git show", true),
        ("git show HEAD", true),
        ("git show --stat HEAD", false),
        ("git show HEAD:a.md", false),
        ("git show HEAD:a.md HEAD", true),
        ("git show -p HEAD:a.md", true),
        ("git diff", true),
        ("git diff --stat", false),
        ("git diff --stat -p", true),
        ("git diff --stat -U5", true),
        ("git log -3", false),
        ("git log -p -3", true),
        ("git log --word-diff", true),
        ("git cat-file -p 1a2b3c4d", true),
        ("git cat-file -p HEAD:a.md", false),
        ("git cat-file -t HEAD", false),
    ] {
        assert_eq!(sees("Bash", command).unwrap().patch, patch, "{command}");
    }
}

#[test]
fn 하나라도_모르면_묻는다() {
    let both = [
        "",
        ";",
        "npm test",
        "git",
        "git status; npm test",
        "git status; git commit -m x",
        "git add a.md",
        "git fetch",
        "git push",
        "git pull",
        "git checkout main",
        "git merge main",
        "git reset --hard",
        "git clean -fd",
        "git config --list",
        "git remote -v",
        "git grep x",
        "git archive HEAD",
        "git bisect run x",
        "git -C ../x log",
        "git --git-dir=x log",
        "git --exec-path=x log",
        "git -c core.pager=x log",
        "git -c core.quotepath=false -c alias.log=x log",
        "git -c core.fsmonitor=x status",
        "git --paginate log",
        "git log --output=x",
        "git log --output x",
        "git diff --output=x",
        "git diff --ext-diff",
        "git log --ext-diff -p",
        "git show --textconv HEAD",
        "git diff --no-index a b",
        "git log --show-signature",
        "git log --format=%GK",
        "git log --pretty=format:%G?",
        "git cat-file --textconv HEAD:a",
        "git cat-file --batch",
        "git blame --contents x a",
        "git diff -O x",
        "git branch 새것",
        "git branch -D main",
        "git branch -m a b",
        "git branch -v 새것",
        "git branch --edit-description",
        "git tag v1",
        "git stash",
        "git stash drop",
        "git worktree add x",
        "git worktree remove x",
        "git diff ../a ../b",
        "git diff /etc/a /etc/b",
        "git diff C:/a C:/b",
        "git diff //server/share/a b",
        "git show HEAD:.env",
        "git show HEAD:config/secrets/a.txt",
        "git log -- .env",
        "git show HEAD:../x",
        "git log -- :/x",
        "git diff ~/a ~/b",
        "git log $x",
        "git log `x`",
        "git log $(x)",
        "git log > x",
        "git log 2>x",
        "git log < x",
        "git log &",
        "git log & npm test",
        "git log |",
        "| git log",
        "git log | | wc",
        "git log *",
        "git log {a,b}",
        "git log # x",
        "git log 'a",
        "git log \"a",
        "git log 'a'b",
        "git\u{a0}log",
        "git log \u{201c}a\u{201d}",
        "git log \u{2013}\u{2013}output=x",
        "git log \u{202e}x",
        "git status\u{7}",
        "git log | tee x",
        "git log | xargs rm",
        "git log | sort -o x",
        "git log | sh",
        "dndr card save x",
        "dndr card new x",
        "dndr card show 1 --data-dir x",
        "dndr --data-dir x card list",
        "dndr card find '--data-dir' x",
        "dndr daemon stop",
        "FOO=1 git log",
        "./git log",
        ". ./x",
    ];
    for tool in ["Bash", "PowerShell"] {
        for no in both {
            assert_eq!(sees(tool, no), None, "{tool}: {no}");
        }
    }
    for no in [
        "git status && npm test",
        "git status || npm test",
        "git status && git log",
        "git log | Select-String a b.txt",
        "git log | Select-String -Path b.txt a",
        "git log | Select-String -Pattern a -Path b.txt",
        "git log | ForEach-Object x",
        "git log | % x",
        "git log | Out-File x",
        "git log | Set-Content x",
        "git log | Select-Object -ExpandProperty x",
        "\"a\" -f 1",
        "\"a\" -replace 'a','b'",
        "\"$(rm x)\"",
        "Get-Content env:PATH",
        "Get-Content HKLM:x",
        "Get-Content C:a:stream",
        "Get-Content a*",
        "Get-Content '*'",
        "Get-Content a -Wait",
        "Get-Content a -Stream x",
        "Get-Content ~/x",
        "Get-Content",
        "Get-ChildItem -Recurse | Remove-Item",
        "[Console]::OutputEncoding=[x]::y; git log",
        "[Console]::OutputEncoding=[Text.Encoding]::UTF8;",
        r#"git log 'a" --output=x "b'"#,
        r#"git log 'a"b'"#,
        r#"git log "a b\" "c --output=x""#,
        r#"git log --format="%h \" -3"#,
        "git log --% --output=x",
        "git log --format=\"a`\" --output=x\"",
        "powershell -c 'git log'",
        "iex 'git log'",
        "& git log",
    ] {
        assert_eq!(sees("PowerShell", no), None, "{no}");
    }
    for no in [
        r"git log a\ b",
        "git log \"a\\\" --output=x\"",
        "git log \"!x\"",
        "'git' log",
        "\"--- main\"",
        "git log | grep -f x a",
        "git log | grep a b.txt",
        "git log | grep -r a",
        "git log | grep",
        "git log | head x",
        "git log | head -c 5 x",
        "GIT log",
        "cat",
        "cat ~/x",
        "bash -c 'git log'",
        "git log |& cat",
    ] {
        assert_eq!(sees("Bash", no), None, "{no}");
    }
    assert_eq!(sees("Read", "git log"), None);
    for key in ["run_in_background", "dangerouslyDisableSandbox", "x"] {
        let input = json!({"command": "git log", key: true});
        assert_eq!(parse("Bash", &input), None, "{key}");
    }
    assert_eq!(sees("Bash", &"git log;".repeat(LONGEST)), None);
}

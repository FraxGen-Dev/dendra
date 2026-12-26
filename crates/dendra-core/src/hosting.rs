pub mod me;
pub mod words;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Host {
    Github,
    Gitlab,
}

impl Host {
    pub const ALL: [Host; 2] = [Host::Github, Host::Gitlab];

    pub fn id(self) -> &'static str {
        match self {
            Host::Github => "github",
            Host::Gitlab => "gitlab",
        }
    }

    pub fn parse(s: &str) -> Option<Host> {
        match s.trim().to_ascii_lowercase().as_str() {
            "github" | "gh" => Some(Host::Github),
            "gitlab" | "glab" => Some(Host::Gitlab),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Host::Github => "GitHub",
            Host::Gitlab => "GitLab",
        }
    }

    pub fn cli(self) -> &'static str {
        match self {
            Host::Github => "gh",
            Host::Gitlab => "glab",
        }
    }

    pub fn request_word(self) -> &'static str {
        match self {
            Host::Github => "PR",
            Host::Gitlab => "MR",
        }
    }

    pub fn login_command(self) -> &'static str {
        match self {
            Host::Github => "gh auth login --web",
            Host::Gitlab => "glab auth login --web",
        }
    }

    pub fn status_args(self) -> [&'static str; 2] {
        ["auth", "status"]
    }
}

pub const CONFIG_HOST: &str = "dendra.hosting";
pub const CONFIG_PATH: &str = "dendra.hostingPath";
pub const CONFIG_GUARD: &str = "dendra.hostingGuard";

pub fn plan_refused(host: Host, detail: &str) -> bool {
    host == Host::Github
        && (detail.contains("Upgrade to GitHub Pro")
            || detail.contains("make this repository public"))
}
pub const REMOTE: &str = "origin";
pub const SHARE_PREFIX: &str = "dendra/share/";

pub fn hosted(dir: &std::path::Path) -> Option<Host> {
    let out = crate::git::text(
        dir,
        &["config", "--local", "--get", CONFIG_HOST],
        &crate::git::Opts::new(std::time::Duration::from_secs(10)).read_only(),
    )
    .ok()?;
    Host::parse(out.trim())
}

pub fn check_path(host: Host, s: &str) -> Result<String, String> {
    let s = s.trim().trim_end_matches('/');
    let parts: Vec<&str> = s.split('/').collect();
    let n_ok = match host {
        Host::Github => parts.len() == 2,
        Host::Gitlab => (2..=20).contains(&parts.len()),
    };
    let part_ok = |p: &str| {
        !p.is_empty()
            && p.len() <= 100
            && !p.starts_with(['.', '-'])
            && !p.contains("..")
            && !p.to_ascii_lowercase().ends_with(".git")
            && p.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    };
    if !n_ok || !parts.iter().all(|p| part_ok(p)) {
        return Err(words::bad_path(host, s));
    }
    Ok(s.to_string())
}

pub fn check_branch(s: &str) -> Result<String, String> {
    let ok = !s.is_empty()
        && s.len() <= 200
        && !s.starts_with(['-', '.', '/'])
        && !s.ends_with(['/', '.'])
        && !s.contains("..")
        && !s.contains("//")
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/'));
    if ok {
        Ok(s.to_string())
    } else {
        Err(words::bad_branch(s))
    }
}

pub fn check_owner(s: &str) -> Result<String, String> {
    let t = s.trim().trim_start_matches('@');
    let ok = !t.is_empty()
        && t.len() <= 200
        && !t.starts_with(['-', '/', '.'])
        && !t.ends_with('/')
        && !t.contains("//")
        && t.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/'));
    if ok {
        Ok(format!("@{t}"))
    } else {
        Err(words::bad_owner(s))
    }
}

pub fn infer(url: &str) -> Option<Host> {
    let u = url.to_ascii_lowercase();
    if u.contains("github.com") || u.contains("github.") {
        Some(Host::Github)
    } else if u.contains("gitlab") {
        Some(Host::Gitlab)
    } else {
        None
    }
}

pub fn create_args(host: Host, path: &str, branch: &str) -> Vec<String> {
    let mut v: Vec<String> = vec![
        "repo".into(),
        "create".into(),
        path.into(),
        "--private".into(),
    ];
    if host == Host::Gitlab {
        v.extend([
            "--defaultBranch".into(),
            branch.into(),
            "--skipGitInit".into(),
        ]);
    }
    v
}

pub fn view_args(host: Host, path: &str) -> Vec<String> {
    match host {
        Host::Github => vec![
            "repo".into(),
            "view".into(),
            path.into(),
            "--json".into(),
            "url,isPrivate".into(),
        ],
        Host::Gitlab => vec![
            "repo".into(),
            "view".into(),
            path.into(),
            "--output".into(),
            "json".into(),
        ],
    }
}

pub fn parse_view(host: Host, out: &str) -> Result<View, String> {
    let v: serde_json::Value =
        serde_json::from_str(out.trim()).map_err(|_| words::view_unreadable(host))?;
    let (url, private) = match host {
        Host::Github => (
            v.get("url")
                .and_then(|u| u.as_str())
                .map(|u| format!("{}.git", u.trim_end_matches('/').trim_end_matches(".git"))),
            v.get("isPrivate").and_then(|p| p.as_bool()),
        ),
        Host::Gitlab => (
            v.get("http_url_to_repo")
                .and_then(|u| u.as_str())
                .map(String::from),
            v.get("visibility")
                .and_then(|p| p.as_str())
                .map(|p| p == "private"),
        ),
    };
    match (url, private) {
        (Some(url), Some(private)) if !url.trim().is_empty() => Ok(View { url, private }),
        _ => Err(words::view_unreadable(host)),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct View {
    pub url: String,
    pub private: bool,
}

pub fn clone_args(_host: Host, path: &str, dest: &str) -> Vec<String> {
    vec!["repo".into(), "clone".into(), path.into(), dest.into()]
}

pub fn request_create_args(host: Host, base: &str, head: &str, title: &str) -> Vec<String> {
    match host {
        Host::Github => vec![
            "pr".into(),
            "create".into(),
            "--base".into(),
            base.into(),
            "--head".into(),
            head.into(),
            "--title".into(),
            title.into(),
            "--body-file".into(),
            "-".into(),
        ],
        Host::Gitlab => vec![
            "mr".into(),
            "create".into(),
            "--source-branch".into(),
            head.into(),
            "--target-branch".into(),
            base.into(),
            "--title".into(),
            title.into(),
            "--description-file".into(),
            "-".into(),
            "--yes".into(),
        ],
    }
}

pub fn request_view_args(host: Host, head: &str) -> Vec<String> {
    match host {
        Host::Github => vec![
            "pr".into(),
            "view".into(),
            head.into(),
            "--json".into(),
            "state,url".into(),
        ],
        Host::Gitlab => vec![
            "mr".into(),
            "view".into(),
            head.into(),
            "--output".into(),
            "json".into(),
        ],
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RequestState {
    Open,
    Merged,
    Closed,
    Unknown,
}

pub fn parse_request_view(out: &str) -> (RequestState, Option<String>) {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(out.trim()) else {
        return (RequestState::Unknown, None);
    };
    let state = match v
        .get("state")
        .and_then(|s| s.as_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "open" | "opened" | "locked" => RequestState::Open,
        "merged" => RequestState::Merged,
        "closed" => RequestState::Closed,
        _ => RequestState::Unknown,
    };
    let url = v
        .get("url")
        .or_else(|| v.get("web_url"))
        .and_then(|u| u.as_str())
        .map(String::from);
    (state, url)
}

pub fn request_url(out: &str) -> Option<String> {
    out.lines()
        .flat_map(str::split_whitespace)
        .rfind(|w| w.starts_with("https://") || w.starts_with("http://"))
        .map(String::from)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiCall {
    pub args: Vec<String>,
    pub body: Option<String>,
    pub optional: bool,
    pub what: String,
}

pub fn protect_calls(host: Host, path: &str, branch: &str, reviews: u8) -> Vec<ApiCall> {
    match host {
        Host::Github => {
            let body = serde_json::json!({
                "required_status_checks": null,
                "enforce_admins": true,
                "required_pull_request_reviews": {
                    "require_code_owner_reviews": true,
                    "required_approving_review_count": reviews.min(6),
                    "dismiss_stale_reviews": true,
                },
                "restrictions": null,
                "allow_force_pushes": false,
                "allow_deletions": false,
            });
            vec![ApiCall {
                args: vec![
                    "api".into(),
                    "--method".into(),
                    "PUT".into(),
                    format!("repos/{path}/branches/{branch}/protection"),
                    "--input".into(),
                    "-".into(),
                ],
                body: Some(body.to_string()),
                optional: false,
                what: words::protect_what_github(branch, reviews),
            }]
        }
        Host::Gitlab => {
            let id = path.replace('/', "%2F");
            vec![
                ApiCall {
                    args: vec![
                        "api".into(),
                        "--method".into(),
                        "DELETE".into(),
                        format!("projects/{id}/protected_branches/{branch}"),
                    ],
                    body: None,
                    optional: true,
                    what: words::protect_what_gitlab_reset(branch),
                },
                ApiCall {
                    args: vec![
                        "api".into(),
                        "--method".into(),
                        "POST".into(),
                        format!("projects/{id}/protected_branches"),
                        "--raw-field".into(),
                        format!("name={branch}"),
                        "--field".into(),
                        "push_access_level=0".into(),
                        "--field".into(),
                        "merge_access_level=40".into(),
                        "--field".into(),
                        "allow_force_push=false".into(),
                    ],
                    body: None,
                    optional: false,
                    what: words::protect_what_gitlab(branch),
                },
                ApiCall {
                    args: vec![
                        "api".into(),
                        "--method".into(),
                        "PATCH".into(),
                        format!("projects/{id}/protected_branches/{branch}"),
                        "--field".into(),
                        "code_owner_approval_required=true".into(),
                    ],
                    body: None,
                    optional: true,
                    what: words::protect_what_gitlab_owners(),
                },
            ]
        }
    }
}

pub const GUARDED: [&str; 5] = [
    "/roles/",
    "/company/rules/",
    "/company/session/",
    "/.claude-plugin/",
    "/CODEOWNERS",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Area {
    /// `roles/`
    Role,
    /// `company/rules/`
    Rule,
    Session,
    /// `CODEOWNERS`, `.claude-plugin/`
    Owners,
    Other,
}

impl Area {
    pub fn guarded(self) -> bool {
        self != Area::Other
    }

    pub fn label(self) -> &'static str {
        words::area_label(self)
    }
}

pub fn area(path: &str) -> Area {
    let p = path.trim_start_matches("./").trim_start_matches('/');
    let lower = p.to_ascii_lowercase();
    if lower.starts_with("roles/") {
        Area::Role
    } else if lower.starts_with("company/rules/") {
        Area::Rule
    } else if lower.starts_with("company/session/") {
        Area::Session
    } else if lower == "codeowners"
        || lower.ends_with("/codeowners")
        || lower.starts_with(".claude-plugin/")
    {
        Area::Owners
    } else {
        Area::Other
    }
}

pub fn codeowners(l: crate::lang::Lang, owners: &[String]) -> String {
    let mut s = String::from(words::codeowners_head(l));
    if owners.is_empty() {
        for g in GUARDED {
            s.push_str(&format!("# {g} {}\n", words::owner_placeholder(l)));
        }
    } else {
        let who = owners.join(" ");
        for g in GUARDED {
            s.push_str(&format!("{g} {who}\n"));
        }
    }
    s
}

pub fn share_branch(stamp: &str, n: u32) -> String {
    if n == 0 {
        format!("{SHARE_PREFIX}{stamp}")
    } else {
        format!("{SHARE_PREFIX}{stamp}-{n}")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Commit {
    pub hash: String,
    pub subject: String,
    pub author: String,
}

pub fn request_title(l: crate::lang::Lang, files: &[String]) -> String {
    words::request_title(l, &count_areas(files))
}

pub fn count_areas(files: &[String]) -> Vec<(Area, usize)> {
    let mut m: std::collections::BTreeMap<Area, usize> = std::collections::BTreeMap::new();
    for f in files {
        *m.entry(area(f)).or_default() += 1;
    }
    m.into_iter().collect()
}

pub fn request_body(
    l: crate::lang::Lang,
    host: Host,
    commits: &[Commit],
    files: &[String],
) -> String {
    words::request_body(l, host, commits, files)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lang::Lang;

    #[test]
    fn 요금제_거절만_호스트_막음_없음으로_본다() {
        let plan = "gh: Upgrade to GitHub Pro or make this repository public to enable this feature. (HTTP 403)";
        assert!(plan_refused(Host::Github, plan));
        assert!(!plan_refused(Host::Gitlab, plan));
        assert!(!plan_refused(
            Host::Github,
            "gh: Resource not accessible by personal access token (HTTP 403)"
        ));
    }

    #[test]
    fn 저장소_이름은_좁게_받는다() {
        assert!(check_path(Host::Github, " 회사/지식 ").is_err());
        assert_eq!(
            check_path(Host::Github, "acme/knowledge").unwrap(),
            "acme/knowledge"
        );
        assert!(check_path(Host::Github, "acme/sub/knowledge").is_err());
        assert_eq!(
            check_path(Host::Gitlab, "acme/hr/people").unwrap(),
            "acme/hr/people"
        );
        for bad in [
            "acme",
            "acme/",
            "/acme/x",
            "acme/../x",
            "acme/-x",
            "acme/x.git",
            "acme/x y",
            "acme/x;rm",
            "acme/x%2F",
        ] {
            assert!(check_path(Host::Gitlab, bad).is_err(), "{bad}");
        }
        assert!(check_branch("main").is_ok());
        assert!(check_branch("dendra/share/20261216-101500").is_ok());
        for bad in ["", "-x", "a..b", "a b", "a/", "../x", "a\\b"] {
            assert!(check_branch(bad).is_err(), "{bad}");
        }
        assert_eq!(check_owner("kim").unwrap(), "@kim");
        assert_eq!(check_owner("@acme/leads").unwrap(), "@acme/leads");
        assert!(check_owner("@").is_err());
        assert!(check_owner("@a b").is_err());
    }

    #[test]
    fn 만들기는_늘_비공개이고_지역_저장소를_건드리지_않는다() {
        assert_eq!(
            create_args(Host::Github, "acme/k", "main"),
            ["repo", "create", "acme/k", "--private"]
        );
        assert_eq!(
            create_args(Host::Gitlab, "acme/k", "main"),
            [
                "repo",
                "create",
                "acme/k",
                "--private",
                "--defaultBranch",
                "main",
                "--skipGitInit"
            ]
        );
    }

    #[test]
    fn 어떤_인자에도_토큰을_꺼내는_명령이_없다() {
        let mut all: Vec<Vec<String>> = Vec::new();
        for h in Host::ALL {
            all.push(create_args(h, "a/b", "main"));
            all.push(view_args(h, "a/b"));
            all.push(clone_args(h, "a/b", "C:\\x"));
            all.push(request_create_args(h, "main", "dendra/share/1", "t"));
            all.push(request_view_args(h, "dendra/share/1"));
            all.push(h.status_args().iter().map(|s| s.to_string()).collect());
            for c in protect_calls(h, "a/b", "main", 0) {
                all.push(c.args);
            }
        }
        for a in all {
            let line = a.join(" ").to_ascii_lowercase();
            assert!(!line.contains("token"), "{line}");
            assert!(!line.contains("config get"), "{line}");
            assert!(!line.contains("--show"), "{line}");
            assert!(!line.contains("--public"), "{line}");
        }
    }

    #[test]
    fn 보기_출력을_읽는다() {
        let v = parse_view(
            Host::Github,
            r#"{"url":"https://github.com/acme/k","isPrivate":true}"#,
        )
        .unwrap();
        assert_eq!(v.url, "https://github.com/acme/k.git");
        assert!(v.private);
        let v = parse_view(
            Host::Gitlab,
            r#"{"http_url_to_repo":"https://gitlab.com/acme/k.git","visibility":"public"}"#,
        )
        .unwrap();
        assert!(!v.private);
        assert!(parse_view(Host::Github, "not json").is_err());
        assert!(parse_view(Host::Github, r#"{"url":"x"}"#).is_err());
        assert_eq!(
            parse_request_view(r#"{"state":"MERGED","url":"https://x/1"}"#),
            (RequestState::Merged, Some("https://x/1".into()))
        );
        assert_eq!(
            parse_request_view(r#"{"state":"opened","web_url":"https://g/1"}"#).0,
            RequestState::Open
        );
        assert_eq!(parse_request_view("?").0, RequestState::Unknown);
        assert_eq!(
            request_url("Creating pull request\nhttps://github.com/a/b/pull/3\n"),
            Some("https://github.com/a/b/pull/3".into())
        );
    }

    #[test]
    fn 보호_설정의_꼴() {
        let g = protect_calls(Host::Github, "acme/k", "main", 9);
        assert_eq!(g.len(), 1);
        assert_eq!(
            g[0].args[3],
            "repos/acme/k/branches/main/protection".to_string()
        );
        let body: serde_json::Value = serde_json::from_str(g[0].body.as_ref().unwrap()).unwrap();
        assert_eq!(body["enforce_admins"], true);
        assert_eq!(
            body["required_pull_request_reviews"]["require_code_owner_reviews"],
            true
        );
        assert_eq!(
            body["required_pull_request_reviews"]["required_approving_review_count"],
            6
        );
        let l = protect_calls(Host::Gitlab, "acme/hr/k", "main", 0);
        assert_eq!(l.len(), 3);
        assert!(l[0].optional && !l[1].optional && l[2].optional);
        assert_eq!(l[1].args[3], "projects/acme%2Fhr%2Fk/protected_branches");
        assert!(l[1].args.contains(&"push_access_level=0".to_string()));
    }

    #[test]
    fn 영역과_승인자_목록() {
        assert_eq!(area("roles/hr/role.md"), Area::Role);
        assert_eq!(area("company/rules/approvals.md"), Area::Rule);
        assert_eq!(area("company/session/claude-settings.json"), Area::Session);
        assert_eq!(area("CODEOWNERS"), Area::Owners);
        assert_eq!(area(".claude-plugin/plugin.json"), Area::Owners);
        assert_eq!(area("board/cards/001-x.md"), Area::Other);
        assert!(!area("company/profile.md").guarded());
        let t = codeowners(Lang::Ko, &[]);
        assert!(t.lines().all(|l| l.is_empty() || l.starts_with('#')), "{t}");
        let t = codeowners(Lang::En, &["@kim".into(), "@lee".into()]);
        assert!(t.contains("/roles/ @kim @lee\n"));
        assert!(t.contains("/CODEOWNERS @kim @lee\n"));
        assert_eq!(
            share_branch("20261216-101500", 0),
            "dendra/share/20261216-101500"
        );
        assert_eq!(
            share_branch("20261216-101500", 2),
            "dendra/share/20261216-101500-2"
        );
        assert_eq!(
            codeowners(Lang::Ko, &[]),
            include_str!("../../../template/ko/CODEOWNERS").replace("\r\n", "\n")
        );
        assert_eq!(
            codeowners(Lang::En, &[]),
            include_str!("../../../template/en/CODEOWNERS").replace("\r\n", "\n")
        );
        let en = codeowners(Lang::En, &[]);
        assert!(!en.chars().any(|c| ('가'..='힣').contains(&c)), "{en}");
        let pick = |t: String| -> Vec<String> {
            t.lines()
                .filter(|l| !l.starts_with('#'))
                .map(String::from)
                .collect()
        };
        let who = ["@kim".to_string()];
        assert_eq!(
            pick(codeowners(Lang::Ko, &who)),
            pick(codeowners(Lang::En, &who))
        );
    }

    #[test]
    fn 영어_화면의_호스팅_글에는_한글이_없다() {
        let hangul = |s: &str| s.chars().any(|c| ('가'..='힣').contains(&c));
        crate::lang::with(Lang::En, || {
            for s in [
                words::staff_cannot_approve(),
                words::no_repo(),
                words::conflict(&["roles/a.md".into()]),
                words::protect_preview(Host::Github, &[]),
                words::ahead_behind(1, 2),
                words::split_guide().into(),
                words::me_help().into(),
                words::me_line(&me::Me::default()),
                check_path(Host::Gitlab, "x").unwrap_err(),
            ] {
                assert!(!hangul(&s), "{s}");
            }
            assert_eq!(Area::Role.label(), "role");
            assert!(words::staff_cannot_approve().contains("--role approver"));
            assert_eq!(
                me::PersonRole::parse("approver"),
                Some(me::PersonRole::Approver)
            );
        });
        crate::lang::with(Lang::Ko, || {
            assert_eq!(Area::Rule.label(), "규칙");
            assert!(words::conflict(&["roles/a.md".into()]).contains("roles/a.md(역할)"));
        });
    }

    #[test]
    fn 올리기_제목과_본문은_저장소_말이다() {
        let files: Vec<String> = ["roles/hr/role.md", "board/cards/001-x.md"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let commits = [Commit {
            hash: "0123456789abcdef".into(),
            subject: "x".into(),
            author: "kim <k@x>".into(),
        }];
        assert_eq!(
            request_title(Lang::Ko, &files),
            "Dendra 올리기: 역할 1, 그 밖 1"
        );
        let t = crate::lang::with(Lang::Ko, || request_title(Lang::En, &files));
        assert!(t.is_ascii(), "{t}");
        let b = crate::lang::with(Lang::Ko, || {
            request_body(Lang::En, Host::Github, &commits, &files)
        });
        assert!(!b.chars().any(|c| ('가'..='힣').contains(&c)), "{b}");
        assert!(b.contains("- `roles/hr/role.md` ("), "{b}");
        let b = crate::lang::with(Lang::En, || {
            request_body(Lang::Ko, Host::Gitlab, &commits, &files)
        });
        assert!(
            b.contains("## 승인자가 봐야 하는 파일") && b.contains("(역할)"),
            "{b}"
        );
    }
}

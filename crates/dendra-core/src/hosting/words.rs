use super::{Area, Commit, Host};
use crate::lang::{self, Lang};
use crate::{ko, t, t_in};

pub const CODEOWNERS_HEAD: &str = ko!("\
# 경로별 승인자(서버 쪽 막기는 선택). GitHub와 GitLab이 같은 파일을 읽는다.
# 보호를 걸면 아래 자리의 변경은 적힌 승인자가 승인해야 회사 저장소에 합쳐진다(요금제에 따라 안 될 수 있다).
# 승인자는 호스팅 계정 이름(@이름)이나 팀(@회사/팀)이다. 그 저장소에 쓰기 권한이 있어야 한다.
# 직접 고치지 말고 `dndr hosting protect --owner @이름`으로 고친다(고친 것도 올리기로 승인을 받는다).
# 승인자를 둘 이상 두십시오. 자기 변경은 자기가 승인할 수 없습니다.
");

pub fn codeowners_head(l: Lang) -> &'static str {
    lang::text(l, CODEOWNERS_HEAD)
}

pub fn owner_placeholder(l: Lang) -> &'static str {
    t_in!(l, "@승인자")
}

pub fn area_paren_in(l: Lang, a: Area) -> &'static str {
    match a {
        Area::Role => t_in!(l, "(역할)"),
        Area::Rule => t_in!(l, "(규칙)"),
        Area::Session => t_in!(l, "(세션 설정)"),
        Area::Owners => t_in!(l, "(승인자 목록)"),
        Area::Other => t_in!(l, "(그 밖: 카드, 회사 지식)"),
    }
}

pub fn area_label(a: Area) -> &'static str {
    area_paren_in(lang::ui(), a)
        .trim_start_matches('(')
        .trim_end_matches(')')
}

pub fn bad_path(host: Host, s: &str) -> String {
    match host {
        Host::Github => {
            t!(
                "GitHub 저장소 이름은 `주인/이름` 꼴입니다(영문, 숫자, . _ -): {s}",
                s = s
            )
        }
        Host::Gitlab => t!(
            "GitLab 저장소 경로는 `그룹/이름`이나 `그룹/하위 그룹/이름` 꼴입니다(영문, 숫자, . _ -): {s}",
            s = s
        ),
    }
}

pub fn bad_branch(s: &str) -> String {
    t!("쓸 수 없는 갈래 이름입니다: {s}", s = s)
}

pub fn bad_owner(s: &str) -> String {
    t!(
        "승인자는 호스팅 계정 이름(@이름)이나 팀(@회사/팀)입니다: {s}",
        s = s
    )
}

pub fn view_unreadable(host: Host) -> String {
    t!(
        "{host} 저장소 정보를 읽지 못했습니다({cli} 판이 다를 수 있습니다).",
        host = host.label(),
        cli = host.cli()
    )
}

pub fn protect_what_github(branch: &str, reviews: u8) -> String {
    if reviews == 0 {
        t!(
            "'{branch}'에 바로 올리지 못하게 하고, 역할·규칙·세션 설정은 승인자가 승인해야 합치게 합니다(관리자 포함).",
            branch = branch
        )
    } else {
        t!(
            "'{branch}'에 바로 올리지 못하게 하고, 역할·규칙·세션 설정은 승인자가 승인해야 합치게 합니다, 그 밖에도 승인 {n}개(관리자 포함).",
            branch = branch,
            n = reviews.min(6)
        )
    }
}

pub fn protect_what_gitlab_reset(branch: &str) -> String {
    t!(
        "'{branch}'의 지금 보호를 풉니다(다시 걸기 위해. 없으면 넘어갑니다).",
        branch = branch
    )
}

pub fn protect_what_gitlab(branch: &str) -> String {
    t!(
        "'{branch}'에 아무도 바로 올리지 못하게 하고, Maintainer만 합치게 합니다(강제 올리기 없음).",
        branch = branch
    )
}

pub fn protect_what_gitlab_owners() -> String {
    t!("역할·규칙·세션 설정은 승인자가 승인해야 합치게 합니다(GitLab Premium 이상).").into()
}

pub fn request_title(l: Lang, counts: &[(Area, usize)]) -> String {
    let parts: Vec<String> = counts.iter().map(|(a, n)| short(l, *a, *n)).collect();
    if parts.is_empty() {
        t_in!(l, "Dendra 올리기").into()
    } else {
        t_in!(l, "Dendra 올리기: {parts}", parts = parts.join(", "))
    }
}

fn short(l: Lang, a: Area, n: usize) -> String {
    match a {
        Area::Role => t_in!(l, "역할 {n}", n = n),
        Area::Rule => t_in!(l, "규칙 {n}", n = n),
        Area::Session => t_in!(l, "세션 설정 {n}", n = n),
        Area::Owners => t_in!(l, "승인자 {n}", n = n),
        Area::Other => t_in!(l, "그 밖 {n}", n = n),
    }
}

pub fn request_body(l: Lang, host: Host, commits: &[Commit], files: &[String]) -> String {
    let mut s = String::from(t_in!(l, "Dendra가 올린 변경입니다."));
    s.push_str("\n\n");
    let guarded: Vec<&String> = files.iter().filter(|f| super::area(f).guarded()).collect();
    if guarded.is_empty() {
        s.push_str(t_in!(l, "경로별 승인자가 필요한 파일은 없습니다."));
        s.push_str("\n\n");
    } else {
        s.push_str(t_in!(l, "## 승인자가 봐야 하는 파일"));
        s.push('\n');
        for f in &guarded {
            s.push_str(&format!("- `{f}` {}\n", area_paren_in(l, super::area(f))));
        }
        s.push('\n');
    }
    s.push_str(t_in!(l, "## 커밋"));
    s.push('\n');
    for c in commits {
        let short: String = c.hash.chars().take(10).collect();
        s.push_str(&format!("- {short} {} — {}\n", c.subject, c.author));
    }
    s.push('\n');
    s.push_str(&t_in!(l, "## 바뀐 파일 {n}개", n = files.len()));
    s.push('\n');
    for f in files.iter().take(200) {
        s.push_str(&format!("- `{f}`\n"));
    }
    if files.len() > 200 {
        s.push_str(&t_in!(l, "- … 그 밖 {n}개", n = files.len() - 200));
        s.push('\n');
    }
    s.push('\n');
    s.push_str(&t_in!(
        l,
        "누가 했는지는 이 {req}을 연 {host} 계정과 커밋 작성자로 봅니다. Dendra 안의 승인 기록(누른 사람 이름)은 \
         참고일 뿐입니다. 합치기는 \"merge commit\"으로 하면 각자의 Dendra가 받아 오기만으로 맞춰집니다.",
        req = host.request_word(),
        host = host.label()
    ));
    s.push('\n');
    s
}

pub fn unguarded_body(l: Lang) -> &'static str {
    t_in!(
        l,
        "주의: 이 저장소는 서버 쪽 막기가 없습니다. 승인권자가 보기 전에 합치지 마십시오."
    )
}

pub fn owners_commit(l: Lang, owners: &[String]) -> String {
    t_in!(
        l,
        "승인자 목록(CODEOWNERS): {owners}",
        owners = owners.join(" ")
    )
}

pub fn owners_title(l: Lang) -> &'static str {
    t_in!(l, "Dendra: 승인자 목록(CODEOWNERS)")
}

// ------------------------------------------------------------------------------------------------

pub fn no_repo() -> String {
    t!("지식 저장소가 연결되어 있지 않습니다. 먼저 처음 설정을 하거나 `dndr hosting clone`으로 회사 저장소를 받아 오십시오.")
        .into()
}

pub fn not_hosted(name: &str) -> String {
    t!(
        "'{name}'은(는) 아직 호스팅(GitHub, GitLab)에 연결되지 않았습니다. 새로 만들려면 `dndr hosting create --host github|gitlab --repo <주인/이름>`, \
         이미 있는 회사 저장소를 받으려면 `dndr hosting clone …`입니다.",
        name = name
    )
}

pub fn no_cli(host: Host) -> String {
    t!(
        "{host}을(를) 쓰려면 {cli}가 필요합니다. 준비 점검(웹 화면 오른쪽 위)에서 공식 방법으로 깔 수 있습니다.",
        host = host.label(),
        cli = host.cli()
    )
}

pub fn need_login(host: Host) -> String {
    t!(
        "{host} 로그인이 필요합니다. 준비 점검에서 \"로그인\"을 누르거나 터미널에서 `{cmd}`을 치십시오. \
         Dendra는 로그인 정보를 읽거나 보관하지 않습니다.",
        host = host.label(),
        cmd = host.login_command()
    )
}

pub fn login_unknown(host: Host) -> String {
    t!(
        "{host} 로그인했는지 확인하지 못했습니다(`{cli} auth status`의 끝 코드). 이어서 해 보고, 막히면 `{cmd}`으로 로그인하십시오.",
        host = host.label(),
        cli = host.cli(),
        cmd = host.login_command()
    )
}

pub fn public_refused(host: Host, path: &str) -> String {
    t!(
        "{host} 저장소 {path}이(가) 비공개가 아닙니다. 회사 지식이 밖에 보일 수 있어 연결하지 않았습니다. \
         {host}에서 비공개로 바꾼 뒤 다시 하십시오.",
        host = host.label(),
        path = path
    )
}

pub fn origin_differs(have: &str) -> String {
    t!(
        "이 저장소에는 이미 다른 원격 저장소(origin: {have})가 있습니다. 바꾸지 않았습니다. 그 저장소를 쓰려면 \
         `dndr hosting link`를, 새로 만들려면 origin을 먼저 정리하십시오.",
        have = have
    )
}

pub fn created(host: Host, path: &str, url: &str) -> String {
    t!(
        "{host} 비공개 저장소 {path}를 만들고 지식 저장소를 올렸습니다({url}). 서버 쪽 막기는 선택입니다(요금제에 \
         따라): `dndr hosting protect --owner @승인자`.",
        host = host.label(),
        path = path,
        url = url
    )
}

pub fn linked(host: Host, path: &str) -> String {
    t!(
        "{host} 저장소 {path}에 연결했습니다.",
        host = host.label(),
        path = path
    )
}

pub fn staff_cannot_approve() -> String {
    t!("이 PC의 Dendra는 \"직원\"으로 정해져 있어 승인할 수 없습니다. 승인권자가 정합니다. 승인권자라면 \
     `dndr hosting me --role 승인권자`로(또는 준비 점검의 회사 저장소 공유에서) 바꾸십시오.")
    .into()
}

pub fn me_set(role: crate::hosting::me::PersonRole) -> String {
    t!(
        "이 PC의 Dendra에서 나는 이제 \"{role}\"입니다.",
        role = role.label()
    )
}

pub fn me_line(me: &crate::hosting::me::Me) -> String {
    use crate::hosting::me::Source;
    let how = match me.source {
        Source::Default => t!("정하지 않아 기본값"),
        Source::Clone => t!("회사 저장소를 받아 와 정해짐"),
        Source::Person => t!("직접 정함"),
    };
    t!("나: {role}({how}).", role = me.role.label(), how = how)
}

pub const ME_HELP: &str = ko!(
    "직원은 업무만 보고, 역할·규칙·세션 설정 변경의 승인은 승인권자가 합니다. 자리는 각자 \
     정하며, 거짓으로 정하거나 git으로 직접 바꾸는 것은 Dendra가 막지 않습니다(회사의 관리 책임)."
);

pub fn me_help() -> &'static str {
    lang::text(lang::ui(), ME_HELP)
}

pub fn no_server_guard() -> String {
    t!("서버 쪽 막기 없음: 승인 없이도 회사 저장소에 들어갈 수 있습니다. 승인은 Dendra 안에서 승인권자가 합니다. \
     요금제가 허락하면 `dndr hosting protect`로 걸 수 있습니다(선택).")
    .into()
}

pub fn first_push(host: Host, path: &str) -> String {
    t!(
        "{host} 저장소 {path}가 비어 있어 지식 저장소를 처음 한 번 올렸습니다. 서버 쪽 막기는 선택입니다(요금제에 \
         따라): `dndr hosting protect --owner @승인자`.",
        host = host.label(),
        path = path
    )
}

pub fn link_not_empty() -> String {
    t!("회사 저장소에 이미 내용이 있어 올리지 않았습니다. 그 내용을 쓰려면 `dndr hosting clone`으로 받아 오십시오. \
     이 지식 저장소가 그 저장소에서 받아 온 것이면 \"받아 오기\"로 맞춥니다.")
    .into()
}

pub fn cloned_main(path: &str, dest: &str) -> String {
    t!(
        "회사 저장소 {path}를 받아 와 지식 저장소로 연결했습니다: {dest}",
        path = path,
        dest = dest
    )
}

pub fn cloned_extra(name: &str, path: &str, dest: &str) -> String {
    t!(
        "저장소 {path}를 '{name}'(으)로 받아 왔습니다: {dest}. 이 저장소는 에이전트 세션에 저절로 실리지 않습니다.",
        path = path,
        name = name,
        dest = dest
    )
}

pub fn clone_refused(host: Host, path: &str) -> String {
    t!(
        "{host} 저장소 {path}를 받아 오지 못했습니다. 그 저장소를 볼 권한이 없거나 이름이 다릅니다. \
         권한은 회사의 {host} 관리자가 줍니다(인사·경영 저장소는 정한 사람만 봅니다).",
        host = host.label(),
        path = path
    )
}

pub fn dest_exists(dest: &str) -> String {
    t!(
        "받을 폴더가 이미 있고 비어 있지 않습니다: {dest}",
        dest = dest
    )
}

pub fn bad_name(s: &str) -> String {
    t!(
        "저장소 이름은 영문, 숫자, 한글, -, _ 로 40자까지입니다: {s}",
        s = s
    )
}

pub fn unknown_repo(name: &str) -> String {
    t!(
        "연결된 저장소에 '{name}'이(가) 없습니다. `dndr hosting`으로 목록을 보십시오.",
        name = name
    )
}

pub fn dirty() -> String {
    t!("지식 저장소에 아직 기록(커밋)하지 않은 고침이 있습니다. 사람이 직접 고치는 중이면 마치고 기록한 뒤 다시 하십시오. \
     Dendra는 그 고침을 건드리지 않았습니다.")
    .into()
}

pub fn in_progress() -> String {
    t!("지식 저장소에서 다른 맞추기(git rebase·merge)가 하다 만 채로 있습니다. 사람이 끝내거나 그만둔 뒤 다시 하십시오.")
        .into()
}

pub fn up_to_date() -> String {
    t!("회사 저장소와 같습니다. 받아 올 것이 없습니다.").into()
}

pub fn fast_forward(n: usize) -> String {
    t!("회사 저장소에서 바뀐 것 {n}개를 받아 왔습니다.", n = n)
}

pub fn rebased(theirs: usize, mine: usize) -> String {
    t!(
        "회사 저장소에서 바뀐 것 {theirs}개를 받아 오고, 아직 올리지 않은 내 변경 {mine}개를 그 뒤에 다시 맞췄습니다. \
         내 변경은 올리기로 승인을 받아야 회사 것이 됩니다.",
        theirs = theirs,
        mine = mine
    )
}

pub fn merged_back(n: usize) -> String {
    t!(
        "올린 변경이 승인되어 합쳐졌습니다. 회사 저장소에 맞췄습니다(받은 것 {n}개).",
        n = n
    )
}

pub fn conflict(files: &[String]) -> String {
    let ui = lang::ui();
    let list = files
        .iter()
        .map(|f| format!("{f}{}", area_paren_in(ui, super::area(f))))
        .collect::<Vec<_>>()
        .join(", ");
    t!(
        "같은 파일을 다른 사람도 고쳤습니다: {list}. 회사 저장소와 내 변경이 같은 줄을 서로 다르게 바꿔 Dendra가 \
         저절로 맞추지 않았습니다. 지식 저장소는 받아 오기 전 그대로입니다(아무것도 잃지 않았습니다). 고를 수 있는 길: \
         (1) 내 변경을 올려 승인권자가 호스팅 화면에서 두 쪽을 보고 맞추게 하기(올리기), \
         (2) 내 변경을 따로 보관하고 회사 것을 받기(받아 오기의 \"내 변경 보관하고 회사 것 받기\", \
         명령은 `dndr hosting sync --keep-theirs`), (3) 사람이 그 파일을 직접 맞추기.",
        list = list
    )
}

pub fn kept_theirs(backup: &str, n: usize) -> String {
    t!(
        "내 변경 {n}개를 갈래 '{backup}'에 보관하고 회사 저장소를 받았습니다. 보관한 것은 지우지 않습니다.",
        n = n,
        backup = backup
    )
}

pub fn fetch_failed(detail: &str) -> String {
    t!(
        "회사 저장소에서 받아 오지 못했습니다. 네트워크를 확인한 뒤 \"준비 점검\"에서 회사 저장소 로그인을 확인하십시오. 자세히: {detail}",
        detail = detail
    )
}

pub fn push_failed(detail: &str) -> String {
    t!(
        "회사 저장소에 올리지 못했습니다. 쓰기 권한이 없거나 로그인이 필요합니다. 자세히: {detail}",
        detail = detail
    )
}

pub fn nothing_to_share() -> String {
    t!("올릴 변경이 없습니다. 회사 저장소와 같거나 이미 올린 것만 있습니다.").into()
}

pub fn shared(host: Host, url: &str, guarded: bool) -> String {
    if guarded {
        t!(
            "{req}을 열었습니다: {url}. 역할·규칙·세션 설정이 들어 있어 승인권자가 보고 합쳐야 회사 저장소에 반영됩니다. \
             반영되면 받아 오기로 맞춥니다.",
            req = host.request_word(),
            url = url
        )
    } else {
        t!(
            "{req}을 열었습니다: {url}. 합칠 권한이 있는 사람이 합치면 회사 저장소에 반영됩니다. 반영되면 받아 오기로 \
             맞춥니다.",
            req = host.request_word(),
            url = url
        )
    }
}

pub fn share_updated(host: Host, url: &str) -> String {
    t!(
        "열려 있는 {req}에 새 변경을 더했습니다: {url}",
        req = host.request_word(),
        url = url
    )
}

pub fn request_failed(host: Host, detail: &str) -> String {
    t!(
        "변경은 회사 저장소의 새 갈래에 올렸지만 {req}을 열지 못했습니다. {host} 화면에서 열거나 다시 올리십시오. 자세히: {detail}",
        req = host.request_word(),
        host = host.label(),
        detail = detail
    )
}

pub fn share_closed(host: Host) -> String {
    t!(
        "지난번 올린 {req}이 합쳐지지 않고 닫혔습니다(승인자가 받지 않음). 내 변경은 이 PC에만 있습니다. \
         다시 올리거나, 버리려면 받아 오기의 \"내 변경 보관하고 회사 것 받기\"를 쓰십시오.",
        req = host.request_word()
    )
}

pub fn protect_preview(host: Host, owners: &[String]) -> String {
    let who = if owners.is_empty() {
        t!("(승인자를 --owner로 주십시오)").to_string()
    } else {
        owners.join(" ")
    };
    t!(
        "보호를 걸면: 기본 갈래에 바로 올리지 못하고 늘 {req}으로 올립니다. 역할·규칙·세션 설정의 변경은 {who}이(가) \
         승인해야 합쳐집니다. CODEOWNERS를 그렇게 고쳐 올리기로 올립니다. 거는 것은 `--yes`를 붙여 다시 치십시오.",
        req = host.request_word(),
        who = who
    )
}

pub fn protect_plan_note(host: Host) -> &'static str {
    match host {
        Host::Github => t!(
            "GitHub: 비공개 저장소의 보호는 GitHub Pro·Team 이상 요금제에서만 됩니다(Free는 공개 저장소만). \
             요금제가 낮으면 GitHub이 거절하고 Dendra가 그대로 알립니다. 돈이 드는 일이라 승인권자가 정합니다."
        ),
        Host::Gitlab => t!(
            "GitLab: 바로 올리기 막기와 Maintainer만 합치기는 Free에서도 됩니다. 경로별 승인(Code Owners)은 Premium \
             이상에서만 됩니다. Free면 \"승인\"은 Maintainer가 합치는 것입니다."
        ),
    }
}

pub fn protected(host: Host) -> String {
    t!(
        "{host} 보호를 걸었습니다. CODEOWNERS를 고친 것은 올리기로 올렸습니다.",
        host = host.label()
    )
}

pub fn protect_failed(what: &str, detail: &str) -> String {
    t!(
        "보호를 걸지 못했습니다({what}). 자세히: {detail}",
        what = what,
        detail = detail
    )
}

pub fn plan_refused(host: Host) -> String {
    t!(
        "이 저장소는 {host} 요금제 때문에 승인 강제를 걸 수 없습니다. 공개 저장소이거나 유료 요금제(Pro·Team 이상)여야 \
         합니다. 그래서 {host}이 막아 주지 않습니다(\"서버 쪽 막기 없음\"). 저장소를 공개로 바꾸지 마십시오(회사 지식이 \
         누구에게나 보입니다). Dendra는 이 저장소에 늘 올리기({req})로만 보내고 바로 올리지 않습니다. 다만 다른 도구나 \
         사람이 바로 올리는 것은 막지 못하니, 합치기 전에 승인권자가 꼭 보십시오.",
        host = host.label(),
        req = host.request_word()
    )
}

pub fn private_unknown(host: Host, path: &str, detail: &str) -> String {
    t!(
        "{host} 저장소 {path}가 비공개인지 확인하지 못해 멈췄습니다(권한이 없거나, 이름이 틀렸거나, 로그인이 필요합니다). \
         회사 지식은 비공개 저장소에서만 주고받습니다. 자세히: {detail}",
        host = host.label(),
        path = path,
        detail = detail
    )
}

pub fn protection_lost(host: Host, branch: &str) -> String {
    t!(
        "서버 쪽 막기 없음: {host} 저장소의 '{branch}' 보호를 다시 걸다가 실패해 지금 보호가 풀려 있습니다. 승인 없이도 회사 \
         저장소에 들어갈 수 있습니다. `dndr hosting protect --owner @승인자 --yes`로 다시 거십시오.",
        host = host.label(),
        branch = branch
    )
}

pub fn untracked_in_way(files: &[String]) -> String {
    let shown: Vec<&str> = files.iter().take(20).map(String::as_str).collect();
    let more = if files.len() > 20 {
        t!(" 외 {n}개", n = files.len() - 20)
    } else {
        String::new()
    };
    t!(
        "회사 것을 받으면 기록(커밋)하지 않은 새 파일 {n}개가 덮어써집니다: {list}{more}. 받기를 멈췄습니다(아무것도 \
         바꾸지 않았습니다). 그 파일을 기록하거나 다른 곳으로 옮긴 뒤 다시 하십시오.",
        n = files.len(),
        list = shown.join(", "),
        more = more
    )
}

pub fn unguarded(host: Host) -> String {
    t!(
        "서버 쪽 막기 없음: {host} 요금제 때문에 걸지 못했습니다. 승인 없이도 회사 저장소에 들어갈 수 있습니다. Dendra는 \
         올리기({req})로만 보냅니다. 합치기 전에 승인권자가 꼭 보십시오.",
        host = host.label(),
        req = host.request_word()
    )
}

pub fn protect_optional_failed(what: &str) -> String {
    t!(
        "이것은 걸리지 않았습니다(요금제나 권한): {what}",
        what = what
    )
}

pub fn need_owner() -> String {
    t!("승인자를 한 명 이상 주십시오(`--owner @이름`). 둘 이상을 권합니다: 자기 변경은 자기가 승인하지 못합니다.")
        .into()
}

pub fn ahead_behind(ahead: usize, behind: usize) -> String {
    match (ahead, behind) {
        (0, 0) => t!("회사 저장소와 같습니다(마지막으로 받아 온 때 기준).").into(),
        (a, 0) => t!("아직 올리지 않은 내 변경 {a}개.", a = a),
        (0, b) => t!("받아 올 회사 변경 {b}개.", b = b),
        (a, b) => t!(
            "올리지 않은 내 변경 {a}개, 받아 올 회사 변경 {b}개.",
            a = a,
            b = b
        ),
    }
}

pub fn guarded_pending(n: usize) -> String {
    t!(
        "그 가운데 승인권자가 봐야 하는 파일(역할·규칙·세션 설정) {n}개. 올리기로 승인을 받아야 다른 사람에게 반영됩니다.",
        n = n
    )
}

pub const SPLIT_GUIDE: &str = ko!("\
저장소 나누기: git은 파일마다 읽기를 막지 못합니다. 볼 수 있는 사람이 다른 정보는 저장소를 나눕니다.
- 공용(지식 저장소): 회사 소개, 서비스, 규칙, 역할, 카드. 모든 직원이 봅니다.
- 인사: 사람 평가, 급여, 채용. 인사 담당만 봅니다.
- 경영: 재무, 계약, 투자. 경영진만 봅니다.
호스팅(GitHub, GitLab)에서 저장소마다 볼 사람을 정하고, 각자는 볼 수 있는 저장소만 받아 옵니다
(`dndr hosting clone --host <github|gitlab> --repo <주인/이름> --extra <이름>`).
권한이 없는 저장소는 받아 오지 못하므로 그 사람의 PC와 에이전트 세션에 들어가지 않습니다.
덧붙인 저장소는 에이전트 세션에 저절로 실리지 않습니다.");

pub fn split_guide() -> &'static str {
    lang::text(lang::ui(), SPLIT_GUIDE)
}

pub fn merge_tip() -> &'static str {
    t!(
        "승인권자는 호스팅 화면에서 \"merge commit\"으로 합치십시오. 그러면 각자 받아 오기만 하면 맞춰집니다."
    )
}

pub fn personal_waiting() -> &'static str {
    t!(
        "호스팅 승인 기다림: 승인 기록을 회사 저장소의 company/session/personal-approvals/에 적었습니다. \
     올리기 뒤 승인권자가 합치고 받아 오기를 하면 켜집니다."
    )
}

pub fn personal_promoted(n: usize) -> String {
    t!("호스팅에서 승인된 개인 설정 {n}개를 켰습니다.", n = n)
}

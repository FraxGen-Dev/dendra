use dendra_core::t;

use super::{Ctx, Fail};

pub type Text = fn() -> &'static str;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Start,
    Work,
    Records,
    People,
    Advanced,
}

impl Section {
    pub const ALL: [Section; 5] = [
        Section::Start,
        Section::Work,
        Section::Records,
        Section::People,
        Section::Advanced,
    ];

    pub fn title(self) -> &'static str {
        match self {
            Section::Start => t!("시작과 상태"),
            Section::Work => t!("일"),
            Section::Records => t!("기록과 보고"),
            Section::People => t!("인력"),
            Section::Advanced => t!("고급"),
        }
    }
}

#[derive(Debug)]
pub struct Command {
    pub verb: &'static str,
    pub usage: Text,
    pub about: Text,
    pub model: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bare {
    Help,
    Run,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Autostart {
    Yes,
    No,
}

pub struct Group {
    pub name: &'static str,
    pub section: Section,
    pub about: Text,
    pub commands: &'static [Command],
    pub bare: Bare,
    pub autostart: Autostart,
    pub run: fn(args: &[String], ctx: &mut Ctx) -> Result<(), Fail>,
}

impl Group {
    pub fn takes_value(&self, opt: &str) -> bool {
        opt.starts_with("--")
            && self.commands.iter().any(|c| {
                let words: Vec<&str> = (c.usage)()
                    .split(|ch: char| ch.is_whitespace() || "[]()|".contains(ch))
                    .filter(|w| !w.is_empty())
                    .collect();
                words
                    .windows(2)
                    .any(|w| w[0] == opt && !w[1].starts_with('-'))
            })
    }

    pub fn wants_help(&self, rest: &[String]) -> bool {
        let mut prev: Option<&str> = None;
        for a in rest.iter().map(String::as_str) {
            if a == "--" {
                return false;
            }
            let value_slot = prev.is_some_and(|p| self.takes_value(p));
            if !value_slot && (a == "--help" || a == "-h") {
                return true;
            }
            prev = if value_slot { None } else { Some(a) };
        }
        false
    }

    pub fn calls_model(&self, verb: &str) -> bool {
        self.commands.iter().any(|c| c.verb == verb && c.model)
    }
}

pub static GROUPS: &[&Group] = &[
    &super::init::GROUP,
    &super::connect::GROUP,
    &super::hosting::GROUP,
    &super::personal::GROUP,
    &super::status::GROUP,
    &super::lang::GROUP,
    &super::daemon::GROUP,
    &super::card::GROUP,
    &super::board::GROUP,
    &super::ask::GROUP,
    &super::svc::GROUP,
    &super::schedule::GROUP,
    &super::report::GROUP,
    &super::log::GROUP,
    &super::find::GROUP,
    &super::table::GROUP,
    &super::shot::GROUP,
    &super::hr::GROUP,
    &super::role::GROUP,
    &super::agent::GROUP,
    &super::curator::GROUP,
    &super::node::GROUP,
    &super::session::GROUP,
    &super::mcp::GROUP,
    &super::setup::GROUP,
];

pub fn find(name: &str) -> Option<&'static Group> {
    GROUPS.iter().copied().find(|g| g.name == name)
}

pub const MODEL_MARK: &str = "*";

fn global() -> &'static str {
    t!("\
전역 옵션(대상 앞에 쓴다):
  --data-dir <경로>  데이터 폴더. 없으면 DENDRA_HOME, 그것도 없으면 %LOCALAPPDATA%\\Dendra
  --no-start         데몬이 없어도 띄우지 않는다(종료 코드 3으로 끝난다)
  --tui              웹 화면 대신 터미널 화면을 연다(개발자용. 인자 없는 dndr에만)
  --model <모델>     터미널 화면에서 메시지를 보낼 때 쓸 모델(dndr --tui에만)
  -h, --help         도움말.  dndr help <대상>은 그 대상의 도움말이다
  --version          판을 출력한다

환경 변수:
  DENDRA_HOME        데이터 폴더(--data-dir가 없을 때)
  DENDRA_LANG        화면 말(en, ko). 저장한 설정(dndr lang)보다 앞선다
  DENDRA_BROWSER     웹 화면을 열 브라우저. default(기본. 기본 브라우저), edge(Edge 창. 없으면 기본 브라우저),
                     none(열지 않고 일회용 주소를 출력한다)")
}

pub fn help_all() -> String {
    let mut s = String::from(t!("사용법: dndr [<전역 옵션>] <대상> <동작> [<인자>...]\n\
         \x20      dndr [<전역 옵션>]    (인자 없이: 데몬을 띄우고 웹 화면을 기본 브라우저로 연다)\n\
         \x20      dndr --tui            (터미널 화면. 지식 저장소가 없으면 온보딩)\n\
         \n\
         데몬이 필요한 명령은 데몬이 없으면 띄운다(dndr status, dndr daemon stop은 띄우지 않는다).\n\
         데몬은 띄워져 있어도 스스로 모델을 부르지 않는다. 예외는 사람이 건 예약, 보드의 넘기기 규칙,\n\
         API 키가 있을 때 받은 남의 트리거다(dndr schedule). 구독 로그인이면 예약과 넘기기는\n\
         준비만 하고 사람이 시작한다(dndr schedule start).\n"));
    for section in Section::ALL {
        s.push_str(&format!("\n{}:\n", section.title()));
        for g in GROUPS.iter().filter(|g| g.section == section) {
            let verbs: Vec<String> = g
                .commands
                .iter()
                .filter(|c| !c.verb.is_empty())
                .map(|c| {
                    if c.model {
                        format!("{}{MODEL_MARK}", c.verb)
                    } else {
                        c.verb.to_string()
                    }
                })
                .collect();
            let head = match (verbs.is_empty(), g.bare) {
                (true, _) => g.name.to_string(),
                (false, Bare::Run) => format!("{} [{}]", g.name, verbs.join("|")),
                (false, Bare::Help) => format!("{} {}", g.name, verbs.join("|")),
            };
            s.push_str(&format!("  {head:<44} {}\n", (g.about)()));
        }
    }
    s.push_str(&t!(
        "\n{mark}는 모델을 부르는 명령이다. 그 밖의 명령은 모델을 부르지 않는다.\n\
         종료 코드: 0 성공, 1 오류, 2 사용법 오류, 3 데몬 없음(띄우지 못함), 4 턴이 오류로 끝남.\n\n",
        mark = MODEL_MARK
    ));
    s.push_str(global());
    s
}

pub fn help_group(g: &Group) -> String {
    let mut s = format!("dndr {}: {}\n\n{}\n", g.name, (g.about)(), t!("사용법:"));
    for c in g.commands {
        let mark = if c.model {
            format!("  {MODEL_MARK}{}", t!("모델을 부른다"))
        } else {
            String::new()
        };
        s.push_str(&format!("  dndr {}{mark}\n", (c.usage)()));
        for l in (c.about)().lines() {
            s.push_str(&format!("      {l}\n"));
        }
        s.push('\n');
    }
    if g.commands.iter().any(|c| c.model) {
        s.push_str(&t!(
            "{mark}모델을 부르는 명령은 사람이 실행할 때만 모델을 부른다. 데몬은 스스로 부르지 않는다.\n\n",
            mark = MODEL_MARK
        ));
    }
    s.push_str(global());
    s.push('\n');
    s
}

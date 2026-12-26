use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use dendra_core::t;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Line;
use ratatui::widgets::Paragraph;

use crate::onboard::flow::{Answers, Entry, Flow, Reply, Step};
use crate::onboard::repo::{self, ResumeStart};
use crate::onboard::spec::{Form, Spec};

use super::text::{Input, fit, pad, wrap_words};

pub enum Mode {
    New,
    Resume(Box<ResumeStart>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Start,
    Connect,
    Ask,
    Location,
    Confirm,
    Working,
    Done,
}

pub enum Effect {
    None,
    Create {
        answers: Answers,
        repo: String,
    },
    Connect(String, bool),
    Resume {
        start: Box<ResumeStart>,
        answers: Answers,
    },
    Close,
}

pub struct Onboard {
    pub mode: Mode,
    pub stage: Stage,
    pub flow: Flow<'static>,
    pub step: Option<Step>,
    pub sel: usize,
    pub input: Input,
    pub custom: Option<String>,
    pub picked: Vec<String>,
    pub error: Option<String>,
    pub done: Vec<String>,
    pub done_ok: bool,
    back_to: Stage,
    preset: Option<String>,
    tried: Option<String>,
    asked: Option<String>,
}

pub fn connect_again() -> String {
    t!("그래도 연결하려면 Enter로 돌아가 같은 경로에서 Enter를 한 번 더 누르십시오.").into()
}

pub const START_N: usize = 2;

pub fn start_entries() -> [&'static str; START_N] {
    [
        t!("새 회사 지식 저장소 만들기(질문에 답한다)"),
        t!("이미 있는 지식 저장소 연결하기"),
    ]
}

impl Onboard {
    pub fn new(spec: &'static Spec, repo: Option<String>) -> Onboard {
        Onboard {
            mode: Mode::New,
            stage: Stage::Start,
            flow: Flow::first(spec),
            step: None,
            sel: 0,
            input: Input::default(),
            custom: None,
            picked: Vec::new(),
            error: None,
            done: Vec::new(),
            done_ok: false,
            back_to: Stage::Start,
            preset: repo,
            tried: None,
            asked: None,
        }
    }

    pub fn resume(spec: &'static Spec, start: Box<ResumeStart>) -> Onboard {
        let mut flow = Flow::with(spec, start.start.clone());
        flow.ctx.repo_path = start.record.repo_path.clone();
        let mut o = Onboard {
            mode: Mode::Resume(start),
            stage: Stage::Ask,
            flow,
            ..Onboard::new(spec, None)
        };
        o.advance();
        if o.stage == Stage::Confirm && !o.flow.can_back() {
            o.stage = Stage::Done;
            o.done_ok = true;
            o.done = vec![t!("다시 물을 빈칸(미정으로 둔 칸)이 없습니다.").into()];
            if let Mode::Resume(s) = &o.mode
                && !s.filled_by_hand.is_empty()
            {
                o.done.push(t!(
                    "미정이었지만 손으로 채운 칸: {fields}",
                    fields = s.filled_by_hand.join(", ")
                ));
            }
        }
        o
    }

    fn advance(&mut self) {
        self.step = self.flow.next_step();
        self.sel = 0;
        self.input.clear();
        self.custom = None;
        self.picked.clear();
        if self.step.is_none() {
            match self.mode {
                Mode::New => {
                    self.stage = Stage::Location;
                    let suggest = self
                        .preset
                        .clone()
                        .unwrap_or_else(|| suggest_location(&self.flow));
                    self.input.set(&suggest);
                }
                Mode::Resume(_) => self.stage = Stage::Confirm,
            }
        } else {
            self.stage = Stage::Ask;
        }
    }

    fn back(&mut self) {
        if self.flow.back() {
            self.step = self.flow.next_step();
            self.stage = Stage::Ask;
            self.sel = 0;
            self.input.clear();
            self.custom = None;
            self.picked.clear();
            self.error = None;
        } else if matches!(self.mode, Mode::New) {
            self.stage = Stage::Start;
            self.sel = 0;
            self.error = None;
        }
    }

    pub fn form(&self) -> Option<Form> {
        match &self.step {
            Some(Step::Ask(at)) => Some(self.flow.question(*at).form),
            _ => None,
        }
    }

    pub fn entries(&self) -> Vec<Entry> {
        match (self.stage, &self.step) {
            (Stage::Ask, Some(s)) => self.flow.entries(s),
            _ => Vec::new(),
        }
    }

    pub fn confirm_entries(&self) -> Vec<&'static str> {
        match self.mode {
            Mode::New => vec![
                t!("만들기(폴더를 만들고 git 첫 커밋, Dendra에 연결)"),
                t!("위치 고치기"),
                t!("앞 질문으로"),
            ],
            Mode::Resume(_) => vec![t!("채우고 커밋하기"), t!("앞 질문으로")],
        }
    }

    pub fn has_input(&self) -> bool {
        match self.stage {
            Stage::Connect | Stage::Location => true,
            Stage::Ask => {
                self.custom.is_some() || matches!(self.entries().get(self.sel), Some(Entry::Text))
            }
            _ => false,
        }
    }

    pub fn paste_char(&mut self, c: char) -> bool {
        if !self.has_input() {
            return false;
        }
        self.input
            .insert(if c == '\n' || c == '\t' { ' ' } else { c });
        true
    }

    pub fn key(&mut self, key: KeyEvent) -> Effect {
        match self.stage {
            Stage::Start => {
                match key.code {
                    KeyCode::Up => self.sel = self.sel.saturating_sub(1),
                    KeyCode::Down => self.sel = (self.sel + 1).min(START_N - 1),
                    KeyCode::Enter => {
                        self.error = None;
                        if self.sel == 0 {
                            self.advance();
                        } else {
                            self.stage = Stage::Connect;
                            self.input.clear();
                        }
                    }
                    _ => {}
                }
                Effect::None
            }
            Stage::Connect => match key.code {
                KeyCode::Esc => {
                    self.stage = Stage::Start;
                    self.error = None;
                    Effect::None
                }
                KeyCode::Enter => {
                    if self.input.is_blank() {
                        self.error = Some(t!("지식 저장소 폴더의 경로를 적으십시오.").into());
                        return Effect::None;
                    }
                    self.back_to = Stage::Connect;
                    self.stage = Stage::Working;
                    let path = self.input.text().trim().to_string();
                    let anyway = self.asked.as_deref() == Some(path.as_str());
                    self.tried = Some(path.clone());
                    Effect::Connect(path, anyway)
                }
                _ => {
                    edit(&mut self.input, key);
                    Effect::None
                }
            },
            Stage::Ask => self.ask_key(key),
            Stage::Location => match key.code {
                KeyCode::Esc => {
                    self.back();
                    Effect::None
                }
                KeyCode::Enter => {
                    let t = self.input.text();
                    match std::path::absolute(t.trim())
                        .map_err(|e| t!("경로를 해석할 수 없습니다: {e}", e = e))
                        .and_then(|p| repo::check_target(&p).map(|_| p))
                    {
                        Ok(p) => {
                            self.input.set(&p.display().to_string());
                            self.error = None;
                            self.stage = Stage::Confirm;
                            self.sel = 0;
                        }
                        Err(e) => self.error = Some(e),
                    }
                    Effect::None
                }
                _ => {
                    edit(&mut self.input, key);
                    Effect::None
                }
            },
            Stage::Confirm => {
                let n = self.confirm_entries().len();
                match key.code {
                    KeyCode::Up => self.sel = self.sel.saturating_sub(1),
                    KeyCode::Down => self.sel = (self.sel + 1).min(n - 1),
                    KeyCode::Esc => self.confirm_back(),
                    KeyCode::Enter => match (&self.mode, self.sel) {
                        (Mode::New, 0) => {
                            self.back_to = Stage::Location;
                            self.stage = Stage::Working;
                            return Effect::Create {
                                answers: self.flow.answers.clone(),
                                repo: self.input.text(),
                            };
                        }
                        (Mode::New, 1) => {
                            self.stage = Stage::Location;
                            self.error = None;
                        }
                        (Mode::Resume(s), 0) => {
                            let start = s.clone();
                            self.back_to = Stage::Confirm;
                            self.stage = Stage::Working;
                            return Effect::Resume {
                                start,
                                answers: self.flow.answers.clone(),
                            };
                        }
                        _ => self.back(),
                    },
                    _ => {}
                }
                Effect::None
            }
            Stage::Working => Effect::None,
            Stage::Done => match key.code {
                KeyCode::Enter | KeyCode::Esc => {
                    if self.done_ok {
                        Effect::Close
                    } else {
                        self.stage = self.back_to;
                        self.sel = 0;
                        Effect::None
                    }
                }
                _ => Effect::None,
            },
        }
    }

    fn confirm_back(&mut self) {
        match self.mode {
            Mode::New => {
                self.stage = Stage::Location;
                self.error = None;
            }
            Mode::Resume(_) => self.back(),
        }
    }

    fn ask_key(&mut self, key: KeyEvent) -> Effect {
        let Some(step) = self.step.clone() else {
            return Effect::None;
        };
        let entries = self.entries();
        if let Some(id) = self.custom.clone() {
            match key.code {
                KeyCode::Esc => {
                    self.custom = None;
                    self.input.clear();
                }
                KeyCode::Enter => self.submit(&step, Reply::Choice(id, Some(self.input.text()))),
                _ => edit(&mut self.input, key),
            }
            return Effect::None;
        }
        let form = self.form();
        let cur = entries.get(self.sel).cloned();
        match key.code {
            KeyCode::Up => self.sel = self.sel.saturating_sub(1),
            KeyCode::Down => self.sel = (self.sel + 1).min(entries.len().saturating_sub(1)),
            KeyCode::Esc => self.back(),
            KeyCode::Char(' ') if form == Some(Form::Multi) => {
                if let Some(Entry::Opt { id, .. }) = cur {
                    self.toggle(&id);
                }
            }
            KeyCode::Enter => match cur {
                Some(Entry::Text) => self.submit(&step, Reply::Text(self.input.text())),
                Some(Entry::Opt {
                    id, custom: true, ..
                }) if form != Some(Form::Multi) => {
                    self.custom = Some(id);
                    self.input.clear();
                }
                Some(Entry::Opt { id, .. }) => {
                    if form == Some(Form::Multi) {
                        if self.picked.is_empty() {
                            self.toggle(&id);
                        }
                        let picked = self.picked.clone();
                        self.submit(&step, Reply::Multi(picked));
                    } else {
                        self.submit(&step, Reply::Choice(id, None));
                    }
                }
                Some(Entry::Name(n)) => {
                    let r = if form == Some(Form::Text) {
                        Reply::Text(n)
                    } else {
                        Reply::Name(n)
                    };
                    self.submit(&step, r);
                }
                Some(Entry::Undecided(_)) => self.submit(&step, Reply::Undecided),
                Some(Entry::Skip(_)) => self.submit(&step, Reply::Skip),
                Some(Entry::More(b)) => self.submit(&step, Reply::More(b)),
                None => {}
            },
            _ if matches!(cur, Some(Entry::Text)) => edit(&mut self.input, key),
            _ => {}
        }
        Effect::None
    }

    fn toggle(&mut self, id: &str) {
        let Some(Step::Ask(at)) = &self.step else {
            return;
        };
        let q = self.flow.question(*at);
        let exclusive = |x: &str| q.options.iter().any(|o| o.id == x && o.exclusive);
        if let Some(i) = self.picked.iter().position(|p| p == id) {
            self.picked.remove(i);
        } else if exclusive(id) {
            self.picked = vec![id.to_string()];
        } else {
            self.picked.retain(|p| !exclusive(p));
            self.picked.push(id.to_string());
        }
    }

    fn submit(&mut self, step: &Step, reply: Reply) {
        match self.flow.answer(step, reply) {
            Ok(()) => {
                self.error = None;
                self.advance();
            }
            Err(e) => self.error = Some(e),
        }
    }

    pub fn finish(&mut self, r: Result<Vec<String>, String>) {
        self.stage = Stage::Done;
        match r {
            Ok(lines) => {
                self.done = lines;
                self.done_ok = true;
            }
            Err(e) => {
                self.asked = if e.ends_with(&connect_again()) {
                    self.tried.take()
                } else {
                    None
                };
                self.done = vec![e];
                self.done_ok = false;
            }
        }
    }

    pub fn progress(&self) -> String {
        let place = self
            .step
            .as_ref()
            .and_then(|s| self.flow.place(s))
            .map(|p| format!(", {p}"))
            .unwrap_or_default();
        t!(
            "답한 질문 {n}{place}",
            n = self.flow.answered(),
            place = place
        )
    }
}

pub(crate) fn suggest_location(flow: &Flow) -> String {
    let name = match flow.answers.get("company_name").map(|a| &a.val) {
        Some(crate::onboard::flow::Val::Text(t)) => t.clone(),
        _ => t!("회사").into(),
    };
    let home = std::env::var("USERPROFILE")
        .or_else(|_| std::env::var("HOME"))
        .unwrap_or_else(|_| ".".into());
    std::path::Path::new(&home)
        .join("Documents")
        .join(folder_name(&name))
        .display()
        .to_string()
}

pub(crate) fn folder_name(company: &str) -> String {
    let cleaned: String = company
        .chars()
        .map(|c| {
            if c.is_control() || r#"<>:"/\|?*"#.contains(c) {
                ' '
            } else {
                c
            }
        })
        .collect();
    let mut name = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    name = name.chars().take(60).collect();
    let name = name.trim_matches(|c: char| c == '.' || c.is_whitespace());
    let name = if name.is_empty() { t!("회사") } else { name };
    let mut out = t!("{name} 지식 저장소", name = name);
    let stem = out
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    let reserved = ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str())
        || ((stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.chars().count() == 4
            && stem[3..]
                .chars()
                .all(|c| c.is_ascii_digit() || "¹²³".contains(c)));
    if reserved {
        out = t!("회사 {name}", name = out);
    }
    out
}

fn edit(input: &mut Input, key: KeyEvent) {
    match key.code {
        KeyCode::Char(c) if !key.modifiers.contains(KeyModifiers::CONTROL) => input.insert(c),
        KeyCode::Backspace => input.backspace(),
        KeyCode::Delete => input.delete(),
        KeyCode::Left => input.left(),
        KeyCode::Right => input.right(),
        KeyCode::Home => input.home(),
        KeyCode::End => input.end(),
        _ => {}
    }
}

// ---------------------------------------------------------------------------------------------

fn sel_style() -> Style {
    Style::default().add_modifier(Modifier::REVERSED)
}

fn dim() -> Style {
    Style::default().fg(Color::DarkGray)
}

pub fn hint(o: &Onboard) -> String {
    match o.stage {
        Stage::Start => {
            t!("위/아래: 고르기  Enter: 고르기  Ctrl+C: 그만(아무것도 만들지 않는다)").into()
        }
        Stage::Connect | Stage::Location => {
            t!("경로를 적고 Enter  Esc: 돌아가기  Ctrl+C: 그만(아무것도 만들지 않는다)").into()
        }
        Stage::Ask if o.custom.is_some() => t!("적고 Enter  Esc: 보기로 돌아가기").into(),
        Stage::Ask if o.form() == Some(Form::Multi) => {
            t!("위/아래: 옮기기  Space: 고르기/풀기  Enter: 답하기  Esc: 앞 질문  Ctrl+C: 그만")
                .into()
        }
        Stage::Ask => {
            t!("위/아래: 고르기  글 칸에서는 적고 Enter  Enter: 답하기  Esc: 앞 질문  Ctrl+C: 그만")
                .into()
        }
        Stage::Confirm => t!("위/아래: 고르기  Enter: 고르기  Esc: 돌아가기").into(),
        Stage::Working => t!("만드는 중입니다.").into(),
        Stage::Done if o.done_ok => t!("Enter: 계속").into(),
        Stage::Done => t!("Enter: 돌아가 고치기").into(),
    }
}

pub fn draw(f: &mut Frame, area: Rect, o: &Onboard) {
    let w = area.width as usize;
    let title = match (&o.mode, o.stage) {
        (Mode::Resume(_), _) => t!("Dendra 온보딩 이어 하기: 미정으로 둔 칸").to_string(),
        (_, Stage::Start) => t!("Dendra 첫 실행: 연결된 회사 지식 저장소가 없습니다").into(),
        (_, Stage::Connect) => t!("Dendra: 이미 있는 지식 저장소 연결").into(),
        (_, Stage::Location) => t!("Dendra 온보딩: 만들 위치").into(),
        (_, Stage::Confirm) => t!("Dendra 온보딩: 확인").into(),
        (_, Stage::Working) => t!("Dendra 온보딩: 만드는 중").into(),
        (_, Stage::Done) if o.done_ok => t!("Dendra 온보딩: 끝").into(),
        (_, Stage::Done) => t!("Dendra 온보딩: 실패").into(),
        _ => t!("Dendra 온보딩 ({progress})", progress = o.progress()),
    };
    let [head, body] = Layout::vertical([Constraint::Length(2), Constraint::Min(3)]).areas(area);
    f.render_widget(
        Paragraph::new(vec![
            Line::styled(pad(&title, w), sel_style()),
            Line::styled(
                fit(
                    t!("모델을 부르지 않습니다. 끝에서 '만들기'를 고르기 전에는 아무것도 쓰지 않습니다."),
                    w,
                ),
                dim(),
            ),
        ]),
        head,
    );
    let mut lines: Vec<Line> = Vec::new();
    let mut cursor: Option<(u16, u16)> = None;
    let text = |lines: &mut Vec<Line>, s: &str, st: Style| {
        for l in wrap_words(s, w) {
            lines.push(Line::styled(l, st));
        }
    };
    let input_line =
        |lines: &mut Vec<Line>, cursor: &mut Option<(u16, u16)>, label: &str, input: &Input| {
            let lw = super::text::width(label);
            let (t, cx) = input.view(w.saturating_sub(lw + 1));
            *cursor = Some((body.x + (lw + cx) as u16, body.y + lines.len() as u16));
            lines.push(Line::styled(pad(&format!("{label}{t}"), w), sel_style()));
        };
    match o.stage {
        Stage::Start => {
            text(
                &mut lines,
                t!(
                    "회사 지식 저장소를 새로 만들거나, 이미 있는 것을 연결합니다. 새로 만들면 몇 가지를 선택지로 묻고, 답으로 뼈대를 채워 git 저장소를 만듭니다."
                ),
                Style::default(),
            );
            lines.push(Line::raw(""));
            for (i, s) in start_entries().iter().enumerate() {
                let t = pad(&format!("{} {s}", if i == o.sel { ">" } else { " " }), w);
                lines.push(if i == o.sel {
                    Line::styled(t, sel_style())
                } else {
                    Line::raw(t)
                });
            }
        }
        Stage::Connect => {
            text(
                &mut lines,
                t!(
                    "지식 저장소(git 저장소의 맨 위 폴더)의 경로를 적으십시오. 한글과 띄어쓰기가 있어도 됩니다. 연결만 하고 파일은 바꾸지 않습니다."
                ),
                Style::default(),
            );
            lines.push(Line::raw(""));
            input_line(&mut lines, &mut cursor, "> ", &o.input);
        }
        Stage::Location => {
            text(
                &mut lines,
                t!(
                    "지식 저장소를 만들 폴더를 적으십시오. 없는 폴더나 빈 폴더여야 합니다. 한글과 띄어쓰기가 있어도 됩니다."
                ),
                Style::default(),
            );
            lines.push(Line::raw(""));
            input_line(&mut lines, &mut cursor, "> ", &o.input);
        }
        Stage::Confirm => {
            let (und, est) = crate::onboard::flow::summary(o.flow.spec, &o.flow.answers);
            match &o.mode {
                Mode::New => {
                    text(
                        &mut lines,
                        &t!("위치: {path}", path = o.input.text()),
                        Style::default(),
                    );
                    if let Some(crate::onboard::flow::Val::Text(n)) =
                        o.flow.answers.get("company_name").map(|a| &a.val)
                    {
                        text(&mut lines, &t!("회사 이름: {n}", n = n), Style::default());
                    }
                }
                Mode::Resume(s) => {
                    text(
                        &mut lines,
                        &t!("지식 저장소: {path}", path = s.repo.display()),
                        Style::default(),
                    );
                }
            }
            text(
                &mut lines,
                &t!(
                    "미정(나중에)으로 둔 칸 {und}개, 묻지 않고 채워 (추정)을 붙일 칸 {est}개.",
                    und = und.len(),
                    est = est.len()
                ),
                dim(),
            );
            lines.push(Line::raw(""));
            for (i, s) in o.confirm_entries().iter().enumerate() {
                let t = pad(&format!("{} {s}", if i == o.sel { ">" } else { " " }), w);
                lines.push(if i == o.sel {
                    Line::styled(t, sel_style())
                } else {
                    Line::raw(t)
                });
            }
        }
        Stage::Working => text(&mut lines, t!("처리하는 중입니다."), Style::default()),
        Stage::Done => {
            let st = if o.done_ok {
                Style::default()
            } else {
                Style::default().fg(Color::Red)
            };
            for d in &o.done {
                text(&mut lines, d, st);
            }
        }
        Stage::Ask => {
            if let Some(step) = &o.step {
                text(
                    &mut lines,
                    &o.flow.ask_text(step),
                    Style::default().add_modifier(Modifier::BOLD),
                );
                if let Step::Ask(at) = step {
                    let q = o.flow.question(*at);
                    if !q.field.is_empty() {
                        text(&mut lines, &t!("채울 곳: {field}", field = q.field), dim());
                    }
                    if !q.undecided.allowed && q.form != Form::Group {
                        text(
                            &mut lines,
                            &t!(
                                "미정으로 둘 수 없습니다: {reason}",
                                reason = q.undecided.reason
                            ),
                            dim(),
                        );
                    }
                }
                lines.push(Line::raw(""));
                let entries = o.entries();
                let multi = o.form() == Some(Form::Multi);
                let top = lines.len();
                let room = (body.height as usize).saturating_sub(top + 3).max(3);
                let off = if o.sel < room { 0 } else { o.sel + 1 - room };
                for (i, e) in entries.iter().enumerate().skip(off).take(room) {
                    let mark = if i == o.sel { ">" } else { " " };
                    if *e == Entry::Text {
                        let label = t!("{mark} 적기: ", mark = mark);
                        if i == o.sel && o.custom.is_none() {
                            input_line(&mut lines, &mut cursor, &label, &o.input);
                        } else {
                            lines.push(Line::raw(pad(&format!("{label}{}", o.input.text()), w)));
                        }
                        continue;
                    }
                    let check = match (multi, e) {
                        (true, Entry::Opt { id, .. }) => {
                            if o.picked.contains(id) {
                                "[x] "
                            } else {
                                "[ ] "
                            }
                        }
                        _ => "",
                    };
                    let first =
                        if i == 0 && !matches!(e, Entry::Undecided(_) | Entry::More(_)) && !multi {
                            t!("  (추천)")
                        } else {
                            ""
                        };
                    let t = pad(&format!("{mark} {check}{}{first}", e.label()), w);
                    lines.push(if i == o.sel {
                        Line::styled(t, sel_style())
                    } else {
                        Line::raw(t)
                    });
                    if i == o.sel
                        && let (Some(cid), Entry::Opt { id, .. }) = (&o.custom, e)
                        && cid == id
                    {
                        input_line(&mut lines, &mut cursor, t!("    적기: "), &o.input);
                    }
                }
            }
        }
    }
    if let Some(e) = &o.error {
        lines.push(Line::raw(""));
        text(&mut lines, e, Style::default().fg(Color::Red));
    }
    let h = body.height as usize;
    let skip = lines.len().saturating_sub(h);
    let skip = match cursor {
        Some((_, y)) if (y - body.y) as usize >= skip => skip,
        Some((_, y)) => (y - body.y) as usize,
        None => skip,
    };
    let shown: Vec<Line> = lines.into_iter().skip(skip).take(h).collect();
    f.render_widget(Paragraph::new(shown), body);
    if let Some((x, y)) = cursor {
        let y = y.saturating_sub(skip as u16);
        if y < body.y + body.height && x < body.x + body.width {
            f.set_cursor_position((x, y));
        }
    }
}

pub mod action;
pub mod app;
pub mod backend;
pub mod onboard;
pub mod text;
pub mod view;

#[cfg(test)]
mod tests;

use std::io;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crossterm::event::{self, Event, KeyEventKind};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use dendra_core::adapter::TurnOptions;
use dendra_core::proto::{Request, Response};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;

use action::Api;
use app::{App, PASTE_GAP};

pub enum UiError {
    NotRunning(String),
    Other(String),
}

pub enum Start {
    Auto,
    Onboard { repo: Option<String> },
    Resume(Box<crate::onboard::repo::ResumeStart>),
}

pub fn run(api: Arc<dyn Api>, options: TurnOptions, start: Start) -> Result<(), UiError> {
    match api.call(&Request::Ping) {
        Ok(Response::Pong { .. }) => {}
        Ok(r) => {
            return Err(UiError::Other(dendra_core::t!(
                "예상하지 못한 응답: {r}",
                r = format!("{r:?}")
            )));
        }
        Err(e) => return Err(UiError::Other(e)),
    }
    let first = first_screen(&*api, start)?;
    let mut app = App::new(api, options);
    match first {
        Some(o) => app.start_onboard(o),
        None => app.refresh_all(),
    }

    let mut term = Screen::enter()
        .map_err(|e| UiError::Other(dendra_core::t!("터미널을 열 수 없습니다: {e}", e = e)))?;
    let r = run_loop(&mut term.terminal, &mut app);
    drop(term);
    r.map_err(|e| UiError::Other(dendra_core::t!("화면 오류: {e}", e = e)))
}

pub fn first_screen(api: &dyn Api, start: Start) -> Result<Option<onboard::Onboard>, UiError> {
    Ok(match start {
        Start::Auto => match action::knowledge(api) {
            Ok(None) => Some(onboard::Onboard::new(spec()?, None)),
            Ok(Some(_)) => None,
            Err(e) => return Err(UiError::Other(e)),
        },
        Start::Onboard { repo } => Some(onboard::Onboard::new(spec()?, repo)),
        Start::Resume(s) => {
            let l = s
                .record
                .lang
                .as_deref()
                .and_then(dendra_core::lang::Lang::parse)
                .unwrap_or(dendra_core::lang::Lang::Ko);
            let spec = crate::onboard::spec_static_in(l).map_err(UiError::Other)?;
            Some(onboard::Onboard::resume(spec, s))
        }
    })
}

fn spec() -> Result<&'static crate::onboard::spec::Spec, UiError> {
    crate::onboard::spec_static().map_err(UiError::Other)
}

type Term = Terminal<backend::RowBackend<CrosstermBackend<io::Stdout>, io::Stdout>>;

struct Screen {
    terminal: Term,
}

impl Screen {
    fn enter() -> io::Result<Screen> {
        enable_raw_mode()?;
        if let Err(e) = execute!(io::stdout(), EnterAlternateScreen) {
            let _ = disable_raw_mode();
            return Err(e);
        }
        let terminal = match Terminal::new(backend::RowBackend::new(
            CrosstermBackend::new(io::stdout()),
            io::stdout(),
        )) {
            Ok(t) => t,
            Err(e) => {
                restore();
                return Err(e);
            }
        };
        let prev = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            restore();
            prev(info);
        }));
        Ok(Screen { terminal })
    }
}

fn restore() {
    let _ = disable_raw_mode();
    let _ = execute!(io::stdout(), LeaveAlternateScreen, crossterm::cursor::Show);
}

impl Drop for Screen {
    fn drop(&mut self) {
        restore();
    }
}

pub const POLL: Duration = Duration::from_millis(100);
pub const SETTLE: Duration = Duration::from_millis(30);
pub const HOLD_MAX: Duration = Duration::from_millis(200);
const BATCH_MAX: usize = 4096;

fn run_loop(term: &mut Term, app: &mut App) -> io::Result<()> {
    let mut src = Crossterm;
    loop {
        term.draw(|f| view::draw(f, app))?;
        if app.quit {
            return Ok(());
        }
        if read_input(&mut src, app)? {
            term.clear()?;
        }
        app.drain();
        app.tick(Instant::now());
    }
}

pub trait Source {
    fn poll(&mut self, timeout: Duration) -> io::Result<bool>;
    fn read(&mut self) -> io::Result<Event>;
    fn now(&self) -> Instant;
}

struct Crossterm;

impl Source for Crossterm {
    fn poll(&mut self, timeout: Duration) -> io::Result<bool> {
        event::poll(timeout)
    }
    fn read(&mut self) -> io::Result<Event> {
        event::read()
    }
    fn now(&self) -> Instant {
        Instant::now()
    }
}

pub fn read_input<S: Source>(src: &mut S, app: &mut App) -> io::Result<bool> {
    let start = src.now();
    let mut resized = false;
    if !app.paste_pending() {
        if !src.poll(POLL)? {
            return Ok(false);
        }
        let at = src.now();
        let mut batch = read_ready(src)?;
        if texty(&batch) == 1 {
            while batch.len() < BATCH_MAX && src.poll(SETTLE)? {
                batch.push(src.read()?);
            }
        }
        resized = has_resize(&batch);
        app.on_keys(&keys_of(batch), at);
    }
    loop {
        let t = src.now();
        if !app.paste_touch(t) {
            break;
        }
        if t.saturating_duration_since(start) >= HOLD_MAX {
            break;
        }
        if !src.poll(PASTE_GAP)? {
            app.paste_end();
            break;
        }
        let batch = read_ready(src)?;
        resized |= has_resize(&batch);
        app.on_keys(&keys_of(batch), t);
    }
    Ok(resized)
}

fn read_ready<S: Source>(src: &mut S) -> io::Result<Vec<Event>> {
    let mut batch = vec![src.read()?];
    while batch.len() < BATCH_MAX && src.poll(Duration::ZERO)? {
        batch.push(src.read()?);
    }
    Ok(batch)
}

fn has_resize(batch: &[Event]) -> bool {
    batch.iter().any(|ev| matches!(ev, Event::Resize(..)))
}

fn keys_of(batch: Vec<Event>) -> Vec<event::KeyEvent> {
    batch
        .into_iter()
        .filter_map(|ev| match ev {
            Event::Key(k) => Some(k),
            _ => None,
        })
        .collect()
}

fn texty(batch: &[Event]) -> usize {
    batch
        .iter()
        .filter(
            |ev| matches!(ev, Event::Key(k) if k.kind != KeyEventKind::Release && app::is_texty(k)),
        )
        .count()
}

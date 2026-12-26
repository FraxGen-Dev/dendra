use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::symbols::border;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Clear, Paragraph};

use dendra_core::board::{Card, STATES, State};

use super::app::{App, Dialog, OPEN_COLUMNS, SCREENS, Screen, screen_name, state_name};
use super::text::{fit, pad, width, wrap, wrap_words};
use dendra_core::t;

pub const MIN_WIDTH: u16 = 50;
pub const MIN_HEIGHT: u16 = 14;

const ASCII: border::Set = border::Set {
    top_left: "+",
    top_right: "+",
    bottom_left: "+",
    bottom_right: "+",
    vertical_left: "|",
    vertical_right: "|",
    horizontal_top: "-",
    horizontal_bottom: "-",
};

fn block(title: &str, w: u16) -> Block<'static> {
    Block::bordered()
        .border_set(ASCII)
        .title(fit(&format!(" {title} "), w.saturating_sub(4) as usize))
}

fn sel_style() -> Style {
    Style::default().add_modifier(Modifier::REVERSED)
}

fn dim() -> Style {
    Style::default().fg(Color::DarkGray)
}

pub fn draw(f: &mut Frame, app: &App) {
    let area = f.area();
    if area.width < MIN_WIDTH || area.height < MIN_HEIGHT {
        let msg = t!(
            "창이 너무 작습니다. 지금 {w}x{h}, 적어도 {min_w}x{min_h}이 필요합니다. q: 끝",
            w = area.width,
            h = area.height,
            min_w = MIN_WIDTH,
            min_h = MIN_HEIGHT
        );
        let lines: Vec<Line> = wrap_words(&msg, area.width as usize)
            .into_iter()
            .map(Line::from)
            .collect();
        f.render_widget(Paragraph::new(lines), area);
        return;
    }
    let status = wrap_words(&app.status.text, area.width as usize);
    let status_h = if app.status.text.is_empty() {
        1
    } else {
        status.len().clamp(1, 5) as u16
    };
    let [top, main, st, hints] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(5),
        Constraint::Length(status_h),
        Constraint::Length(1),
    ])
    .areas(area);

    match &app.onboard {
        Some(o) => super::onboard::draw(f, Rect::union(top, main), o),
        None => {
            tabs(f, top, app);
            match app.screen {
                Screen::Tree => tree(f, main, app),
                Screen::Board => board(f, main, app),
                Screen::Session => session(f, main, app),
                Screen::Report => report(f, main, app),
            }
        }
    }
    let style = if app.status.error {
        Style::default().fg(Color::Red)
    } else {
        Style::default()
    };
    let lines: Vec<Line> = status
        .into_iter()
        .take(status_h as usize)
        .map(|l| Line::styled(l, style))
        .collect();
    f.render_widget(Paragraph::new(lines), st);
    f.render_widget(
        Paragraph::new(Line::styled(
            fit(&hint(app), hints.width as usize),
            Style::default().fg(Color::Cyan),
        )),
        hints,
    );
    if let Some(d) = &app.dialog {
        dialog(f, main, app, d);
    }
    mend_wide(f.buffer_mut());
}

pub fn mend_wide(buf: &mut ratatui::buffer::Buffer) {
    let a = buf.area;
    for y in a.top()..a.bottom() {
        let mut x = a.left();
        while x < a.right() {
            let w = width(buf[(x, y)].symbol()) as u16;
            if w < 2 {
                x += 1;
                continue;
            }
            let fits = x + w <= a.right();
            let clear_tail = fits && (1..w).all(|i| buf[(x + i, y)].symbol() == " ");
            if !clear_tail {
                buf[(x, y)].set_symbol(" ");
                x += 1;
                continue;
            }
            x += w;
        }
    }
}

fn tabs(f: &mut Frame, area: Rect, app: &App) {
    let mut spans = vec![Span::raw(" Dendra ")];
    for (s, k, _) in SCREENS {
        let t = format!(" {k} {} ", screen_name(s));
        spans.push(if s == app.screen {
            Span::styled(t, sel_style())
        } else {
            Span::raw(t)
        });
    }
    let mut right = String::new();
    if !app.sending.is_empty() {
        let ids: Vec<String> = app.sending.keys().map(|i| i.to_string()).collect();
        right.push_str(&t!(" 보낸 턴 진행 중: 노드 {ids} ", ids = ids.join(", ")));
    }
    if app.busy() {
        right.push_str(t!(" 처리 중 "));
    }
    if app.hr_planning {
        right.push_str(t!(" 인력계획 중 "));
    } else if app.hr_stale {
        right.push_str(t!(" 인력계획 낡음(H) "));
    }
    let used: usize = spans.iter().map(|s| s.width()).sum();
    let room = (area.width as usize).saturating_sub(used);
    if room > 2 && !right.is_empty() {
        let r = fit(&right, room);
        spans.push(Span::raw(" ".repeat(room - width(&r))));
        spans.push(Span::styled(r, Style::default().fg(Color::Yellow)));
    }
    f.render_widget(Paragraph::new(Line::from(spans)), area);
}

pub fn hint(app: &App) -> String {
    if let Some(o) = &app.onboard {
        return super::onboard::hint(o);
    }
    if let Some(d) = &app.dialog {
        return match d {
            Dialog::ConfirmQuit => t!("y: 닫기(보낸 턴은 중단된다)  n/Esc: 돌아가기").into(),
            Dialog::ConfirmPasteSend => {
                t!("y/ㅛ: 보내기(모델을 부른다)  Esc나 다른 키: 계속 쓰기").into()
            }
            Dialog::ConfirmHr => t!("y/ㅛ: 다시 계획(모델을 부른다)  다른 키: 그만").into(),
            Dialog::NewCard { .. } => {
                t!("Tab/위/아래: 칸 옮기기  Enter: 다음 칸, 조건 더하기  빈 조건 칸에서 Enter: 만들기  Esc: 그만").into()
            }
            Dialog::MoveChoose { .. } => t!("위/아래: 고르기  Enter: 고르기  Esc: 그만").into(),
            Dialog::MoveFields { .. } => {
                t!("Tab/위/아래: 칸 옮기기  Enter: 다음 칸, 마지막 칸에서 옮기기  Esc: 그만").into()
            }
            Dialog::Check { .. } => {
                t!("위/아래: 고르기  Enter/Space: 체크하거나 풀기  Esc: 그만").into()
            }
        };
    }
    if app.typing {
        return t!(
            "글을 쓰고 Enter: 보내기(모델을 부른다)  Esc: 쓰기 그만  왼쪽/오른쪽/Home/End: 커서"
        )
        .into();
    }
    let common = t!("1-4/Tab: 화면  r: 새로 읽기  q: 끝");
    let own = match app.screen {
        Screen::Tree => t!("위/아래: 고르기  Enter: 세션 화면"),
        Screen::Board => {
            t!(
                "좌우/위아래: 고르기  n: 새 카드  m: 옮기기  c: 조건 체크  s: 세션 열기  z: 닫힌 카드"
            )
        }
        Screen::Session => {
            t!("i/Enter: 메시지 쓰기  x: 턴 중단  위/아래/PgUp/PgDn: 응답 넘기기  Esc: 트리")
        }
        Screen::Report => t!("위/아래/PgUp/PgDn: 넘기기"),
    };
    format!("{own}  {common}")
}

// ---------------------------------------------------------------------------------------------

pub fn node_state(app: &App, n: &dendra_core::store::Node) -> &'static str {
    if app.is_running(n.id) {
        t!("진행 중")
    } else if n.native_session_id.is_some() {
        t!("쉼")
    } else {
        t!("세션 없음")
    }
}

fn tree(f: &mut Frame, area: Rect, app: &App) {
    let [list, detail] = Layout::vertical([Constraint::Min(4), Constraint::Length(6)]).areas(area);
    let rows = app.tree_rows();
    let running = rows.iter().filter(|(_, n)| app.is_running(n.id)).count();
    let b = block(
        &t!(
            "노드 트리: {n}개, 턴 진행 중 {running}개",
            n = rows.len(),
            running = running
        ),
        list.width,
    );
    let inner = b.inner(list);
    f.render_widget(b, list);
    let w = inner.width as usize;
    let title_w = w.saturating_sub(9 + 5 + 8 + 8 + 4).max(4);
    let mut lines = vec![Line::styled(
        fit(
            &format!(
                "{} {} {} {} {}",
                pad(t!("상태"), 9),
                pad("id", 5),
                pad(t!("종류"), 8),
                pad(t!("제목"), title_w),
                pad(t!("폴더"), 8)
            ),
            w,
        ),
        dim(),
    )];
    if let Some(e) = &app.tree_error {
        for l in wrap_words(e, w) {
            lines.push(Line::styled(l, Style::default().fg(Color::Red)));
        }
    } else if rows.is_empty() {
        lines.push(Line::raw(t!(
            "노드가 없습니다. 보드(2)에서 카드를 고르고 s로 세션을 열 수 있습니다."
        )));
    }
    let h = (inner.height as usize).saturating_sub(1);
    let off = scroll_to(app.tree_sel, h);
    for (i, (depth, n)) in rows.iter().enumerate().skip(off).take(h) {
        let folder = if n.worktree.is_some() {
            "worktree"
        } else if n.cwd.is_some() {
            "cwd"
        } else {
            "-"
        };
        let title = format!("{}{}", "  ".repeat(*depth), n.title);
        let text = format!(
            "{} {:>5} {} {} {}",
            pad(node_state(app, n), 9),
            fit(&n.id.to_string(), 5),
            pad(&n.kind, 8),
            pad(&title, title_w),
            pad(folder, 8)
        );
        let mut style = Style::default();
        if app.is_running(n.id) {
            style = style.fg(Color::Yellow);
        }
        if i == app.tree_sel {
            style = style.add_modifier(Modifier::REVERSED);
        }
        lines.push(Line::styled(fit(&text, w), style));
    }
    f.render_widget(Paragraph::new(lines), inner);

    let b = block(t!("고른 노드"), detail.width);
    let inner = b.inner(detail);
    f.render_widget(b, detail);
    let w = inner.width as usize;
    let mut d = Vec::new();
    if let Some(n) = app.selected_node() {
        d.push(t!(
            "노드 {id} {kind} {title}",
            id = n.id,
            kind = n.kind,
            title = n.title
        ));
        d.push(match &n.native_session_id {
            Some(s) => t!(
                "세션 {provider} {s} ({state})",
                provider = n.provider.as_deref().unwrap_or("?"),
                s = s,
                state = node_state(app, n)
            ),
            None => t!("세션 없음").into(),
        });
        d.push(t!(
            "작업 폴더 {path}",
            path = n.cwd.as_deref().unwrap_or("-")
        ));
        let mut wt = format!("worktree {}", n.worktree.as_deref().unwrap_or("-"));
        if let Some(p) = n.parent_id {
            wt.push_str(&t!("  부모 노드 {p}", p = p));
        }
        d.push(wt);
    }
    let lines: Vec<Line> = d.iter().map(|l| Line::raw(fit(l, w))).collect();
    f.render_widget(Paragraph::new(lines), inner);
}

fn scroll_to(sel: usize, h: usize) -> usize {
    if h == 0 || sel < h { 0 } else { sel + 1 - h }
}

// ---------------------------------------------------------------------------------------------

fn scope(c: &Card) -> String {
    match (&c.service, &c.feature) {
        (Some(s), Some(f)) => format!("{s}/{f}"),
        (Some(s), None) => s.clone(),
        _ => "-".into(),
    }
}

pub fn card_lines(app: &App, c: &Card, w: usize, closed_col: bool) -> Vec<String> {
    let head = if closed_col {
        let st = c.state.map_or_else(
            || format!("?{}", c.state_text),
            |s| state_name(s).to_string(),
        );
        format!("{:03} [{st}] {}", c.number, c.title)
    } else {
        format!("{:03} {}", c.number, c.title)
    };
    let done = c.conditions.iter().filter(|x| x.checked).count();
    let mut out = vec![
        fit(&head, w),
        fit(
            &t!(
                "  {scope} 조건 {done}/{all}",
                scope = scope(c),
                done = done,
                all = c.conditions.len()
            ),
            w,
        ),
    ];
    if let Some(wait) = app.waiting_of(c) {
        out.push(fit(&t!("  기다림: {wait}", wait = wait), w));
    }
    out
}

fn board(f: &mut Frame, area: Rect, app: &App) {
    if let Some(e) = &app.board_error {
        let b = block(t!("보드"), area.width);
        let inner = b.inner(area);
        f.render_widget(b, area);
        let mut lines: Vec<Line> = wrap_words(e, inner.width as usize)
            .into_iter()
            .map(|l| Line::styled(l, Style::default().fg(Color::Red)))
            .collect();
        lines.push(Line::raw(""));
        lines.push(Line::raw(t!(
            "지식 저장소를 연결하려면: dndr connect <폴더>. r: 다시 읽기"
        )));
        f.render_widget(Paragraph::new(lines), inner);
        return;
    }
    let [cols_area, summary, detail] = Layout::vertical([
        Constraint::Min(5),
        Constraint::Length(1),
        Constraint::Length(8),
    ])
    .areas(area);
    let n = app.board_columns();
    let cols = Layout::horizontal((0..n).map(|_| Constraint::Ratio(1, n as u32))).split(cols_area);
    for (i, r) in cols.iter().enumerate() {
        let cards = app.column_cards(i);
        let name = OPEN_COLUMNS.get(i).map_or(t!("닫힘"), |s| state_name(*s));
        let mut b = block(&format!("{name} {}", cards.len()), r.width);
        if i == app.board_col {
            b = b.border_style(Style::default().fg(Color::Cyan));
        }
        let inner = b.inner(*r);
        f.render_widget(b, *r);
        let w = inner.width as usize;
        let h = inner.height as usize;
        let mut all: Vec<(String, bool)> = Vec::new();
        let mut sel_range = (0, 0);
        for (k, c) in cards.iter().enumerate() {
            let selected = i == app.board_col && k == app.board_row[i];
            let start = all.len();
            for l in card_lines(app, c, w, i == 4) {
                all.push((l, selected));
            }
            if selected {
                sel_range = (start, all.len());
            }
        }
        let off = sel_range.1.saturating_sub(h);
        let lines: Vec<Line> = all
            .into_iter()
            .skip(off)
            .take(h)
            .map(|(l, s)| {
                if s {
                    Line::styled(pad(&l, w), sel_style())
                } else {
                    Line::raw(l)
                }
            })
            .collect();
        f.render_widget(Paragraph::new(lines), inner);
    }

    let count = |s: State| app.cards.iter().filter(|c| c.state == Some(s)).count();
    let unknown = app.cards.iter().filter(|c| c.state.is_none()).count();
    let mut sum = t!(
        "닫힌 카드: 완료 {done}, 취소 {canceled}, 종료 {ended}",
        done = count(State::Done),
        canceled = count(State::Cancelled),
        ended = count(State::Ended)
    );
    if unknown > 0 {
        sum.push_str(&t!(", 상태 모름 {unknown}", unknown = unknown));
    }
    sum.push_str(if app.show_closed {
        t!(" (z: 접기)")
    } else {
        t!(" (z: 펼치기)")
    });
    if !app.problems.is_empty() {
        sum.push_str(&t!(
            "  카드 파일 문제 {n}개(4: 보고)",
            n = app.problems.len()
        ));
    }
    if !app.board_loaded {
        sum = t!("카드를 읽는 중입니다.").into();
    }
    f.render_widget(
        Paragraph::new(Line::styled(fit(&sum, summary.width as usize), dim())),
        summary,
    );

    let b = block(t!("고른 카드"), detail.width);
    let inner = b.inner(detail);
    f.render_widget(b, detail);
    let w = inner.width as usize;
    let mut d: Vec<String> = Vec::new();
    if let Some(c) = app.selected_card() {
        d.push(t!(
            "카드 {no} {title}",
            no = format!("{:03}", c.number),
            title = c.title
        ));
        let state = c.state.map_or_else(
            || t!("알 수 없음({text})", text = c.state_text),
            |s| state_name(s).to_string(),
        );
        d.push(t!(
            "상태 {state}  서비스 {scope}  요청자 {requester}  역할 {role}",
            state = state,
            scope = scope(c),
            requester = c.requester.as_deref().unwrap_or("-"),
            role = c.role.as_deref().unwrap_or("-")
        ));
        d.push(t!(
            "노드 {node}  작업한 쪽 {workers}",
            node = c.node_id.map_or_else(|| "-".to_string(), |n| n.to_string()),
            workers = if c.workers.is_empty() {
                "-".to_string()
            } else {
                c.workers
                    .iter()
                    .map(|w| dendra_core::board::shown_label(w))
                    .collect::<Vec<_>>()
                    .join(", ")
            }
        ));
        if let Some(wait) = app.waiting_of(c) {
            d.push(t!("기다림: {wait}", wait = wait));
        }
        let done = c.conditions.iter().filter(|x| x.checked).count();
        d.push(t!(
            "완료 조건 {done}/{all}:",
            done = done,
            all = c.conditions.len()
        ));
        for (k, x) in c.conditions.iter().enumerate() {
            d.push(format!(
                "  {}. [{}] {}",
                k + 1,
                if x.checked { "x" } else { " " },
                x.text
            ));
        }
    } else if app.board_loaded {
        d.push(t!("고른 카드가 없습니다. n: 새 카드").into());
    }
    let lines: Vec<Line> = d.iter().map(|l| Line::raw(fit(l, w))).collect();
    f.render_widget(Paragraph::new(lines), inner);
}

// ---------------------------------------------------------------------------------------------

fn short_time(t: &str) -> String {
    dendra_core::clock::local_short(t)
}

pub fn ledger_line(e: &dendra_core::store::LedgerEntry) -> String {
    let secs = e.duration_ms.unwrap_or(e.wall_ms) as f64 / 1000.0;
    let tokens = e.usage.map_or_else(
        || t!("토큰 -").to_string(),
        |u| t!("토큰 {n}", n = u.total()),
    );
    t!(
        "대장 {id}: {outcome}{error}, {secs}초, {tokens}{cost}, 파일 {files}개, 요청자 {requester}",
        id = e.id,
        outcome = e.outcome,
        error = if e.is_error { t!("(오류)") } else { "" },
        secs = format!("{secs:.1}"),
        tokens = tokens,
        cost = match e.cost_usd {
            Some(c) => format!(", ${c:.4}"),
            None if e.turn_id.is_some() => t!(", 비용 알 수 없음").into(),
            None => String::new(),
        },
        files = e.files.len(),
        requester = e.requester
    )
}

fn session(f: &mut Frame, area: Rect, app: &App) {
    let Some(node_id) = app.session_node else {
        let b = block(t!("세션"), area.width);
        let inner = b.inner(area);
        f.render_widget(b, area);
        f.render_widget(
            Paragraph::new(t!("노드를 고르지 않았습니다. 1(트리)에서 노드를 고르고 Enter, 또는 2(보드)에서 카드를 고르고 s.")),
            inner,
        );
        return;
    };
    let turns_n = app
        .session
        .as_ref()
        .map_or(0, |s| s.info.turns.len())
        .clamp(1, 6) as u16;
    let [head, turns, resp, ledger, input] = Layout::vertical([
        Constraint::Length(5),
        Constraint::Length(turns_n + 2),
        Constraint::Min(3),
        Constraint::Length(1),
        Constraint::Length(3),
    ])
    .areas(area);

    let b = block(&t!("세션: 노드 {node}", node = node_id), head.width);
    let inner = b.inner(head);
    f.render_widget(b, head);
    let w = inner.width as usize;
    let mut h: Vec<Line> = Vec::new();
    match (&app.session, &app.session_error) {
        (_, Some(e)) => {
            for l in wrap_words(e, w).into_iter().take(3) {
                h.push(Line::styled(l, Style::default().fg(Color::Red)));
            }
        }
        (Some(s), None) => {
            let n = &s.info.node;
            h.push(Line::raw(fit(
                &format!("{} {} {}", n.id, n.kind, n.title),
                w,
            )));
            let (state, style) = match (s.info.running_pid, app.sending.contains_key(&n.id)) {
                (Some(pid), _) => (
                    t!("상태: 턴 진행 중 (pid {pid})", pid = pid),
                    Style::default().fg(Color::Yellow),
                ),
                (None, true) => (
                    t!("상태: 보내는 중 (에이전트를 띄우는 중)").to_string(),
                    Style::default().fg(Color::Yellow),
                ),
                (None, false) if n.native_session_id.is_none() => (
                    t!("상태: 세션 없음 (카드에서 s로 열거나 dndr session start)").to_string(),
                    dim(),
                ),
                (None, false) => (
                    t!("상태: 쉬는 중 (프로세스 없음)").to_string(),
                    Style::default(),
                ),
            };
            h.push(Line::styled(fit(&state, w), style));
            let folder = match (&n.worktree, &n.cwd) {
                (Some(wt), _) => t!("작업 폴더(worktree) {path}", path = wt),
                (None, Some(c)) => t!("작업 폴더 {path}", path = c),
                _ => t!("작업 폴더 {path}", path = "-"),
            };
            h.push(Line::raw(fit(&folder, w)));
        }
        (None, None) => h.push(Line::raw(t!("읽는 중입니다."))),
    }
    f.render_widget(Paragraph::new(h), inner);

    let all_turns = app.session.as_ref().map_or(0, |s| s.info.turns.len());
    let b = block(
        &t!("턴 {n}개 (시각은 이 PC 기준)", n = all_turns),
        turns.width,
    );
    let inner = b.inner(turns);
    f.render_widget(b, turns);
    let w = inner.width as usize;
    let mut t: Vec<Line> = Vec::new();
    if let Some(s) = &app.session {
        let k = inner.height as usize;
        let skip = s.info.turns.len().saturating_sub(k);
        for turn in s.info.turns.iter().skip(skip) {
            let preview = s
                .info
                .messages
                .iter()
                .find(|m| m.turn_id == turn.id)
                .map(|m| m.preview.as_str())
                .unwrap_or("");
            let line = t!(
                "턴 {id} {time} {outcome}{cost}  {preview}",
                id = turn.id,
                time = short_time(&turn.started_at),
                outcome = turn.outcome.as_deref().unwrap_or(t!("진행 중")),
                cost = turn
                    .cost_usd
                    .map(|c| format!(" ${c:.4}"))
                    .unwrap_or_default(),
                preview = preview
            );
            let style = if turn.outcome.is_none() {
                Style::default().fg(Color::Yellow)
            } else if turn.is_error == Some(true) {
                Style::default().fg(Color::Red)
            } else {
                Style::default()
            };
            t.push(Line::styled(fit(&line, w), style));
        }
        if s.info.turns.is_empty() {
            t.push(Line::styled(t!("아직 턴이 없습니다."), dim()));
        }
    }
    f.render_widget(Paragraph::new(t), inner);

    let last = app.session.as_ref().and_then(|s| s.last.as_ref());
    let title = match last {
        Some(e) => t!(
            "마지막 응답 (대장 {id}, 턴 {turn})",
            id = e.id,
            turn = e.turn_id.map_or("-".into(), |t| t.to_string())
        ),
        None => t!("마지막 응답").into(),
    };
    let b = block(&title, resp.width);
    let inner = b.inner(resp);
    f.render_widget(b, resp);
    let w = inner.width as usize;
    let body = match last {
        Some(e) if !e.result_text.is_empty() => wrap(&e.result_text, w),
        Some(_) => vec![t!("(응답 문장 없음)").to_string()],
        None => vec![t!("이 노드에서 보낸 요청이 대장에 없습니다.").to_string()],
    };
    let h = inner.height as usize;
    let max_off = body.len().saturating_sub(h);
    let off = app.response_scroll.min(max_off);
    let lines: Vec<Line> = body.into_iter().skip(off).take(h).map(Line::from).collect();
    f.render_widget(Paragraph::new(lines), inner);

    let l = match last {
        Some(e) => ledger_line(e),
        None => t!("대장: 아직 없음").into(),
    };
    f.render_widget(
        Paragraph::new(Line::styled(fit(&l, ledger.width as usize), dim())),
        ledger,
    );

    let title = if app.typing {
        t!("메시지 (Enter: 보내기, Esc: 그만)")
    } else {
        t!("메시지 (i: 쓰기)")
    };
    let mut b = block(title, input.width);
    if app.typing {
        b = b.border_style(Style::default().fg(Color::Cyan));
    }
    let inner = b.inner(input);
    f.render_widget(b, input);
    let (text, cx) = app.message.view(inner.width as usize);
    f.render_widget(Paragraph::new(Line::raw(text)), inner);
    if app.typing {
        f.set_cursor_position((inner.x + cx as u16, inner.y));
    }
}

// ---------------------------------------------------------------------------------------------

fn report(f: &mut Frame, area: Rect, app: &App) {
    let b = block(
        t!("진척 보고 (카드 파일과 작업 대장에서 셈, 모델 호출 없음)"),
        area.width,
    );
    let inner = b.inner(area);
    f.render_widget(b, area);
    let w = inner.width as usize;
    let (body, style) = match &app.report {
        Some(Ok(r)) => (wrap(&r.to_text(), w), Style::default()),
        Some(Err(e)) => (wrap_words(e, w), Style::default().fg(Color::Red)),
        None => (vec![t!("읽는 중입니다.").to_string()], dim()),
    };
    let h = inner.height as usize;
    let off = app.report_scroll.min(body.len().saturating_sub(h));
    let lines: Vec<Line> = body
        .into_iter()
        .skip(off)
        .take(h)
        .map(|l| Line::styled(l, style))
        .collect();
    f.render_widget(Paragraph::new(lines), inner);
}

// ---------------------------------------------------------------------------------------------

fn popup(area: Rect, w: u16, h: u16) -> Rect {
    let w = w.min(area.width.saturating_sub(2));
    let h = h.min(area.height);
    Rect::new(
        area.x + (area.width - w) / 2,
        area.y + (area.height - h) / 2,
        w,
        h,
    )
}

fn ask(f: &mut Frame, area: Rect, title: &str, msg: &str, h: u16) {
    let r = popup(area, 64, h);
    f.render_widget(Clear, r);
    let b = block(title, r.width);
    let inner = b.inner(r);
    f.render_widget(b, r);
    let lines: Vec<Line> = wrap_words(msg, inner.width as usize)
        .into_iter()
        .map(Line::from)
        .collect();
    f.render_widget(Paragraph::new(lines), inner);
}

fn dialog(f: &mut Frame, area: Rect, app: &App, d: &Dialog) {
    let _ = app;
    match d {
        Dialog::ConfirmQuit => {
            let mut ids: Vec<String> = app
                .sending
                .keys()
                .map(|i| t!("노드 {node}", node = i))
                .collect();
            if app.hr_planning {
                ids.push(t!("두리와 함께 인력계획 세우기").into());
            }
            let msg = t!(
                "보낸 메시지의 턴이 진행 중입니다({ids}). 화면을 닫으면 그 send의 연결이 끊겨 데몬이 턴을 중단합니다. 데몬과 다른 세션은 그대로입니다. 닫을까요? y/n",
                ids = ids.join(", ")
            );
            ask(f, area, t!("화면 닫기"), &msg, 8);
        }
        Dialog::ConfirmPasteSend => {
            let msg = t!(
                "붙여 넣은 글이 들어 있습니다({n}자). 보내려면 y(한글 모드는 ㅛ), 계속 쓰려면 Esc.",
                n = app.message.text().chars().count()
            );
            ask(f, area, t!("붙여 넣은 글 보내기"), &msg, 6);
        }
        Dialog::ConfirmHr => ask(
            f,
            area,
            t!("인력계획"),
            t!(
                "두리의 세션을 열어 인력계획을 다시 합니다. 모델을 부릅니다. 반영은 위임 수준을 따릅니다. 할까요? y/n"
            ),
            6,
        ),
        Dialog::NewCard {
            fields,
            focus,
            conditions,
        } => {
            let h = 2 + 6 + 1 + conditions.len().min(6) as u16;
            let r = popup(area, 72, h);
            f.render_widget(Clear, r);
            let b = block(t!("새 카드"), r.width);
            let inner = b.inner(r);
            f.render_widget(b, r);
            let w = inner.width as usize;
            let mut lines = Vec::new();
            let mut cursor = None;
            for (i, fl) in fields.iter().enumerate() {
                lines.push(Line::styled(fit(fl.label, w), dim()));
                let (t, cx) = fl.input.view(w.saturating_sub(2));
                if i == *focus {
                    cursor = Some((inner.x + 2 + cx as u16, inner.y + lines.len() as u16));
                    lines.push(Line::styled(pad(&format!("> {t}"), w), sel_style()));
                } else {
                    lines.push(Line::raw(format!("  {t}")));
                }
            }
            lines.push(Line::raw(fit(
                &t!("더한 완료 조건 {n}개", n = conditions.len()),
                w,
            )));
            let skip = conditions.len().saturating_sub(6);
            for (i, c) in conditions.iter().enumerate().skip(skip) {
                lines.push(Line::raw(fit(&format!("  {}. {c}", i + 1), w)));
            }
            f.render_widget(Paragraph::new(lines), inner);
            if let Some(p) = cursor
                && p.1 < inner.y + inner.height
            {
                f.set_cursor_position(p);
            }
        }
        Dialog::MoveChoose { card, sel } => {
            let r = popup(area, 64, STATES.len() as u16 + 4);
            f.render_widget(Clear, r);
            let now = card.state.map_or("?", state_name);
            let b = block(
                &t!(
                    "카드 {no} 옮기기 (지금 {now})",
                    no = format!("{:03}", card.number),
                    now = now
                ),
                r.width,
            );
            let inner = b.inner(r);
            f.render_widget(b, r);
            let w = inner.width as usize;
            let next = card.state.map(|s| s.next()).unwrap_or(&[]);
            let mut lines = vec![Line::styled(
                fit(
                    t!("흐름 규칙은 데몬이 본다. 거절되면 이유가 그대로 아래에 나온다."),
                    w,
                ),
                dim(),
            )];
            for (i, s) in STATES.iter().enumerate() {
                let note = if next.contains(s) {
                    t!("바로 갈 수 있음")
                } else {
                    t!("바로 갈 수 없음")
                };
                let text = pad(
                    &format!(
                        "{} {}  ({note})",
                        if i == *sel { ">" } else { " " },
                        state_name(*s)
                    ),
                    w,
                );
                lines.push(if i == *sel {
                    Line::styled(text, sel_style())
                } else if next.contains(s) {
                    Line::raw(text)
                } else {
                    Line::styled(text, dim())
                });
            }
            f.render_widget(Paragraph::new(lines), inner);
        }
        Dialog::MoveFields {
            card,
            to,
            fields,
            focus,
        } => {
            let r = popup(area, 72, 2 + 1 + 2 * fields.len() as u16);
            f.render_widget(Clear, r);
            let now = card.state.map_or("?", state_name);
            let b = block(
                &format!(
                    "{} {:03}: {now} -> {}",
                    t!("카드"),
                    card.number,
                    state_name(*to)
                ),
                r.width,
            );
            let inner = b.inner(r);
            f.render_widget(b, r);
            let w = inner.width as usize;
            let mut lines = vec![Line::styled(
                fit(&format!("{:03} {}", card.number, card.title), w),
                dim(),
            )];
            let mut cursor = None;
            for (i, (_, fl)) in fields.iter().enumerate() {
                lines.push(Line::styled(fit(fl.label, w), dim()));
                let (t, cx) = fl.input.view(w.saturating_sub(2));
                if i == *focus {
                    cursor = Some((inner.x + 2 + cx as u16, inner.y + lines.len() as u16));
                    lines.push(Line::styled(pad(&format!("> {t}"), w), sel_style()));
                } else {
                    lines.push(Line::raw(format!("  {t}")));
                }
            }
            f.render_widget(Paragraph::new(lines), inner);
            if let Some(p) = cursor
                && p.1 < inner.y + inner.height
            {
                f.set_cursor_position(p);
            }
        }
        Dialog::Check { card, sel } => {
            let r = popup(area, 72, card.conditions.len().min(12) as u16 + 2);
            f.render_widget(Clear, r);
            let b = block(
                &t!("카드 {no} 완료 조건", no = format!("{:03}", card.number)),
                r.width,
            );
            let inner = b.inner(r);
            f.render_widget(b, r);
            let w = inner.width as usize;
            let h = inner.height as usize;
            let off = scroll_to(*sel, h);
            let lines: Vec<Line> = card
                .conditions
                .iter()
                .enumerate()
                .skip(off)
                .take(h)
                .map(|(i, c)| {
                    let t = pad(
                        &format!(
                            "{}. [{}] {}",
                            i + 1,
                            if c.checked { "x" } else { " " },
                            c.text
                        ),
                        w,
                    );
                    if i == *sel {
                        Line::styled(t, sel_style())
                    } else {
                        Line::raw(t)
                    }
                })
                .collect();
            f.render_widget(Paragraph::new(lines), inner);
        }
    }
}

use std::collections::BTreeSet;
use std::io::{self, Write};

use crossterm::cursor::MoveTo;
use crossterm::queue;
use crossterm::style::ResetColor;
use crossterm::terminal::{Clear, ClearType as CtClear};
use ratatui::backend::{Backend, ClearType, WindowSize};
use ratatui::buffer::{Buffer, Cell};
use ratatui::layout::{Position, Rect, Size};

use super::text::width;

fn io_err<E: Into<Box<dyn std::error::Error + Send + Sync>>>(e: E) -> io::Error {
    io::Error::other(e)
}

pub struct RowBackend<B, W> {
    inner: B,
    ctl: W,
    shadow: Buffer,
    blank: Cell,
}

impl<B: Backend, W: Write> RowBackend<B, W>
where
    B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    pub fn new(inner: B, ctl: W) -> Self {
        RowBackend {
            inner,
            ctl,
            shadow: Buffer::empty(Rect::ZERO),
            blank: Cell::EMPTY,
        }
    }

    pub fn inner(&self) -> &B {
        &self.inner
    }

    fn fresh_shadow(&mut self) -> io::Result<()> {
        let s = self.inner.size().map_err(io_err)?;
        self.shadow = Buffer::empty(Rect::new(0, 0, s.width, s.height));
        Ok(())
    }
}

impl<B: Backend, W: Write> Backend for RowBackend<B, W>
where
    B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    type Error = io::Error;

    fn draw<'a, I>(&mut self, content: I) -> io::Result<()>
    where
        I: Iterator<Item = (u16, u16, &'a Cell)>,
    {
        let now = self.inner.size().map_err(io_err)?;
        if self.shadow.area.width != now.width || self.shadow.area.height != now.height {
            self.fresh_shadow()?;
        }
        let area = self.shadow.area;
        let mut rows = BTreeSet::new();
        for (x, y, cell) in content {
            if x >= area.width || y >= area.height {
                continue;
            }
            self.shadow[(x, y)] = cell.clone();
            let w = width(cell.symbol()) as u16;
            for i in 1..w {
                if x + i < area.width {
                    self.shadow[(x + i, y)].reset();
                }
            }
            rows.insert(y);
        }
        let RowBackend {
            inner,
            ctl,
            shadow,
            blank,
        } = self;
        for y in rows {
            queue!(ctl, ResetColor, MoveTo(0, y), Clear(CtClear::CurrentLine))?;
            let w = area.width;
            let mut cells = Vec::with_capacity(w as usize);
            let mut x = 0;
            while x < w {
                let c = &shadow[(x, y)];
                let cw = (width(c.symbol()) as u16).max(1);
                cells.push((x, y, if x + cw > w { &*blank } else { c }));
                x += cw;
            }
            inner.draw(cells.into_iter()).map_err(io_err)?;
        }
        Ok(())
    }

    fn hide_cursor(&mut self) -> io::Result<()> {
        self.inner.hide_cursor().map_err(io_err)
    }

    fn show_cursor(&mut self) -> io::Result<()> {
        self.inner.show_cursor().map_err(io_err)
    }

    fn get_cursor_position(&mut self) -> io::Result<Position> {
        self.inner.get_cursor_position().map_err(io_err)
    }

    fn set_cursor_position<P: Into<Position>>(&mut self, position: P) -> io::Result<()> {
        self.inner.set_cursor_position(position).map_err(io_err)
    }

    fn clear(&mut self) -> io::Result<()> {
        self.inner.clear().map_err(io_err)?;
        self.fresh_shadow()
    }

    fn clear_region(&mut self, clear_type: ClearType) -> io::Result<()> {
        self.inner.clear_region(clear_type).map_err(io_err)?;
        self.fresh_shadow()
    }

    fn size(&self) -> io::Result<Size> {
        self.inner.size().map_err(io_err)
    }

    fn window_size(&mut self) -> io::Result<WindowSize> {
        self.inner.window_size().map_err(io_err)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.ctl.flush()?;
        self.inner.flush().map_err(io_err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::widgets::Paragraph;

    #[test]
    fn 바뀐_칸이_있는_줄은_지우고_처음부터_다시_쓴다() {
        let mut ctl = Vec::new();
        {
            let back = RowBackend::new(TestBackend::new(12, 3), &mut ctl);
            let mut term = Terminal::new(back).unwrap();
            term.draw(|f| f.render_widget(Paragraph::new("상태 대기\n둘째 줄"), f.area()))
                .unwrap();
            term.draw(|f| f.render_widget(Paragraph::new(" 상태 진행\n둘째 줄"), f.area()))
                .unwrap();
            let got: Vec<String> = (0..3)
                .map(|y| {
                    let buf = term.backend().inner().buffer();
                    let mut s = String::new();
                    let mut x = 0;
                    while x < 12 {
                        let sym = buf[(x, y)].symbol();
                        s.push_str(sym);
                        x += width(sym).max(1) as u16;
                    }
                    s
                })
                .collect();
            assert_eq!(got[0].trim_end(), " 상태 진행");
            assert_eq!(got[1].trim_end(), "둘째 줄");
        }
        let out = String::from_utf8(ctl).unwrap();
        let clears = out.matches("\x1b[2K").count();
        assert!(clears >= 1, "{out:?}");
        let last = out.rfind("\x1b[1;1H").expect("첫 줄로 옮기기");
        assert_eq!(out[last..].matches("\x1b[2K").count(), 1, "{out:?}");
    }
}

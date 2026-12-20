use std::future::Future;
use std::pin::Pin;

use console::measure_text_width;
use ratatui::Frame;
use ratatui::buffer::Buffer;
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Paragraph};
use snob_engine::api::CancelToken;

use crate::ui::browser::input::{self, Stopped, watching_cancel_keys};
use crate::ui::tui::{self, Tui};

pub struct Busy {
    text: String,
    under: Buffer,
    colors: bool,
}

impl Busy {
    pub fn begin(
        tui: &mut Tui,
        text: impl Into<String>,
        under: impl FnOnce(&mut Frame<'_>),
    ) -> std::io::Result<Self> {
        let mut kept = Buffer::default();
        tui.terminal.draw(|frame| {
            under(frame);
            kept = frame.buffer_mut().clone();
        })?;
        Ok(Self::over(text, kept, tui::colors_enabled()))
    }

    fn over(text: impl Into<String>, under: Buffer, colors: bool) -> Self {
        Self {
            text: text.into(),
            under,
            colors,
        }
    }

    pub fn run<'a, T: 'a>(
        self,
        tui: &'a mut Tui,
        cancel: &'a CancelToken,
        work: impl Future<Output = T> + 'a,
    ) -> Pin<Box<dyn Future<Output = (T, Stopped)> + 'a>> {
        Box::pin(async move {
            let waited = async {
                tokio::pin!(work);
                let mut turn = 0usize;
                let mut wait = input::TICK;
                loop {
                    tokio::select! {
                        biased;
                        out = &mut work => break out,
                        () = tokio::time::sleep(wait) => {
                            let _ = tui.terminal.draw(|frame| self.draw(frame, turn));
                            turn = turn.wrapping_add(1);
                            wait = input::tick();
                        }
                    }
                }
            };
            watching_cancel_keys(cancel, waited).await
        })
    }

    fn draw(&self, frame: &mut Frame<'_>, turn: usize) {
        let buffer = frame.buffer_mut();
        if buffer.area == self.under.area {
            buffer.content.clone_from(&self.under.content);
        }
        modal(frame, &self.text, turn, self.colors);
    }
}

fn spinner(turn: usize) -> char {
    let frames = crate::progress::tick_chars(crate::progress::rich_glyphs());
    let turning = frames.chars().count().saturating_sub(1).max(1);
    frames.chars().nth(turn % turning).unwrap_or(' ')
}

pub fn modal(frame: &mut Frame<'_>, text: &str, turn: usize, colors: bool) {
    let dim = tui::paint(colors, tui::DIM);
    tui::veil(frame, colors);
    let turning = format!("{} ", spinner(turn));
    let width = (measure_text_width(&turning) as u16 + measure_text_width(text) as u16 + 8)
        .max(34)
        .min(frame.area().width);
    let area = tui::modal_area(frame.area(), width, 5);
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(dim)
        .padding(tui::card_padding())
        .title_bottom(Line::from(Span::styled(" q or ctrl+c cancels ", dim)).centered());
    let inner = tui::open_modal(frame, area, block);
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled(turning, tui::paint(colors, tui::accent_bold())),
            Span::styled(text.to_string(), tui::paint(colors, tui::BOLD)),
        ])),
        inner,
    );
}

#[cfg(test)]
mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;

    use super::*;

    fn screen(terminal: &Terminal<TestBackend>) -> String {
        let height = terminal.backend().buffer().area.height;
        (0..height)
            .map(|y| tui::row_text(terminal, y) + "\n")
            .collect()
    }

    fn kept(width: u16, height: u16, text: &str) -> Buffer {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        let mut kept = Buffer::default();
        terminal
            .draw(|frame| {
                frame.render_widget(Paragraph::new(text), frame.area());
                kept = frame.buffer_mut().clone();
            })
            .unwrap();
        kept
    }

    #[test]
    fn the_busy_box_names_what_is_going_on_and_how_to_stop_it() {
        let mut terminal = Terminal::new(TestBackend::new(70, 14)).unwrap();
        terminal
            .draw(|frame| modal(frame, "Opening story 3", 0, false))
            .unwrap();
        let screen = screen(&terminal);
        assert!(screen.contains("Opening story 3"), "{screen}");
        assert!(screen.contains("q or ctrl+c cancels"), "{screen}");
    }

    #[test]
    fn the_busy_box_is_drawn_over_the_view_it_found() {
        let busy = Busy::over("Reading @anna", kept(70, 14, "Followers of @me"), false);
        let mut terminal = Terminal::new(TestBackend::new(70, 14)).unwrap();
        terminal.draw(|frame| busy.draw(frame, 0)).unwrap();
        let screen = screen(&terminal);
        assert!(screen.starts_with("Followers of @me"), "{screen}");
        assert!(screen.contains("Reading @anna"), "{screen}");
    }

    #[test]
    fn a_resize_during_a_wait_draws_the_box_alone() {
        let busy = Busy::over("Reading @anna", kept(70, 14, "Followers of @me"), false);
        let mut terminal = Terminal::new(TestBackend::new(50, 10)).unwrap();
        terminal.draw(|frame| busy.draw(frame, 0)).unwrap();
        let screen = screen(&terminal);
        assert!(!screen.contains("Followers of @me"), "{screen}");
        assert!(screen.contains("Reading @anna"), "{screen}");
    }

    #[test]
    fn the_spinner_turns_and_never_shows_its_finished_frame() {
        let frames = crate::progress::tick_chars(crate::progress::rich_glyphs());
        let finished = frames.chars().last().unwrap();
        let turning = frames.chars().count() - 1;
        assert_ne!(spinner(0), spinner(1));
        assert_eq!(spinner(0), spinner(turning));
        for turn in 0..turning * 2 {
            assert_ne!(spinner(turn), finished, "turn {turn}");
        }
    }
}

use anyhow::Result;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Cell, Padding, Paragraph, Row, TableState};
use snob_core::model::printable;
use snob_core::outcome::Outcome;
use snob_engine::actions::media::Kind;
use snob_engine::actions::posts::{self, Comments, Grid, Opened, Post};
use snob_engine::local::paths::AppPaths;
use snob_engine::session::app::{Acting, Viewer};

use crate::commands::post::{MORE_NOT_SHOWN, comment_line};
use crate::commands::posts::{about, headline_cell, size_of};

use crate::ui::browser::busy::Busy;
use crate::ui::browser::input::{self, Action, Raw, page};
use crate::ui::browser::scratch::Scratch;
use crate::ui::help;
use crate::ui::preview;
use crate::ui::tui::{self, Tui};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Key {
    Shared(Action),
    Previous,
    Next,
    Open,
    SaveOne,
    SaveAll,
    Comments,
    MoreComments,
    Replies,
    About,
    Back,
}

fn key_of(key: KeyEvent) -> Key {
    let plain = !key.modifiers.contains(KeyModifiers::CONTROL)
        && !key.modifiers.contains(KeyModifiers::ALT);
    if !plain {
        return Key::Shared(input::action_of(key));
    }
    match key.code {
        KeyCode::Left | KeyCode::Char('h') => Key::Previous,
        KeyCode::Right | KeyCode::Char('l') => Key::Next,
        KeyCode::Enter | KeyCode::Char('o') => Key::Open,
        KeyCode::Char('d') => Key::SaveOne,
        KeyCode::Char('D') => Key::SaveAll,
        KeyCode::Char('c') => Key::Comments,
        KeyCode::Char('n') => Key::MoreComments,
        KeyCode::Char('r') => Key::Replies,
        KeyCode::Char(' ') => Key::About,
        KeyCode::Esc | KeyCode::Backspace => Key::Back,
        _ => Key::Shared(input::action_of(key)),
    }
}

const GRID_KEYS: &[help::Key] = &[
    help::MOVE,
    help::PAGE,
    help::ENDS,
    help::key("enter o → l", "open the post", KeyCode::Enter),
    help::key("d", "save every item of the post here", KeyCode::Char('d')),
    help::key("space", "all the post says, in a box", KeyCode::Char(' ')),
    help::key("w", "open the post on the web", KeyCode::Char('w')),
    help::key(
        "esc backspace",
        "leave, or back where it came from",
        KeyCode::Esc,
    ),
    help::REDRAW,
    help::QUIT,
    help::STOP,
];

const POST_KEYS: &[help::Key] = &[
    help::key("← → h l", "the item before, the item after", KeyCode::Right),
    help::key("↑ ↓ j k", "the same, or scroll the comments", KeyCode::Down),
    help::key(
        "pgup pgdn g G",
        "the comments a page, or to an end",
        KeyCode::PageDown,
    ),
    help::key(
        "enter o",
        "open the item in the system viewer",
        KeyCode::Enter,
    ),
    help::key("d", "save the item here", KeyCode::Char('d')),
    help::key("D", "save every item of the post here", KeyCode::Char('D')),
    help::key("c", "show or hide the comments", KeyCode::Char('c')),
    help::key("n", "read more comments", KeyCode::Char('n')),
    help::key(
        "r",
        "read the replies of the topmost comment on screen with more",
        KeyCode::Char('r'),
    ),
    help::key("w", "open the post on the web", KeyCode::Char('w')),
    help::key("esc backspace", "back to the grid, or leave", KeyCode::Esc),
    help::REDRAW,
    help::QUIT,
    help::STOP,
];

struct Detail {
    post: Post,
    comments: Option<Comments>,
    showing_comments: bool,
    item: usize,
    scroll: usize,
    opened: Opened,
}

impl Detail {
    fn new(post: Post, comments: Option<Comments>) -> Self {
        let opened = vec![None; post.items.len()];
        Self {
            post,
            comments,
            showing_comments: false,
            item: 0,
            scroll: 0,
            opened,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Level {
    Grid,
    Post(usize),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum First {
    Open(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ended {
    Leave(Outcome),
    Back,
}

#[derive(Debug, Default)]
struct Seen {
    page_rows: usize,
    text_width: usize,
    beside: bool,
}

pub async fn browse_grid(
    app: &Acting,
    grid: Grid,
    start: Option<usize>,
    paths: &AppPaths,
) -> Result<Outcome> {
    let mut session = Session::at_a_grid(app, grid, false);
    session.selected = start.unwrap_or(0);
    session.first = start.map(First::Open);
    session.run(app.viewer(), paths).await
}

pub async fn browse_post(
    app: &Acting,
    post: Post,
    comments: Result<Comments>,
    paths: &AppPaths,
) -> Result<Outcome> {
    let (comments, note) = match comments {
        Ok(comments) => (Some(comments), String::new()),
        Err(e) => (None, format!("Could not read the comments: {e:#}")),
    };
    let session = Session {
        app,
        grid: None,
        details: vec![Some(Detail::new(post, comments))],
        level: Level::Post(0),
        selected: 0,
        note,
        receipts: Vec::new(),
        lent: false,
        first: None,
        gallery: preview::Gallery::new(),
        pictures: preview::Gallery::draws(),
    };
    session.run(app.viewer(), paths).await
}

pub(crate) async fn browse_grid_in(
    tui: &mut Tui,
    scratch: &Scratch,
    app: &Acting,
    grid: Grid,
    receipts: &mut Vec<String>,
) -> Result<Option<Outcome>> {
    let mut session = Session::at_a_grid(app, grid, true);
    let ended = session.run_in(tui, scratch, app.viewer()).await;
    receipts.append(&mut session.receipts);
    Ok(match ended? {
        Ended::Back => None,
        Ended::Leave(code) => Some(code),
    })
}

struct Session<'a> {
    app: &'a Acting,
    grid: Option<Grid>,
    details: Vec<Option<Detail>>,
    level: Level,
    selected: usize,
    note: String,
    receipts: Vec<String>,
    lent: bool,
    first: Option<First>,
    gallery: preview::Gallery<'a>,
    pictures: bool,
}

impl<'a> Session<'a> {
    fn at_a_grid(app: &'a Acting, grid: Grid, lent: bool) -> Self {
        let details = grid.posts.iter().map(|_| None).collect();
        Self {
            app,
            grid: Some(grid),
            details,
            level: Level::Grid,
            selected: 0,
            note: String::new(),
            receipts: Vec::new(),
            lent,
            first: None,
            gallery: preview::Gallery::new(),
            pictures: preview::Gallery::draws(),
        }
    }

    fn thumb(&self) -> Option<&str> {
        self.item_under_the_cursor()?.thumb.as_deref()
    }

    fn item_under_the_cursor(&self) -> Option<&posts::Item> {
        match self.level {
            Level::Grid => self.grid.as_ref()?.posts.get(self.selected)?.items.first(),
            Level::Post(index) => {
                let detail = self.detail(index)?;
                detail.post.items.get(detail.item)
            }
        }
    }

    fn beside(&self) -> preview::Beside<'_> {
        preview::Beside {
            on: self.pictures,
            picture: self.thumb().and_then(|address| self.gallery.get(address)),
            cover: self
                .item_under_the_cursor()
                .is_some_and(|item| item.kind == Kind::Video),
        }
    }

    async fn run(mut self, viewer: &Viewer, paths: &AppPaths) -> Result<Outcome> {
        let scratch = Scratch::open(paths)?;
        let mut tui = tui::claim_fullscreen(
            "--no-interactive prints the listing; --download saves without one",
        )?;

        let ended = self.run_in(&mut tui, &scratch, viewer).await;
        drop(tui);
        tui::print_receipts(&self.receipts);
        Ok(match ended? {
            Ended::Leave(code) => code,
            Ended::Back => Outcome::Ok,
        })
    }

    async fn run_in(&mut self, tui: &mut Tui, scratch: &Scratch, viewer: &Viewer) -> Result<Ended> {
        let colors = tui::colors_enabled();
        let mut list = TableState::default();
        let mut seen = Seen::default();

        if let Some(first) = self.first.take() {
            let left = match first {
                First::Open(index) => {
                    self.open_post(index, tui, &mut list, viewer, colors, &mut seen)
                        .await?
                }
            };
            if let Some(code) = left {
                return Ok(Ended::Leave(code));
            }
        }

        let app = self.app;
        loop {
            self.draw(tui, &mut list, viewer, colors, &mut seen)?;
            let wanted = self
                .thumb()
                .filter(|_| self.pictures && seen.beside)
                .map(str::to_string);
            self.gallery.want(wanted.as_deref());
            let raw = self
                .gallery
                .read(|address| Box::pin(app.download_preview(&address)))
                .await
                .map_err(input::unreadable)?;
            let key = match raw {
                Raw::Key(key) => key_of(key),
                Raw::Resized | Raw::Paste(_) | Raw::Tick => continue,
            };
            self.note.clear();
            let acted =
                Box::pin(self.act(key, tui, &mut list, viewer, colors, &mut seen, scratch)).await?;
            if let Some(ended) = acted {
                return Ok(ended);
            }
        }
    }

    #[expect(clippy::too_many_arguments, reason = "one frame's worth of state")]
    async fn act(
        &mut self,
        key: Key,
        tui: &mut Tui,
        list: &mut TableState,
        viewer: &Viewer,
        colors: bool,
        seen: &mut Seen,
        scratch: &Scratch,
    ) -> Result<Option<Ended>> {
        match key {
            Key::Shared(Action::Interrupt) => {
                return Ok(Some(Ended::Leave(Outcome::Interrupted)));
            }
            Key::Shared(Action::Quit) => return Ok(Some(Ended::Leave(Outcome::Ok))),
            Key::Shared(Action::Redraw) => {
                tui.terminal.clear()?;
                return Ok(None);
            }
            Key::Shared(Action::Help) => {
                let (title, keys) = match self.level {
                    Level::Grid => ("Posts", GRID_KEYS.to_vec()),
                    Level::Post(_) => ("A post", preview::with_key(POST_KEYS)),
                };
                help::show(tui, title, &keys, |frame| {
                    self.frame(frame, list, viewer, colors, seen);
                })?;
                return Ok(None);
            }
            Key::Shared(Action::Web) => {
                let post = match self.level {
                    Level::Grid => self.grid.as_ref().and_then(|g| g.posts.get(self.selected)),
                    Level::Post(index) => self.detail(index).map(|detail| &detail.post),
                };
                if let Some(link) = post.map(Post::link) {
                    self.note = tui::web_note(&link, &mut self.receipts);
                }
                return Ok(None);
            }
            _ => {}
        }
        let left = match self.level {
            Level::Grid => {
                return self
                    .act_at_the_grid(key, tui, list, viewer, colors, seen)
                    .await;
            }
            Level::Post(index) => {
                self.act_in_a_post(index, key, tui, list, viewer, colors, seen, scratch)
                    .await?
            }
        };
        Ok(left)
    }

    async fn act_at_the_grid(
        &mut self,
        key: Key,
        tui: &mut Tui,
        list: &mut TableState,
        viewer: &Viewer,
        colors: bool,
        seen: &mut Seen,
    ) -> Result<Option<Ended>> {
        let total = self.grid.as_ref().map_or(0, |g| g.posts.len());
        let last = total.saturating_sub(1);
        let before = self.selected;
        match key {
            Key::Shared(Action::Up) => self.selected = self.selected.saturating_sub(1),
            Key::Shared(Action::Down) => self.selected = (self.selected + 1).min(last),
            Key::Shared(Action::PageUp) => {
                self.selected = self.selected.saturating_sub(page(seen.page_rows));
            }
            Key::Shared(Action::PageDown) => {
                self.selected = (self.selected + page(seen.page_rows)).min(last);
            }
            Key::Shared(Action::First) => self.selected = 0,
            Key::Shared(Action::Last) => self.selected = last,
            Key::Open | Key::Next | Key::Shared(Action::Open) => {
                let index = self.selected;
                let left = self
                    .open_post(index, tui, list, viewer, colors, seen)
                    .await?;
                if let Some(code) = left {
                    return Ok(Some(Ended::Leave(code)));
                }
            }
            Key::SaveOne | Key::SaveAll | Key::Shared(Action::Download) => {
                let Some(post) = self.grid.as_ref().and_then(|g| g.posts.get(self.selected)) else {
                    return Ok(None);
                };
                let post = post.clone();
                let left = self
                    .keep_all(&post, tui, list, viewer, colors, seen)
                    .await?;
                if let Some(code) = left {
                    return Ok(Some(Ended::Leave(code)));
                }
            }
            Key::About => {
                if let Some(post) = self.grid.as_ref().and_then(|g| g.posts.get(self.selected)) {
                    show_about(tui, post, |frame| {
                        self.frame(frame, list, viewer, colors, seen);
                    })?;
                }
            }
            Key::Back => {
                return Ok(Some(if self.lent {
                    Ended::Back
                } else {
                    Ended::Leave(Outcome::Ok)
                }));
            }
            Key::Previous if self.lent => return Ok(Some(Ended::Back)),
            _ => {}
        }
        let at_the_end = total > 0 && self.selected + 1 == total && before + 1 != total;
        if at_the_end && self.grid.as_ref().is_some_and(|g| g.next.is_some()) {
            let busy = Busy::begin(tui, "Reading the next page...", |frame| {
                self.frame(frame, list, viewer, colors, seen);
            })?;
            let app = self.app;
            let Some(grid) = self.grid.as_mut() else {
                return Ok(None);
            };
            let (read, stopped) = busy.run(tui, app.cancel(), posts::more(app, grid)).await;
            if let Some(code) = stopped.leave() {
                return Ok(Some(Ended::Leave(code)));
            }
            match read {
                Ok(_) => {
                    let read = self.grid.as_ref().map_or(0, |g| g.posts.len());
                    self.details.resize_with(read, || None);
                }
                Err(e) => self.note = format!("Could not read more: {e}"),
            }
        }
        Ok(None)
    }

    #[expect(clippy::too_many_arguments, reason = "one frame's worth of state")]
    async fn act_in_a_post(
        &mut self,
        index: usize,
        key: Key,
        tui: &mut Tui,
        list: &mut TableState,
        viewer: &Viewer,
        colors: bool,
        seen: &mut Seen,
        scratch: &Scratch,
    ) -> Result<Option<Ended>> {
        let leave = |code| Ok(Some(Ended::Leave(code)));
        let app = self.app;
        let Some(detail) = self.detail_mut(index) else {
            self.level = Level::Grid;
            return Ok(None);
        };
        let last_item = detail.post.items.len().saturating_sub(1);
        let at = detail.item;
        let furthest = furthest(detail, seen);
        let a_page = page(seen.page_rows);
        match key {
            Key::Previous => detail.item = detail.item.saturating_sub(1),
            Key::Next => detail.item = (detail.item + 1).min(last_item),
            Key::Shared(Action::Up) if detail.showing_comments => {
                detail.scroll = detail.scroll.min(furthest).saturating_sub(1);
            }
            Key::Shared(Action::Down) if detail.showing_comments => {
                detail.scroll = (detail.scroll + 1).min(furthest);
            }
            Key::Shared(Action::PageUp) if detail.showing_comments => {
                detail.scroll = detail.scroll.min(furthest).saturating_sub(a_page);
            }
            Key::Shared(Action::PageDown) if detail.showing_comments => {
                detail.scroll = (detail.scroll + a_page).min(furthest);
            }
            Key::Shared(Action::First) if detail.showing_comments => detail.scroll = 0,
            Key::Shared(Action::Last) if detail.showing_comments => detail.scroll = furthest,
            Key::Shared(Action::Up) => detail.item = detail.item.saturating_sub(1),
            Key::Shared(Action::Down) => detail.item = (detail.item + 1).min(last_item),
            Key::Shared(Action::First) => detail.item = 0,
            Key::Shared(Action::Last) => detail.item = last_item,
            Key::Open | Key::Shared(Action::Open) => {
                let busy = Busy::begin(tui, format!("Opening item {}...", at + 1), |frame| {
                    self.frame(frame, list, viewer, colors, seen);
                })?;
                let Some(detail) = self.detail_mut(index) else {
                    return Ok(None);
                };
                let (result, stopped) = busy
                    .run(
                        tui,
                        app.cancel(),
                        crate::output::posts::open_item(
                            app,
                            &detail.post,
                            at,
                            scratch.dir(),
                            &mut detail.opened,
                        ),
                    )
                    .await;
                self.note = tui::opened_note(result);
                if let Some(code) = stopped.leave() {
                    return leave(code);
                }
            }
            Key::SaveOne | Key::Shared(Action::Download) => {
                let busy = Busy::begin(tui, format!("Saving item {}...", at + 1), |frame| {
                    self.frame(frame, list, viewer, colors, seen);
                })?;
                let Some(detail) = self.detail_mut(index) else {
                    return Ok(None);
                };
                let (result, stopped) = busy
                    .run(
                        tui,
                        app.cancel(),
                        posts::keep_item(
                            app,
                            &detail.post,
                            at,
                            &detail.opened,
                            std::path::Path::new("."),
                        ),
                    )
                    .await;
                let said = result.as_ref().ok().and_then(|kept| kept.said.clone());
                self.note = tui::saved_note(result.map(|kept| kept.path), &mut self.receipts);
                if let Some(said) = said {
                    self.note = format!("{}; {said}", self.note);
                    self.receipts.push(said);
                }
                if let Some(code) = stopped.leave() {
                    return leave(code);
                }
            }
            Key::SaveAll => {
                let post = detail.post.clone();
                let left = self
                    .keep_all(&post, tui, list, viewer, colors, seen)
                    .await?;
                if let Some(code) = left {
                    return leave(code);
                }
            }
            Key::Shared(Action::Preview) => {
                let kind = detail.post.items.get(at).map(|item| item.kind);
                if let Some(why) = preview::refused(kind) {
                    self.note = why;
                    return Ok(None);
                }
                let busy = Busy::begin(tui, format!("Fetching item {}...", at + 1), |frame| {
                    self.frame(frame, list, viewer, colors, seen);
                })?;
                let Some(detail) = self.detail_mut(index) else {
                    return Ok(None);
                };
                let (file, stopped) = busy
                    .run(
                        tui,
                        app.cancel(),
                        posts::fetched_item(
                            app,
                            &detail.post,
                            at,
                            scratch.dir(),
                            &mut detail.opened,
                        ),
                    )
                    .await;
                if let Some(code) = stopped.leave() {
                    return leave(code);
                }
                let note = preview::show_file(tui, file, |frame| {
                    self.frame(frame, list, viewer, colors, seen);
                })?;
                self.note = note;
            }
            Key::Comments => {
                detail.showing_comments = !detail.showing_comments;
                detail.scroll = 0;
                if detail.comments.is_none() {
                    self.note = "The comments could not be read when it opened".into();
                }
            }
            Key::MoreComments => {
                let Some(comments) = detail.comments.as_ref() else {
                    self.note = "The comments could not be read when it opened".into();
                    return Ok(None);
                };
                if comments.next.is_none() {
                    self.note = "No more comments".into();
                    return Ok(None);
                }
                detail.showing_comments = true;
                let busy = Busy::begin(tui, "Reading more comments...", |frame| {
                    self.frame(frame, list, viewer, colors, seen);
                })?;
                let Some(detail) = self.detail_mut(index) else {
                    return Ok(None);
                };
                let Some(comments) = detail.comments.as_mut() else {
                    return Ok(None);
                };
                let (read, stopped) = busy
                    .run(
                        tui,
                        app.cancel(),
                        posts::more_comments(app, &detail.post, comments),
                    )
                    .await;
                if let Some(code) = stopped.leave() {
                    return leave(code);
                }
                if let Err(e) = read {
                    self.note = format!("Could not read more comments: {e}");
                }
            }
            Key::Replies => {
                let Some(any_missing) = detail
                    .comments
                    .as_ref()
                    .map(|c| c.lines.iter().any(posts::CommentLine::replies_missing))
                else {
                    self.note = "The comments could not be read when it opened".into();
                    return Ok(None);
                };
                if !detail.showing_comments {
                    self.note = "c shows the comments, and r then reads a thread".into();
                    return Ok(None);
                }
                let scroll = detail.scroll.min(furthest);
                let Some(at) = replies_target(detail, seen.text_width, scroll) else {
                    self.note = if any_missing {
                        "No comment from here down has replies to read; scroll up".into()
                    } else {
                        "No comment has replies to read".into()
                    };
                    return Ok(None);
                };
                let busy = Busy::begin(tui, "Reading the replies...", |frame| {
                    self.frame(frame, list, viewer, colors, seen);
                })?;
                let Some(detail) = self.detail_mut(index) else {
                    return Ok(None);
                };
                let post = detail.post.clone();
                let Some(line) = detail.comments.as_mut().and_then(|c| c.lines.get_mut(at)) else {
                    return Ok(None);
                };
                let (read, stopped) = busy
                    .run(tui, app.cancel(), posts::replies_under(app, &post, line))
                    .await;
                if let Some(code) = stopped.leave() {
                    return leave(code);
                }
                match read {
                    Ok(true) => {}
                    Ok(false) => self.note = "Instagram answered no replies to it".into(),
                    Err(e) => self.note = format!("Could not read the replies: {e}"),
                }
            }
            Key::Back | Key::Shared(Action::Back) => {
                if self.grid.is_none() {
                    return leave(Outcome::Ok);
                }
                self.level = Level::Grid;
                *list = TableState::default();
            }
            _ => {}
        }
        Ok(None)
    }

    fn detail(&self, index: usize) -> Option<&Detail> {
        self.details.get(index).and_then(Option::as_ref)
    }

    fn detail_mut(&mut self, index: usize) -> Option<&mut Detail> {
        self.details.get_mut(index).and_then(Option::as_mut)
    }

    async fn open_post(
        &mut self,
        index: usize,
        tui: &mut Tui,
        list: &mut TableState,
        viewer: &Viewer,
        colors: bool,
        seen: &mut Seen,
    ) -> Result<Option<Outcome>> {
        if self.detail(index).is_some() {
            self.level = Level::Post(index);
            return Ok(None);
        }
        let Some(post) = self.grid.as_ref().and_then(|g| g.posts.get(index)).cloned() else {
            return Ok(None);
        };
        let busy = Busy::begin(tui, format!("Opening post {}...", index + 1), |frame| {
            self.frame(frame, list, viewer, colors, seen);
        })?;
        let app = self.app;
        let (opened, stopped) = busy.run(tui, app.cancel(), posts::open(app, &post)).await;
        if let Some(code) = stopped.leave() {
            return Ok(Some(code));
        }
        match opened {
            Ok((post, comments)) => {
                if self.details.len() <= index {
                    self.details.resize_with(index + 1, || None);
                }
                self.details[index] = Some(Detail::new(post, Some(comments)));
                self.level = Level::Post(index);
            }
            Err(e) => self.note = format!("Could not open it: {e}"),
        }
        Ok(None)
    }

    async fn keep_all(
        &mut self,
        post: &Post,
        tui: &mut Tui,
        list: &mut TableState,
        viewer: &Viewer,
        colors: bool,
        seen: &mut Seen,
    ) -> Result<Option<Outcome>> {
        let busy = Busy::begin(tui, "Saving every item of the post...", |frame| {
            self.frame(frame, list, viewer, colors, seen);
        })?;
        let app = self.app;
        let (summary, stopped) = busy
            .run(
                tui,
                app.cancel(),
                posts::keep_post(app, post, std::path::Path::new(".")),
            )
            .await;
        let saved = summary.kept > 0;
        let mut note = if summary.canceled {
            format!("Stopped after {} of {}", summary.kept, summary.total)
        } else if summary.failed == 0 {
            format!(
                "Saved {} of {} from {} here",
                summary.kept, summary.total, summary.code
            )
        } else {
            format!(
                "Saved {} of {} from {}; {} failed",
                summary.kept, summary.total, summary.code, summary.failed
            )
        };
        if !summary.canceled && summary.smaller > 0 {
            note.push_str(&format!("; {} as the app's smaller file", summary.smaller));
        }
        if saved {
            self.receipts.push(note.clone());
        }
        if stopped == input::Stopped::No && !input::focused() {
            crate::ui::notify::finished(&note, true);
        }
        self.note = note;
        Ok(stopped.leave())
    }

    fn draw(
        &self,
        tui: &mut Tui,
        list: &mut TableState,
        viewer: &Viewer,
        colors: bool,
        seen: &mut Seen,
    ) -> Result<()> {
        tui.terminal
            .draw(|frame| self.frame(frame, list, viewer, colors, seen))?;
        Ok(())
    }

    fn frame(
        &self,
        frame: &mut Frame<'_>,
        list: &mut TableState,
        viewer: &Viewer,
        colors: bool,
        seen: &mut Seen,
    ) {
        match self.level {
            Level::Grid => {
                if let Some(grid) = &self.grid {
                    list.select(Some(self.selected));
                    draw_grid(
                        frame,
                        grid,
                        self.lent,
                        viewer,
                        list,
                        &self.note,
                        colors,
                        self.beside(),
                        seen,
                    );
                }
            }
            Level::Post(index) => {
                if let Some(detail) = self.detail(index) {
                    let out = match (&self.grid, self.lent) {
                        (Some(_), _) => "esc back",
                        (None, _) => "esc leave",
                    };
                    draw_post(
                        frame,
                        detail,
                        out,
                        viewer,
                        &self.note,
                        colors,
                        self.beside(),
                        seen,
                    );
                }
            }
        }
    }
}

const CAPTION_MIN: u16 = 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Columns {
    posted: bool,
    likes: bool,
    comments: bool,
}

const ALWAYS_W: u16 = 2 + (4 + 2) + (9 + 2);
const POSTED_W: u16 = 13 + 2;
const COUNT_W: u16 = 9 + 2;

fn columns(width: u16) -> Columns {
    let all = ALWAYS_W + POSTED_W + 2 * COUNT_W + CAPTION_MIN;
    Columns {
        comments: width >= all,
        likes: width >= all - COUNT_W,
        posted: width >= all - 2 * COUNT_W,
    }
}

const PANEL_FROM: u16 = 110;

const PANEL_W: u16 = 40;

#[expect(clippy::too_many_arguments, reason = "one frame's worth of state")]
fn draw_grid(
    frame: &mut Frame<'_>,
    grid: &Grid,
    lent: bool,
    viewer: &Viewer,
    list: &mut TableState,
    note: &str,
    colors: bool,
    beside: preview::Beside<'_>,
    seen: &mut Seen,
) {
    let total = grid.posts.len();
    let selected = list.selected().unwrap_or(0);
    let area = frame.area();
    let more = if grid.next.is_some() {
        ", more below"
    } else {
        ""
    };
    let mut block = tui::view_block(
        format!(
            "Posts · @{} · {total} read{more}",
            printable(&grid.username)
        ),
        colors,
        tui::list_padding(area),
    );
    let inner = block.inner(area);
    let viewport = (inner.height as usize).saturating_sub(1).max(1);
    seen.page_rows = viewport;
    let fits = total <= viewport;
    block = tui::top_right(
        block,
        (!fits).then(|| tui::position_line(selected, total, colors)),
        tui::viewer_line(viewer, colors),
    );
    let out = if lent { "esc back" } else { "q quit" };
    block = block.title_bottom(tui::footer(
        note,
        &format!("↑↓ move · enter open · d save all · space about · ? keys · {out}"),
        colors,
    ));
    frame.render_widget(block, area);

    let (table, panel) = if area.width >= PANEL_FROM {
        let [table, panel] =
            Layout::horizontal([Constraint::Fill(1), Constraint::Length(PANEL_W)]).areas(inner);
        (table, Some(panel))
    } else {
        (inner, None)
    };
    let shown = columns(table.width);

    *list.offset_mut() = tui::scrolled_offset(list.offset(), selected, total, viewport, 2);
    let dim = tui::paint(colors, tui::DIM);
    let rows = grid.posts.iter().enumerate().map(|(index, post)| {
        let likes = if post.likes_hidden {
            "-".to_string()
        } else {
            post.likes.map_or("-".into(), posts::grouped)
        };
        let mut cells = vec![
            Cell::from(
                Line::from(format!("{}.", index + 1))
                    .right_aligned()
                    .style(dim),
            ),
            Cell::from(post.kind.label()),
        ];
        if shown.posted {
            cells.push(Cell::from(post.posted()).style(dim));
        }
        if shown.likes {
            cells.push(Cell::from(Line::from(likes).right_aligned()));
        }
        if shown.comments {
            cells.push(Cell::from(
                Line::from(post.comments.map_or("-".into(), posts::grouped)).right_aligned(),
            ));
        }
        cells.push(Cell::from(headline_cell(post, 80)));
        Row::new(cells)
    });
    let mut widths = vec![Constraint::Length(4), Constraint::Length(9)];
    let mut names = vec!["", "kind"];
    for (there, width, name) in [
        (shown.posted, 13, "posted"),
        (shown.likes, 9, "likes"),
        (shown.comments, 9, "comments"),
    ] {
        if there {
            widths.push(Constraint::Length(width));
            names.push(name);
        }
    }
    widths.push(Constraint::Fill(1));
    names.push("caption");
    frame.render_stateful_widget(
        tui::list_table(rows, widths).header(tui::header_row(&names, colors)),
        table,
        list,
    );
    if !fits {
        tui::scrollbar(frame, area, total, selected, viewport as u16);
    }

    if let (Some(panel), Some(post)) = (panel, grid.posts.get(selected)) {
        let block = Block::new()
            .borders(Borders::LEFT)
            .border_style(dim)
            .padding(Padding::horizontal(1));
        let within = block.inner(panel);
        frame.render_widget(block, panel);
        let slot = (within.width / 2).min(within.height / 2);
        seen.beside = beside.on && slot >= PICTURE_MIN_ROWS;
        let text = if seen.beside {
            let [picture, _, text] = Layout::vertical([
                Constraint::Length(slot),
                Constraint::Length(1),
                Constraint::Fill(1),
            ])
            .areas(within);
            if let Some(pixels) = beside.picture {
                pixels.draw_in(frame, picture);
            }
            text
        } else {
            within
        };
        frame.render_widget(
            Paragraph::new(about_lines(
                post,
                text.width as usize,
                text.height as usize,
                colors,
            )),
            text,
        );
    } else {
        seen.beside = false;
    }
}

const PICTURE_MIN_ROWS: u16 = 6;

const PICTURE_MIN_W: u16 = 24;

const TEXT_MIN_W: u16 = 60;

fn about_styled(post: &Post, colors: bool) -> Vec<Line<'static>> {
    let dim = tui::paint(colors, tui::DIM);
    let bold = tui::paint(colors, tui::BOLD);
    about(post)
        .into_iter()
        .enumerate()
        .map(|(i, line)| match i {
            0 => Line::from(line).style(bold),
            1 | 2 => Line::from(line).style(dim),
            _ => Line::from(line),
        })
        .collect()
}

fn about_lines(post: &Post, width: usize, rows: usize, colors: bool) -> Vec<Line<'static>> {
    let mut lines = visual(about_styled(post, colors), width);
    while lines.last().is_some_and(|line| line.width() == 0) {
        lines.pop();
    }
    if lines.len() > rows {
        lines.truncate(rows);
        if let Some(last) = lines.last_mut() {
            *last = Line::from("…").style(tui::paint(colors, tui::DIM));
        }
    }
    lines
}

const ABOUT_MAX_W: u16 = 72;

fn about_modal(frame: &mut Frame<'_>, post: &Post, colors: bool) {
    let dim = tui::paint(colors, tui::DIM);
    let bold = tui::paint(colors, tui::BOLD);
    tui::veil(frame, colors);
    let screen = frame.area();
    let width = screen.width.min(ABOUT_MAX_W);
    let text_w = width.saturating_sub(2 + 4).max(8) as usize;
    let most = screen.height.saturating_sub(2 + 2) as usize;
    let lines = about_lines(post, text_w, most, colors);
    let area = tui::modal_area(screen, width, lines.len() as u16 + 2 + 2);
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(dim)
        .padding(tui::card_padding())
        .title_top(Line::from(Span::styled(format!(" {} ", post.code), bold)))
        .title_bottom(Line::from(Span::styled(" any key closes ", dim)).centered());
    let inner = tui::open_modal(frame, area, block);
    frame.render_widget(Paragraph::new(lines), inner);
}

fn show_about(tui: &mut Tui, post: &Post, mut under: impl FnMut(&mut Frame<'_>)) -> Result<()> {
    let colors = tui::colors_enabled();
    loop {
        tui.terminal.draw(|frame| {
            under(frame);
            about_modal(frame, post, colors);
        })?;
        if let Raw::Key(_) = input::read(input::tick()).map_err(input::unreadable)? {
            return Ok(());
        }
    }
}

fn visual(lines: Vec<Line<'static>>, width: usize) -> Vec<Line<'static>> {
    let width = width.max(8);
    let mut rows = Vec::with_capacity(lines.len());
    for line in lines {
        if line.width() <= width {
            rows.push(line);
            continue;
        }
        let text: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
        let style = match line.spans.as_slice() {
            [only] => line.style.patch(only.style),
            _ => line.style,
        };
        let body = text.trim_start_matches(' ');
        let indent = " ".repeat(text.len() - body.len());
        let room = width.saturating_sub(indent.len()).max(1);
        for piece in tui::wrapped(body, room) {
            rows.push(Line::from(format!("{indent}{piece}")).style(style));
        }
    }
    rows
}

fn furthest(detail: &Detail, seen: &Seen) -> usize {
    visual(post_lines(detail, false), seen.text_width)
        .len()
        .saturating_sub(seen.page_rows.max(1))
}

#[expect(clippy::too_many_arguments, reason = "one frame's worth of state")]
fn draw_post(
    frame: &mut Frame<'_>,
    detail: &Detail,
    out: &str,
    viewer: &Viewer,
    note: &str,
    colors: bool,
    beside: preview::Beside<'_>,
    seen: &mut Seen,
) {
    let post = &detail.post;
    let area = frame.area();
    let mut block = tui::view_block(
        format!("@{} · {}", post.owner, post.code),
        colors,
        tui::card_padding(),
    );
    let whole = block.inner(area);
    let picture_w = (whole.height * 2)
        .min(whole.width / 2)
        .min(whole.width.saturating_sub(TEXT_MIN_W + 2));
    seen.beside = beside.on && picture_w >= PICTURE_MIN_W;
    let (inner, picture) = if seen.beside {
        let [text, _, picture] = Layout::horizontal([
            Constraint::Fill(1),
            Constraint::Length(2),
            Constraint::Length(picture_w),
        ])
        .areas(whole);
        (text, Some(picture))
    } else {
        (whole, None)
    };
    seen.page_rows = inner.height as usize;
    seen.text_width = inner.width as usize;

    let item_line = about(post).len() + 1 + detail.item;
    let mut lines: Vec<Line<'static>> = Vec::new();
    let mut item_row = 0usize;
    for (index, line) in post_lines(detail, colors).into_iter().enumerate() {
        if index == item_line {
            item_row = lines.len();
        }
        lines.extend(visual(vec![line], inner.width as usize));
    }
    let viewport = inner.height as usize;
    let overflow = lines.len().saturating_sub(viewport);
    let scroll = if detail.showing_comments {
        detail.scroll.min(overflow)
    } else {
        item_row
            .saturating_sub(viewport.saturating_sub(1))
            .min(overflow)
    };
    let scrolls = detail.showing_comments && overflow > 0;
    block = tui::top_right(
        block,
        scrolls.then(|| tui::position_line(scroll, overflow + 1, colors)),
        tui::viewer_line(viewer, colors),
    );
    block = block.title_bottom(tui::footer(
        note,
        &format!("←→ item · o open · d save · c comments · n more · r replies · ? keys · {out}"),
        colors,
    ));
    frame.render_widget(block, area);

    let shown: Vec<Line<'static>> = lines
        .into_iter()
        .skip(scroll)
        .take(inner.height as usize)
        .collect();
    frame.render_widget(Paragraph::new(shown), inner);
    if scrolls {
        tui::scrollbar(frame, area, overflow + 1, scroll, inner.height);
    }
    if let Some(area) = picture {
        beside.draw_in(frame, area, colors);
    }
}

fn post_lines(detail: &Detail, colors: bool) -> Vec<Line<'static>> {
    marked_lines(detail, colors).0
}

fn replies_target(detail: &Detail, width: usize, scroll: usize) -> Option<usize> {
    let comments = detail.comments.as_ref()?;
    let (lines, marks) = marked_lines(detail, false);
    let mut row = 0;
    let mut starts = Vec::with_capacity(lines.len());
    for line in lines {
        starts.push(row);
        row += visual(vec![line], width).len();
    }
    marks
        .iter()
        .enumerate()
        .filter(|(at, _)| comments.lines.get(*at).is_some_and(|c| c.replies_missing()))
        .find(|(_, line)| starts.get(**line).is_some_and(|start| *start >= scroll))
        .map(|(at, _)| at)
}

fn marked_lines(detail: &Detail, colors: bool) -> (Vec<Line<'static>>, Vec<usize>) {
    let mut marks = Vec::new();
    let post = &detail.post;
    let dim = tui::paint(colors, tui::DIM);
    let bold = tui::paint(colors, tui::BOLD);
    let mut lines = about_styled(post, colors);
    lines.push(Line::default());
    for (index, item) in post.items.iter().enumerate() {
        let here = index == detail.item;
        let marker = if here { "> " } else { "  " };
        let line = Line::from(format!(
            "{marker}{}. {} {}",
            index + 1,
            item.kind.label(),
            size_of(item.width, item.height)
        ));
        lines.push(if here {
            line.style(tui::paint(colors, tui::selection()))
        } else {
            line
        });
    }
    if detail.showing_comments {
        lines.push(Line::default());
        match &detail.comments {
            None => lines.push(Line::from("The comments could not be read").style(dim)),
            Some(comments) => {
                let total = comments
                    .total
                    .map(|n| format!(" ({})", posts::grouped(n)))
                    .unwrap_or_default();
                lines.push(Line::from(format!("Comments{total}")).style(bold));
                if comments.lines.is_empty() {
                    lines.push(Line::from("none").style(dim));
                }
                for comment in &comments.lines {
                    marks.push(lines.len());
                    lines.push(Line::from(comment_line(comment)));
                    for reply in &comment.replies {
                        lines.push(Line::from(format!("    ↳ {}", comment_line(reply))).style(dim));
                    }
                    if comment.more_replies == Some(true) {
                        lines.push(Line::from(format!("    {MORE_NOT_SHOWN}")).style(dim));
                    }
                }
                if comments
                    .lines
                    .iter()
                    .any(posts::CommentLine::replies_missing)
                {
                    lines.push(Line::from("r reads the replies of a comment").style(dim));
                }
                if comments.next.is_some() {
                    lines.push(Line::from("n reads more").style(dim));
                }
            }
        }
    } else if detail
        .comments
        .as_ref()
        .is_some_and(|c| !c.lines.is_empty())
    {
        lines.push(Line::default());
        lines.push(Line::from("c shows the comments").style(dim));
    }
    (lines, marks)
}

#[cfg(test)]
mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use snob_core::Epoch;
    use snob_engine::actions::posts::CommentLine;
    use snob_engine::foundations::ig::PostMedia as Media;

    use super::*;

    fn post() -> Post {
        let media: Media = serde_json::from_str(
            r#"{"pk":"3995556159532654737","code":"DdzEShhEWCR","media_type":8,"taken_at":1790510400,
            "caption":{"text":"sun"},"like_count":80,"comment_count":2,"top_likers":["close"],
            "carousel_media":[{"pk":"1","media_type":1,"original_width":1080,"original_height":1350},
                              {"pk":"2","media_type":2,"video_versions":[{"url":"https://x.cdninstagram.com/b.mp4","width":720,"height":1280}]}]}"#,
        )
        .unwrap();
        Post::from_media(&media, "someone")
    }

    fn grid() -> Grid {
        let mut grid = Grid::of("someone", None, None);
        grid.posts = vec![post(), post()];
        grid.next = Some("x".into());
        grid.declared = Some(30);
        grid
    }

    fn comment(author: &str, text: &str) -> CommentLine {
        CommentLine {
            author: author.into(),
            text: text.into(),
            at: Epoch::new(1_790_510_400),
            likes: 0,
            replies_count: 0,
            replies: Vec::new(),
            pk: None,
            author_pk: None,
            author_picture: None,
            more_replies: None,
            edited: None,
        }
    }

    fn comments(lines: Vec<CommentLine>) -> Comments {
        Comments {
            total: Some(lines.len() as u64),
            lines,
            next: None,
        }
    }

    fn screen_of(terminal: &Terminal<TestBackend>) -> String {
        let height = terminal.backend().buffer().area.height;
        (0..height)
            .map(|y| tui::row_text(terminal, y) + "\n")
            .collect()
    }

    fn grid_drawn(width: u16, height: u16, lent: bool) -> Terminal<TestBackend> {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        let mut list = TableState::default();
        list.select(Some(0));
        let mut seen = Seen::default();
        terminal
            .draw(|frame| {
                draw_grid(
                    frame,
                    &grid(),
                    lent,
                    &tui::me(),
                    &mut list,
                    "",
                    false,
                    preview::Beside::default(),
                    &mut seen,
                );
            })
            .unwrap();
        terminal
    }

    #[test]
    fn the_grid_draws_a_post_a_row() {
        let terminal = grid_drawn(100, 8, false);
        let title = tui::row_text(&terminal, 0);
        assert!(
            title.contains("Posts · @someone · 2 read, more below"),
            "{title}"
        );
        let header = tui::row_text(&terminal, 1);
        assert!(header.contains("caption"), "{header}");
        let first = tui::row_text(&terminal, 2);
        assert!(first.contains("1."), "{first}");
        assert!(first.contains("2 items"), "{first}");
        assert!(first.contains("80"), "{first}");
        assert!(first.contains("sun"), "{first}");
        let edge = tui::row_text(&terminal, 7);
        assert!(edge.contains("enter open"), "{edge}");
        assert!(edge.contains("? keys · q quit"), "{edge}");
        let edge = tui::row_text(&grid_drawn(100, 8, true), 7);
        assert!(edge.contains("esc back"), "{edge}");
    }

    #[test]
    fn the_grid_title_draws_the_name_through_printable() {
        let mut grid = grid();
        grid.username = "some\u{202e}one".into();
        let mut terminal = Terminal::new(TestBackend::new(100, 8)).unwrap();
        let mut list = TableState::default();
        list.select(Some(0));
        let mut seen = Seen::default();
        terminal
            .draw(|frame| {
                draw_grid(
                    frame,
                    &grid,
                    false,
                    &tui::me(),
                    &mut list,
                    "",
                    false,
                    preview::Beside::default(),
                    &mut seen,
                );
            })
            .unwrap();
        let title = tui::row_text(&terminal, 0);
        assert!(title.contains("Posts · @someone · 2 read"), "{title}");
    }

    #[test]
    fn a_narrow_grid_gives_up_its_columns_from_the_right() {
        let all = Columns {
            posted: true,
            likes: true,
            comments: true,
        };
        assert_eq!(columns(76), all);
        assert_eq!(columns(200), all);
        assert_eq!(
            columns(75),
            Columns {
                comments: false,
                ..all
            }
        );
        assert_eq!(
            columns(64),
            Columns {
                posted: true,
                likes: false,
                comments: false
            }
        );
        assert_eq!(
            columns(53),
            Columns {
                posted: false,
                likes: false,
                comments: false
            }
        );

        let header = tui::row_text(&grid_drawn(80, 8, false), 1);
        assert!(header.contains("comments"), "{header}");
        let terminal = grid_drawn(54, 8, false);
        let header = tui::row_text(&terminal, 1);
        assert!(header.contains("kind"), "{header}");
        assert!(header.contains("caption"), "{header}");
        assert!(!header.contains("likes"), "{header}");
        assert!(!header.contains("posted"), "{header}");
        let first = tui::row_text(&terminal, 2);
        assert!(
            first.contains("2 items") && first.contains("sun"),
            "{first}"
        );
    }

    #[test]
    fn a_wide_grid_says_what_the_selected_post_does_beside_it() {
        let wide = screen_of(&grid_drawn(120, 12, false));
        assert!(wide.contains("@someone · 2 items"), "{wide}");
        assert!(wide.contains("instagram.com/p/"), "{wide}");
        assert!(wide.contains("Liked by close and 79 others"), "{wide}");
        let narrow = screen_of(&grid_drawn(109, 12, false));
        assert!(!narrow.contains("Liked by close"), "{narrow}");

        let mut terminal = Terminal::new(TestBackend::new(80, 20)).unwrap();
        terminal
            .draw(|frame| about_modal(frame, &post(), false))
            .unwrap();
        let boxed = screen_of(&terminal);
        assert!(boxed.contains("DdzEShhEWCR"), "{boxed}");
        assert!(boxed.contains("Liked by close and 79 others"), "{boxed}");
        assert!(boxed.contains("any key closes"), "{boxed}");
        let cut = about_lines(&post(), 40, 2, false);
        assert_eq!(cut.len(), 2);
        assert_eq!(cut[1].to_string(), "…");
    }

    #[test]
    fn a_post_shows_what_it_says_its_items_and_its_comments() {
        let mut detail = Detail::new(post(), Some(comments(vec![comment("friend", "nice")])));
        detail.item = 1;
        let text = |detail: &Detail| -> Vec<String> {
            post_lines(detail, false)
                .iter()
                .map(|line| line.spans.iter().map(|s| s.content.as_ref()).collect())
                .collect()
        };
        let shown = text(&detail);
        assert_eq!(shown[0], "@someone · 2 items");
        assert!(shown.contains(&"Liked by close and 79 others · 2 comments".to_string()));
        assert!(
            shown.contains(&"  1. photo 1080×1350".to_string()),
            "{shown:?}"
        );
        assert!(
            shown.contains(&"> 2. video 720×1280".to_string()),
            "{shown:?}"
        );
        assert_eq!(shown.last().unwrap(), "c shows the comments");

        detail.showing_comments = true;
        let shown = text(&detail);
        assert!(shown.contains(&"Comments (1)".to_string()), "{shown:?}");
        assert!(
            shown.last().unwrap().starts_with("@friend: nice"),
            "{shown:?}"
        );

        let mut terminal = Terminal::new(TestBackend::new(100, 20)).unwrap();
        let mut seen = Seen::default();
        terminal
            .draw(|frame| {
                draw_post(
                    frame,
                    &detail,
                    "esc back",
                    &tui::me(),
                    "",
                    false,
                    preview::Beside::default(),
                    &mut seen,
                );
            })
            .unwrap();
        assert!(tui::row_text(&terminal, 0).contains("@someone · DdzEShhEWCR"));
        assert!(tui::row_text(&terminal, 19).contains("esc back"));
        assert!(tui::row_text(&terminal, 19).contains("? keys"));
        assert_eq!((seen.page_rows, seen.text_width), (16, 94));
    }

    #[test]
    fn the_item_on_screen_stays_in_view_under_a_long_caption() {
        let draw = |detail: &Detail, seen: &mut Seen| {
            let mut terminal = Terminal::new(TestBackend::new(60, 16)).unwrap();
            terminal
                .draw(|frame| {
                    draw_post(
                        frame,
                        detail,
                        "esc back",
                        &tui::me(),
                        "",
                        false,
                        preview::Beside::default(),
                        seen,
                    );
                })
                .unwrap();
            screen_of(&terminal)
        };
        let mut long = post();
        long.caption = (0..40).map(|i| format!("caption line {i} ")).collect();
        let mut detail = Detail::new(long, None);
        detail.item = 1;
        let mut seen = Seen::default();
        let screen = draw(&detail, &mut seen);
        assert!(screen.contains("> 2. video 720×1280"), "{screen}");
        assert!(
            furthest(&detail, &seen) > 0,
            "forty lines of caption do not fit in sixteen rows"
        );
        detail.item = 0;
        let screen = draw(&detail, &mut seen);
        assert!(screen.contains("> 1. photo 1080×1350"), "{screen}");

        let mut short = Detail::new(post(), None);
        short.item = 1;
        let screen = draw(&short, &mut seen);
        assert!(screen.contains("@someone · 2 items"), "{screen}");
        assert!(screen.contains("> 2. video 720×1280"), "{screen}");
    }

    #[test]
    fn a_long_line_wraps_under_its_own_indent() {
        let dim = tui::DIM;
        let lines = vec![
            Line::from("short"),
            Line::from("    ↳ @friend: one two three four five").style(dim),
            Line::from("> 1. photo"),
        ];
        let rows = visual(lines, 20);
        let text: Vec<String> = rows.iter().map(Line::to_string).collect();
        assert_eq!(
            text,
            [
                "short",
                "    ↳ @friend: one",
                "    two three four",
                "    five",
                "> 1. photo"
            ]
        );
        assert_eq!(rows[2].style, dim, "the rows it became keep its style");
        assert_eq!(rows[0].style, ratatui::style::Style::default());
        for row in &rows {
            assert!(row.width() <= 20, "{row}");
        }
    }

    #[test]
    fn the_comments_scroll_to_their_last_row_and_no_further() {
        let long = "word ".repeat(60);
        let said: Vec<CommentLine> = (1..=6)
            .map(|n| comment(&format!("friend{n}"), long.trim()))
            .chain([comment("last", "the end of it")])
            .collect();
        let mut detail = Detail::new(post(), Some(comments(said)));
        detail.showing_comments = true;

        let draw = |detail: &Detail, seen: &mut Seen| {
            let mut terminal = Terminal::new(TestBackend::new(60, 14)).unwrap();
            terminal
                .draw(|frame| {
                    draw_post(
                        frame,
                        detail,
                        "esc back",
                        &tui::me(),
                        "",
                        false,
                        preview::Beside::default(),
                        seen,
                    );
                })
                .unwrap();
            screen_of(&terminal)
        };
        let mut seen = Seen::default();
        let top = draw(&detail, &mut seen);
        assert!(top.contains("@someone · 2 items"), "{top}");
        assert!(!top.contains("the end of it"), "{top}");

        let furthest_row = furthest(&detail, &seen);
        let unwrapped = post_lines(&detail, false).len();
        assert!(
            furthest_row > unwrapped,
            "more rows to scroll than there are lines: {furthest_row} > {unwrapped}"
        );

        detail.scroll = furthest_row;
        let bottom = draw(&detail, &mut seen);
        let rows: Vec<&str> = bottom.lines().collect();
        assert!(rows[11].contains("@last: the end of it"), "{bottom}");
        detail.scroll = usize::MAX;
        assert_eq!(draw(&detail, &mut seen), bottom);
    }

    #[test]
    fn the_keys_inside_a_post_are_its_own() {
        let key = |code| key_of(KeyEvent::new(code, KeyModifiers::NONE));
        assert_eq!(key(KeyCode::Left), Key::Previous);
        assert_eq!(key(KeyCode::Right), Key::Next);
        assert_eq!(key(KeyCode::Char('h')), Key::Previous);
        assert_eq!(key(KeyCode::Char('l')), Key::Next);
        assert_eq!(key(KeyCode::Char('o')), Key::Open);
        assert_eq!(key(KeyCode::Enter), Key::Open);
        assert_eq!(key(KeyCode::Char('d')), Key::SaveOne);
        assert_eq!(
            key_of(KeyEvent::new(KeyCode::Char('D'), KeyModifiers::SHIFT)),
            Key::SaveAll
        );
        assert_eq!(key(KeyCode::Char('c')), Key::Comments);
        assert_eq!(key(KeyCode::Char('n')), Key::MoreComments);
        assert_eq!(key(KeyCode::Char('r')), Key::Replies);
        assert_eq!(key(KeyCode::Char(' ')), Key::About);
        assert_eq!(key(KeyCode::Esc), Key::Back);
        assert_eq!(key(KeyCode::Char('q')), Key::Shared(Action::Quit));
        assert_eq!(key(KeyCode::Char('w')), Key::Shared(Action::Web));
        assert_eq!(key(KeyCode::Char('?')), Key::Shared(Action::Help));
        assert_eq!(key(KeyCode::Char('p')), Key::Shared(Action::Preview));
        assert_eq!(
            key_of(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            Key::Shared(Action::Interrupt)
        );
        assert_eq!(
            key_of(KeyEvent::new(KeyCode::Char('l'), KeyModifiers::CONTROL)),
            Key::Shared(Action::Redraw)
        );
        assert_eq!(
            key_of(KeyEvent::new(KeyCode::Left, KeyModifiers::CONTROL)),
            Key::Shared(Action::None),
            "a modified arrow belongs to somebody else"
        );
        assert_eq!(
            key_of(KeyEvent::new(KeyCode::Char('L'), KeyModifiers::SHIFT)),
            Key::Shared(Action::None)
        );
    }

    #[test]
    fn r_reads_the_topmost_comment_on_screen_with_replies_to_read() {
        let mut whole = comment("whole", "one reply, shown");
        whole.replies_count = 1;
        whole.replies = vec![comment("owner", "yes")];
        let mut first = comment("first", "nine replies");
        first.replies_count = 9;
        let mut second = comment("second", "two replies");
        second.replies_count = 2;
        let mut detail = Detail::new(
            post(),
            Some(comments(vec![
                whole,
                first,
                second,
                comment("quiet", "none"),
            ])),
        );
        detail.showing_comments = true;
        assert_eq!(replies_target(&detail, 200, 0), Some(1));
        let (lines, marks) = marked_lines(&detail, false);
        assert_eq!(lines.len(), post_lines(&detail, false).len());
        assert_eq!(replies_target(&detail, 200, marks[2]), Some(2));
        assert_eq!(replies_target(&detail, 200, marks[3]), None);
        if let Some(comments) = detail.comments.as_mut() {
            comments.lines[1].more_replies = Some(false);
        }
        assert_eq!(replies_target(&detail, 200, 0), Some(2));
    }

    #[test]
    fn every_key_the_help_names_does_something() {
        for named in GRID_KEYS.iter().chain(POST_KEYS).chain([&preview::KEY]) {
            assert_ne!(
                key_of(named.press),
                Key::Shared(Action::None),
                "{}",
                named.keys
            );
        }
    }

    fn blocks(terminal: &Terminal<TestBackend>) -> usize {
        screen_of(terminal).matches('▀').count()
    }

    #[test]
    fn a_wide_grid_draws_the_selected_posts_picture_over_what_it_says() {
        let picture = preview::Pixels::plain(320, 400, (200, 10, 10));
        let draw = |width: u16, beside: preview::Beside<'_>| {
            let mut terminal = Terminal::new(TestBackend::new(width, 40)).unwrap();
            let mut list = TableState::default();
            list.select(Some(0));
            let mut seen = Seen::default();
            terminal
                .draw(|frame| {
                    draw_grid(
                        frame,
                        &grid(),
                        false,
                        &tui::me(),
                        &mut list,
                        "",
                        true,
                        beside,
                        &mut seen,
                    );
                })
                .unwrap();
            (terminal, seen.beside)
        };
        let row_of = |terminal: &Terminal<TestBackend>, text: &str| {
            screen_of(terminal)
                .lines()
                .position(|line| line.contains(text))
                .unwrap_or_else(|| panic!("{}", screen_of(terminal)))
        };

        let on = preview::Beside {
            on: true,
            picture: None,
            cover: false,
        };
        let (waiting, room) = draw(120, on);
        assert!(room, "the frame has room for a picture");
        assert_eq!(blocks(&waiting), 0, "and none has arrived");
        let (arrived, _) = draw(
            120,
            preview::Beside {
                picture: Some(&picture),
                ..on
            },
        );
        assert!(blocks(&arrived) > 0, "{}", screen_of(&arrived));
        assert_eq!(
            row_of(&waiting, "@someone · 2 items"),
            row_of(&arrived, "@someone · 2 items"),
            "the text does not move when the picture arrives"
        );

        let (plain, room) = draw(120, preview::Beside::default());
        assert!(!room);
        assert_eq!(blocks(&plain), 0);
        assert!(
            row_of(&plain, "@someone · 2 items") < row_of(&waiting, "@someone · 2 items"),
            "with no pictures the text starts at the top"
        );
        let (narrow, room) = draw(100, on);
        assert!(!room, "no panel, no picture to fetch");
        assert_eq!(blocks(&narrow), 0);
    }

    #[test]
    fn a_post_draws_the_item_on_screen_beside_its_text() {
        let picture = preview::Pixels::plain(320, 400, (10, 200, 10));
        let mut detail = Detail::new(post(), None);
        let draw = |detail: &Detail, width: u16, beside: preview::Beside<'_>| {
            let mut terminal = Terminal::new(TestBackend::new(width, 30)).unwrap();
            let mut seen = Seen::default();
            terminal
                .draw(|frame| {
                    draw_post(
                        frame,
                        detail,
                        "esc back",
                        &tui::me(),
                        "",
                        true,
                        beside,
                        &mut seen,
                    );
                })
                .unwrap();
            (terminal, seen)
        };
        let shown = preview::Beside {
            on: true,
            picture: Some(&picture),
            cover: false,
        };

        let (wide, seen) = draw(&detail, 160, shown);
        assert!(seen.beside);
        assert!(blocks(&wide) > 0, "{}", screen_of(&wide));
        assert_eq!((seen.page_rows, seen.text_width), (26, 154 - 2 - 52));
        assert!(!screen_of(&wide).contains("the video's cover"));

        detail.item = 1;
        let (video, _) = draw(
            &detail,
            160,
            preview::Beside {
                cover: true,
                ..shown
            },
        );
        assert!(
            screen_of(&video).contains("the video's cover"),
            "{}",
            screen_of(&video)
        );

        let (narrow, seen) = draw(&detail, 80, shown);
        assert!(!seen.beside, "the text keeps its columns first");
        assert_eq!(blocks(&narrow), 0);
        assert_eq!(seen.text_width, 74);
        let (plain, seen) = draw(&detail, 160, preview::Beside::default());
        assert!(!seen.beside);
        assert_eq!(blocks(&plain), 0);
        assert_eq!(seen.text_width, 154);
    }
}

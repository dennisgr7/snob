use std::path::PathBuf;

use anyhow::Result;
use console::measure_text_width;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{Block, BorderType, Cell, Padding, Paragraph, Row, Table, TableState, Wrap};
use snob_core::model::{ListKind, User, printable};
use snob_core::outcome::Outcome;
use snob_engine::actions::highlights::{Highlight, Tray};
use snob_engine::actions::lists::scan::Scan;
use snob_engine::actions::lists::{self as engine};
use snob_engine::actions::media::{self, Story};
use snob_engine::actions::posts::Fetched;
use snob_engine::actions::profile::{self, Picture};
use snob_engine::api::{self, Failure, Who, Yes};
use snob_engine::foundations::pager;
use snob_engine::local::paths::AppPaths;
use snob_engine::local::secrets::SecretStore;
use snob_engine::session::app::{Acting, Viewer};

use crate::commands::common;
use crate::commands::profile::{Profile, Visibility, badges};
use crate::report;
use crate::ui::accounts::{self, Browsed, Picked};
use crate::ui::browser::busy::Busy;
use crate::ui::browser::input::{
    self, Action, Raw, Stopped, action_of, page, watching_cancel_keys,
};
use crate::ui::browser::scratch::Scratch;
use crate::ui::help;
use crate::ui::highlights::{Folder, empty_note, folder_title, keep_folder, stem_of, walk_in};
use crate::ui::people::Shelf;
use crate::ui::preview;
use crate::ui::theme::Role;
use crate::ui::tui::{self, Tui};

const MAX_AGE: std::time::Duration = engine::DEFAULT_MAX_AGE;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Level {
    Card,
    Actions { selected: usize },
    Stories,
    Inside { index: usize },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CardRow {
    Actions,
    Picture,
    Stories,
    FollowedBy,
    Counts,
    Highlights,
}

fn card_rows(profile: &Profile) -> Vec<CardRow> {
    card_rows_of(profile, false)
}

fn card_rows_of(profile: &Profile, pictured: bool) -> Vec<CardRow> {
    let mut rows = Vec::new();
    if pictured {
        rows.push(CardRow::Picture);
    }
    rows.push(CardRow::Actions);
    if matches!(&profile.stories, Some(Visibility::Shown(items)) if !items.is_empty()) {
        rows.push(CardRow::Stories);
    }
    if profile.mutual.as_ref().is_some_and(|m| m.count > 0) {
        rows.push(CardRow::FollowedBy);
    }
    rows.push(CardRow::Counts);
    if matches!(&profile.highlights, Visibility::Shown(list) if !list.is_empty()) {
        rows.push(CardRow::Highlights);
    }
    rows
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ask {
    None,
    Scan,
    List(ListKind),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Answer {
    Yes,
    No,
    Interrupt,
    Ignored,
}

pub(crate) fn answer(key: KeyEvent) -> Answer {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let plain = !ctrl && !key.modifiers.contains(KeyModifiers::ALT);
    match key.code {
        KeyCode::Char('c') if ctrl => Answer::Interrupt,
        KeyCode::Char('y' | 'Y') if plain => Answer::Yes,
        KeyCode::Char('n' | 'N') | KeyCode::Esc if plain => Answer::No,
        _ => Answer::Ignored,
    }
}

struct State {
    level: Level,
    row: usize,
    counts_col: usize,
    hl_col: usize,
    stories_selected: usize,
    ask: Ask,
}

struct Media {
    stories: Vec<Story>,
    stories_opened: Vec<Option<PathBuf>>,
    tray: Tray,
    folders: Vec<Folder>,
    mutual: Option<Vec<User>>,
    pfp: Option<Picture>,
    pfp_opened: Option<PathBuf>,
    pfp_is_a_request: bool,
    pictured: bool,
    avatar: Option<preview::Pixels>,
    pictures: bool,
    side: Option<preview::Pixels>,
}

impl Media {
    fn item_under_the_cursor(&self, state: &State) -> Option<&Story> {
        match state.level {
            Level::Stories => self.stories.get(state.stories_selected),
            Level::Inside { index } => {
                let folder = self.folders.get(index)?;
                folder.items.as_deref()?.get(folder.selected)
            }
            Level::Card | Level::Actions { .. } => None,
        }
    }

    fn beside(&self, state: &State) -> preview::Beside<'_> {
        preview::Beside {
            on: self.pictures,
            picture: self.side.as_ref(),
            cover: self
                .item_under_the_cursor(state)
                .is_some_and(|item| item.kind == media::Kind::Video),
        }
    }
}

fn want_pictures(
    profile: &Profile,
    media: &mut Media,
    state: &State,
    gallery: &mut preview::Gallery<'_>,
    room: bool,
) {
    let side = media
        .item_under_the_cursor(state)
        .and_then(|item| item.thumb.clone());
    media.side = side
        .as_deref()
        .and_then(|address| gallery.get(address))
        .cloned();
    let avatar = adopt_avatar(profile, media, gallery);
    let wanted = match state.level {
        Level::Card | Level::Actions { .. } => avatar,
        Level::Stories | Level::Inside { .. } => side.as_deref().filter(|_| media.pictures && room),
    };
    gallery.want(wanted);
}

fn adopt_avatar<'p>(
    profile: &'p Profile,
    media: &mut Media,
    gallery: &preview::Gallery<'_>,
) -> Option<&'p str> {
    let address = profile.pfp_url.as_deref().filter(|_| media.pictured)?;
    if media.avatar.is_none() {
        media.avatar = gallery.get(address).cloned();
    }
    media.avatar.is_none().then_some(address)
}

fn pictured(profile: &Profile) -> bool {
    preview::Gallery::draws() && !profile.pfp_anonymous && profile.pfp_url.is_some()
}

impl Media {
    fn of(profile: &Profile) -> Self {
        let stories = match &profile.stories {
            Some(Visibility::Shown(items)) => items.clone(),
            Some(Visibility::Hidden) | None => Vec::new(),
        };
        let tray = Tray {
            username: profile.username.clone(),
            entries: match &profile.highlights {
                Visibility::Shown(list) => list.clone(),
                Visibility::Hidden => Vec::new(),
            },
        };
        Self {
            stories_opened: vec![None; stories.len()],
            folders: Folder::for_tray(&tray),
            stories,
            tray,
            mutual: None,
            pfp: None,
            pfp_opened: None,
            pfp_is_a_request: false,
            pictured: false,
            avatar: None,
            pictures: false,
            side: None,
        }
    }
}

fn picture_is_a_request(app: &Acting, profile: &Profile) -> bool {
    profile.pfp_full_size.is_none() && !app.has_page()
}

pub async fn card_posts(app: &Acting, profile: &Profile) -> Result<Fetched> {
    let own = app.viewer().pk == profile.pk;
    if profile.is_private && !own && !profile.relation.is_some_and(|relation| relation.you_follow) {
        return Ok(Fetched::Hidden {
            username: profile.username.clone(),
        });
    }
    let mut grid =
        snob_engine::actions::posts::first_page(app, &profile.username, profile.pk, None).await?;
    grid.declared = profile.posts;
    Ok(Fetched::Grid(grid))
}

enum After {
    Stay(String),
    Leave(Outcome),
}

pub async fn browse(
    app: &mut Acting,
    profile: &Profile,
    typed: Option<&str>,
    paths: &AppPaths,
    secrets: &SecretStore,
    mut note: String,
) -> Result<Browsed> {
    let scratch = Scratch::open(paths)?;

    let mut tui =
        tui::claim_fullscreen("--no-interactive prints the profile; --format and -o shape it")?;

    let viewer = app.viewer().clone();
    let own = viewer.pk == profile.pk;
    let pictured = pictured(profile);
    let rows = card_rows_of(profile, pictured);
    let mut state = State {
        level: Level::Card,
        row: 0,
        counts_col: 0,
        hl_col: 0,
        stories_selected: 0,
        ask: Ask::None,
    };
    let mut media = Media::of(profile);
    media.pictured = pictured;
    media.pictures = preview::Gallery::draws();
    let mut gallery = preview::Gallery::new();

    let colors = tui::colors_enabled();
    let mut receipts: Vec<String> = Vec::new();
    let mut list = TableState::default();
    let mut page_rows = 1usize;
    let mut switch_to: Option<Viewer> = None;

    macro_rules! level_frame {
        () => {
            |frame: &mut Frame<'_>| {
                draw_level(
                    frame,
                    profile,
                    &media,
                    &state,
                    &rows,
                    own,
                    &viewer,
                    &note,
                    colors,
                    &mut list,
                    &mut page_rows,
                );
            }
        };
    }

    let outcome: Result<Outcome> = async {
        loop {
            let room = crate::ui::stories::room_for_a_picture(&tui, crate::ui::stories::STORY);
            want_pictures(profile, &mut media, &state, &mut gallery, room);
            match state.level {
                Level::Stories => list.select(Some(state.stories_selected)),
                Level::Inside { index } => list.select(Some(media.folders[index].selected)),
                Level::Card | Level::Actions { .. } => {}
            }
            tui.terminal.draw(|frame| {
                draw_level(
                    frame,
                    profile,
                    &media,
                    &state,
                    &rows,
                    own,
                    &viewer,
                    &note,
                    colors,
                    &mut list,
                    &mut page_rows,
                );
            })?;

            let event = gallery
                .read(|address| Box::pin(app.download_preview(&address)))
                .await
                .map_err(input::unreadable)?;
            let key = match event {
                Raw::Tick | Raw::Resized | Raw::Paste(_) => continue,
                Raw::Key(key) => key,
            };
            let plain = !key
                .modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
            if state.ask == Ask::None {
                note.clear();
            }

            if state.ask != Ask::None {
                match answer(key) {
                    Answer::Interrupt => break Ok(Outcome::Interrupted),
                    Answer::Yes => {
                        let pending = std::mem::replace(&mut state.ask, Ask::None);
                        let after = match pending {
                            Ask::List(kind) => {
                                consent_was_given(app, typed, own);
                                walk_and_open(
                                    app,
                                    &mut tui,
                                    &mut receipts,
                                    &scratch,
                                    typed,
                                    profile,
                                    kind,
                                )
                                .await?
                            }
                            Ask::Scan => {
                                consent_was_given(app, typed, own);
                                scan_and_open(
                                    app,
                                    &mut tui,
                                    &mut receipts,
                                    &scratch,
                                    typed,
                                    profile,
                                )
                                .await?
                            }
                            Ask::None => After::Stay(String::new()),
                        };
                        match after {
                            After::Stay(text) => note = text,
                            After::Leave(code) => break Ok(code),
                        }
                    }
                    Answer::No => {
                        state.ask = Ask::None;
                        note = "Nothing walked".to_string();
                    }
                    Answer::Ignored => {}
                }
                continue;
            }

            if action_of(key) == Action::Accounts {
                let picked = accounts::pick(&mut tui, secrets, paths, &viewer, |frame| {
                    draw_level(
                        frame,
                        profile,
                        &media,
                        &state,
                        &rows,
                        own,
                        &viewer,
                        &note,
                        colors,
                        &mut list,
                        &mut page_rows,
                    );
                })
                .await?;
                match picked {
                    Picked::Stay => {}
                    Picked::Switch(to) => {
                        switch_to = Some(to);
                        break Ok(Outcome::Ok);
                    }
                    Picked::Leave(code) => break Ok(code),
                }
                continue;
            }

            match action_of(key) {
                Action::Web => {
                    note = tui::web_note(&tui::page_of(&profile.username), &mut receipts);
                    continue;
                }
                Action::Help => {
                    let (title, keys) = match state.level {
                        Level::Card if pictured => ("Profile", preview::with_key(CARD_KEYS)),
                        Level::Card => ("Profile", CARD_KEYS.to_vec()),
                        Level::Actions { .. } => ("Actions", preview::with_key(ACTIONS_KEYS)),
                        Level::Stories => (
                            "Stories",
                            preview::with_key(crate::ui::stories::FOLDER_KEYS),
                        ),
                        Level::Inside { .. } => (
                            "A highlight",
                            preview::with_key(crate::ui::stories::FOLDER_KEYS),
                        ),
                    };
                    help::show(&mut tui, title, &keys, level_frame!())?;
                    continue;
                }
                _ => {}
            }
            if state.level == Level::Card && asks_about(key) {
                if says_something(profile) {
                    show_about(&mut tui, profile, level_frame!())?;
                } else {
                    note = nothing_said(profile);
                }
                continue;
            }

            let level_before = state.level;
            let on_the_picture = state.level == Level::Card
                && rows[state.row.min(rows.len() - 1)] == CardRow::Picture
                && matches!(
                    action_of(key),
                    Action::Open | Action::Download | Action::Preview
                );
            let level_of_the_key = if on_the_picture {
                Level::Actions { selected: 0 }
            } else {
                state.level
            };
            match level_of_the_key {
                Level::Card => {
                    let here = rows[state.row.min(rows.len() - 1)];
                    if plain && matches!(here, CardRow::Counts | CardRow::Highlights) {
                        let (col, len) = match here {
                            CardRow::Counts => (&mut state.counts_col, 3),
                            CardRow::Highlights => (&mut state.hl_col, media.tray.entries.len()),
                            _ => unreachable!(),
                        };
                        match key.code {
                            KeyCode::Left | KeyCode::Char('h') => {
                                *col = col.saturating_sub(1);
                                continue;
                            }
                            KeyCode::Right | KeyCode::Char('l') => {
                                *col = (*col + 1).min(len.saturating_sub(1));
                                continue;
                            }
                            _ => {}
                        }
                    }
                    match action_of(key) {
                        Action::Up => state.row = state.row.saturating_sub(1),
                        Action::Down => state.row = (state.row + 1).min(rows.len() - 1),
                        Action::First => state.row = 0,
                        Action::Last => state.row = rows.len() - 1,
                        Action::Open => match here {
                            CardRow::Actions => state.level = Level::Actions { selected: 0 },
                            CardRow::Picture => {}
                            CardRow::Stories => state.level = Level::Stories,
                            CardRow::FollowedBy => {
                                match followed_by_open(
                                    app,
                                    &mut tui,
                                    &mut receipts,
                                    &scratch,
                                    profile,
                                    &mut media,
                                )
                                .await?
                                {
                                    After::Stay(text) => note = text,
                                    After::Leave(code) => break Ok(code),
                                }
                            }
                            CardRow::Counts => match state.counts_col {
                                0 if profile.posts == Some(0) => {
                                    note = "No posts".to_string();
                                }
                                0 => {
                                    let busy = Busy::begin(
                                        &mut tui,
                                        "Reading the posts...",
                                        level_frame!(),
                                    )?;
                                    let (read, stopped) = busy
                                        .run(&mut tui, app.cancel(), card_posts(app, profile))
                                        .await;
                                    if let Some(code) = stopped.leave() {
                                        break Ok(code);
                                    }
                                    match read {
                                        Err(e) => note = format!("Could not read the posts: {e}"),
                                        Ok(Fetched::Hidden { .. }) => {
                                            note = "The posts are for followers only".to_string();
                                        }
                                        Ok(Fetched::Grid(grid)) if grid.posts.is_empty() => {
                                            note = "No posts".to_string();
                                        }
                                        Ok(Fetched::Grid(grid)) => {
                                            let left = Box::pin(crate::ui::posts::browse_grid_in(
                                                &mut tui,
                                                &scratch,
                                                app,
                                                grid,
                                                &mut receipts,
                                            ))
                                            .await?;
                                            if let Some(code) = left {
                                                break Ok(code);
                                            }
                                            tui.terminal.clear()?;
                                        }
                                    }
                                }
                                col => {
                                    let kind = if col == 1 {
                                        ListKind::Followers
                                    } else {
                                        ListKind::Following
                                    };
                                    match list_open(
                                        app,
                                        &mut tui,
                                        &mut receipts,
                                        &scratch,
                                        profile,
                                        kind,
                                        &mut state,
                                    )
                                    .await?
                                    {
                                        After::Stay(text) => note = text,
                                        After::Leave(code) => break Ok(code),
                                    }
                                }
                            },
                            CardRow::Highlights => {
                                let index = state.hl_col;
                                let busy = Busy::begin(
                                    &mut tui,
                                    format!("Opening highlight {}...", index + 1),
                                    level_frame!(),
                                )?;
                                let (result, stopped) = busy
                                    .run(
                                        &mut tui,
                                        app.cancel(),
                                        walk_in(app, &media.tray, index, &mut media.folders),
                                    )
                                    .await;
                                match result {
                                    Ok(true) => state.level = Level::Inside { index },
                                    Ok(false) => note = empty_note(index),
                                    Err(e) => note = format!("Could not open it: {e}"),
                                }
                                if let Some(code) = stopped.leave() {
                                    break Ok(code);
                                }
                            }
                        },
                        Action::Download => {
                            if here == CardRow::Highlights {
                                let (folder_note, stopped) = watching_cancel_keys(
                                    app.cancel(),
                                    keep_folder(
                                        app,
                                        &mut tui,
                                        &media.tray,
                                        state.hl_col,
                                        &mut media.folders,
                                        &viewer,
                                        &mut receipts,
                                    ),
                                )
                                .await;
                                note = folder_note;
                                if let Some(code) = stopped.leave() {
                                    break Ok(code);
                                }
                            }
                        }
                        Action::Redraw => tui.terminal.clear()?,
                        Action::Quit => break Ok(Outcome::Ok),
                        Action::Interrupt => break Ok(Outcome::Interrupted),
                        Action::Back
                        | Action::PageUp
                        | Action::PageDown
                        | Action::Accounts
                        | Action::Web
                        | Action::Help
                        | Action::Preview
                        | Action::None => {}
                    }
                }
                Level::Actions { selected } => {
                    if plain && key.code == KeyCode::Esc {
                        state.level = Level::Card;
                        continue;
                    }
                    match action_of(key) {
                        Action::Up => state.level = Level::Actions { selected: 0 },
                        Action::Down => state.level = Level::Actions { selected: 1 },
                        Action::Open => {
                            if selected == 0 {
                                let busy = Busy::begin(
                                    &mut tui,
                                    "Opening the picture...",
                                    level_frame!(),
                                )?;
                                let (text, stopped) = busy
                                    .run(
                                        &mut tui,
                                        app.cancel(),
                                        pfp_open(app, profile, &mut media, &scratch),
                                    )
                                    .await;
                                note = text;
                                if let Some(code) = stopped.leave() {
                                    break Ok(code);
                                }
                            } else {
                                state.ask = Ask::Scan;
                                state.level = Level::Card;
                            }
                        }
                        Action::Download => {
                            if selected == 0 {
                                let busy =
                                    Busy::begin(&mut tui, "Saving the picture...", level_frame!())?;
                                let (text, stopped) = busy
                                    .run(
                                        &mut tui,
                                        app.cancel(),
                                        pfp_keep(app, profile, &mut media, &mut receipts),
                                    )
                                    .await;
                                note = text;
                                if let Some(code) = stopped.leave() {
                                    break Ok(code);
                                }
                            }
                        }
                        Action::Preview => {
                            if selected == 0 {
                                if let Some(why) = preview::refused(None) {
                                    note = why;
                                    continue;
                                }
                                let busy = Busy::begin(
                                    &mut tui,
                                    "Fetching the picture...",
                                    level_frame!(),
                                )?;
                                let (fetched, stopped) = busy
                                    .run(
                                        &mut tui,
                                        app.cancel(),
                                        ensure_pfp(app, profile, &mut media),
                                    )
                                    .await;
                                if let Some(code) = stopped.leave() {
                                    break Ok(code);
                                }
                                note = match (fetched, media.pfp.as_ref()) {
                                    (Err(e), _) => could_not_fetch_the_picture(&e),
                                    (Ok(()), Some(picture)) => preview::show(
                                        &mut tui,
                                        &picture_name(profile),
                                        &picture.bytes,
                                        level_frame!(),
                                    )?,
                                    (Ok(()), None) => String::new(),
                                };
                            }
                        }
                        Action::Back => state.level = Level::Card,
                        Action::Redraw => tui.terminal.clear()?,
                        Action::Quit => break Ok(Outcome::Ok),
                        Action::Interrupt => break Ok(Outcome::Interrupted),
                        _ => {}
                    }
                }
                Level::Stories => {
                    if plain && key.code == KeyCode::Esc {
                        state.level = Level::Card;
                        continue;
                    }
                    let total = media.stories.len();
                    match action_of(key) {
                        Action::Up => {
                            state.stories_selected = state.stories_selected.saturating_sub(1)
                        }
                        Action::Down => {
                            state.stories_selected =
                                (state.stories_selected + 1).min(total.saturating_sub(1));
                        }
                        Action::PageUp => {
                            state.stories_selected =
                                state.stories_selected.saturating_sub(page(page_rows));
                        }
                        Action::PageDown => {
                            state.stories_selected = (state.stories_selected + page(page_rows))
                                .min(total.saturating_sub(1));
                        }
                        Action::First => state.stories_selected = 0,
                        Action::Last => state.stories_selected = total.saturating_sub(1),
                        Action::Open => {
                            let busy = Busy::begin(
                                &mut tui,
                                format!("Opening story {}...", state.stories_selected + 1),
                                level_frame!(),
                            )?;
                            let (text, stopped) = story_open(
                                busy,
                                &mut tui,
                                app,
                                profile,
                                &mut media,
                                state.stories_selected,
                                &scratch,
                            )
                            .await;
                            note = text;
                            if let Some(code) = stopped.leave() {
                                break Ok(code);
                            }
                        }
                        Action::Download => {
                            let busy = Busy::begin(
                                &mut tui,
                                format!("Saving story {}...", state.stories_selected + 1),
                                level_frame!(),
                            )?;
                            let (text, stopped) = story_keep(
                                busy,
                                &mut tui,
                                app,
                                profile,
                                &mut media,
                                state.stories_selected,
                                &mut receipts,
                            )
                            .await;
                            note = text;
                            if let Some(code) = stopped.leave() {
                                break Ok(code);
                            }
                        }
                        Action::Back => state.level = Level::Card,
                        Action::Redraw => tui.terminal.clear()?,
                        Action::Quit => break Ok(Outcome::Ok),
                        Action::Interrupt => break Ok(Outcome::Interrupted),
                        Action::Preview => {
                            let at = state.stories_selected;
                            let kind = media.stories.get(at).map(|story| story.kind);
                            if let Some(why) = preview::refused(kind) {
                                note = why;
                                continue;
                            }
                            let busy = Busy::begin(
                                &mut tui,
                                format!("Fetching story {}...", at + 1),
                                level_frame!(),
                            )?;
                            let (file, stopped) = story_fetched(
                                busy, &mut tui, app, profile, &mut media, at, &scratch,
                            )
                            .await;
                            if let Some(code) = stopped.leave() {
                                break Ok(code);
                            }
                            note = preview::show_file(&mut tui, file, level_frame!())?;
                        }
                        Action::Accounts | Action::Web | Action::Help | Action::None => {}
                    }
                }
                Level::Inside { index } => {
                    if plain && key.code == KeyCode::Esc {
                        state.level = Level::Card;
                        continue;
                    }
                    let stem = stem_of(&media.tray, index);
                    let folder = &mut media.folders[index];
                    let items = folder.items.as_deref().unwrap_or_default();
                    let total = items.len();
                    match action_of(key) {
                        Action::Up => folder.selected = folder.selected.saturating_sub(1),
                        Action::Down => {
                            folder.selected = (folder.selected + 1).min(total.saturating_sub(1));
                        }
                        Action::PageUp => {
                            folder.selected = folder.selected.saturating_sub(page(page_rows));
                        }
                        Action::PageDown => {
                            folder.selected =
                                (folder.selected + page(page_rows)).min(total.saturating_sub(1));
                        }
                        Action::First => folder.selected = 0,
                        Action::Last => folder.selected = total.saturating_sub(1),
                        Action::Open => {
                            let busy = Busy::begin(
                                &mut tui,
                                format!("Opening item {}...", folder.selected + 1),
                                level_frame!(),
                            )?;
                            let folder = &mut media.folders[index];
                            let items = folder.items.as_deref().unwrap_or_default();
                            let (result, stopped) = busy
                                .run(
                                    &mut tui,
                                    app.cancel(),
                                    crate::ui::stories::open(
                                        app,
                                        &stem,
                                        items,
                                        folder.selected,
                                        &scratch,
                                        &mut folder.opened,
                                    ),
                                )
                                .await;
                            note = tui::opened_note(result);
                            if let Some(code) = stopped.leave() {
                                break Ok(code);
                            }
                        }
                        Action::Download => {
                            let busy = Busy::begin(
                                &mut tui,
                                format!("Saving item {}...", folder.selected + 1),
                                level_frame!(),
                            )?;
                            let folder = &mut media.folders[index];
                            let items = folder.items.as_deref().unwrap_or_default();
                            let (result, stopped) = busy
                                .run(
                                    &mut tui,
                                    app.cancel(),
                                    crate::ui::stories::keep(
                                        app,
                                        &stem,
                                        items,
                                        folder.selected,
                                        &folder.opened,
                                        &media::Videos::Compat { say_how: false },
                                    ),
                                )
                                .await;
                            note = tui::kept_note(result, &mut receipts);
                            if let Some(code) = stopped.leave() {
                                break Ok(code);
                            }
                        }
                        Action::Back => state.level = Level::Card,
                        Action::Redraw => tui.terminal.clear()?,
                        Action::Quit => break Ok(Outcome::Ok),
                        Action::Interrupt => break Ok(Outcome::Interrupted),
                        Action::Preview => {
                            let at = folder.selected;
                            let kind = items.get(at).map(|item| item.kind);
                            if let Some(why) = preview::refused(kind) {
                                note = why;
                                continue;
                            }
                            let busy = Busy::begin(
                                &mut tui,
                                format!("Fetching item {}...", at + 1),
                                level_frame!(),
                            )?;
                            let folder = &mut media.folders[index];
                            let items = folder.items.as_deref().unwrap_or_default();
                            let (file, stopped) = busy
                                .run(
                                    &mut tui,
                                    app.cancel(),
                                    crate::ui::stories::fetched(
                                        app,
                                        &stem,
                                        items,
                                        at,
                                        &scratch,
                                        &mut folder.opened,
                                    ),
                                )
                                .await;
                            if let Some(code) = stopped.leave() {
                                break Ok(code);
                            }
                            note = preview::show_file(&mut tui, file, level_frame!())?;
                        }
                        Action::Accounts | Action::Web | Action::Help | Action::None => {}
                    }
                }
            }
            if state.level != level_before {
                list = TableState::default();
            }
        }
    }
    .await;

    drop(tui);
    tui::print_receipts(&receipts);
    outcome.map(|code| Browsed::of(code, switch_to))
}

#[expect(clippy::too_many_arguments, reason = "one frame's worth of state")]
fn draw_level(
    frame: &mut Frame<'_>,
    profile: &Profile,
    media: &Media,
    state: &State,
    rows: &[CardRow],
    own: bool,
    viewer: &Viewer,
    note: &str,
    colors: bool,
    list: &mut TableState,
    page_rows: &mut usize,
) {
    match state.level {
        Level::Card => draw_card(
            frame, profile, media, state, rows, own, viewer, note, colors,
        ),
        Level::Actions { selected } => {
            draw_card(
                frame, profile, media, state, rows, own, viewer, note, colors,
            );
            draw_actions_panel(frame, profile, selected, note, colors);
        }
        Level::Stories => crate::ui::stories::draw_items_view(
            frame,
            stories_title(profile, media),
            crate::ui::stories::FOLDER_HINT,
            &media.stories,
            true,
            viewer,
            list,
            note,
            colors,
            media.beside(state),
            page_rows,
        ),
        Level::Inside { index } => {
            let folder = &media.folders[index];
            let items = folder.items.as_deref().unwrap_or_default();
            crate::ui::stories::draw_items_view(
                frame,
                folder_title(
                    &profile.username,
                    &media.tray.entries[index],
                    index,
                    items.len(),
                ),
                crate::ui::stories::FOLDER_HINT,
                items,
                false,
                viewer,
                list,
                note,
                colors,
                media.beside(state),
                page_rows,
            );
        }
    }
}

fn entry_title(entry: &Highlight) -> String {
    if entry.title.is_empty() {
        "(untitled)".to_string()
    } else {
        entry.title.clone()
    }
}

fn consent_was_given(app: &mut Acting, typed: Option<&str>, own: bool) {
    if !own && let Some(name) = typed {
        app.record_consent(engine::target::clean(name));
    }
}

fn list_query(typed: Option<&str>) -> engine::ListQuery {
    engine::ListQuery {
        target: typed.map(str::to_string),
        yes: true,
        refresh: false,
        cache: false,
        max_age: MAX_AGE,
        no_resume: false,
        max_pages: None,
        over_budget: Some(pager::OverBudget::Pause),
        walk_at_most_every: None,
    }
}

fn subject_of(profile: &Profile) -> String {
    format!("@{}", printable(&profile.username))
}

async fn list_open(
    app: &mut Acting,
    tui: &mut Tui,
    receipts: &mut Vec<String>,
    scratch: &Scratch,
    profile: &Profile,
    kind: ListKind,
    state: &mut State,
) -> Result<After> {
    let declared = match kind {
        ListKind::Followers => profile.followers,
        ListKind::Following => profile.following,
    };
    if let Some(people) =
        engine::freshness::fresh_members(app, profile.pk, kind, declared, MAX_AGE)?
    {
        let shelf = Shelf::flat(
            format!("{kind} of {}", subject_of(profile)),
            &people,
            app.viewer().clone(),
        );
        let code = crate::ui::people::browse_in(tui, app, &shelf, scratch, receipts).await?;
        if code == Outcome::Interrupted {
            return Ok(After::Leave(code));
        }
        return Ok(After::Stay(format!(
            "{}, from the stored list",
            report::count(people.len(), "account")
        )));
    }
    state.ask = Ask::List(kind);
    Ok(After::Stay(String::new()))
}

async fn walk_and_open(
    app: &mut Acting,
    tui: &mut Tui,
    receipts: &mut Vec<String>,
    scratch: &Scratch,
    typed: Option<&str>,
    profile: &Profile,
    kind: ListKind,
) -> Result<After> {
    let _ = tui.suspend();
    let subject = subject_of(profile);
    let query = list_query(typed);
    let result = common::walk_named(app, &query, kind, &subject, |_| Ok(())).await;
    app.progress().finish();
    let (people, outcome) = match result {
        Ok(pair) => pair,
        Err(e) => return stay_or_leave(app, tui, e),
    };
    if app.cancel().is_canceled() {
        return Ok(After::Leave(Outcome::Interrupted));
    }
    tui.resume()?;
    let short = report::why_short(&outcome)
        .map(|why| format!(" · INCOMPLETE: {why}"))
        .unwrap_or_default();
    if people.is_empty() {
        return Ok(After::Stay(format!("The {kind} list is empty{short}")));
    }
    let shelf = Shelf::flat(
        format!("{kind} of {subject}"),
        &people,
        app.viewer().clone(),
    );
    let code = crate::ui::people::browse_in(tui, app, &shelf, scratch, receipts).await?;
    if code == Outcome::Interrupted {
        return Ok(After::Leave(code));
    }
    Ok(After::Stay(format!(
        "{} · {}{short}",
        report::count(people.len(), "account"),
        report::count(outcome.requests, "request")
    )))
}

async fn scan_and_open(
    app: &mut Acting,
    tui: &mut Tui,
    receipts: &mut Vec<String>,
    scratch: &Scratch,
    typed: Option<&str>,
    profile: &Profile,
) -> Result<After> {
    let _ = tui.suspend();
    let subject = subject_of(profile);
    let walk = api::lists::Walk {
        max_age: MAX_AGE,
        ..api::lists::Walk::of(typed.map(str::to_string))
    };
    let result = scan(Who::Pk(app.viewer().pk), walk).await;
    app.progress().finish();
    if app.cancel().is_canceled() {
        return Ok(After::Leave(Outcome::Interrupted));
    }
    let scanned = match result {
        Ok(scanned) => scanned,
        Err(failure) => {
            tui.resume()?;
            let e = common::in_a_walks_words(failure, typed);
            return Ok(After::Stay(format!("Not crossed: {e}")));
        }
    };
    tui.resume()?;

    let engine::cross::Scanned {
        followers,
        following,
        ..
    } = &*scanned.scanned;
    let sets =
        crate::ui::people::scan_sets(followers, following, &snob_core::filters::Filter::default());
    let shelf = Shelf::tray(format!("scan of {subject}"), &sets, app.viewer().clone());
    let code = crate::ui::people::browse_in(tui, app, &shelf, scratch, receipts).await?;
    if code == Outcome::Interrupted {
        return Ok(After::Leave(code));
    }
    Ok(After::Stay(format!(
        "Scanned · {}",
        report::count(scanned.requests(), "request")
    )))
}

pub async fn scan(who: Who, walk: api::lists::Walk) -> std::result::Result<Scan, Failure> {
    let request = api::lists::scan::Request {
        walk,
        filter: snob_core::filters::Filter::default(),
    };
    crate::case::try_run_with::<api::lists::Scan>(who, true, Some(Yes::Person), request).await
}

async fn followed_by_open(
    app: &mut Acting,
    tui: &mut Tui,
    receipts: &mut Vec<String>,
    scratch: &Scratch,
    profile: &Profile,
    media: &mut Media,
) -> Result<After> {
    let Some(mutual) = profile.mutual.as_ref() else {
        return Ok(After::Stay(String::new()));
    };
    if media.mutual.is_none() {
        let _ = tui.suspend();
        eprintln!(
            "Walking the accounts you follow that follow @{}...",
            printable(&profile.username)
        );
        let walked = profile::mutuals(
            app,
            profile.pk,
            &profile.username,
            mutual.count,
            mutual.preview.clone(),
        )
        .await;
        app.progress().finish();
        match walked {
            Ok(list) => media.mutual = Some(list.people),
            Err(e) => return stay_or_leave(app, tui, e),
        }
        if app.cancel().is_canceled() {
            return Ok(After::Leave(Outcome::Interrupted));
        }
        tui.resume()?;
    }
    let people = media.mutual.as_deref().unwrap_or_default();
    if people.is_empty() {
        return Ok(After::Stay("The mutual list came back empty".to_string()));
    }
    let shelf = Shelf::flat(
        format!("followed by, of {}", subject_of(profile)),
        people,
        app.viewer().clone(),
    );
    let code = crate::ui::people::browse_in(tui, app, &shelf, scratch, receipts).await?;
    if code == Outcome::Interrupted {
        return Ok(After::Leave(code));
    }
    Ok(After::Stay(format!(
        "{} you follow",
        report::count(people.len(), "account")
    )))
}

fn stay_or_leave(app: &Acting, tui: &mut Tui, error: anyhow::Error) -> Result<After> {
    if app.cancel().is_canceled() {
        return Ok(After::Leave(Outcome::Interrupted));
    }
    tui.resume()?;
    Ok(After::Stay(format!("Could not walk it: {error}")))
}

async fn pfp_open(app: &Acting, profile: &Profile, media: &mut Media, scratch: &Scratch) -> String {
    if let Err(e) = ensure_pfp(app, profile, media).await {
        return could_not_fetch_the_picture(&e);
    }
    let Some(picture) = media.pfp.as_ref() else {
        return String::new();
    };
    tui::opened_note(crate::ui::pfp::open(
        picture,
        scratch,
        &mut media.pfp_opened,
    ))
}

async fn pfp_keep(
    app: &Acting,
    profile: &Profile,
    media: &mut Media,
    receipts: &mut Vec<String>,
) -> String {
    if let Err(e) = ensure_pfp(app, profile, media).await {
        return could_not_fetch_the_picture(&e);
    }
    let Some(picture) = media.pfp.as_ref() else {
        return String::new();
    };
    tui::saved_note(crate::ui::pfp::keep(picture), receipts)
}

async fn ensure_pfp(app: &Acting, profile: &Profile, media: &mut Media) -> Result<()> {
    if media.pfp.is_none() {
        if profile.pfp_anonymous {
            return Err(profile::no_picture(&profile.username));
        }
        media.pfp = Some(
            profile::picture(
                app,
                profile.pk,
                &profile.username,
                profile.pfp_url.clone(),
                profile.pfp_full_size.clone(),
            )
            .await?,
        );
    }
    Ok(())
}

async fn story_open(
    busy: Busy,
    tui: &mut Tui,
    app: &Acting,
    profile: &Profile,
    media: &mut Media,
    index: usize,
    scratch: &Scratch,
) -> (String, Stopped) {
    let (result, stopped) = busy
        .run(
            tui,
            app.cancel(),
            crate::ui::stories::open(
                app,
                &profile.username,
                &media.stories,
                index,
                scratch,
                &mut media.stories_opened,
            ),
        )
        .await;
    (tui::opened_note(result), stopped)
}

async fn story_keep(
    busy: Busy,
    tui: &mut Tui,
    app: &Acting,
    profile: &Profile,
    media: &mut Media,
    index: usize,
    receipts: &mut Vec<String>,
) -> (String, Stopped) {
    let (result, stopped) = busy
        .run(
            tui,
            app.cancel(),
            crate::ui::stories::keep(
                app,
                &profile.username,
                &media.stories,
                index,
                &media.stories_opened,
                &media::Videos::for_the_view(),
            ),
        )
        .await;
    (tui::kept_note(result, receipts), stopped)
}

async fn story_fetched(
    busy: Busy,
    tui: &mut Tui,
    app: &Acting,
    profile: &Profile,
    media: &mut Media,
    index: usize,
    scratch: &Scratch,
) -> (Result<PathBuf>, Stopped) {
    busy.run(
        tui,
        app.cancel(),
        crate::ui::stories::fetched(
            app,
            &profile.username,
            &media.stories,
            index,
            scratch,
            &mut media.stories_opened,
        ),
    )
    .await
}

fn could_not_fetch_the_picture(error: &anyhow::Error) -> String {
    format!("Could not fetch the picture: {error}")
}

fn picture_name(profile: &Profile) -> String {
    format!("@{}", printable(&profile.username))
}

fn stories_title(profile: &Profile, media: &Media) -> String {
    format!(
        "Stories · @{} · {} up",
        printable(&profile.username),
        media.stories.len()
    )
}

fn nothing_said(profile: &Profile) -> String {
    format!(
        "@{} says nothing about itself",
        printable(&profile.username)
    )
}

fn moved(selected: usize, total: usize, page_rows: usize, action: Action) -> Option<usize> {
    let last = total.saturating_sub(1);
    Some(match action {
        Action::Up => selected.saturating_sub(1),
        Action::Down => (selected + 1).min(last),
        Action::PageUp => selected.saturating_sub(page(page_rows)),
        Action::PageDown => (selected + page(page_rows)).min(last),
        Action::First => 0,
        Action::Last => last,
        _ => return None,
    })
}

pub(crate) const PEEK_HINT: &str = "w open on the web · ? keys · esc back";

const PEEK_HINT_SHORT: &str = "w web · ? keys · esc back";

const PEEK_STORIES_HINT: &str = "↑↓ move · enter open · d save · ← back · ? keys";

const ABOUT_KEY: help::Key =
    help::key("i", "all the account says about itself", KeyCode::Char('i'));

const PEEK_KEYS: &[help::Key] = &[
    help::key("↑ ↓ j k", "move between what opens", KeyCode::Down),
    help::key(
        "enter → l",
        "open the picture, or the stories",
        KeyCode::Enter,
    ),
    help::key("d", "save the picture here", KeyCode::Char('d')),
    ABOUT_KEY,
    help::WEB,
    help::key("esc q ← h backspace", "back to the list", KeyCode::Esc),
    help::REDRAW,
    help::STOP,
];

const PEEK_STORIES_KEYS: &[help::Key] = &[
    help::MOVE,
    help::PAGE,
    help::ENDS,
    crate::ui::stories::OPEN_KEY,
    crate::ui::stories::SAVE_KEY,
    help::key("esc q ← h backspace", "back to the card", KeyCode::Left),
    help::WEB,
    help::REDRAW,
    help::STOP,
];

const CARD_KEYS: &[help::Key] = &[
    help::key("↑ ↓ j k", "move between the rows", KeyCode::Down),
    help::key("← → h l", "pick within a row", KeyCode::Right),
    help::key("g G home end", "the first row, the last", KeyCode::Home),
    help::key("enter", "open what is under the cursor", KeyCode::Enter),
    help::key(
        "d",
        "save the picture, or all of a highlight",
        KeyCode::Char('d'),
    ),
    ABOUT_KEY,
    help::ACCOUNT,
    help::WEB,
    help::REDRAW,
    help::QUIT,
    help::STOP,
];

const ACTIONS_KEYS: &[help::Key] = &[
    help::MOVE,
    help::key(
        "enter → l",
        "open the picture, or start the scan",
        KeyCode::Enter,
    ),
    help::key("d", "save the picture here", KeyCode::Char('d')),
    help::key("esc ← h backspace", "back to the card", KeyCode::Left),
    help::ACCOUNT,
    help::WEB,
    help::REDRAW,
    help::QUIT,
    help::STOP,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Peeked {
    Back,
    Interrupt,
    Browser,
    Help,
    About,
    Up,
    Down,
    Open,
    Save,
    Preview,
    Redraw,
    Ignored,
}

pub(crate) fn peek_key(key: KeyEvent) -> Peeked {
    let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
    let plain = !ctrl && !key.modifiers.contains(KeyModifiers::ALT);
    match key.code {
        KeyCode::Char('c') if ctrl => Peeked::Interrupt,
        KeyCode::Char('l') if ctrl => Peeked::Redraw,
        KeyCode::Esc | KeyCode::Char('q' | 'h') | KeyCode::Backspace | KeyCode::Left if plain => {
            Peeked::Back
        }
        KeyCode::Char('w' | 'o' | 'O') if plain => Peeked::Browser,
        KeyCode::Char('?') if plain => Peeked::Help,
        KeyCode::Char('i') if plain => Peeked::About,
        KeyCode::Char('p') if plain => Peeked::Preview,
        KeyCode::Up | KeyCode::Char('k') if plain => Peeked::Up,
        KeyCode::Down | KeyCode::Char('j') if plain => Peeked::Down,
        KeyCode::Enter | KeyCode::Right | KeyCode::Char('l') if plain => Peeked::Open,
        KeyCode::Char('d' | 'D') if plain => Peeked::Save,
        _ => Peeked::Ignored,
    }
}

fn opens_in_a_list(row: CardRow) -> bool {
    matches!(row, CardRow::Picture | CardRow::Stories)
}

fn peek_hint(focus: Option<CardRow>, several: bool, cut: bool) -> String {
    let mut hint = String::new();
    if several {
        hint.push_str("↑↓ move · ");
    }
    match focus {
        Some(CardRow::Picture) => hint.push_str("enter open · d save · "),
        Some(_) => hint.push_str("enter open · "),
        None => {}
    }
    if cut {
        hint.push_str("i bio · ");
    }
    hint.push_str(if focus.is_some() {
        PEEK_HINT_SHORT
    } else {
        PEEK_HINT
    });
    hint
}

pub(crate) async fn peek(
    tui: &mut Tui,
    app: &Acting,
    profile: &Profile,
    scratch: &Scratch,
    receipts: &mut Vec<String>,
) -> Result<Option<Outcome>> {
    let colors = tui::colors_enabled();
    let viewer = app.viewer().clone();
    let own = viewer.pk == profile.pk;
    let rows = viewing_rows(profile);
    let opening: Vec<usize> = (0..rows.len())
        .filter(|at| opens_in_a_list(rows[*at]))
        .collect();
    let mut media = Media::of(profile);
    media.pfp_is_a_request = picture_is_a_request(app, profile);
    media.pictured = pictured(profile);
    media.pictures = preview::Gallery::draws();
    let mut gallery = preview::Gallery::new();
    let mut state = State {
        level: Level::Card,
        row: opening.first().copied().unwrap_or(0),
        counts_col: 0,
        hl_col: 0,
        stories_selected: 0,
        ask: Ask::None,
    };
    let mut note = String::new();
    let mut list = TableState::default();
    let mut page_rows = 1usize;

    macro_rules! peek_frame {
        () => {
            |frame: &mut Frame<'_>| {
                draw_peek(
                    frame,
                    profile,
                    &media,
                    &state,
                    &rows,
                    own,
                    &viewer,
                    &note,
                    colors,
                    &mut list,
                    &mut page_rows,
                );
            }
        };
    }

    loop {
        let room = crate::ui::stories::room_for_a_picture(tui, crate::ui::stories::STORY);
        want_pictures(profile, &mut media, &state, &mut gallery, room);
        if state.level == Level::Stories {
            list.select(Some(state.stories_selected));
        }
        tui.terminal.draw(peek_frame!())?;
        let read = gallery
            .read(|address| Box::pin(app.download_preview(&address)))
            .await
            .map_err(input::unreadable)?;
        let key = match read {
            Raw::Tick | Raw::Resized | Raw::Paste(_) => continue,
            Raw::Key(key) => key,
        };
        note.clear();

        if state.level == Level::Stories {
            let plain = !key
                .modifiers
                .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
            if plain && key.code == KeyCode::Esc {
                state.level = Level::Card;
                continue;
            }
            let action = action_of(key);
            let total = media.stories.len();
            if let Some(to) = moved(state.stories_selected, total, page_rows, action) {
                state.stories_selected = to;
                continue;
            }
            match action {
                Action::Open => {
                    let busy = Busy::begin(
                        tui,
                        format!("Opening story {}...", state.stories_selected + 1),
                        peek_frame!(),
                    )?;
                    let (text, stopped) = story_open(
                        busy,
                        tui,
                        app,
                        profile,
                        &mut media,
                        state.stories_selected,
                        scratch,
                    )
                    .await;
                    note = text;
                    if let Some(code) = stopped.leave() {
                        return Ok(Some(code));
                    }
                }
                Action::Download => {
                    let busy = Busy::begin(
                        tui,
                        format!("Saving story {}...", state.stories_selected + 1),
                        peek_frame!(),
                    )?;
                    let (text, stopped) = story_keep(
                        busy,
                        tui,
                        app,
                        profile,
                        &mut media,
                        state.stories_selected,
                        receipts,
                    )
                    .await;
                    note = text;
                    if let Some(code) = stopped.leave() {
                        return Ok(Some(code));
                    }
                }
                Action::Back | Action::Quit => state.level = Level::Card,
                Action::Redraw => tui.terminal.clear()?,
                Action::Interrupt => return Ok(Some(Outcome::Interrupted)),
                Action::Web => {
                    note = tui::web_note(&tui::page_of(&profile.username), receipts);
                }
                Action::Help => {
                    help::show(
                        tui,
                        "Stories",
                        &preview::with_key(PEEK_STORIES_KEYS),
                        peek_frame!(),
                    )?;
                }
                Action::Preview => {
                    let at = state.stories_selected;
                    let kind = media.stories.get(at).map(|story| story.kind);
                    if let Some(why) = preview::refused(kind) {
                        note = why;
                        continue;
                    }
                    let busy =
                        Busy::begin(tui, format!("Fetching story {}...", at + 1), peek_frame!())?;
                    let (file, stopped) =
                        story_fetched(busy, tui, app, profile, &mut media, at, scratch).await;
                    if let Some(code) = stopped.leave() {
                        return Ok(Some(code));
                    }
                    note = preview::show_file(tui, file, peek_frame!())?;
                }
                Action::Up
                | Action::Down
                | Action::PageUp
                | Action::PageDown
                | Action::First
                | Action::Last
                | Action::Accounts
                | Action::None => {}
            }
            continue;
        }

        let here = opening
            .iter()
            .position(|at| *at == state.row)
            .map(|place| (place, rows[state.row]));
        match peek_key(key) {
            Peeked::Back => return Ok(None),
            Peeked::Interrupt => return Ok(Some(Outcome::Interrupted)),
            Peeked::Redraw => tui.terminal.clear()?,
            Peeked::Browser => {
                note = tui::web_note(&tui::page_of(&profile.username), receipts);
            }
            Peeked::Help => {
                help::show(tui, "Profile", &preview::with_key(PEEK_KEYS), peek_frame!())?
            }
            Peeked::About => {
                if says_something(profile) {
                    show_about(tui, profile, peek_frame!())?;
                } else {
                    note = nothing_said(profile);
                }
            }
            Peeked::Up => {
                if let Some((place, _)) = here {
                    state.row = opening[place.saturating_sub(1)];
                }
            }
            Peeked::Down => {
                if let Some((place, _)) = here {
                    state.row = opening[(place + 1).min(opening.len() - 1)];
                }
            }
            Peeked::Open => match here {
                Some((_, CardRow::Stories)) => {
                    state.level = Level::Stories;
                    list = TableState::default();
                }
                Some((_, CardRow::Picture)) => {
                    let busy = Busy::begin(tui, "Opening the picture...", peek_frame!())?;
                    let (text, stopped) = busy
                        .run(
                            tui,
                            app.cancel(),
                            pfp_open(app, profile, &mut media, scratch),
                        )
                        .await;
                    note = text;
                    if let Some(code) = stopped.leave() {
                        return Ok(Some(code));
                    }
                }
                _ => {}
            },
            Peeked::Save => {
                if let Some((_, CardRow::Picture)) = here {
                    let busy = Busy::begin(tui, "Saving the picture...", peek_frame!())?;
                    let (text, stopped) = busy
                        .run(
                            tui,
                            app.cancel(),
                            pfp_keep(app, profile, &mut media, receipts),
                        )
                        .await;
                    note = text;
                    if let Some(code) = stopped.leave() {
                        return Ok(Some(code));
                    }
                }
            }
            Peeked::Preview => {
                if let Some((_, CardRow::Picture)) = here {
                    if let Some(why) = preview::refused(None) {
                        note = why;
                        continue;
                    }
                    let busy = Busy::begin(tui, "Fetching the picture...", peek_frame!())?;
                    let (fetched, stopped) = busy
                        .run(tui, app.cancel(), ensure_pfp(app, profile, &mut media))
                        .await;
                    if let Some(code) = stopped.leave() {
                        return Ok(Some(code));
                    }
                    note = match (fetched, media.pfp.as_ref()) {
                        (Err(e), _) => could_not_fetch_the_picture(&e),
                        (Ok(()), Some(picture)) => preview::show(
                            tui,
                            &picture_name(profile),
                            &picture.bytes,
                            peek_frame!(),
                        )?,
                        (Ok(()), None) => String::new(),
                    };
                }
            }
            Peeked::Ignored => {}
        }
    }
}

#[expect(clippy::too_many_arguments, reason = "one frame's worth of state")]
fn draw_peek(
    frame: &mut Frame<'_>,
    profile: &Profile,
    media: &Media,
    state: &State,
    rows: &[CardRow],
    own: bool,
    viewer: &Viewer,
    note: &str,
    colors: bool,
    list: &mut TableState,
    page_rows: &mut usize,
) {
    if state.level == Level::Stories {
        crate::ui::stories::draw_items_view(
            frame,
            stories_title(profile, media),
            PEEK_STORIES_HINT,
            &media.stories,
            true,
            viewer,
            list,
            note,
            colors,
            media.beside(state),
            page_rows,
        );
    } else {
        card_frame(
            frame, profile, media, state, rows, own, viewer, note, colors, true,
        );
    }
}

fn viewing_rows(profile: &Profile) -> Vec<CardRow> {
    let mut rows = card_rows(profile);
    rows.retain(|row| *row != CardRow::Actions);
    if !profile.pfp_anonymous {
        rows.insert(0, CardRow::Picture);
    }
    rows
}

const CARD_MAX_W: u16 = 96;

const BIO_ROWS: usize = 6;

const BIO_ROWS_KEPT: usize = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Fit {
    bio: usize,
    gaps: bool,
    padded: bool,
    avatar: bool,
}

const AVATAR_W: u16 = 16;
const AVATAR_ROWS: u16 = AVATAR_W / 2 + 1;

const AVATAR_GAP: u16 = 3;

impl Fit {
    const WHOLE: Fit = Fit {
        bio: BIO_ROWS,
        gaps: true,
        padded: true,
        avatar: false,
    };

    fn about_width(self, text_w: usize) -> usize {
        if self.avatar {
            text_w.saturating_sub(usize::from(AVATAR_W + AVATAR_GAP))
        } else {
            text_w
        }
    }

    fn padding(self) -> Padding {
        if self.padded {
            tui::card_padding()
        } else {
            Padding::horizontal(2)
        }
    }
}

fn card_width(area: Rect) -> u16 {
    area.width.min(CARD_MAX_W)
}

fn text_width(area: Rect) -> usize {
    card_width(area).saturating_sub(2 + 4) as usize
}

fn card_height(profile: &Profile, rows: &[CardRow], text_w: usize, fit: Fit) -> u16 {
    2 + if fit.padded { 2 } else { 0 } + about_rows(profile, text_w, fit) + {
        let banded = banded(rows, fit);
        let body: u16 = banded.clone().map(row_height).sum();
        let air = if fit.gaps { banded.count() as u16 } else { 0 };
        body + air
    }
}

fn about_rows(profile: &Profile, text_w: usize, fit: Fit) -> u16 {
    let text = about_lines(profile, fit.about_width(text_w), fit.bio, false).len() as u16;
    if fit.avatar {
        text.max(AVATAR_ROWS)
    } else {
        text
    }
}

fn banded(rows: &[CardRow], fit: Fit) -> impl Iterator<Item = &CardRow> + Clone {
    rows.iter()
        .filter(move |row| !(fit.avatar && **row == CardRow::Picture))
}

fn fitted(profile: &Profile, rows: &[CardRow], area: Rect, pictured: bool) -> Fit {
    let text_w = text_width(area);
    let fits = |fit: Fit| card_height(profile, rows, text_w, fit) <= area.height;
    let with_the_picture = Fit {
        avatar: true,
        ..Fit::WHOLE
    };
    if pictured && rows.contains(&CardRow::Picture) && fits(with_the_picture) {
        return with_the_picture;
    }
    let mut fit = Fit::WHOLE;
    while fit.bio > BIO_ROWS_KEPT && !fits(fit) {
        fit.bio -= 1;
    }
    if !fits(fit) {
        fit.gaps = false;
    }
    if !fits(fit) {
        fit.padded = false;
    }
    if !fits(fit) {
        fit.bio = 1;
    }
    fit
}

fn row_height(row: &CardRow) -> u16 {
    if *row == CardRow::Counts { 2 } else { 1 }
}

fn bio_on_the_card(bio: &str, width: usize, rows: usize) -> (Vec<String>, bool) {
    let width = width.max(8);
    let mut lines: Vec<String> = tui::wrapped(bio, width)
        .into_iter()
        .filter(|line| !line.is_empty())
        .collect();
    let cut = lines.len() > rows;
    if cut {
        lines.truncate(rows);
        if let Some(last) = lines.last_mut() {
            while measure_text_width(last) + 1 > width {
                last.pop();
            }
            last.truncate(last.trim_end().len());
            last.push('…');
        }
    }
    (lines, cut)
}

fn bio_is_cut(profile: &Profile, width: usize, rows: usize) -> bool {
    profile
        .biography
        .as_deref()
        .is_some_and(|bio| bio_on_the_card(bio, width, rows).1)
}

fn about_lines(
    profile: &Profile,
    width: usize,
    bio_rows: usize,
    colors: bool,
) -> Vec<Line<'static>> {
    let dim = tui::paint(colors, tui::DIM);
    let mut lines = Vec::new();
    if let Some(name) = &profile.full_name {
        lines.push(Line::from(Span::styled(
            name.clone(),
            tui::paint(colors, tui::BOLD),
        )));
    }
    if let Some(category) = &profile.category {
        lines.push(Line::from(Span::styled(category.clone(), dim)));
    }
    if let Some(bio) = &profile.biography {
        for line in bio_on_the_card(bio, width, bio_rows).0 {
            lines.push(Line::from(line));
        }
    }
    if let Some(url) = &profile.external_url {
        lines.push(Line::from(Span::styled(
            url.clone(),
            tui::paint(colors, Role::Accent.style()),
        )));
    }
    if lines.is_empty() {
        lines.push(Line::default());
    }
    lines
}

fn about_text(profile: &Profile, width: usize, colors: bool) -> Vec<Line<'static>> {
    let mut blocks: Vec<Vec<Line<'static>>> = Vec::new();
    let mut heading = Vec::new();
    if let Some(name) = &profile.full_name {
        for line in tui::wrapped(name, width) {
            heading.push(Line::from(Span::styled(
                line,
                tui::paint(colors, tui::BOLD),
            )));
        }
    }
    if let Some(category) = &profile.category {
        for line in tui::wrapped(category, width) {
            heading.push(Line::from(Span::styled(line, tui::paint(colors, tui::DIM))));
        }
    }
    blocks.push(heading);
    if let Some(bio) = &profile.biography {
        blocks.push(
            tui::wrapped(bio, width)
                .into_iter()
                .map(Line::from)
                .collect(),
        );
    }
    if let Some(url) = &profile.external_url {
        blocks.push(
            tui::wrapped(url, width)
                .into_iter()
                .map(|line| {
                    Line::from(Span::styled(line, tui::paint(colors, Role::Accent.style())))
                })
                .collect(),
        );
    }
    let mut lines = Vec::new();
    for block in blocks.into_iter().filter(|block| !block.is_empty()) {
        if !lines.is_empty() {
            lines.push(Line::default());
        }
        lines.extend(block);
    }
    lines
}

const ABOUT_MAX_W: u16 = 72;

fn about_modal(frame: &mut Frame<'_>, profile: &Profile, scroll: usize, colors: bool) -> usize {
    let dim = tui::paint(colors, tui::DIM);
    let bold = tui::paint(colors, tui::BOLD);
    tui::veil(frame, colors);

    let screen = frame.area();
    let width = screen.width.min(ABOUT_MAX_W);
    let text = about_text(profile, width.saturating_sub(2 + 4).max(8) as usize, colors);
    let height = (2 + 2 + text.len() as u16).min(screen.height);
    let area = tui::modal_area(screen, width, height);
    let rows = height.saturating_sub(2 + 2) as usize;
    let furthest = text.len().saturating_sub(rows);
    let scroll = scroll.min(furthest);
    let closes = if furthest > 0 {
        " ↑↓ scroll · any other key closes "
    } else {
        " any key closes "
    };
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(dim)
        .padding(tui::card_padding())
        .title_top(Line::from(Span::styled(
            format!(" About @{} ", printable(&profile.username)),
            bold,
        )))
        .title_bottom(Line::from(Span::styled(closes, dim)).centered());
    let inner = tui::open_modal(frame, area, block);
    let shown: Vec<Line<'static>> = text.into_iter().skip(scroll).take(rows).collect();
    frame.render_widget(Paragraph::new(shown), inner);
    if furthest > 0 {
        tui::scrollbar(frame, area, furthest + 1, scroll, rows as u16);
    }
    furthest
}

fn says_something(profile: &Profile) -> bool {
    profile.full_name.is_some()
        || profile.category.is_some()
        || profile.biography.is_some()
        || profile.external_url.is_some()
}

fn show_about(
    tui: &mut Tui,
    profile: &Profile,
    mut under: impl FnMut(&mut Frame<'_>),
) -> Result<()> {
    let colors = tui::colors_enabled();
    let mut scroll = 0usize;
    let mut furthest = 0usize;
    let mut rows = 1usize;
    loop {
        tui.terminal.draw(|frame| {
            under(frame);
            furthest = about_modal(frame, profile, scroll, colors);
            rows = frame.area().height.saturating_sub(2 + 2).max(1) as usize;
        })?;
        scroll = scroll.min(furthest);
        let key = match input::read(input::tick()).map_err(input::unreadable)? {
            Raw::Tick | Raw::Resized | Raw::Paste(_) => continue,
            Raw::Key(key) => key,
        };
        match action_of(key) {
            Action::Up => scroll = scroll.saturating_sub(1),
            Action::Down => scroll = (scroll + 1).min(furthest),
            Action::PageUp => scroll = scroll.saturating_sub(page(rows)),
            Action::PageDown => scroll = (scroll + page(rows)).min(furthest),
            Action::First => scroll = 0,
            Action::Last => scroll = furthest,
            _ => return Ok(()),
        }
    }
}

fn asks_about(key: KeyEvent) -> bool {
    key.code == KeyCode::Char('i')
        && !key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
}

#[expect(clippy::too_many_arguments, reason = "one frame's worth of state")]
fn draw_card(
    frame: &mut Frame<'_>,
    profile: &Profile,
    media: &Media,
    state: &State,
    rows: &[CardRow],
    own: bool,
    viewer: &Viewer,
    note: &str,
    colors: bool,
) {
    card_frame(
        frame, profile, media, state, rows, own, viewer, note, colors, false,
    );
}

#[expect(clippy::too_many_arguments, reason = "one frame's worth of state")]
fn card_frame(
    frame: &mut Frame<'_>,
    profile: &Profile,
    media: &Media,
    state: &State,
    rows: &[CardRow],
    own: bool,
    viewer: &Viewer,
    note: &str,
    colors: bool,
    viewing: bool,
) {
    let area = frame.area();
    let here = rows[state.row.min(rows.len() - 1)];
    let opens = |row: CardRow| !viewing || opens_in_a_list(row);
    let focus = opens(here).then_some(here);
    let dim = tui::paint(colors, tui::DIM);

    let [label, below] = Layout::vertical([Constraint::Length(1), Constraint::Fill(1)]).areas(area);
    frame.render_widget(Paragraph::new(tui::viewer_line(viewer, colors)), label);
    let fit = fitted(profile, rows, below, media.pictured);
    let text_w = text_width(below);
    let h = card_height(profile, rows, text_w, fit).min(below.height);
    let card = below.centered(Constraint::Length(card_width(below)), Constraint::Length(h));
    let cut = bio_is_cut(profile, fit.about_width(text_w), fit.bio);

    let mut attrs: Vec<&str> = badges(profile);
    attrs.extend(relation_words(profile));
    let mut block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(dim)
        .padding(fit.padding())
        .title_top(Line::from(Span::styled(
            format!(" @{} ", printable(&profile.username)),
            tui::paint(colors, tui::accent_bold()),
        )));
    if !attrs.is_empty() {
        let text = format!(" {} ", attrs.join(" · "));
        block = block.title_top(Line::from(Span::styled(text, dim)).right_aligned());
    }
    block = block.title_bottom(if viewing {
        let several = rows.iter().filter(|row| opens_in_a_list(**row)).count() > 1;
        tui::footer(note, &peek_hint(focus, several, cut), colors)
    } else {
        card_footer_line(here, cut, note, colors)
    });
    let inner = block.inner(card);
    frame.render_widget(block, card);
    let width = inner.width as usize;

    let about = about_lines(profile, fit.about_width(width), fit.bio, colors);
    let mut constraints = vec![Constraint::Length(about_rows(profile, width, fit))];
    let mut at = Vec::with_capacity(rows.len());
    for row in banded(rows, fit) {
        if fit.gaps {
            constraints.push(Constraint::Length(1));
        }
        at.push(constraints.len());
        constraints.push(Constraint::Length(row_height(row)));
    }
    constraints.push(Constraint::Fill(1));
    let bands = Layout::vertical(constraints).split(inner);
    let about_at = if fit.avatar {
        let [picture, _, text] = Layout::horizontal([
            Constraint::Length(AVATAR_W),
            Constraint::Length(AVATAR_GAP),
            Constraint::Fill(1),
        ])
        .areas(bands[0]);
        draw_avatar(
            frame,
            picture,
            media.avatar.as_ref(),
            focus == Some(CardRow::Picture),
            colors,
        );
        text
    } else {
        bands[0]
    };
    frame.render_widget(Paragraph::new(about).wrap(Wrap { trim: false }), about_at);

    for (row, at) in banded(rows, fit).zip(at) {
        let band = bands[at];
        match row {
            CardRow::Actions => draw_row_button(
                frame,
                band,
                "actions on this account",
                None,
                focus == Some(CardRow::Actions),
                opens(CardRow::Actions),
                colors,
            ),
            CardRow::Picture => draw_row_button(
                frame,
                band,
                "profile picture",
                media.pfp_is_a_request.then_some("one request"),
                focus == Some(CardRow::Picture),
                opens(CardRow::Picture),
                colors,
            ),
            CardRow::Stories => {
                let n = media.stories.len();
                let label = if n == 1 {
                    "1 story up".to_string()
                } else {
                    format!("{n} stories up")
                };
                draw_row_button(
                    frame,
                    band,
                    &label,
                    None,
                    focus == Some(CardRow::Stories),
                    opens(CardRow::Stories),
                    colors,
                );
            }
            CardRow::FollowedBy => {
                let Some(mutual) = profile.mutual.as_ref() else {
                    continue;
                };
                let aside = if mutual.preview.is_empty() {
                    None
                } else {
                    Some(mutual.preview.join(", "))
                };
                draw_row_button(
                    frame,
                    band,
                    &format!("followed by {} you follow", grouped(mutual.count)),
                    aside.as_deref(),
                    focus == Some(CardRow::FollowedBy),
                    opens(CardRow::FollowedBy),
                    colors,
                );
            }
            CardRow::Counts => draw_counts(
                frame,
                band,
                profile,
                focus == Some(CardRow::Counts),
                state.counts_col,
                colors,
            ),
            CardRow::Highlights => {
                let labels: Vec<String> = media
                    .tray
                    .entries
                    .iter()
                    .enumerate()
                    .map(|(i, entry)| {
                        let count = media.folders[i]
                            .items
                            .as_ref()
                            .map(|items| items.len() as u64)
                            .or(entry.declared_items);
                        match count {
                            Some(n) => format!("{} · {n}", entry_title(entry)),
                            None => entry_title(entry),
                        }
                    })
                    .collect();
                let selected = (focus == Some(CardRow::Highlights)).then_some(state.hl_col);
                frame.render_widget(
                    Paragraph::new(chip_row("Highlights  ", &labels, selected, width, colors)),
                    band,
                );
            }
        }
    }

    if state.ask != Ask::None {
        tui::veil(frame, colors);
        question_modal(frame, &ask_wording(state.ask, own, profile), colors);
    }
}

fn draw_row_button(
    frame: &mut Frame<'_>,
    band: Rect,
    label: &str,
    aside: Option<&str>,
    focused: bool,
    opens: bool,
    colors: bool,
) {
    let dim = tui::DIM;
    let marker = if focused && !colors { ">" } else { " " };
    let mut spans = vec![Span::raw(format!("{marker} {label}"))];
    if let Some(aside) = aside {
        let text = format!("   {aside}");
        spans.push(if colors {
            Span::styled(text, dim)
        } else {
            Span::raw(text)
        });
    }
    frame.render_widget(Paragraph::new(Line::from(spans)), band);
    if opens {
        frame.render_widget(
            Paragraph::new(
                Line::from(if colors {
                    Span::styled("› ", dim)
                } else {
                    Span::raw("› ")
                })
                .right_aligned(),
            ),
            band,
        );
    }
    if focused && colors {
        frame.buffer_mut().set_style(band, tui::selection());
    }
}

fn draw_counts(
    frame: &mut Frame<'_>,
    band: Rect,
    profile: &Profile,
    focused: bool,
    col: usize,
    colors: bool,
) {
    let dim = tui::DIM;
    let tiles = [
        ("posts", profile.posts),
        ("followers", profile.followers),
        ("following", profile.following),
    ];
    let w = tiles
        .iter()
        .flat_map(|(label, n)| [label.len(), counted(*n).len()])
        .max()
        .unwrap_or(6) as u16
        + 2;

    let row = Row::new(tiles.iter().enumerate().map(|(i, (label, n))| {
        let label_line = if colors && focused && i == col {
            Line::from((*label).to_string()).centered()
        } else if colors {
            Line::from(Span::styled((*label).to_string(), dim)).centered()
        } else {
            let marker = if focused && i == col { ">" } else { " " };
            Line::from(format!("{marker}{label}")).centered()
        };
        let count_line = tui::styled_line(counted(*n), tui::BOLD, colors).centered();
        Cell::from(Text::from(vec![label_line, count_line]))
    }))
    .height(2);

    let mut ts = TableState::default();
    if focused && colors {
        ts.select_column(Some(col));
    }
    frame.render_stateful_widget(
        Table::new([row], [Constraint::Length(w); 3])
            .column_spacing(3)
            .column_highlight_style(tui::selection()),
        band,
        &mut ts,
    );
}

fn counted(n: Option<u64>) -> String {
    n.map(grouped).unwrap_or_else(|| "?".to_string())
}

fn card_footer_line(here: CardRow, cut: bool, note: &str, colors: bool) -> Line<'static> {
    tui::footer(note, &card_hint(here, cut), colors)
}

fn draw_avatar(
    frame: &mut Frame<'_>,
    area: Rect,
    picture: Option<&preview::Pixels>,
    focused: bool,
    colors: bool,
) {
    let [place, label] = Layout::vertical([Constraint::Fill(1), Constraint::Length(1)]).areas(
        Rect::new(area.x, area.y, area.width, area.height.min(AVATAR_ROWS)),
    );
    if let Some(picture) = picture {
        picture.draw_in(frame, place);
    }
    let style = if focused {
        tui::paint(colors, tui::selection())
    } else {
        tui::paint(colors, tui::DIM)
    };
    let text = if focused { "picture ›" } else { "picture" };
    frame.render_widget(
        Paragraph::new(Line::from(text).centered()).style(style),
        label,
    );
}

fn card_hint(here: CardRow, cut: bool) -> String {
    let mut hint = String::from("↑↓ move · ←→ pick · enter open");
    hint.push_str(match here {
        CardRow::Highlights => " · d save all",
        CardRow::Picture => " · d save",
        _ => " · a account",
    });
    if cut {
        hint.push_str(" · i bio");
    }
    hint.push_str(" · ? keys · q quit");
    hint
}

const ANSWER_WORDS: &str = "y  walk it now    n  leave it    esc = no"; // layout-allow: the gaps are the columns being measured
const MODAL_MIN_W: u16 = 46;
const MODAL_MAX_W: u16 = 72;

fn question_size(question: &str, area: Rect) -> (u16, u16) {
    let content = measure_text_width(question).max(measure_text_width(ANSWER_WORDS)) as u16;
    let width = (content + 6)
        .clamp(MODAL_MIN_W, MODAL_MAX_W)
        .min(area.width);
    let text_w = width.saturating_sub(6) as usize;
    let lines = tui::wrapped(question, text_w.max(8)).len().clamp(1, 3) as u16;
    let height = (2 + 2 + lines + 1 + 1).min(area.height);
    (width, height)
}

pub(crate) fn question_modal(frame: &mut Frame<'_>, question: &str, colors: bool) {
    let dim = tui::paint(colors, tui::DIM);
    let bold = tui::paint(colors, tui::BOLD);
    let (w, h) = question_size(question, frame.area());
    let area = tui::modal_area(frame.area(), w, h);
    let block = Block::bordered()
        .border_type(BorderType::Double)
        .padding(tui::card_padding())
        .title_top(Line::from(Span::styled(" a question ", dim)).centered());
    let inner = tui::open_modal(frame, area, block);

    let [text_band, _, answer_band] = Layout::vertical([
        Constraint::Fill(1),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .areas(inner);
    frame.render_widget(
        Paragraph::new(tui::styled_line(question, tui::BOLD, colors)).wrap(Wrap { trim: false }),
        text_band,
    );
    let [yes, no] =
        Layout::horizontal([Constraint::Fill(1), Constraint::Fill(1)]).areas(answer_band);
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled("y", bold),
            Span::raw("  walk it now"),
        ])),
        yes,
    );
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled("n", bold),
            Span::raw("  leave it"),
            Span::styled("    esc = no", dim),
        ])),
        no,
    );
}

fn ask_wording(ask: Ask, own: bool, profile: &Profile) -> String {
    let whose = if own {
        "your".to_string()
    } else {
        format!("@{}'s", printable(&profile.username))
    };
    match ask {
        Ask::List(kind) => {
            let count = match kind {
                ListKind::Followers => profile.followers,
                ListKind::Following => profile.following,
            };
            let count = count
                .map(|n| format!("{} ", grouped(n)))
                .unwrap_or_default();
            format!("Walk {whose} {count}{kind} now?")
        }
        Ask::Scan => format!("Walk and cross {whose} followers and following now?"),
        Ask::None => String::new(),
    }
}

fn draw_actions_panel(
    frame: &mut Frame<'_>,
    profile: &Profile,
    selected: usize,
    note: &str,
    colors: bool,
) {
    let dim = tui::paint(colors, tui::DIM);
    tui::veil(frame, colors);

    let rows = [
        ("profile picture", "look at it or save it"),
        ("scan", "followers and following, crossed"),
    ];
    let name_w = 16u16;
    let what_w = rows.iter().map(|(_, what)| what.len()).max().unwrap_or(20) as u16;
    let w = (2 + 4 + 2 + name_w + 2 + what_w)
        .clamp(44, 72)
        .min(frame.area().width);
    let area = tui::modal_area(frame.area(), w, 6);

    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(dim)
        .padding(tui::card_padding())
        .title_top(
            Line::from(Span::styled(
                format!(" actions on @{} ", printable(&profile.username)),
                dim,
            ))
            .centered(),
        )
        .title_bottom(tui::footer(
            note,
            "enter open · d save the picture · esc back",
            colors,
        ));
    let inner = tui::open_modal(frame, area, block);

    let mut ts = TableState::default();
    ts.select(Some(selected));
    frame.render_stateful_widget(
        tui::list_table(
            rows.iter().map(|(name, what)| {
                Row::new(vec![
                    Cell::from((*name).to_string()),
                    Cell::from((*what).to_string()).style(dim),
                ])
            }),
            [Constraint::Length(name_w), Constraint::Fill(1)],
        ),
        inner,
        &mut ts,
    );
}

fn chip(text: &str, focused: bool, colors: bool) -> Span<'static> {
    if focused {
        if colors {
            Span::styled(format!(" {text} "), tui::selection())
        } else {
            Span::raw(format!(">{text} "))
        }
    } else {
        Span::raw(format!(" {text} "))
    }
}

fn chip_window(
    widths: &[usize],
    sep: usize,
    selected: usize,
    width: usize,
) -> std::ops::Range<usize> {
    if widths.is_empty() {
        return 0..0;
    }
    let selected = selected.min(widths.len() - 1);
    let mut start = selected;
    let mut used = widths[selected];
    while start > 0 && used + sep + widths[start - 1] <= width {
        start -= 1;
        used += sep + widths[start];
    }
    let mut end = selected + 1;
    while end < widths.len() && used + sep + widths[end] <= width {
        used += sep + widths[end];
        end += 1;
    }
    start..end
}

fn chip_row(
    prefix: &str,
    labels: &[String],
    selected: Option<usize>,
    width: usize,
    colors: bool,
) -> Line<'static> {
    let widths: Vec<usize> = labels.iter().map(|l| measure_text_width(l) + 2).collect();
    let room = width
        .saturating_sub(measure_text_width(prefix))
        .saturating_sub(3);
    let window = chip_window(&widths, 3, selected.unwrap_or(0), room);

    let dim = tui::paint(colors, tui::DIM);
    let mut spans: Vec<Span<'static>> = vec![Span::raw(prefix.to_string())];
    if window.start > 0 {
        spans.push(Span::styled("‹", dim));
    }
    for index in window.clone() {
        if index > window.start {
            spans.push(Span::raw("   "));
        }
        let label = if window.len() == 1 && widths[index] > room {
            console::truncate_str(&labels[index], room.saturating_sub(3), "…").into_owned()
        } else {
            labels[index].clone()
        };
        spans.push(chip(&label, selected == Some(index), colors));
    }
    if window.end < labels.len() {
        spans.push(Span::styled(" ›", dim));
    }
    Line::from(spans)
}

fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn relation_words(profile: &Profile) -> Vec<&'static str> {
    let mut words = Vec::new();
    if let Some(r) = profile.relation {
        if r.you_follow {
            words.push("you follow them");
        } else if r.you_requested {
            words.push("you requested");
        }
        if r.follows_you {
            words.push("follows you");
        } else if r.they_requested {
            words.push("they requested");
        }
    }
    words
}

#[cfg(test)]
mod tests {
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use ratatui::style::Modifier;
    use snob_core::{Epoch, Pk};

    use super::*;

    #[test]
    fn a_pending_question_ignores_the_account_key() {
        let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
        assert_eq!(answer(key(KeyCode::Char('a'))), Answer::Ignored);
        assert_eq!(answer(key(KeyCode::Char('q'))), Answer::Ignored);
        assert_eq!(answer(key(KeyCode::Char('y'))), Answer::Yes);
        assert_eq!(answer(key(KeyCode::Esc)), Answer::No);
        assert_eq!(
            answer(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            Answer::Interrupt
        );
    }

    fn bare_profile() -> Profile {
        Profile {
            pk: Pk::new(7),
            username: "someone".to_string(),
            full_name: Some("Some One".to_string()),
            biography: None,
            external_url: None,
            is_private: false,
            is_verified: true,
            category: None,
            followers: Some(1234),
            following: Some(567),
            posts: Some(128),
            relation: Some(profile::Relation {
                you_follow: true,
                follows_you: false,
                you_requested: false,
                they_requested: true,
            }),
            mutual: Some(profile::Mutual {
                count: 33,
                preview: vec!["ana".to_string()],
                people: Vec::new(),
                complete: false,
            }),
            highlights: Visibility::Shown(vec![Highlight {
                id: "highlight:1".to_string(),
                title: "trip".to_string(),
                declared_items: Some(5),
                created_at: None,
                updated_at: None,
                cover: None,
            }]),
            pfp_url: None,
            pfp_full_size: None,
            pfp_anonymous: false,
            pfp_small: None,
            story_up: false,
            stories: Some(Visibility::Shown(vec![])),
            read_at: Epoch::new(0),
        }
    }

    #[test]
    fn the_card_only_offers_what_the_profile_has() {
        let full = {
            let mut p = bare_profile();
            p.stories = Some(Visibility::Shown(vec![story()]));
            p
        };
        assert_eq!(
            card_rows(&full),
            vec![
                CardRow::Actions,
                CardRow::Stories,
                CardRow::FollowedBy,
                CardRow::Counts,
                CardRow::Highlights
            ]
        );

        let mut hidden = bare_profile();
        hidden.stories = Some(Visibility::Hidden);
        hidden.highlights = Visibility::Hidden;
        hidden.mutual = None;
        assert_eq!(
            card_rows(&hidden),
            vec![CardRow::Actions, CardRow::Counts],
            "a hidden tray and no mutuals leave nothing to open there"
        );

        let mut none_in_common = bare_profile();
        none_in_common.mutual.as_mut().unwrap().count = 0;
        assert!(!card_rows(&none_in_common).contains(&CardRow::FollowedBy));
    }

    fn story() -> Story {
        Story {
            pk: "1".into(),
            kind: media::Kind::Photo,
            taken_at: Epoch::new(0),
            expiring_at: None,
            url: None,
            mentions: Vec::new(),
            thumb: None,
            best: None,
            viewed: Default::default(),
        }
    }

    #[test]
    fn the_chip_window_keeps_the_selection_visible_and_fits() {
        let widths = [10, 8, 12, 6, 9];
        for selected in 0..widths.len() {
            for width in [12, 20, 30, 100] {
                let window = chip_window(&widths, 1, selected, width);
                assert!(
                    window.contains(&selected),
                    "selected {selected} fell out of {window:?} at width {width}"
                );
                let used: usize = window.clone().map(|i| widths[i]).sum::<usize>()
                    + window.len().saturating_sub(1);
                assert!(
                    used <= width || window.len() == 1,
                    "window {window:?} uses {used} of {width}"
                );
            }
        }
        assert_eq!(chip_window(&widths, 1, 2, 3), 2..3);
        assert_eq!(chip_window(&[], 1, 0, 10), 0..0);
    }

    #[test]
    fn the_chip_row_measures_within_the_width() {
        let labels: Vec<String> = (0..8).map(|i| format!("highlight-{i} · 12")).collect();
        for width in [30, 50, 80] {
            let row = chip_row("Highlights: ", &labels, Some(4), width, false);
            assert!(
                row.width() <= width,
                "{} columns into {width}: {row}",
                row.width()
            );
            let text: String = row.spans.iter().map(|s| s.content.as_ref()).collect();
            assert!(text.contains("highlight"), "the selection fell off: {text}");
        }
        let wide: String = chip_row("Highlights: ", &labels, Some(4), 80, false)
            .spans
            .iter()
            .map(|s| s.content.as_ref())
            .collect();
        assert!(wide.contains("highlight-4 · 12"));
        let narrow: String = chip_row("Highlights: ", &labels, Some(4), 30, false)
            .spans
            .iter()
            .map(|s| s.content.as_ref())
            .collect();
        assert!(narrow.contains('…'));
    }

    #[test]
    fn the_counts_group_their_thousands() {
        assert_eq!(grouped(0), "0");
        assert_eq!(grouped(128), "128");
        assert_eq!(grouped(1234), "1,234");
        assert_eq!(grouped(1234567), "1,234,567");
    }

    #[test]
    fn the_relation_reads_as_attributes() {
        let p = bare_profile();
        assert_eq!(
            relation_words(&p),
            vec!["you follow them", "they requested"]
        );

        let mut own = bare_profile();
        own.relation = None;
        assert!(relation_words(&own).is_empty());
    }

    #[test]
    fn the_question_names_the_size_and_the_owner() {
        let p = bare_profile();
        assert_eq!(
            ask_wording(Ask::List(ListKind::Followers), false, &p),
            "Walk @someone's 1,234 followers now?"
        );
        assert_eq!(
            ask_wording(Ask::List(ListKind::Following), true, &p),
            "Walk your 567 following now?"
        );
        assert_eq!(
            ask_wording(Ask::Scan, true, &p),
            "Walk and cross your followers and following now?"
        );
        let mut unknown = bare_profile();
        unknown.followers = None;
        assert_eq!(
            ask_wording(Ask::List(ListKind::Followers), false, &unknown),
            "Walk @someone's followers now?"
        );
    }

    #[test]
    fn a_highlight_with_no_title_is_called_untitled() {
        let entry = Highlight {
            id: "highlight:9".to_string(),
            title: String::new(),
            declared_items: Some(3),
            created_at: None,
            updated_at: Some(Epoch::new(5)),
            cover: None,
        };
        assert_eq!(entry_title(&entry), "(untitled)");
    }

    fn card_rendered(
        profile: &Profile,
        media: &Media,
        state: &State,
        rows: &[CardRow],
        note: &str,
    ) -> Terminal<TestBackend> {
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
        terminal
            .draw(|frame| {
                draw_card(
                    frame,
                    profile,
                    media,
                    state,
                    rows,
                    false,
                    &tui::me(),
                    note,
                    false,
                )
            })
            .unwrap();
        terminal
    }

    #[test]
    fn the_card_is_a_centered_column_with_one_voice_at_the_bottom() {
        let mut profile = bare_profile();
        profile.stories = Some(Visibility::Shown(vec![story()]));
        let rows = card_rows(&profile);
        let media = Media::of(&profile);
        let state = State {
            level: Level::Card,
            row: 0,
            counts_col: 0,
            hl_col: 0,
            stories_selected: 0,
            ask: Ask::None,
        };

        let terminal = card_rendered(&profile, &media, &state, &rows, "");
        assert!(
            tui::row_text(&terminal, 0).ends_with(" as @me "),
            "{}",
            tui::row_text(&terminal, 0)
        );
        let top = tui::row_text(&terminal, 5);
        assert!(top.contains("@someone"), "{top}");
        assert!(top.contains("verified"), "{top}");
        assert!(tui::row_text(&terminal, 7).contains("Some One"));
        let actions = tui::row_text(&terminal, 9);
        assert!(actions.contains("actions on this account"), "{actions}");
        assert!(actions.contains('›'), "the row says it opens: {actions}");
        let labels = tui::row_text(&terminal, 15);
        assert!(labels.contains("posts"), "{labels}");
        assert!(labels.contains("followers"), "{labels}");
        let numbers = tui::row_text(&terminal, 16);
        assert!(numbers.contains("1,234"), "{numbers}");
        assert!(numbers.contains("567"), "{numbers}");
        assert!(tui::row_text(&terminal, 18).contains("trip"));
        let bottom = tui::row_text(&terminal, 20);
        assert!(bottom.contains("enter open"), "{bottom}");
        let buffer = terminal.backend().buffer();
        for cell in &buffer.content {
            assert!(cell.modifier.is_empty(), "styled without colors: {cell:?}");
            assert_eq!(cell.fg, ratatui::style::Color::Reset, "{cell:?}");
        }

        let terminal = card_rendered(&profile, &media, &state, &rows, "Saved x");
        assert!(tui::row_text(&terminal, 20).contains("Saved x"));
    }

    #[test]
    fn a_short_terminal_keeps_the_account_above_the_card() {
        let profile = bare_profile();
        let rows = card_rows(&profile);
        let media = Media::of(&profile);
        let state = State {
            level: Level::Card,
            row: 0,
            counts_col: 0,
            hl_col: 0,
            stories_selected: 0,
            ask: Ask::None,
        };
        let mut terminal = Terminal::new(TestBackend::new(80, 8)).unwrap();
        terminal
            .draw(|frame| {
                draw_card(
                    frame,
                    &profile,
                    &media,
                    &state,
                    &rows,
                    false,
                    &tui::me(),
                    "",
                    false,
                );
            })
            .unwrap();
        assert!(
            tui::row_text(&terminal, 0).ends_with(" as @me "),
            "{}",
            tui::row_text(&terminal, 0)
        );
        assert!(
            tui::row_text(&terminal, 1).contains("@someone"),
            "{}",
            tui::row_text(&terminal, 1)
        );
    }

    #[test]
    fn the_question_lands_where_the_eyes_are_and_the_card_stays_behind_it() {
        let mut profile = bare_profile();
        profile.stories = Some(Visibility::Shown(vec![story()]));
        let rows = card_rows(&profile);
        let media = Media::of(&profile);
        let state = State {
            level: Level::Card,
            row: 0,
            counts_col: 0,
            hl_col: 0,
            stories_selected: 0,
            ask: Ask::List(ListKind::Followers),
        };

        let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
        terminal
            .draw(|frame| {
                draw_card(
                    frame,
                    &profile,
                    &media,
                    &state,
                    &rows,
                    false,
                    &tui::me(),
                    "",
                    true,
                )
            })
            .unwrap();
        let buffer = terminal.backend().buffer();
        let text_row =
            |y: u16| -> String { (0..100u16).map(|x| buffer[(x, y)].symbol()).collect() };

        let y = (0..30u16)
            .find(|&y| text_row(y).contains("followers now?"))
            .expect("the question is on screen");
        assert!((5..=15).contains(&y), "the question landed on row {y}");
        assert!(!text_row(29).contains("now?"), "back on the bottom edge");

        let corners = text_row(y - 2);
        assert!(corners.contains('╔'), "{corners}");
        assert!(corners.contains('╗'), "{corners}");

        assert!(
            buffer[(10, 10)].modifier.contains(Modifier::DIM),
            "the background was not veiled"
        );
        let inside = (0..100u16)
            .find(|&x| text_row(y).contains("followers now?") && buffer[(x, y)].symbol() == "W")
            .unwrap_or(40);
        assert!(
            !buffer[(inside, y)].modifier.contains(Modifier::DIM),
            "the veil leaked into the modal"
        );

        let answers = text_row(y + 2);
        assert!(answers.contains("walk it now"), "{answers}");
        assert!(answers.contains("leave it"), "{answers}");

        assert!(
            (0..30u16).any(|yy| text_row(yy).contains("@someone")),
            "the card vanished"
        );
    }

    #[test]
    fn the_question_size_is_bounded_and_wraps() {
        let area = Rect::new(0, 0, 100, 30);
        let (w, h) = question_size("Walk your 567 following now?", area);
        assert_eq!(w, 47);
        assert_eq!(h, 7);
        let long =
            "Walk and cross @averyveryverylongaccountname's followers and following right now?";
        let (w, h) = question_size(long, area);
        assert_eq!(w, MODAL_MAX_W, "long questions get the ceiling");
        assert_eq!(h, 8, "and wrap to two lines");
    }

    #[test]
    fn the_card_a_list_opens_binds_its_own_keys() {
        let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
        for back in [
            KeyCode::Esc,
            KeyCode::Char('q'),
            KeyCode::Char('h'),
            KeyCode::Backspace,
            KeyCode::Left,
        ] {
            assert_eq!(peek_key(key(back)), Peeked::Back, "{back:?}");
        }
        assert_eq!(peek_key(key(KeyCode::Char('w'))), Peeked::Browser);
        assert_eq!(peek_key(key(KeyCode::Char('o'))), Peeked::Browser);
        assert_eq!(peek_key(key(KeyCode::Char('?'))), Peeked::Help);
        assert_eq!(peek_key(key(KeyCode::Char('i'))), Peeked::About);
        for up in [KeyCode::Up, KeyCode::Char('k')] {
            assert_eq!(peek_key(key(up)), Peeked::Up, "{up:?}");
        }
        for down in [KeyCode::Down, KeyCode::Char('j')] {
            assert_eq!(peek_key(key(down)), Peeked::Down, "{down:?}");
        }
        for open in [KeyCode::Enter, KeyCode::Right, KeyCode::Char('l')] {
            assert_eq!(peek_key(key(open)), Peeked::Open, "{open:?}");
        }
        assert_eq!(peek_key(key(KeyCode::Char('d'))), Peeked::Save);
        assert_eq!(peek_key(preview::KEY.press), Peeked::Preview);
        assert_eq!(peek_key(key(KeyCode::Char('a'))), Peeked::Ignored);
        assert_eq!(
            peek_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)),
            Peeked::Interrupt
        );
        assert_eq!(
            peek_key(KeyEvent::new(KeyCode::Char('l'), KeyModifiers::CONTROL)),
            Peeked::Redraw
        );
        assert_eq!(
            peek_key(KeyEvent::new(KeyCode::Char('o'), KeyModifiers::ALT)),
            Peeked::Ignored
        );
    }

    #[test]
    fn every_key_the_help_names_does_something() {
        for key in CARD_KEYS.iter().chain(ACTIONS_KEYS) {
            assert!(
                action_of(key.press) != Action::None || asks_about(key.press),
                "{}",
                key.keys
            );
        }
        for key in PEEK_KEYS {
            assert_ne!(peek_key(key.press), Peeked::Ignored, "{}", key.keys);
        }
        for key in PEEK_STORIES_KEYS {
            assert_ne!(action_of(key.press), Action::None, "{}", key.keys);
        }
        assert!(asks_about(ABOUT_KEY.press));
        assert_eq!(action_of(ABOUT_KEY.press), Action::None);
        assert!(!asks_about(KeyEvent::new(
            KeyCode::Char('i'),
            KeyModifiers::CONTROL
        )));
    }

    fn at_the_card() -> State {
        State {
            level: Level::Card,
            row: 0,
            counts_col: 0,
            hl_col: 0,
            stories_selected: 0,
            ask: Ask::None,
        }
    }

    fn screen_of(terminal: &Terminal<TestBackend>) -> String {
        let height = terminal.backend().buffer().area.height;
        (0..height)
            .map(|y| tui::row_text(terminal, y) + "\n")
            .collect()
    }

    fn peeked(profile: &Profile, state: &State, width: u16, height: u16) -> String {
        let rows = viewing_rows(profile);
        let media = Media::of(profile);
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        let mut list = TableState::default();
        let mut page_rows = 1usize;
        terminal
            .draw(|frame| {
                draw_peek(
                    frame,
                    profile,
                    &media,
                    state,
                    &rows,
                    false,
                    &tui::me(),
                    "",
                    false,
                    &mut list,
                    &mut page_rows,
                );
            })
            .unwrap();
        screen_of(&terminal)
    }

    #[test]
    fn the_card_a_list_opens_shows_the_page_and_opens_only_what_is_a_file_away() {
        let profile = bare_profile();
        let rows = viewing_rows(&profile);
        assert_eq!(rows[0], CardRow::Picture);
        assert!(!rows.contains(&CardRow::Actions));
        assert!(!rows.contains(&CardRow::Stories), "it has none up");
        for row in [
            CardRow::Actions,
            CardRow::FollowedBy,
            CardRow::Counts,
            CardRow::Highlights,
        ] {
            assert!(!opens_in_a_list(row), "{row:?}");
        }

        let screen = peeked(&profile, &at_the_card(), 80, 24);
        assert!(screen.contains("@someone"), "{screen}");
        assert!(screen.contains("Some One"), "{screen}");
        assert!(screen.contains("followed by 33 you follow"), "{screen}");
        assert!(screen.contains("1,234"), "{screen}");
        assert!(screen.contains("trip"), "{screen}");
        assert!(!screen.contains("actions on this account"), "{screen}");
        assert!(screen.contains("> profile picture"), "{screen}");
        assert_eq!(
            screen.matches('›').count(),
            1,
            "the picture alone opens: {screen}"
        );
        assert!(screen.contains("enter open · d save"), "{screen}");
        assert!(screen.contains("? keys · esc back"), "{screen}");
        assert!(!screen.contains("↑↓ move"), "one row, nowhere to move");

        let mut plain = bare_profile();
        plain.pfp_anonymous = true;
        assert!(!viewing_rows(&plain).contains(&CardRow::Picture));
        let screen = peeked(&plain, &at_the_card(), 80, 24);
        assert!(!screen.contains('›'), "nothing here opens: {screen}");
        assert!(
            !screen.contains('>'),
            "and nothing has the cursor: {screen}"
        );
        assert!(screen.contains(PEEK_HINT), "{screen}");
    }

    #[test]
    fn the_card_a_list_opens_can_open_its_stories() {
        let mut profile = bare_profile();
        profile.stories = Some(Visibility::Shown(vec![story(), story()]));
        let rows = viewing_rows(&profile);
        assert_eq!(&rows[..2], [CardRow::Picture, CardRow::Stories]);
        assert!(opens_in_a_list(CardRow::Picture) && opens_in_a_list(CardRow::Stories));

        let mut state = at_the_card();
        state.row = 1;
        let screen = peeked(&profile, &state, 80, 24);
        assert!(screen.contains("> 2 stories up"), "{screen}");
        assert_eq!(screen.matches('›').count(), 2, "{screen}");
        assert!(screen.contains("↑↓ move · enter open · w web"), "{screen}");
        assert!(!screen.contains("d save"), "a row of stories is opened");

        state.level = Level::Stories;
        let screen = peeked(&profile, &state, 80, 24);
        assert!(screen.contains("Stories · @someone · 2 up"), "{screen}");
        assert!(screen.contains("enter open · d save"), "{screen}");
        assert!(!screen.contains("q quit"), "q is back here: {screen}");

        let mut media = Media::of(&profile);
        media.pfp_is_a_request = true;
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
        terminal
            .draw(|frame| {
                card_frame(
                    frame,
                    &profile,
                    &media,
                    &at_the_card(),
                    &rows,
                    false,
                    &tui::me(),
                    "",
                    false,
                    true,
                );
            })
            .unwrap();
        let screen = screen_of(&terminal);
        assert!(screen.contains("profile picture   one request"), "{screen}"); // layout-allow: the gap is the one the row draws
    }

    #[test]
    fn the_hints_of_the_card_a_list_opens_fit_eighty_columns() {
        assert_eq!(peek_hint(None, false, false), PEEK_HINT);
        let longest = peek_hint(Some(CardRow::Picture), true, true);
        assert!(longest.contains("i bio"), "{longest}");
        assert!(measure_text_width(&longest) <= 76, "{longest}");
        for here in [
            CardRow::Actions,
            CardRow::Stories,
            CardRow::Counts,
            CardRow::Highlights,
        ] {
            let hint = card_hint(here, true);
            assert!(measure_text_width(&hint) <= 76, "{hint}");
            assert!(hint.contains("? keys"), "{hint}");
        }
        assert!(!card_hint(CardRow::Counts, false).contains("i bio"));
    }

    #[test]
    fn a_selection_moves_within_its_list() {
        assert_eq!(moved(0, 5, 3, Action::Up), Some(0));
        assert_eq!(moved(3, 5, 3, Action::Down), Some(4));
        assert_eq!(moved(4, 5, 3, Action::Down), Some(4));
        assert_eq!(moved(0, 5, 3, Action::PageDown), Some(2));
        assert_eq!(moved(4, 5, 3, Action::PageUp), Some(2));
        assert_eq!(moved(2, 5, 3, Action::First), Some(0));
        assert_eq!(moved(2, 5, 3, Action::Last), Some(4));
        assert_eq!(moved(0, 0, 3, Action::Last), Some(0));
        assert_eq!(moved(2, 5, 3, Action::Open), None);
    }

    fn with_a_bio(bio: &str) -> Profile {
        let mut profile = bare_profile();
        profile.biography = Some(bio.to_string());
        profile
    }

    #[test]
    fn a_bio_of_several_lines_is_shown_whole_when_it_fits() {
        let profile = with_a_bio("climber\n\nbased in Oslo\nprints at the shop");
        let rows = card_rows(&profile);
        let media = Media::of(&profile);
        let terminal = card_rendered(&profile, &media, &at_the_card(), &rows, "");
        let screen = screen_of(&terminal);
        let lines: Vec<&str> = screen.lines().collect();
        let first = lines
            .iter()
            .position(|line| line.contains("climber"))
            .unwrap_or_else(|| panic!("{screen}"));
        assert!(lines[first + 1].contains("based in Oslo"), "{screen}");
        assert!(lines[first + 2].contains("prints at the shop"), "{screen}");
        assert!(!screen.contains('…'), "nothing was left out: {screen}");
        assert!(!screen.contains("i bio"), "so `i` is not offered: {screen}");
        assert!(
            lines[first + 3].replace('│', "").trim().is_empty(),
            "{screen}"
        );
    }

    #[test]
    fn a_long_bio_ends_in_an_ellipsis_and_i_shows_the_rest() {
        let bio = (1..=9)
            .map(|n| format!("line number {n}"))
            .collect::<Vec<_>>()
            .join("\n");
        let profile = with_a_bio(&format!("{bio}\n\nthe last one"));
        let (shown, cut) = bio_on_the_card(profile.biography.as_deref().unwrap(), 70, BIO_ROWS);
        assert!(cut);
        assert_eq!(shown.len(), BIO_ROWS);
        assert_eq!(shown[BIO_ROWS - 1], "line number 6…");
        let (narrow, _) = bio_on_the_card("abcdefgh abcdefgh abcdefgh", 8, 2);
        assert_eq!(narrow, ["abcdefgh", "abcdefg…"]);

        let rows = card_rows(&profile);
        let media = Media::of(&profile);
        let terminal = card_rendered(&profile, &media, &at_the_card(), &rows, "");
        let screen = screen_of(&terminal);
        assert!(screen.contains("line number 1"), "{screen}");
        assert!(!screen.contains("the last one"), "{screen}");
        assert!(screen.contains('…'), "{screen}");
        assert!(screen.contains("i bio"), "{screen}");

        let mut terminal = Terminal::new(TestBackend::new(80, 30)).unwrap();
        let mut furthest = usize::MAX;
        terminal
            .draw(|frame| furthest = about_modal(frame, &profile, 0, false))
            .unwrap();
        let screen = screen_of(&terminal);
        assert_eq!(furthest, 0, "{screen}");
        assert!(screen.contains("About @someone"), "{screen}");
        assert!(screen.contains("Some One"), "{screen}");
        assert!(screen.contains("line number 9"), "{screen}");
        assert!(screen.contains("the last one"), "{screen}");
        assert!(screen.contains("any key closes"), "{screen}");

        let mut terminal = Terminal::new(TestBackend::new(80, 10)).unwrap();
        terminal
            .draw(|frame| furthest = about_modal(frame, &profile, 0, false))
            .unwrap();
        let screen = screen_of(&terminal);
        assert!(furthest > 0, "{screen}");
        assert!(screen.contains("↑↓ scroll"), "{screen}");
        assert!(!screen.contains("the last one"), "{screen}");
        terminal
            .draw(|frame| {
                about_modal(frame, &profile, usize::MAX, false);
            })
            .unwrap();
        let screen = screen_of(&terminal);
        assert!(screen.contains("the last one"), "{screen}");
        assert!(!screen.contains("Some One"), "{screen}");
    }

    #[test]
    fn i_has_something_to_show_only_where_the_account_said_something() {
        let mut profile = bare_profile();
        assert!(says_something(&profile), "it has a name");
        profile.full_name = None;
        assert!(!says_something(&profile));
        assert!(about_text(&profile, 40, false).is_empty());
        assert_eq!(nothing_said(&profile), "@someone says nothing about itself");
        profile.external_url = Some("https://example.com".to_string());
        assert!(says_something(&profile));
    }

    #[test]
    fn a_short_terminal_gives_up_the_air_before_a_row() {
        let mut profile = with_a_bio("one\ntwo\nthree\nfour");
        profile.stories = Some(Visibility::Shown(vec![story()]));
        let rows = card_rows(&profile);
        let media = Media::of(&profile);
        let draw = |height: u16, row: usize| {
            let mut state = at_the_card();
            state.row = row;
            let mut terminal = Terminal::new(TestBackend::new(80, height)).unwrap();
            terminal
                .draw(|frame| {
                    draw_card(
                        frame,
                        &profile,
                        &media,
                        &state,
                        &rows,
                        false,
                        &tui::me(),
                        "",
                        false,
                    );
                })
                .unwrap();
            screen_of(&terminal)
        };
        let every_row = |screen: &str| {
            for part in [
                "actions on this account",
                "1 story up",
                "followed by 33 you follow",
                "followers",
                "1,234",
                "Highlights",
            ] {
                assert!(screen.contains(part), "{part} is missing: {screen}");
            }
        };

        let area = Rect::new(0, 0, 80, 29);
        assert_eq!(fitted(&profile, &rows, area, false), Fit::WHOLE);
        let screen = draw(30, 0);
        every_row(&screen);
        assert!(screen.contains("four"), "{screen}");

        assert_eq!(
            fitted(&profile, &rows, Rect::new(0, 0, 80, 20), false),
            Fit::WHOLE
        );
        let fit = fitted(&profile, &rows, Rect::new(0, 0, 80, 19), false);
        assert_eq!((fit.bio, fit.gaps, fit.padded), (3, true, true));
        let fit = fitted(&profile, &rows, Rect::new(0, 0, 80, 18), false);
        assert_eq!((fit.bio, fit.gaps, fit.padded), (2, true, true));

        let fit = fitted(&profile, &rows, Rect::new(0, 0, 80, 13), false);
        assert_eq!((fit.bio, fit.gaps), (2, false));
        let screen = draw(14, rows.len() - 1);
        every_row(&screen);
        assert!(screen.contains("two…"), "{screen}");
        assert!(screen.contains(">trip"), "the cursor shows: {screen}");

        let fit = fitted(&profile, &rows, Rect::new(0, 0, 80, 10), false);
        assert_eq!((fit.bio, fit.gaps, fit.padded), (1, false, false));
        let screen = draw(11, rows.len() - 1);
        every_row(&screen);
        assert!(screen.contains("one…"), "{screen}");
    }

    #[test]
    fn the_focused_tile_keeps_its_label_bright() {
        let profile = bare_profile();
        let mut terminal = Terminal::new(TestBackend::new(60, 2)).unwrap();
        terminal
            .draw(|frame| draw_counts(frame, frame.area(), &profile, true, 1, true))
            .unwrap();
        let buffer = terminal.backend().buffer();
        let row = tui::row_text(&terminal, 0);
        let cell_of = |label: &str| {
            let at = row.find(label).unwrap_or_else(|| panic!("{row}")) as u16;
            &buffer[(at, 0)]
        };
        let focused = cell_of("followers");
        assert!(focused.modifier.contains(Modifier::REVERSED), "{focused:?}");
        assert!(!focused.modifier.contains(Modifier::DIM), "{focused:?}");
        let other = cell_of("posts");
        assert!(other.modifier.contains(Modifier::DIM), "{other:?}");
        assert!(!other.modifier.contains(Modifier::REVERSED), "{other:?}");
    }

    fn pictured_card(
        profile: &Profile,
        rows: &[CardRow],
        row: usize,
        arrived: bool,
        viewing: bool,
        height: u16,
    ) -> Terminal<TestBackend> {
        let mut media = Media::of(profile);
        media.pictured = true;
        if arrived {
            media.avatar = Some(preview::Pixels::plain(150, 150, (9, 9, 200)));
        }
        let mut state = at_the_card();
        state.row = row;
        let mut terminal = Terminal::new(TestBackend::new(80, height)).unwrap();
        terminal
            .draw(|frame| {
                card_frame(
                    frame,
                    profile,
                    &media,
                    &state,
                    rows,
                    false,
                    &tui::me(),
                    "",
                    true,
                    viewing,
                );
            })
            .unwrap();
        terminal
    }

    #[test]
    fn the_card_draws_the_picture_beside_what_the_account_says() {
        let mut profile = with_a_bio("climber\nbased in Oslo");
        profile.pfp_url = Some("https://x.cdninstagram.com/small.jpg".to_string());
        let rows = card_rows_of(&profile, true);
        assert_eq!(&rows[..2], [CardRow::Picture, CardRow::Actions]);
        assert!(!card_rows(&profile).contains(&CardRow::Picture));

        let terminal = pictured_card(&profile, &rows, 0, true, false, 30);
        let screen = screen_of(&terminal);
        let lines: Vec<&str> = screen.lines().collect();
        let named = lines
            .iter()
            .position(|line| line.contains("Some One"))
            .unwrap_or_else(|| panic!("{screen}"));
        assert_eq!(lines[named].matches('▀').count(), 16, "{screen}");
        assert_eq!(screen.matches('▀').count(), 16 * 8, "{screen}");
        let column = |text: &str| {
            let line = lines.iter().find(|line| line.contains(text)).unwrap();
            line.chars().position(|c| c == text.chars().next().unwrap())
        };
        assert_eq!(column("Some One"), column("climber"), "{screen}");
        assert!(
            lines[named].find('▀') < lines[named].find("Some One"),
            "{screen}"
        );
        assert!(lines[named + 8].contains("picture ›"), "{screen}");
        assert!(!screen.contains("profile picture"), "{screen}");
        assert!(screen.contains("actions on this account"), "{screen}");
        assert!(screen.contains("enter open · d save"), "{screen}");
        let buffer = terminal.backend().buffer();
        let at = lines[named + 8].find("picture").unwrap();
        let x = lines[named + 8][..at].chars().count() as u16;
        assert!(
            buffer[(x, named as u16 + 8)]
                .modifier
                .contains(Modifier::REVERSED),
            "{screen}"
        );

        let waiting = screen_of(&pictured_card(&profile, &rows, 1, false, false, 30));
        assert_eq!(waiting.matches('▀').count(), 0, "{waiting}");
        assert_eq!(
            waiting.lines().position(|line| line.contains("Some One")),
            Some(named)
        );
        assert!(waiting.contains("picture") && !waiting.contains("picture ›"));
    }

    #[test]
    fn a_short_terminal_gives_up_the_picture_and_keeps_its_row() {
        let mut profile = bare_profile();
        profile.pfp_url = Some("https://x.cdninstagram.com/small.jpg".to_string());
        let rows = card_rows_of(&profile, true);
        let fit = fitted(&profile, &rows, Rect::new(0, 0, 80, 22), true);
        assert!(fit.avatar, "22 rows hold it: {fit:?}");
        let fit = fitted(&profile, &rows, Rect::new(0, 0, 80, 21), true);
        assert!(!fit.avatar, "21 do not: {fit:?}");
        assert!(!fitted(&profile, &rows, Rect::new(0, 0, 80, 40), false).avatar);

        let short = screen_of(&pictured_card(&profile, &rows, 0, true, false, 20));
        assert_eq!(short.matches('▀').count(), 0, "{short}");
        assert!(short.contains("> profile picture") || short.contains("profile picture"));
        assert!(short.contains("actions on this account"), "{short}");

        let viewing = viewing_rows(&profile);
        let peeked = screen_of(&pictured_card(&profile, &viewing, 0, true, true, 30));
        assert_eq!(peeked.matches('▀').count(), 16 * 8, "{peeked}");
        assert!(peeked.contains("picture ›"), "{peeked}");
        assert!(!peeked.contains("profile picture"), "{peeked}");
        assert!(peeked.contains("enter open · d save"), "{peeked}");
    }

    #[test]
    fn the_cards_picture_is_wanted_until_it_arrives() {
        let mut profile = bare_profile();
        profile.pfp_url = Some("https://x.cdninstagram.com/small.jpg".to_string());
        let gallery = preview::Gallery::new();
        let mut media = Media::of(&profile);
        assert_eq!(adopt_avatar(&profile, &mut media, &gallery), None);
        media.pictured = true;
        assert_eq!(
            adopt_avatar(&profile, &mut media, &gallery),
            profile.pfp_url.as_deref()
        );
        media.avatar = Some(preview::Pixels::plain(2, 2, (1, 1, 1)));
        assert_eq!(adopt_avatar(&profile, &mut media, &gallery), None);
    }
}

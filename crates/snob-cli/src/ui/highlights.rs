use std::path::PathBuf;

use anyhow::Result;
use crossterm::event::{KeyCode, KeyEvent};
use ratatui::Frame;
use ratatui::layout::Constraint;
use ratatui::text::Line;
use ratatui::widgets::{Cell, Row, TableState};
use snob_core::model::printable;
use snob_core::outcome::Outcome;
use snob_engine::actions::highlights::{self, Highlight, Tray};
use snob_engine::actions::media::{Saved, Story, Videos, save_story};
use snob_engine::foundations::sentences;
use snob_engine::local::paths::AppPaths;
use snob_engine::local::secrets::SecretStore;
use snob_engine::session::app::{Acting, Viewer};

use crate::ui::accounts::{self, Browsed, Picked};
use crate::ui::browser::busy::Busy;
use crate::ui::browser::input::{self, Action, Raw, page, watching_cancel_keys};
use crate::ui::browser::scratch::Scratch;
use crate::ui::help;
use crate::ui::preview;
use crate::ui::stories;
use crate::ui::tui::{self, Tui};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Level {
    Tray,
    Inside(usize),
}

#[derive(Default)]
pub(crate) struct Folder {
    pub(crate) items: Option<Vec<Story>>,
    pub(crate) opened: Vec<Option<PathBuf>>,
    pub(crate) selected: usize,
}

impl Folder {
    pub(crate) fn for_tray(tray: &Tray) -> Vec<Self> {
        tray.entries.iter().map(|_| Self::default()).collect()
    }
}

pub async fn browse(
    app: &Acting,
    tray: &Tray,
    start: Option<usize>,
    paths: &AppPaths,
    secrets: &SecretStore,
    mut note: String,
) -> Result<Browsed> {
    let viewer = app.viewer();
    let scratch = Scratch::open(paths)?;

    let mut tui =
        tui::claim_fullscreen("--no-interactive prints the listing; --download saves without one")?;

    let colors = tui::colors_enabled();
    let mut folders = Folder::for_tray(tray);
    let mut level = Level::Tray;
    let mut tray_selected = start.unwrap_or(0);
    let mut receipts: Vec<String> = Vec::new();
    let mut list = TableState::default();
    let mut page_rows = 1usize;
    let mut switch_to: Option<Viewer> = None;
    let pictures = preview::Gallery::draws();
    let mut gallery = preview::Gallery::new();

    if let Some(index) = start {
        match walk_in(app, tray, index, &mut folders).await {
            Ok(true) => level = Level::Inside(index),
            Ok(false) => note = empty_note(index),
            Err(e) => note = format!("Could not open it: {e}"),
        }
    }

    let outcome: Result<Outcome> = async {
        loop {
            let total = match level {
                Level::Tray => tray.entries.len(),
                Level::Inside(index) => folders[index].items.as_ref().map_or(0, Vec::len),
            };
            let mut selected = match level {
                Level::Tray => tray_selected,
                Level::Inside(index) => folders[index].selected,
            };

            list.select(Some(selected));
            tui.terminal.draw(|frame| match level {
                Level::Tray => {
                    draw_tray(
                        frame,
                        tray,
                        &folders,
                        viewer,
                        &mut list,
                        &note,
                        colors,
                        (pictures, &gallery),
                        &mut page_rows,
                    );
                }
                Level::Inside(index) => {
                    draw_items(
                        frame,
                        tray,
                        index,
                        &folders[index],
                        viewer,
                        &mut list,
                        &note,
                        colors,
                        (pictures, &gallery),
                        &mut page_rows,
                    );
                }
            })?;

            let wanted = match level {
                Level::Tray => tray
                    .entries
                    .get(selected)
                    .and_then(|entry| entry.cover.as_deref())
                    .filter(|_| stories::room_for_a_picture(&tui, COVER)),
                Level::Inside(index) => folders[index]
                    .items
                    .as_deref()
                    .and_then(|items| items.get(selected))
                    .and_then(|item| item.thumb.as_deref())
                    .filter(|_| stories::room_for_a_picture(&tui, stories::STORY)),
            };
            gallery.want(wanted.filter(|_| pictures));
            let read = gallery
                .read(|address| Box::pin(app.download_preview(&address)))
                .await
                .map_err(input::unreadable)?;
            let Some(action) = bound_from(level, read) else {
                continue;
            };
            note.clear();

            let level_before = level;
            match action {
                Action::Up => selected = selected.saturating_sub(1),
                Action::Down => selected = (selected + 1).min(total.saturating_sub(1)),
                Action::PageUp => selected = selected.saturating_sub(page(page_rows)),
                Action::PageDown => {
                    selected = (selected + page(page_rows)).min(total.saturating_sub(1));
                }
                Action::First => selected = 0,
                Action::Last => selected = total.saturating_sub(1),
                Action::Open => match level {
                    Level::Tray => {
                        let busy = Busy::begin(
                            &mut tui,
                            format!("Opening highlight {}...", selected + 1),
                            |frame| {
                                draw_tray(
                                    frame,
                                    tray,
                                    &folders,
                                    viewer,
                                    &mut list,
                                    &note,
                                    colors,
                                    (pictures, &gallery),
                                    &mut page_rows,
                                );
                            },
                        )?;
                        let (result, stopped) = busy
                            .run(
                                &mut tui,
                                app.cancel(),
                                walk_in(app, tray, selected, &mut folders),
                            )
                            .await;
                        match result {
                            Ok(true) => level = Level::Inside(selected),
                            Ok(false) => note = empty_note(selected),
                            Err(e) => note = format!("Could not open it: {e}"),
                        }
                        if let Some(code) = stopped.leave() {
                            break Ok(code);
                        }
                    }
                    Level::Inside(index) => {
                        let busy = Busy::begin(
                            &mut tui,
                            format!("Opening item {}...", selected + 1),
                            |frame| {
                                draw_items(
                                    frame,
                                    tray,
                                    index,
                                    &folders[index],
                                    viewer,
                                    &mut list,
                                    &note,
                                    colors,
                                    (pictures, &gallery),
                                    &mut page_rows,
                                );
                            },
                        )?;
                        let folder = &mut folders[index];
                        let items = folder.items.as_deref().unwrap_or_default();
                        let (result, stopped) = busy
                            .run(
                                &mut tui,
                                app.cancel(),
                                crate::ui::stories::open(
                                    app,
                                    &stem_of(tray, index),
                                    items,
                                    selected,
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
                },
                Action::Download => match level {
                    Level::Tray => {
                        let (folder_note, stopped) = watching_cancel_keys(
                            app.cancel(),
                            keep_folder(
                                app,
                                &mut tui,
                                tray,
                                selected,
                                &mut folders,
                                viewer,
                                &mut receipts,
                            ),
                        )
                        .await;
                        note = folder_note;
                        if let Some(code) = stopped.leave() {
                            break Ok(code);
                        }
                    }
                    Level::Inside(index) => {
                        let busy = Busy::begin(
                            &mut tui,
                            format!("Saving item {}...", selected + 1),
                            |frame| {
                                draw_items(
                                    frame,
                                    tray,
                                    index,
                                    &folders[index],
                                    viewer,
                                    &mut list,
                                    &note,
                                    colors,
                                    (pictures, &gallery),
                                    &mut page_rows,
                                );
                            },
                        )?;
                        let folder = &mut folders[index];
                        let items = folder.items.as_deref().unwrap_or_default();
                        let (result, stopped) = busy
                            .run(
                                &mut tui,
                                app.cancel(),
                                crate::ui::stories::keep(
                                    app,
                                    &stem_of(tray, index),
                                    items,
                                    selected,
                                    &folder.opened,
                                    &Videos::Compat { say_how: false },
                                ),
                            )
                            .await;
                        note = tui::kept_note(result, &mut receipts);
                        if let Some(code) = stopped.leave() {
                            break Ok(code);
                        }
                    }
                },
                Action::Back => {
                    if let Level::Inside(_) = level {
                        level = Level::Tray;
                    }
                }
                Action::Redraw => tui.terminal.clear()?,
                Action::Quit => break Ok(Outcome::Ok),
                Action::Interrupt => break Ok(Outcome::Interrupted),
                Action::Accounts => {
                    let picked =
                        accounts::pick(&mut tui, secrets, paths, viewer, |frame| match level {
                            Level::Tray => draw_tray(
                                frame,
                                tray,
                                &folders,
                                viewer,
                                &mut list,
                                &note,
                                colors,
                                (pictures, &gallery),
                                &mut page_rows,
                            ),
                            Level::Inside(index) => draw_items(
                                frame,
                                tray,
                                index,
                                &folders[index],
                                viewer,
                                &mut list,
                                &note,
                                colors,
                                (pictures, &gallery),
                                &mut page_rows,
                            ),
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
                }
                Action::Web => {
                    note = tui::web_note(&tui::page_of(&tray.username), &mut receipts);
                }
                Action::Help => {
                    let (title, keys) = match level {
                        Level::Tray => ("Highlights", TRAY_KEYS.to_vec()),
                        Level::Inside(_) => (
                            "A highlight",
                            preview::with_key(crate::ui::stories::FOLDER_KEYS),
                        ),
                    };
                    help::show(&mut tui, title, &keys, |frame| match level {
                        Level::Tray => draw_tray(
                            frame,
                            tray,
                            &folders,
                            viewer,
                            &mut list,
                            &note,
                            colors,
                            (pictures, &gallery),
                            &mut page_rows,
                        ),
                        Level::Inside(index) => draw_items(
                            frame,
                            tray,
                            index,
                            &folders[index],
                            viewer,
                            &mut list,
                            &note,
                            colors,
                            (pictures, &gallery),
                            &mut page_rows,
                        ),
                    })?;
                }
                Action::Preview => {
                    if let Level::Inside(index) = level {
                        let kind = folders[index]
                            .items
                            .as_deref()
                            .and_then(|items| items.get(selected))
                            .map(|item| item.kind);
                        if let Some(why) = preview::refused(kind) {
                            note = why;
                        } else if kind.is_some() {
                            let busy = Busy::begin(
                                &mut tui,
                                format!("Fetching item {}...", selected + 1),
                                |frame| {
                                    draw_items(
                                        frame,
                                        tray,
                                        index,
                                        &folders[index],
                                        viewer,
                                        &mut list,
                                        &note,
                                        colors,
                                        (pictures, &gallery),
                                        &mut page_rows,
                                    );
                                },
                            )?;
                            let folder = &mut folders[index];
                            let items = folder.items.as_deref().unwrap_or_default();
                            let (file, stopped) = busy
                                .run(
                                    &mut tui,
                                    app.cancel(),
                                    crate::ui::stories::fetched(
                                        app,
                                        &stem_of(tray, index),
                                        items,
                                        selected,
                                        &scratch,
                                        &mut folder.opened,
                                    ),
                                )
                                .await;
                            if let Some(code) = stopped.leave() {
                                break Ok(code);
                            }
                            note = preview::show_file(&mut tui, file, |frame| {
                                draw_items(
                                    frame,
                                    tray,
                                    index,
                                    &folders[index],
                                    viewer,
                                    &mut list,
                                    &note,
                                    colors,
                                    (pictures, &gallery),
                                    &mut page_rows,
                                );
                            })?;
                        }
                    }
                }
                Action::None => {}
            }
            if level == level_before {
                match level {
                    Level::Tray => tray_selected = selected,
                    Level::Inside(index) => folders[index].selected = selected,
                }
            } else {
                list = TableState::default();
            }
        }
    }
    .await;

    drop(tui);
    tui::print_receipts(&receipts);
    outcome.map(|code| Browsed::of(code, switch_to))
}

fn bound_from(level: Level, read: Raw) -> Option<Action> {
    match read {
        Raw::Tick | Raw::Resized => None,
        Raw::Paste(_) => Some(Action::None),
        Raw::Key(key) => Some(bound_at(level, key)),
    }
}

const COVER: (u16, u16) = (1, 1);

fn bound_at(level: Level, key: KeyEvent) -> Action {
    match (level, input::action_of(key)) {
        (Level::Inside(_), Action::Quit) if key.code == KeyCode::Esc => Action::Back,
        (_, action) => action,
    }
}

const TRAY_KEYS: &[help::Key] = &[
    help::MOVE,
    help::PAGE,
    help::ENDS,
    help::key("enter → l", "open the highlight", KeyCode::Enter),
    help::key("d", "save all of it here", KeyCode::Char('d')),
    help::ACCOUNT,
    help::WEB,
    help::REDRAW,
    help::QUIT,
    help::STOP,
];

pub(crate) fn stem_of(tray: &Tray, index: usize) -> String {
    crate::commands::highlights::stem_of(tray, index + 1)
}

pub(crate) async fn walk_in(
    app: &Acting,
    tray: &Tray,
    index: usize,
    folders: &mut [Folder],
) -> Result<bool> {
    if folders[index].items.is_none() {
        let items = highlights::items(app, tray, &tray.entries[index]).await?;
        folders[index].opened = vec![None; items.len()];
        folders[index].selected = 0;
        folders[index].items = Some(items);
    }
    Ok(folders[index]
        .items
        .as_ref()
        .is_some_and(|items| !items.is_empty()))
}

pub(crate) async fn keep_folder(
    app: &Acting,
    tui: &mut Tui,
    tray: &Tray,
    index: usize,
    folders: &mut [Folder],
    viewer: &Viewer,
    receipts: &mut Vec<String>,
) -> String {
    match walk_in(app, tray, index, folders).await {
        Ok(true) => {}
        Ok(false) => return empty_note(index),
        Err(e) => return format!("Could not fetch it: {e}"),
    }
    let items = folders[index].items.as_deref().unwrap_or_default();
    let stem = stem_of(tray, index);
    let total = items.len();
    let mut kept = 0usize;
    let mut failed = 0usize;
    let mut stopped = false;
    for number in 1..=total {
        if app.cancel().is_canceled() {
            stopped = true;
            break;
        }
        draw_saving(tui, &tray.username, viewer, index, number, total);
        let videos = Videos::Compat { say_how: false };
        match save_story(
            app,
            &stem,
            items,
            number,
            std::path::Path::new("."),
            &videos,
        )
        .await
        {
            Ok(Saved::Now(_) | Saved::Already(_)) => kept += 1,
            Err(_) => failed += 1,
        }
    }
    let note = if stopped {
        format!(
            "Stopped after {kept} of {total} from highlight {}",
            index + 1
        )
    } else if failed == 0 {
        format!("Saved {kept} of highlight {} here", index + 1)
    } else {
        format!(
            "Saved {kept} of {total} from highlight {}; {failed} failed",
            index + 1
        )
    };
    if kept > 0 {
        receipts.push(note.clone());
    }
    if !stopped && !crate::ui::browser::input::focused() {
        crate::ui::notify::finished(&note, true);
    }
    note
}

fn draw_saving(
    tui: &mut Tui,
    username: &str,
    viewer: &Viewer,
    index: usize,
    number: usize,
    total: usize,
) {
    let colors = tui::colors_enabled();
    let _ = tui.terminal.draw(|frame| {
        let area = frame.area();
        let block = tui::top_right(
            tui::view_block(
                format!("Highlights · @{}", printable(username)),
                colors,
                tui::list_padding(area),
            ),
            None,
            tui::viewer_line(viewer, colors),
        )
        .title_bottom(tui::outcome_line(
            format!(
                "Saving {number} of {total} from highlight {} · q stops",
                index + 1
            ),
            colors,
        ));
        frame.render_widget(block, area);
    });
}

pub(crate) fn empty_note(index: usize) -> String {
    format!("Highlight {} is empty", index + 1)
}

#[expect(clippy::too_many_arguments, reason = "one frame's worth of state")]
fn draw_tray(
    frame: &mut Frame<'_>,
    tray: &Tray,
    folders: &[Folder],
    viewer: &Viewer,
    list: &mut TableState,
    note: &str,
    colors: bool,
    (pictures, gallery): (bool, &preview::Gallery<'_>),
    page_rows: &mut usize,
) {
    let total = tray.entries.len();
    let selected = list.selected().unwrap_or(0);
    let area = frame.area();

    let mut block = tui::view_block(
        format!("Highlights · @{} · {total} kept", printable(&tray.username)),
        colors,
        tui::list_padding(area),
    );
    let whole = block.inner(area);
    let (inner, cover) = match stories::picture_beside(whole, COVER).filter(|_| pictures) {
        Some((list, cover)) => (list, Some(cover)),
        None => (whole, None),
    };
    let viewport = (inner.height as usize).saturating_sub(1).max(1);
    *page_rows = viewport;
    let fits = total <= viewport;
    block = tui::top_right(
        block,
        (!fits).then(|| tui::position_line(selected, total, colors)),
        tui::viewer_line(viewer, colors),
    );
    block = block.title_bottom(tui::footer(
        note,
        "↑↓ move · enter open · d save all · a account · ? keys · q quit",
        colors,
    ));
    frame.render_widget(block, area);

    *list.offset_mut() = tui::scrolled_offset(list.offset(), selected, total, viewport, 2);
    let title_w = tray
        .entries
        .iter()
        .map(|e| console::measure_text_width(&e.title))
        .max()
        .unwrap_or(1)
        .clamp(9, 28) as u16;
    frame.render_stateful_widget(
        tui::list_table(
            tray.entries
                .iter()
                .zip(folders)
                .enumerate()
                .map(|(index, (entry, folder))| tray_row(index, entry, folder, colors)),
            [
                Constraint::Length(crate::ui::stories::number_width(total)),
                Constraint::Length(title_w),
                Constraint::Length(8),
                Constraint::Length(14),
            ],
        )
        .header(tui::header_row(
            &["", "highlight", "items", "updated"],
            colors,
        )),
        inner,
        list,
    );
    if !fits {
        tui::scrollbar(frame, area, total, selected, viewport as u16);
    }
    if let Some(place) = cover {
        preview::Beside {
            on: pictures,
            picture: tray
                .entries
                .get(selected)
                .and_then(|entry| entry.cover.as_deref())
                .and_then(|address| gallery.get(address)),
            cover: false,
        }
        .draw_in(frame, place, colors);
    }
}

#[expect(clippy::too_many_arguments, reason = "one frame's worth of state")]
fn draw_items(
    frame: &mut Frame<'_>,
    tray: &Tray,
    index: usize,
    folder: &Folder,
    viewer: &Viewer,
    list: &mut TableState,
    note: &str,
    colors: bool,
    (pictures, gallery): (bool, &preview::Gallery<'_>),
    page_rows: &mut usize,
) {
    let items = folder.items.as_deref().unwrap_or_default();
    let selected = list.selected().unwrap_or(0);
    crate::ui::stories::draw_items_view(
        frame,
        folder_title(&tray.username, &tray.entries[index], index, items.len()),
        crate::ui::stories::FOLDER_HINT,
        items,
        false,
        viewer,
        list,
        note,
        colors,
        stories::beside(pictures, items, selected, gallery),
        page_rows,
    );
}

pub(crate) fn folder_title(
    username: &str,
    entry: &Highlight,
    index: usize,
    items: usize,
) -> String {
    let name = if entry.title.is_empty() {
        format!("highlight {}", index + 1)
    } else {
        format!("\"{}\"", entry.title)
    };
    format!(
        "@{} · {name} · {items} {}",
        printable(username),
        if items == 1 { "item" } else { "items" }
    )
}

fn tray_row(index: usize, entry: &Highlight, folder: &Folder, colors: bool) -> Row<'static> {
    let dim = tui::paint(colors, tui::DIM);
    let count = match folder.items.as_ref() {
        Some(items) => items.len().to_string(),
        None => match entry.declared_items {
            Some(n) => n.to_string(),
            None => "-".to_string(),
        },
    };
    let updated = entry.updated_at.map(sentences::dated).unwrap_or_default();
    let number = Line::from(format!("{}.", index + 1)).right_aligned();
    let title = if entry.title.is_empty() {
        "-".to_string()
    } else {
        entry.title.clone()
    };
    let count = Line::from(count).right_aligned();
    Row::new(vec![
        Cell::from(number.style(dim)),
        Cell::from(title),
        Cell::from(count),
        Cell::from(updated).style(dim),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use snob_core::Epoch;
    use snob_engine::actions::media::Kind;

    fn entry(title: &str, declared: Option<u64>) -> Highlight {
        Highlight {
            id: "highlight:1".into(),
            title: title.into(),
            declared_items: declared,
            created_at: None,
            updated_at: None,
            cover: None,
        }
    }

    fn folder(items: Option<usize>) -> Folder {
        Folder {
            items: items.map(|n| {
                (0..n)
                    .map(|_| Story {
                        pk: "1".into(),
                        kind: Kind::Photo,
                        taken_at: Epoch::new(1_700_000_000),
                        expiring_at: None,
                        url: None,
                        mentions: Vec::new(),
                        thumb: None,
                        best: None,
                        viewed: Default::default(),
                    })
                    .collect()
            }),
            ..Folder::default()
        }
    }

    #[test]
    fn the_tray_prefers_the_count_the_session_has_seen() {
        let tray = Tray {
            username: "someone".into(),
            entries: vec![entry("trip", Some(9)), entry("", Some(3))],
        };
        let folders = vec![folder(Some(2)), folder(None)];
        let mut terminal = Terminal::new(TestBackend::new(60, 8)).unwrap();
        let mut list = TableState::default();
        list.select(Some(0));
        let mut page_rows = 0usize;
        terminal
            .draw(|frame| {
                draw_tray(
                    frame,
                    &tray,
                    &folders,
                    &tui::me(),
                    &mut list,
                    "",
                    false,
                    (false, &preview::Gallery::new()),
                    &mut page_rows,
                );
            })
            .unwrap();
        assert!(tui::row_text(&terminal, 0).contains("Highlights · @someone · 2 kept"));
        assert!(tui::row_text(&terminal, 0).ends_with(" as @me ╮"));
        let header = tui::row_text(&terminal, 1);
        assert!(header.contains("highlight"), "{header}");
        assert!(header.contains("items"), "{header}");
        let first = tui::row_text(&terminal, 2);
        assert!(first.contains("1."), "{first}");
        assert!(first.contains("trip"), "{first}");
        assert!(first.contains('2'), "{first}");
        let second = tui::row_text(&terminal, 3);
        assert!(second.contains("2."), "{second}");
        assert!(second.contains('-'), "{second}");
        assert!(second.contains('3'), "{second}");
        assert!(tui::row_text(&terminal, 7).contains("d save all"));
    }

    #[test]
    fn an_open_folder_is_named_one_way() {
        assert_eq!(
            folder_title("someone", &entry("trip", None), 0, 1),
            "@someone · \"trip\" · 1 item"
        );
        assert_eq!(
            folder_title("someone", &entry("", None), 2, 4),
            "@someone · highlight 3 · 4 items"
        );
    }

    #[test]
    fn esc_walks_out_of_a_folder_and_leaves_from_the_tray() {
        use crossterm::event::KeyModifiers;
        let key = |code| KeyEvent::new(code, KeyModifiers::NONE);
        assert_eq!(bound_at(Level::Inside(0), key(KeyCode::Esc)), Action::Back);
        assert_eq!(bound_at(Level::Inside(0), key(KeyCode::Left)), Action::Back);
        assert_eq!(bound_at(Level::Tray, key(KeyCode::Esc)), Action::Quit);
        assert_eq!(
            bound_at(Level::Inside(0), key(KeyCode::Char('q'))),
            Action::Quit
        );
    }

    #[test]
    fn a_folder_draws_under_its_own_name() {
        let tray = Tray {
            username: "someone".into(),
            entries: vec![entry("trip", Some(1))],
        };
        let opened = folder(Some(1));
        let mut terminal = Terminal::new(TestBackend::new(60, 8)).unwrap();
        let mut list = TableState::default();
        list.select(Some(0));
        let mut page_rows = 0usize;
        terminal
            .draw(|frame| {
                draw_items(
                    frame,
                    &tray,
                    0,
                    &opened,
                    &tui::me(),
                    &mut list,
                    "",
                    false,
                    (false, &preview::Gallery::new()),
                    &mut page_rows,
                );
            })
            .unwrap();
        assert!(tui::row_text(&terminal, 0).contains("@someone · \"trip\" · 1 item"));
        assert!(tui::row_text(&terminal, 0).ends_with(" as @me ╮"));
        assert!(
            tui::row_text(&terminal, 1).contains("taken"),
            "the header names it"
        );
        let first = tui::row_text(&terminal, 2);
        assert!(first.contains("1."), "{first}");
        assert!(first.contains("photo"), "{first}");
        assert!(tui::row_text(&terminal, 7).contains("← back"));
    }

    #[test]
    fn every_key_the_help_names_does_something() {
        for key in TRAY_KEYS {
            assert_ne!(input::action_of(key.press), Action::None, "{}", key.keys);
        }
    }
}

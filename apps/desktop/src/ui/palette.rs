//! The command palette: what can be done from the screen shown, found by
//! typing. Opened with Ctrl+K, or Cmd+K on macOS.
//!
//! **It keeps focus inside it while it is open, closes on Escape or a press
//! outside, and hands focus back to where it was.** The arrows choose, and
//! keep the row chosen in sight; Enter does; what it lists is
//! `state::commands`, and nothing is done only here. Each row shows its
//! drawing, what it does and its keys; while nothing is typed the rows are
//! under their groups' headings, and what is typed ranks them
//! (`commands::rank`). The card is the shared glass, with the keys of the
//! list in a legend at its foot.

use gpui_kit::base::{Button, FocusTrapElement as _, TestSupportExt as _};
use gpui_kit::component::Sizable as _;
use gpui_kit::component::input::Input;
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, Context, FontWeight, MouseButton, Role, ScrollHandle, Window, div, point, px,
};

use super::look::{Look, color, sp};
use super::parts;
use super::screens::handle;
use super::shell::Shell;
use crate::state::commands::{Command, Group};
use crate::state::flow::Place;
use crate::theme::tokens::{frame, shape};
use crate::ui::{assets, keys};

/// How wide the palette is, at the default text size: a name, what it does
/// and its keys side by side.
const WIDTH: f32 = 560.0;

/// How tall a command's row is, at the default text size: its name over
/// what it does.
const ROW: f32 = 48.0;

/// How tall a group's heading is: less than a row, so it is not read as one.
const HEADING: f32 = 28.0;

/// The tile a command's drawing sits in.
const TILE: f32 = 28.0;

/// How tall the legend of keys at the foot is.
const FOOTER: f32 = 36.0;

/// A command the palette lists, with what it is called and what it does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Listed {
    pub command: Command,
    pub name: String,
    pub note: String,
}

/// What a command is called: the words of the button that does the same.
pub fn label(command: Command, shell: &Shell, look: &Look) -> String {
    match command {
        Command::SignInBrowser => look.tr("start-browser"),
        Command::SignInPaste => look.tr("start-paste"),
        Command::Go(place) => super::screens::section_title(place, look),
        Command::Settings => look.tr("account-settings"),
        Command::AddAccount => look.tr("account-add"),
        Command::SwitchTo(pk) => {
            let account = shell
                .accounts()
                .iter()
                .find(|account| account.named.pk == pk)
                .map_or_else(|| pk.to_string(), |account| handle(&account.named));
            look.tr_with("palette-switch", &[("account", &account)])
        }
        Command::SignOut => look.tr("account-sign-out"),
        Command::OpenLogs => look.tr("settings-open-logs"),
        Command::CopyReport => look.tr("settings-copy-report"),
        Command::Profile => look.tr("account-profile"),
    }
}

/// What a command does, in one line.
pub fn note(command: Command, look: &Look) -> String {
    look.tr(match command {
        Command::SignInBrowser => "palette-note-browser",
        Command::SignInPaste => "palette-note-paste",
        Command::Go(Place::Home) => "palette-note-home",
        Command::Go(Place::Search) => "palette-note-search",
        Command::Go(Place::Reels) => "palette-note-reels",
        Command::Go(Place::Automations) => "palette-note-automations",
        Command::Settings => "palette-note-settings",
        Command::AddAccount => "palette-note-add",
        Command::SwitchTo(_) => "palette-note-switch",
        Command::Profile => "palette-note-profile",
        Command::SignOut => "palette-note-sign-out",
        Command::OpenLogs => "palette-note-logs",
        Command::CopyReport => "palette-note-report",
    })
}

/// The drawing of a command: the one its button shows, where it has one.
fn drawing(command: Command) -> &'static str {
    match command {
        Command::SignInBrowser => assets::BROWSER,
        Command::SignInPaste => assets::PASTE,
        Command::Go(place) => super::rail::drawing(place),
        Command::Settings => assets::SETTINGS,
        Command::AddAccount => assets::ADD,
        Command::SwitchTo(_) => assets::FOLLOWERS,
        Command::Profile => assets::PROFILE,
        Command::SignOut => assets::SIGN_OUT,
        Command::OpenLogs => assets::FOLDER,
        Command::CopyReport => assets::COPY,
    }
}

/// A group's heading.
fn heading(group: Group, look: &Look) -> String {
    look.tr(match group {
        Group::SignIn => "palette-group-sign-in",
        Group::GoTo => "palette-group-go",
        Group::Account => "palette-group-account",
        Group::Diagnostics => "palette-group-diagnostics",
    })
}

/// Whether `listed` is shown under its groups' headings: only while
/// nothing is typed, since what is typed ranks across the groups, and only
/// where there are two groups or more.
pub(crate) fn headed(listed: &[Listed], untyped: bool) -> bool {
    untyped
        && listed
            .windows(2)
            .any(|pair| pair[0].command.group() != pair[1].command.group())
}

/// Where the row `row` starts and ends in the list, at the default text
/// size and under the room kept for the focus ring: each row before it,
/// and each heading up to its own when `headed`.
fn place_of(groups: &[Group], headed: bool, row: usize) -> (f32, f32) {
    let headings = if headed {
        1 + groups[..=row]
            .windows(2)
            .filter(|pair| pair[0] != pair[1])
            .count()
    } else {
        0
    };
    let top = row as f32 * ROW + headings as f32 * HEADING;
    (top, top + ROW)
}

/// Scrolls the list `list` the least that shows the row `row` whole, with
/// the room for its focus ring; `scale` is the text's size against the
/// default. A heading over the first row of a group comes into sight with
/// it, being part of what it is under.
pub(crate) fn keep_in_sight(
    list: &ScrollHandle,
    listed: &[Listed],
    headed: bool,
    row: usize,
    scale: f32,
) {
    let groups: Vec<Group> = listed.iter().map(|listed| listed.command.group()).collect();
    let (top, bottom) = place_of(&groups, headed, row);
    let first_of_its_group = headed && (row == 0 || groups[row - 1] != groups[row]);
    let top = if first_of_its_group {
        top - HEADING
    } else {
        top
    };
    let seen = f32::from(list.bounds().size.height) - 2.0 * shape::FOCUS_ROOM;
    if seen <= 0.0 {
        return;
    }
    let (top, bottom) = (top * scale, bottom * scale);
    let scrolled = -f32::from(list.offset().y);
    let to = if top < scrolled {
        top
    } else if bottom > scrolled + seen {
        bottom - seen
    } else {
        return;
    };
    list.set_offset(point(px(0.), px(-to.max(0.))));
}

/// A command's row: its drawing, its name over what it does, its keys.
fn row(
    at: usize,
    of: usize,
    listed: &Listed,
    selected: bool,
    look: &Look,
    cx: &mut Context<Shell>,
) -> Button {
    let colors = look.palette;
    let command = listed.command;
    let keys = keys::of(command);
    let wash = parts::glass::wash(look);
    let ink = if selected {
        colors.text
    } else {
        colors.secondary
    };
    Button::new(("palette-command", at))
        .role(Role::ListBoxOption)
        .accessibility_label(listed.name.clone())
        .aria_description(listed.note.clone())
        .aria_selected(selected)
        .aria_position_in_set(at + 1)
        .aria_size_of_set(of)
        .when_some(keys, |row, keys| row.aria_keyshortcuts(keys.aria))
        .relative()
        .w_full()
        .h(sp(ROW))
        .flex_none()
        .px(sp(10.))
        .gap(sp(10.))
        .justify_start()
        .rounded(px(shape::CONTROL_RADIUS))
        .text_color(color(colors.text))
        .when(selected, |row| {
            // The wash is the panel's frame under more contrast: there
            // the outline says which, and everywhere the accent's bar.
            row.bg(wash)
                .when(look.settings.more_contrast, |row| {
                    row.border_1().border_color(color(colors.text))
                })
                .child(
                    div()
                        .absolute()
                        .left(px(0.))
                        .top(sp(10.))
                        .bottom(sp(10.))
                        .w(px(3.))
                        .rounded_r(px(2.))
                        .bg(color(colors.accent)),
                )
        })
        .hover(move |style| style.bg(wash))
        .focus_visible(parts::focus_ring(&colors))
        .cursor_pointer()
        .child(
            div()
                .flex_none()
                .size(sp(TILE))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(shape::CONTROL_RADIUS))
                .bg(wash)
                .when(look.settings.more_contrast, |tile| {
                    tile.border_1().border_color(color(colors.line))
                })
                .child(parts::icon(drawing(command), 16.).text_color(color(ink))),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .truncate()
                        .text_size(sp(14.))
                        .line_height(sp(18.))
                        .when(selected, |name| name.font_weight(FontWeight::MEDIUM))
                        .child(listed.name.clone()),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(sp(shape::MIN_TEXT))
                        .line_height(sp(16.))
                        .text_color(color(colors.secondary))
                        .child(listed.note.clone()),
                ),
        )
        .children(keys.map(|keys| parts::kbd::caps(keys.caps, look)))
        .on_click(cx.listener(move |shell, _, window, cx| {
            shell.run_from_the_palette(command, window, cx);
        }))
}

/// The legend of the list's keys, at the foot of the card: a drawing, not
/// controls; the card tells a screen reader the same in a sentence.
fn legend(look: &Look) -> gpui_kit::Div {
    div()
        .flex_none()
        .flex()
        .items_center()
        .gap(sp(16.))
        .min_h(sp(FOOTER))
        .px(sp(16.))
        .py(sp(6.))
        .border_t_1()
        .border_color(parts::glass::edge(look))
        .child(parts::kbd::hint(
            keys::UP_DOWN,
            look.tr("keys-hint-choose"),
            look,
        ))
        .child(parts::kbd::hint(
            keys::ENTER,
            look.tr("keys-hint-run"),
            look,
        ))
        .child(div().flex_1())
        .child(parts::kbd::hint(
            keys::ESCAPE,
            look.tr("keys-hint-close"),
            look,
        ))
}

/// The palette and what is under it, when it is open.
pub fn render(
    shell: &mut Shell,
    look: &Look,
    window: &Window,
    cx: &mut Context<Shell>,
) -> Vec<AnyElement> {
    let colors = look.palette;
    let Some(open) = shell.palette.as_ref() else {
        return Vec::new();
    };
    let (input, trap, list) = (open.input.clone(), open.focus.clone(), open.list.clone());
    let listed = shell.listed(cx);
    let headed = headed(&listed, shell.palette_untyped(cx));
    let selected = open.selected.min(listed.len().saturating_sub(1));
    let title = look.tr("palette-title");
    let arrival = super::arrive::dialog("palette", look, window);

    let mut rows = listed
        .iter()
        .enumerate()
        .map(|(at, each)| {
            (
                each.command.group(),
                row(at, listed.len(), each, at == selected, look, cx),
            )
        })
        .peekable();
    let mut lines: Vec<AnyElement> = Vec::new();
    if headed {
        while let Some((group, first)) = rows.next() {
            let mut members = vec![first];
            while let Some((_, next)) = rows.next_if(|(next, _)| *next == group) {
                members.push(next);
            }
            let name = heading(group, look);
            lines.push(
                div()
                    .id(("palette-group", group as usize))
                    .test_support()
                    .role(Role::Group)
                    .aria_label(name.clone())
                    .flex_none()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex_none()
                            .h(sp(HEADING))
                            .px(sp(12.))
                            .pt(sp(9.))
                            .text_size(sp(shape::MIN_TEXT))
                            .line_height(sp(16.))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(color(colors.secondary))
                            .child(name),
                    )
                    .children(members)
                    .into_any_element(),
            );
        }
    } else {
        lines.extend(rows.map(|(_, row)| row.into_any_element()));
    }

    let dialog = div()
        .id("palette")
        .test_support()
        .role(Role::Dialog)
        .aria_label(title.clone())
        .aria_description(look.tr("palette-keys"))
        .key_context("SnobPalette")
        .on_action(cx.listener(|shell, _: &super::PaletteUp, window, cx| {
            shell.palette_moves(-1, window, cx);
        }))
        .on_action(cx.listener(|shell, _: &super::PaletteDown, window, cx| {
            shell.palette_moves(1, window, cx);
        }))
        .occlude()
        .w(sp(WIDTH))
        .max_w_full()
        .max_h_full()
        .relative()
        .flex()
        .flex_col()
        .text_color(color(colors.text))
        .child(parts::glass::layer("palette", arrival, look));
    let inside = div()
        .min_h_0()
        .flex()
        .flex_col()
        .gap(sp(6.))
        .p(sp(8.))
        .child(
            Input::new(&input)
                .id("palette-input")
                .aria_label(look.tr("palette-placeholder"))
                .large(),
        )
        .child(parts::room_for_focus(
            div()
                .id("palette-commands")
                .test_support()
                .role(Role::ListBox)
                .aria_label(title)
                .min_h_0()
                .flex()
                .flex_col()
                // Six rows and a half, and the room each side keeps for
                // a row's focus ring; less where the window is lower.
                .max_h(px(
                    ROW * 6.5 * look.settings.text_scale() + 2.0 * shape::FOCUS_ROOM
                ))
                .overflow_y_scroll()
                .track_scroll(&list)
                .children(lines),
        ))
        .when(listed.is_empty(), |inside| {
            // Said to a screen reader too: the list just went empty.
            inside.child(
                div()
                    .id("palette-empty")
                    .test_support()
                    .role(Role::Status)
                    .aria_label(look.tr("palette-empty"))
                    .px(sp(12.))
                    .py(sp(10.))
                    .text_size(sp(14.))
                    .text_color(color(colors.secondary))
                    .child(look.tr("palette-empty")),
            )
        })
        .focus_trap("palette-inside", &trap);

    vec![
        // A press anywhere else closes it.
        div()
            .id("palette-backdrop")
            .absolute()
            .inset_0()
            .occlude()
            .bg(arrival.veil("palette", &colors, window))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|shell, _, window, cx| shell.close_the_palette(window, cx)),
            )
            .into_any_element(),
        div()
            .absolute()
            .top(px(frame::BAND + 40.))
            .left(px(frame::SIDE * 2.))
            .right(px(frame::SIDE * 2.))
            .bottom(px(frame::SIDE * 2.))
            .flex()
            .justify_center()
            .items_start()
            .child(arrival.lands(dialog.child(inside).child(legend(look))))
            .into_any_element(),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_row_is_placed_under_the_rows_and_headings_before_it() {
        let groups = [Group::GoTo, Group::GoTo, Group::Account, Group::Diagnostics];
        assert_eq!(place_of(&groups, false, 0), (0.0, ROW));
        assert_eq!(place_of(&groups, false, 2), (2.0 * ROW, 3.0 * ROW));
        assert_eq!(place_of(&groups, true, 0), (HEADING, HEADING + ROW));
        assert_eq!(
            place_of(&groups, true, 1),
            (HEADING + ROW, HEADING + 2.0 * ROW)
        );
        assert_eq!(
            place_of(&groups, true, 3),
            (3.0 * HEADING + 3.0 * ROW, 3.0 * HEADING + 4.0 * ROW)
        );
    }
}

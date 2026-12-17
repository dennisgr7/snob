//! What opens over a profile, the frame included: the press anywhere that
//! closes a small menu, the question a list of another account asks first,
//! the question a scan asks before it starts, a scan's details,
//! "About this account", the picture large over a dark backdrop, which
//! grows from where the page draws it and goes back there once closed, and
//! the story viewer (`screens::stories`), which does the same from the
//! picture or the highlight that opened it, and the post viewer
//! (`screens::post`), which fades in over a post's tile.
//! **Each keeps focus inside it while it is open, closes on Escape or a
//! press outside, and hands focus back to what opened it**
//! (`Shell::dismiss`).

use std::path::PathBuf;
use std::time::Instant;

use gpui_kit::base::{Button, FocusTrapElement as _, TestSupportExt as _};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, Context, CursorStyle, Div, FontWeight, ImgResourceLoader, KeyDownEvent,
    MouseButton, ObjectFit, Resource, Role, ScrollDelta, Window, div, img, point, px,
};

use super::assets;
use super::frames;
use super::look::{Look, color, color_at, sp};
use super::parts::dialog::{Dialog, paragraph};
use super::parts::{self, Kind, icon};
use super::screens::handle;
use super::screens::profile::{as_account, grouped};
use super::screens::words;
use super::shell::{PictureDrawn, Shell, eased, viewer_fit};
use crate::state::profile::{About, AboutRow, Side};
use crate::theme::motion;
use crate::theme::tokens::{Rgb, frame, shape};

/// The backdrop under the picture: dark in either theme, as a photo is
/// looked at.
const BACKDROP: Rgb = Rgb::hex(0x0b0b0f);

/// How dark the backdrop is once the picture has come in.
const BACKDROP_AT_MOST: f32 = 0.86;

/// Everything of the pages that is open over the screen, in the order it is
/// drawn.
pub fn render(
    shell: &mut Shell,
    look: &Look,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Vec<AnyElement> {
    let mut over = Vec::new();
    if shell.pages.popup.is_some() {
        // A press anywhere but the menu closes it; the menu itself is drawn
        // over everything (`screens::profile`).
        over.push(
            div()
                .id("profile-menu-backdrop")
                .absolute()
                .inset_0()
                .occlude()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|shell, _, window, cx| shell.close_the_popup(window, cx)),
                )
                .into_any_element(),
        );
    }
    if shell.reels_share_is_open(cx)
        && let Some(page) = shell.reels.clone()
    {
        over.push(
            div()
                .id("reels-share-backdrop")
                .absolute()
                .inset_0()
                .occlude()
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    page.update(cx, |page, cx| page.close_share(window, cx));
                })
                .into_any_element(),
        );
    }
    over.extend(question(shell, look, window, cx));
    over.extend(scan_details(shell, look, window, cx));
    over.extend(scan_question(shell, look, window, cx));
    over.extend(about(shell, look, window, cx));
    over.extend(viewer(shell, look, window, cx));
    over.extend(leaving(shell, look, window));
    over.extend(super::screens::stories::leaving(shell, look, window));
    over.extend(super::screens::stories::render(shell, look, window, cx));
    over.extend(super::screens::post::render(shell, look, window, cx));
    over.extend(super::screens::automation_dialogs(shell, look, window, cx));
    over.extend(super::screens::repost_question(shell, look, window, cx));
    over.extend(super::screens::follow_question(shell, look, window, cx));
    over
}

/// The question reading another account's list asks before anything of it
/// is sent: **only a yes reads it**.
fn question(
    shell: &mut Shell,
    look: &Look,
    window: &Window,
    cx: &mut Context<Shell>,
) -> Option<AnyElement> {
    let asking = shell.pages.asking.as_ref()?;
    let account = handle(&asking.owner);
    let title = look.tr_with(
        match asking.side {
            Side::Followers => "list-question-followers",
            Side::Following => "list-question-following",
        },
        &[("account", &account)],
    );
    let body = look.tr("list-question-body");
    let answers = [
        parts::button(
            "list-question-cancel",
            look.tr("cancel"),
            Kind::Secondary,
            true,
            look,
        )
        .track_focus(&asking.cancel)
        .on_click(cx.listener(|shell, _, window, cx| {
            shell.keep_the_list_closed(window, cx);
        }))
        .into_any_element(),
        parts::button(
            "list-question-confirm",
            look.tr("list-question-confirm"),
            Kind::Primary,
            true,
            look,
        )
        .on_click(cx.listener(|shell, _, window, cx| {
            shell.read_the_list(window, cx);
        }))
        .into_any_element(),
    ];
    Some(
        Dialog::new("list-question", title, &asking.focus)
            .alert(body.clone())
            .drawing(assets::FOLLOWERS)
            .body([paragraph("list-question-body", body, look).into_any_element()])
            .answers(answers)
            .close(
                None,
                cx.listener(|shell, _, window, cx| shell.keep_the_list_closed(window, cx)),
            )
            .outside(cx.listener(|shell, _, window, cx| shell.keep_the_list_closed(window, cx)))
            .render(look, window),
    )
}

/// The question a scan asks once its cost is known, before anything of it
/// is sent: what it reads, about how long, and that it goes on. **Only a
/// yes starts it**; one that cannot start has no yes, and its one answer
/// closes it.
fn scan_question(
    shell: &mut Shell,
    look: &Look,
    window: &Window,
    cx: &mut Context<Shell>,
) -> Option<AnyElement> {
    use super::screens::scanning;
    use crate::state::scan::Said;

    let palette = look.palette;
    let now = crate::ui::now::of(cx);
    let scans = shell.scans.clone();
    let (title, body, listed, goes_on, can_go, trap, cancel, scroll, lines_focus) = {
        let tracker = scans.read(cx);
        let asking = tracker.asking.as_ref()?;
        let question = &asking.question;
        let title = scanning::question_title(&question.owner, question.own, look);
        let body = look.tr(if question.own {
            "scan-question-own"
        } else {
            "scan-question-consent"
        });
        // The consent is the body; the yes's going on is said under the list.
        let listed: Vec<String> = question
            .lines
            .iter()
            .filter(|said| !matches!(said, Said::Consent | Said::GoesOn))
            .map(|said| scanning::said_words(said, now, look))
            .collect();
        let goes_on = (question.can_go && question.lines.contains(&Said::GoesOn))
            .then(|| scanning::said_words(&Said::GoesOn, now, look));
        (
            title,
            body,
            listed,
            goes_on,
            question.can_go,
            asking.focus.clone(),
            asking.cancel.clone(),
            asking.scroll.clone(),
            asking.lines.clone(),
        )
    };
    let described = listed
        .iter()
        .chain(goes_on.iter())
        .cloned()
        .collect::<Vec<_>>()
        .join(" ");
    let keyed = scroll.clone();

    let lines = listed.into_iter().enumerate().map(|(at, said)| {
        div()
            .id(("scan-question-line", at))
            .test_support()
            .flex()
            .items_start()
            .gap(sp(8.))
            .child(
                div()
                    .flex_none()
                    .text_color(color(palette.secondary))
                    .child("\u{2022}"),
            )
            .child(div().flex_1().min_w_0().child(said))
    });

    let region = div()
        // What it says scrolls where the room runs short, its bar shown
        // while there is more, the keys scrolling it once it has focus; that
        // it goes on stays in sight by the answers.
        .relative()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .child(
            div()
                .id("scan-question-lines")
                .test_support()
                .role(Role::Group)
                .aria_label(look.tr("scan-question-details"))
                .track_focus(&lines_focus)
                .focus_visible(parts::focus_ring(&palette))
                .rounded(px(shape::CONTROL_RADIUS))
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_y_scroll()
                .track_scroll(&scroll)
                .on_key_down(move |event: &KeyDownEvent, window, cx| {
                    let seen = f32::from(keyed.bounds().size.height);
                    let by = match event.keystroke.key.as_str() {
                        "down" => -40.0,
                        "up" => 40.0,
                        "pagedown" => -seen,
                        "pageup" => seen,
                        "home" => f32::MAX,
                        "end" => f32::MIN,
                        _ => return,
                    };
                    let most = f32::from(keyed.max_offset().y);
                    let now = f32::from(keyed.offset().y);
                    let to = (now + by).clamp(-most, 0.0);
                    keyed.set_offset(point(px(0.), px(to)));
                    window.refresh();
                    cx.stop_propagation();
                })
                .pr(sp(12.))
                .flex()
                .flex_col()
                .gap(sp(10.))
                .text_size(sp(14.))
                .line_height(sp(21.))
                .text_color(color(palette.secondary))
                // Never shrunk to the room: what does not fit scrolls.
                .child(
                    div()
                        .flex_none()
                        .child(parts::said("scan-question-body", body.clone())),
                )
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .flex_col()
                        .gap(sp(4.))
                        .text_color(color(palette.text))
                        .children(lines),
                ),
        )
        .child(parts::scrollbar(
            "scan-question-scrollbar",
            &scroll,
            sp(0.),
            look,
        ));
    let goes_on = goes_on.map(|said| {
        div()
            .id("scan-question-goes-on-line")
            .test_support()
            .flex_none()
            .text_size(sp(14.))
            .line_height(sp(21.))
            .text_color(color(palette.secondary))
            .child(parts::said("scan-question-goes-on", said))
            .into_any_element()
    });
    let keep_from_scanning = {
        let scans = scans.clone();
        move |window: &mut Window, cx: &mut gpui_kit::App| {
            scans.update(cx, |scans, cx| scans.keep_from_scanning(window, cx));
        }
    };
    let mut answers = vec![
        parts::button(
            "scan-question-cancel",
            look.tr(if can_go {
                "cancel"
            } else {
                "scan-question-close"
            }),
            Kind::Secondary,
            true,
            look,
        )
        .track_focus(&cancel)
        .on_click({
            let keep = keep_from_scanning.clone();
            move |_, window, cx| keep(window, cx)
        })
        .into_any_element(),
    ];
    if can_go {
        answers.push(
            parts::button(
                "scan-question-confirm",
                look.tr("scan-question-confirm"),
                Kind::Primary,
                true,
                look,
            )
            .on_click(move |_, window, cx| {
                scans.update(cx, |scans, cx| scans.start_the_scan(window, cx));
            })
            .into_any_element(),
        );
    }
    Some(
        Dialog::new("scan-question", title, &trap)
            .alert(format!("{body} {described}"))
            .drawing(assets::SEARCH)
            .width(500.)
            .body(std::iter::once(region.into_any_element()).chain(goes_on))
            .answers(answers)
            .close(None, {
                let keep = keep_from_scanning.clone();
                move |_, window, cx| keep(window, cx)
            })
            .outside(move |_, window, cx| keep_from_scanning(window, cx))
            .render(look, window),
    )
}

/// How tall a row of the scan's details is, and how far its words are from
/// its card's edge.
const DETAILS_ROW: f32 = 44.0;
const DETAILS_ROW_PAD: f32 = 14.0;

/// A profile's scan in full: what it says of itself first (where the one
/// going is, with its bar, or how the last one ended and what it read),
/// then the two lists' counts and what the scan crossed of them, each a row
/// that opens its list, and at the foot the scan's own button or its Stop.
/// **What the page left out of its one line is here**, and nothing is sent
/// to show it. A crossing no scan of one moment gave says so and opens
/// nothing.
fn scan_details(
    shell: &mut Shell,
    look: &Look,
    window: &Window,
    cx: &mut Context<Shell>,
) -> Option<AnyElement> {
    use super::screens::scanning;
    use crate::backend::{Mutuals, ScanSet};
    use crate::state::scan::Button as ScanButton;

    let palette = look.palette;
    let language = look.texts.language();
    let details = shell.pages.scan_details.as_ref()?;
    let (trap, close_focus, scroll) = (
        details.focus.clone(),
        details.close.clone(),
        details.scroll.clone(),
    );
    let page = shell.profile_page()?;
    let (named, profile, kept) = {
        let page = page.read(cx);
        (
            page.profile
                .as_ref()
                .map_or_else(|| page.who.clone(), |profile| profile.named.clone()),
            page.profile.clone(),
            page.scan.clone(),
        )
    };
    let (profile, kept) = (profile.as_ref(), kept.as_ref());
    let row = shell.scan_row(&named, profile, kept, cx);
    let own = shell
        .active()
        .is_none_or(|account| account.named.pk == named.pk);
    let open = profile.is_some_and(|profile| profile.visible == Some(true));
    let now = crate::ui::now::of(cx);
    let account = handle(&named);

    // What the scan says of itself.
    let going = matches!(row.button, ScanButton::Going(_));
    let said = scanning::scan_said(&row, kept, now, look);
    let reason = scanning::button_reason(&row.button, now, look);
    let words = if said.words.is_empty() {
        // Why a scan cannot start is said before that there is none yet.
        reason
            .clone()
            .filter(|_| !row.button.starts())
            .unwrap_or_else(|| look.tr("scan-details-never"))
    } else {
        said.words.clone()
    };
    let line = div()
        .id("profile-scan-said")
        .test_support()
        .role(Role::Status)
        .aria_label(words.clone())
        .flex()
        .items_start()
        .gap(sp(8.))
        .text_size(sp(14.))
        .line_height(sp(21.))
        .text_color(color(palette.secondary))
        .when(said.warned, |line| {
            line.child(
                div()
                    .flex_none()
                    .pt(sp(3.))
                    .child(icon(assets::ERROR, 14.).text_color(color(palette.error))),
            )
        })
        .child(div().flex_1().min_w_0().child(words));
    let bar = going.then(|| {
        let share = row
            .progress
            .as_ref()
            .and_then(crate::state::scan::share)
            .map_or(0.0, |share| f32::from(share) / 100.0);
        div()
            .id("profile-scan-bar")
            .test_support()
            .role(Role::ProgressIndicator)
            .aria_label(look.tr("profile-scanning"))
            .w_full()
            .h(px(3.))
            .rounded_full()
            .bg(color_at(palette.text, 0.08))
            .overflow_hidden()
            .child(
                div()
                    .h_full()
                    .w(gpui_kit::relative(share.max(0.02)))
                    .rounded_full()
                    .bg(color(palette.accent)),
            )
    });
    let status = div()
        .flex_none()
        .flex()
        .flex_col()
        .gap(sp(10.))
        .child(line)
        .children(bar);

    // The two lists, as the page's counts open them. The page is still
    // under the details: nothing here is named as a control of it is.
    let mut lists = Vec::new();
    for side in [Side::Followers, Side::Following] {
        let (id, count) = match side {
            Side::Followers => (
                "scan-details-followers",
                profile.and_then(|profile| profile.followers),
            ),
            Side::Following => (
                "scan-details-following",
                profile.and_then(|profile| profile.following),
            ),
        };
        let what = look.tr(id);
        let claimed = row.claimed.contains(&side);
        let number = count.map_or_else(|| "\u{2014}".to_string(), |n| grouped(n, language));
        let label = if claimed {
            format!("{what}: {}", look.tr("profile-list-scanning"))
        } else {
            look.tr_with(
                "scan-details-list-open",
                &[("what", &what), ("count", &number)],
            )
        };
        lists.push(
            details_row(id, what, number, label, open && !claimed, look).on_click(cx.listener(
                move |shell, _, window, cx| {
                    shell.close_the_scan_details(window, cx);
                    shell.open_a_list(side, window, cx);
                },
            )),
        );
    }

    // What a scan of one moment crossed of them, its counts with no
    // subfilter.
    let tally = (open && crate::state::scan::crossings_shown(kept))
        .then(|| kept.and_then(|kept| kept.tally(None)))
        .flatten();
    let (friends, unfollowers) = if own {
        (
            ("scan-details-friends", "profile-friends-open"),
            ("scan-details-unfollowers", "profile-unfollowers-open"),
        )
    } else {
        (
            ("scan-details-mutual", "profile-mutual-open"),
            (
                "scan-details-unfollowers-theirs",
                "profile-unfollowers-theirs-open",
            ),
        )
    };
    let fans = if own {
        "scan-details-fans"
    } else {
        "scan-details-fans-theirs"
    };
    let mut crossings = Vec::new();
    for (id, set, count, (what, label)) in [
        (
            "profile-friends",
            ScanSet::Friends,
            tally.as_ref().map(|tally| tally.friends),
            friends,
        ),
        (
            "profile-fans",
            ScanSet::Fans,
            tally.as_ref().map(|tally| tally.fans),
            (fans, "profile-fans-open"),
        ),
        (
            "profile-unfollowers",
            ScanSet::Unfollowers,
            tally.as_ref().map(|tally| tally.unfollowers),
            unfollowers,
        ),
    ] {
        let what = look.tr(what);
        let (number, label) = match count {
            Some(count) => {
                let number = grouped(count, language);
                let label =
                    look.tr_count(label, count, &[("count", &number), ("account", &account)]);
                (number, label)
            }
            None => (
                "\u{2014}".to_string(),
                look.tr_with("scan-details-unknown", &[("what", &what)]),
            ),
        };
        crossings.push(
            details_row(id, what, number, label, count.is_some(), look).on_click(cx.listener(
                move |shell, _, window, cx| {
                    shell.close_the_scan_details(window, cx);
                    shell.open_a_set(set, window, cx);
                },
            )),
        );
    }
    if !own
        && kept.is_some_and(|kept| kept.followed_by == Mutuals::Shown)
        && let Some(count) = tally.as_ref().and_then(|tally| tally.followed_by)
    {
        let number = grouped(count, language);
        let label = look.tr_count("profile-followed-by-open", count, &[("count", &number)]);
        crossings.push(
            details_row(
                "profile-followed-by",
                look.tr("scan-details-followed-by"),
                number,
                label,
                true,
                look,
            )
            .on_click(cx.listener(|shell, _, window, cx| {
                shell.close_the_scan_details(window, cx);
                shell.open_a_set(ScanSet::FollowedBy, window, cx);
            })),
        );
    }

    // The scan's own button, or its Stop: what the page's line offers.
    let scans = shell.scans.clone();
    let mut answers = Vec::new();
    if going && row.stoppable {
        let stop = look.tr("profile-scan-stop-open");
        answers.push(
            parts::button(
                "scan-details-stop",
                look.tr("profile-scan-stop"),
                Kind::Secondary,
                true,
                look,
            )
            .tooltip(parts::tip(stop))
            .on_click(move |_, window, cx| {
                scans.update(cx, |scans, cx| scans.stop_the_scan(window, cx));
            })
            .into_any_element(),
        );
    } else if row.button.starts() {
        let name = if own {
            look.tr("profile-scan-own-open")
        } else {
            look.tr_with("profile-scan-open", &[("account", &account)])
        };
        answers.push(
            parts::button(
                "scan-details-scan",
                look.tr(if matches!(row.button, ScanButton::ScanAgain { .. }) {
                    "scan-details-scan-again"
                } else {
                    "profile-scan"
                }),
                Kind::Primary,
                true,
                look,
            )
            .tooltip(parts::tip(name))
            // Its question is asked over the page, focus back on what
            // opens these details once answered.
            .on_click(cx.listener(move |shell, _, window, cx| {
                shell.close_the_scan_details(window, cx);
                scans.update(cx, |scans, cx| scans.press_scan(window, cx));
            }))
            .into_any_element(),
        );
    }

    let title = if own {
        look.tr("scan-details-title-own")
    } else {
        look.tr_with("scan-details-title", &[("account", &account)])
    };
    Some(
        Dialog::new("scan-details", title, &trap)
            .drawing(assets::FOLLOWERS)
            .width(440.)
            .body([
                status.into_any_element(),
                details_card(lists, look).into_any_element(),
                details_card(crossings, look).into_any_element(),
            ])
            .body_id("scan-details-body")
            .scrolls(&scroll, "scan-details-scrollbar")
            .answers(answers)
            .close(
                Some(look.tr("scan-details-close-name")),
                cx.listener(|shell, _, window, cx| shell.close_the_scan_details(window, cx)),
            )
            .close_as("scan-details-close", &close_focus)
            .trap_id("scan-details-items")
            .outside(cx.listener(|shell, _, window, cx| {
                shell.close_the_scan_details(window, cx);
            }))
            .render(look, window),
    )
}

/// A card of the scan's details: its rows, a line between each two.
fn details_card(rows: Vec<Button>, look: &Look) -> Div {
    let edge = parts::glass::edge(look);
    div()
        .flex_none()
        .flex()
        .flex_col()
        .rounded(px(shape::CARD_RADIUS))
        .border_1()
        .border_color(edge)
        .children(rows.into_iter().enumerate().map(|(at, row)| {
            div()
                .when(at > 0, |held| held.border_t_1().border_color(edge))
                .child(row)
        }))
}

/// A row of the scan's details: what it counts at the left, how many at
/// the right before the mark of a way on, the whole row a button named
/// `label`, its tooltip while it opens nothing.
fn details_row(
    id: &'static str,
    what: String,
    number: String,
    label: String,
    enabled: bool,
    look: &Look,
) -> Button {
    let palette = look.palette;
    let ink = if enabled {
        palette.text
    } else {
        palette.disabled_text
    };
    Button::new(id)
        .accessibility_label(label.clone())
        .when(!enabled, |button| button.tooltip(parts::tip(label)))
        .disabled(!enabled)
        .w_full()
        .h(sp(DETAILS_ROW))
        .px(sp(DETAILS_ROW_PAD))
        .flex()
        .items_center()
        .gap(sp(10.))
        .rounded(px(shape::CARD_RADIUS - 1.))
        .focus_visible(parts::focus_ring(&palette))
        .text_size(sp(14.))
        .line_height(sp(20.))
        .when(enabled, |button| {
            let wash = parts::glass::wash(look);
            button.cursor_pointer().hover(move |style| style.bg(wash))
        })
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_color(color(ink))
                .child(what),
        )
        .child(
            div()
                .flex_none()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color(ink))
                .child(number),
        )
        .child(
            // The chevron points down as drawn: turned to point on.
            div().flex_none().child(
                icon(assets::CHEVRON, 14.)
                    .text_color(color(if enabled {
                        palette.secondary
                    } else {
                        palette.disabled_text
                    }))
                    .with_transformation(gpui_kit::Transformation::rotate(gpui_kit::radians(
                        -std::f32::consts::FRAC_PI_2,
                    ))),
            ),
        )
}

/// "About this account": the picture, the @username and what Instagram's
/// own app tells of the account. **snob reads none of it yet and makes none
/// of it up**: each row says it is not read until the engine reads it.
fn about(
    shell: &mut Shell,
    look: &Look,
    window: &Window,
    cx: &mut Context<Shell>,
) -> Option<AnyElement> {
    let palette = look.palette;
    let about = shell.pages.about.as_ref()?;
    let title = look.tr("profile-about");
    let account = as_account(
        &about.who,
        about.full_name.as_deref(),
        about.picture.clone(),
    );
    let rows = AboutRow::ALL.into_iter().enumerate().map(|(at, row)| {
        let (label, value) = about_row(&about.known, row, look);
        div()
            .flex()
            .flex_wrap()
            .justify_between()
            .gap_x(sp(16.))
            .py(sp(10.))
            .border_t_1()
            .border_color(parts::glass::edge(look))
            .text_size(sp(14.))
            .line_height(sp(21.))
            .child(
                div()
                    .id(("profile-about-label", at))
                    .test_support()
                    .role(Role::Label)
                    .aria_label(label.clone())
                    .text_color(color(palette.text))
                    .child(label),
            )
            .child(
                div()
                    .id(("profile-about-value", at))
                    .test_support()
                    .role(Role::Label)
                    .aria_label(value.clone())
                    .text_color(color(palette.secondary))
                    .child(value),
            )
    });

    // What it tells scrolls when the window is too low for it whole; the
    // title and its X stay.
    let told = [
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(sp(8.))
            .child(parts::avatar(&account, 72., look, 1.0))
            .child(
                div()
                    .id("profile-about-username")
                    .test_support()
                    .role(Role::Label)
                    .aria_label(handle(&about.who))
                    .child(
                        parts::username(look)
                            .font_weight(FontWeight::MEDIUM)
                            .text_size(sp(16.))
                            .line_height(sp(24.))
                            .child(handle(&about.who)),
                    ),
            )
            .into_any_element(),
        div().flex().flex_col().children(rows).into_any_element(),
        div()
            .text_size(sp(13.))
            .line_height(sp(19.))
            .text_color(color(palette.secondary))
            .child(parts::said(
                "profile-about-note",
                look.tr("profile-about-note"),
            ))
            .into_any_element(),
    ];

    let close = look.tr("profile-about-close-name");
    Some(
        Dialog::new("profile-about", title, &about.focus)
            .drawing(assets::PROFILE)
            .width(400.)
            .body(told)
            .body_id("profile-about-body")
            .scrolls(&about.scroll, "profile-about-scrollbar")
            .close(
                Some(close),
                cx.listener(|shell, _, window, cx| shell.close_about_the_account(window, cx)),
            )
            .close_as("profile-about-close", &about.close)
            .trap_id("profile-about-items")
            .outside(cx.listener(|shell, _, window, cx| {
                shell.close_about_the_account(window, cx);
            }))
            .render(look, window),
    )
}

/// What a row of "About this account" is called, and what it says: the
/// value once read, and that it is not read until then.
fn about_row(known: &About, row: AboutRow, look: &Look) -> (String, String) {
    let label = look.tr(match row {
        AboutRow::Joined => "profile-about-joined",
        AboutRow::BasedIn => "profile-about-based",
        AboutRow::UsernameChanges => "profile-about-usernames",
    });
    let value = match row {
        AboutRow::Joined => known.joined.map(|joined| {
            look.tr_with(
                "profile-about-joined-in",
                &[
                    ("month", &words::month_words(joined.month, look)),
                    ("year", &joined.year.to_string()),
                ],
            )
        }),
        AboutRow::BasedIn => known.based_in.as_deref().map(snob_core::model::printable),
        AboutRow::UsernameChanges => known
            .username_changes
            .map(|count| grouped(count, look.texts.language())),
    };
    (
        label,
        value.unwrap_or_else(|| look.tr("profile-about-unread")),
    )
}

/// A round button over the dark backdrop, its drawing light whatever the
/// theme, its name as its tip. **Measured in pixels, as its drawing is**:
/// it shows no words, and the row of them must fit over the picture at
/// any text size.
fn over_button(id: &'static str, label: String, drawing: &'static str, look: &Look) -> Button {
    let palette = look.palette;
    Button::new(id)
        .accessibility_label(label.clone())
        .tooltip(parts::tip(label))
        .size(px(40.))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(color_at(Rgb::hex(0xffffff), 0.12))
        .hover(|style| style.bg(color_at(Rgb::hex(0xffffff), 0.22)))
        .focus_visible(parts::focus_ring(&palette))
        .cursor_pointer()
        .child(
            icon(drawing, 18.)
                .size(px(18.))
                .text_color(color(Rgb::hex(0xffffff))),
        )
}

/// The picture large over the screen: the wheel zooms it about the pointer,
/// a drag moves it once zoomed, a double click fits it again, a right click offers to copy it or save it
/// where the person chooses, and the buttons above it save it in the
/// downloads, copy it, or close it.
fn viewer(
    shell: &mut Shell,
    look: &Look,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Option<AnyElement> {
    let palette = look.palette;
    // The large picture comes in over the small one once it is decoded, and
    // not before the picture has arrived: no blank frame and no pop.
    if let Some(viewer) = shell.pages.viewer.as_mut()
        && viewer.large_since.is_none()
        && let Some(large) = viewer.large.clone()
        && matches!(
            window.use_asset::<ImgResourceLoader>(&Resource::from(large), cx),
            Some(Ok(_))
        )
    {
        viewer.large_since = Some(Instant::now().max(viewer.arrives(look)));
    }
    let viewer = shell.pages.viewer.as_ref()?;
    let viewport = window.viewport_size();
    let (width, height) = (f32::from(viewport.width), f32::from(viewport.height));
    let fit = viewer_fit(window);

    // It grows from where the page draws it, or fades in under "reduce
    // motion", the backdrop darkening with it; zoom and the buttons are
    // the viewer's once it has arrived.
    let (at, arrived) = viewer.along(look);
    if !arrived {
        frames::ask(window);
    }
    let drawn = viewer.drawn(at, fit);
    let large_shown = viewer
        .large_since
        .map_or(0.0, |since| eased(since, motion::FADE, window));
    let buttons_shown = if arrived {
        eased(viewer.arrives(look), motion::FADE, window)
    } else {
        0.0
    };
    let fit_top = fit.y;

    let named = viewer.who.clone();
    let username = named
        .username
        .clone()
        .unwrap_or_else(|| named.pk.to_string());
    let account = as_account(&named, None, viewer.small.clone());
    let held = viewer.dragging.is_some();
    let zoomed = viewer.zoom.zoomed();

    let picture = placed_picture(
        &account,
        viewer.small.clone(),
        viewer.large.clone(),
        large_shown,
        drawn,
        look,
    )
    .id("viewer-picture")
    .test_support()
    .role(Role::Image)
    .aria_label(look.tr_with("account-photo", &[("username", &username)]))
    .occlude()
    .when(zoomed, |picture| {
        picture.cursor(if held {
            CursorStyle::ClosedHand
        } else {
            CursorStyle::OpenHand
        })
    })
    .on_mouse_down(
        MouseButton::Left,
        cx.listener(|shell, event: &gpui_kit::MouseDownEvent, _, cx| {
            // A second press back to where it fits; one holds it.
            if event.click_count >= 2 {
                shell.fit_the_picture(cx);
            } else {
                shell.hold_the_picture(Some(event.position), cx);
            }
            cx.stop_propagation();
        }),
    )
    .on_mouse_down(
        MouseButton::Right,
        cx.listener(|shell, event: &gpui_kit::MouseDownEvent, window, cx| {
            shell.picture_menu(Some(event.position), window, cx);
            cx.stop_propagation();
        }),
    );

    let buttons = div()
        .absolute()
        .left_0()
        .right_0()
        .top(px((fit_top - 60.0).max(frame::BAND + 8.0)))
        .flex()
        .justify_center()
        .opacity(buttons_shown)
        // Nothing to press or reach with Tab before the picture has arrived.
        .when(arrived, |buttons| {
            buttons.child(
                div()
                    .occlude()
                    .flex()
                    .gap(px(10.))
                    .child(
                        over_button(
                            "viewer-download",
                            look.tr("viewer-download"),
                            assets::DOWNLOAD,
                            look,
                        )
                        .on_click(cx.listener(|shell, _, window, cx| {
                            shell.save_the_picture(false, window, cx);
                        })),
                    )
                    .child(
                        over_button("viewer-copy", look.tr("viewer-copy"), assets::COPY, look)
                            .on_click(cx.listener(|shell, _, window, cx| {
                                shell.copy_the_picture(window, cx);
                            })),
                    )
                    .child(
                        over_button("viewer-close", look.tr("viewer-close"), assets::CLOSE, look)
                            .on_click(cx.listener(|shell, _, window, cx| {
                                shell.close_the_picture(window, cx);
                            })),
                    ),
            )
        });

    let said = viewer.said.clone().map(|said| {
        div()
            .absolute()
            .left_0()
            .right_0()
            .bottom(px(28.))
            .flex()
            .justify_center()
            .child(
                div()
                    .px(sp(14.))
                    .py(sp(6.))
                    .rounded_full()
                    .bg(color_at(Rgb::hex(0xffffff), 0.12))
                    .text_size(sp(13.))
                    .text_color(color(Rgb::hex(0xffffff)))
                    .child(said),
            )
    });

    let menu = viewer.menu.map(|at| {
        let item = |id: &'static str, label: String| {
            Button::new(id)
                .role(Role::MenuItem)
                .accessibility_label(label.clone())
                .w_full()
                .h(sp(36.))
                .px(sp(10.))
                .justify_start()
                .rounded(px(shape::CONTROL_RADIUS))
                .text_size(sp(14.))
                .text_color(color(palette.text))
                .focus_visible(parts::focus_ring(&palette))
                .cursor_pointer()
                .child(parts::glass::lively(look))
                .child(label)
        };
        let menu_width = 220.0 * look.settings.text_scale();
        // On the glass too: the backdrop under it stays dark.
        parts::glass::surface(
            div()
                .id("viewer-menu")
                .test_support()
                .role(Role::Menu)
                .aria_label(look.tr("viewer-menu"))
                .occlude()
                .absolute()
                .left(px(f32::from(at.x).min(width - menu_width - 8.0).max(8.0)))
                .top(px(f32::from(at.y).min(height - 100.0).max(8.0)))
                .w(px(menu_width))
                .p(sp(6.)),
            look,
        )
        .on_mouse_down_out(cx.listener(|shell, _, window, cx| {
            shell.picture_menu(None, window, cx);
        }))
        .child(
            div()
                .flex()
                .flex_col()
                .child(
                    item("viewer-menu-copy", look.tr("viewer-menu-copy")).on_click(
                        cx.listener(|shell, _, window, cx| shell.copy_the_picture(window, cx)),
                    ),
                )
                .child(
                    item("viewer-menu-save", look.tr("viewer-menu-save")).on_click(cx.listener(
                        |shell, _, window, cx| {
                            shell.save_the_picture(true, window, cx);
                        },
                    )),
                )
                .focus_trap("viewer-menu-items", &viewer.menu_focus),
        )
    });

    let size = (fit.w, fit.h);
    Some(
        div()
            .id("photo-viewer")
            .test_support()
            .role(Role::Dialog)
            .aria_label(look.tr_with("viewer-title", &[("username", &username)]))
            .absolute()
            .inset_0()
            .occlude()
            .bg(color_at(BACKDROP, BACKDROP_AT_MOST * drawn.backdrop))
            // A press on the backdrop closes it; one on the picture, the
            // buttons or the menu is theirs.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|shell, _, window, cx| shell.close_the_picture(window, cx)),
            )
            .on_mouse_move(
                cx.listener(move |shell, event: &gpui_kit::MouseMoveEvent, _, cx| {
                    shell.drag_the_picture(event.position, size, cx);
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|shell, _, _, cx| shell.hold_the_picture(None, cx)),
            )
            .on_scroll(
                cx.listener(move |shell, event: &gpui_kit::ScrollEvent, _, cx| {
                    if !arrived {
                        return;
                    }
                    let notches = match event.delta {
                        ScrollDelta::Lines(lines) => lines.y,
                        ScrollDelta::Pixels(pixels) => f32::from(pixels.y) / 50.0,
                    };
                    let at = (
                        f32::from(event.position.x) - width / 2.0,
                        f32::from(event.position.y) - height / 2.0,
                    );
                    shell.zoom_the_picture(notches, at, size, cx);
                }),
            )
            .child(picture)
            .child(buttons.focus_trap("viewer-buttons", &viewer.focus))
            .children(said)
            .children(menu)
            .into_any_element(),
    )
}

/// The picture on its way back to the page once its viewer closed: toward
/// where the page draws it now, or fading where it was, the backdrop
/// lightening with it. **Nothing to act on and nothing a screen reader is
/// told**: the viewer is already gone and focus back on the page.
fn leaving(shell: &mut Shell, look: &Look, window: &mut Window) -> Option<AnyElement> {
    let leaving = shell.pages.leaving.as_mut()?;
    if leaving.done {
        shell.pages.leaving = None;
        return None;
    }
    let (at, arrived) = leaving.along(look);
    // Drawn at its end once more, where the page's own comes back on the
    // next frame: never a frame with neither.
    frames::ask(window);
    leaving.done = arrived;
    let drawn = leaving.drawn(at);
    let account = as_account(&leaving.who, None, leaving.small.clone());
    let picture = placed_picture(
        &account,
        leaving.small.clone(),
        leaving.large.clone(),
        leaving.large_shown,
        drawn,
        look,
    );
    Some(
        div()
            .id("viewer-leaving")
            .test_support()
            .absolute()
            .inset_0()
            .bg(color_at(BACKDROP, BACKDROP_AT_MOST * drawn.backdrop))
            .child(picture)
            .into_any_element(),
    )
}

/// The picture where it is drawn on its way, `drawn`: the small one, and
/// the large one coming in over it, `large_shown`, which hides it once
/// all in; the account's initial while neither is there.
fn placed_picture(
    account: &crate::backend::Account,
    small: Option<PathBuf>,
    large: Option<PathBuf>,
    large_shown: f32,
    drawn: PictureDrawn,
    look: &Look,
) -> Div {
    let PictureDrawn {
        rect,
        corner,
        shown,
        ..
    } = drawn;
    let fallback = {
        let account = account.clone();
        let look = look.clone();
        move || {
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(parts::avatar(&account, rect.w * 0.8, &look, 1.0))
                .into_any_element()
        }
    };
    let large = large.filter(|_| large_shown > 0.0);
    let under = (large_shown < 1.0).then(|| match small {
        Some(path) => img(path)
            .absolute()
            .size_full()
            .rounded(px(corner))
            .object_fit(ObjectFit::Contain)
            .with_fallback(fallback.clone())
            .into_any_element(),
        None => fallback(),
    });
    let over = large.map(|path| {
        img(path)
            .absolute()
            .size_full()
            .rounded(px(corner))
            .object_fit(ObjectFit::Contain)
            .opacity(large_shown)
            .with_fallback(fallback.clone())
            .into_any_element()
    });
    div()
        .absolute()
        .left(px(rect.x))
        .top(px(rect.y))
        .w(px(rect.w))
        .h(px(rect.h))
        .rounded(px(corner))
        .overflow_hidden()
        .opacity(shown)
        .children(under)
        .children(over)
}

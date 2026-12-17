//! A profile: the viewer's own or another account's, as Instagram lays one
//! out. The picture, with a ring while a story is up; the names; the bio;
//! the two lists' counters, which open them, with the scan's button beside
//! them on a line that keeps its height; the highlights; and the posts
//! of four tabs, seen from afar as a grid or a list. **Nothing is marked as
//! seen**: the page draws what the profile and the pages of each tab said,
//! a tab read on a page at a time as its end comes near
//! (`state::profile::reads_on`). A highlight's cover and the picture's
//! small menu open the story viewer (`screens::stories`), which reads what
//! it shows then and not before, and a post's tile opens it
//! (`Shell::open_the_post`). The pointer over a tile of the grid, or
//! keyboard focus on it, shows its counts over its picture blurred, **which
//! asks nothing** (`state::profile::over`, `ui::shell::tiles`).
//!
//! Two layouts (`state::profile::Layout`): the card above the posts, the
//! whole page scrolling, or the card standing at the left and the posts at
//! its right scrolling alone. What opens over the page (the picture large,
//! the small menus, the question a list asks) is in `ui::overlays`.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::base::{
    Align, Button, ElementExt as _, POPUP_PRIORITY, Placement, Scrollbar, ScrollbarMode,
    TestSupportExt as _,
};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Bounds, Context, Div, Entity, FocusHandle, FontWeight, ObjectFit, Pixels,
    RenderImage, Role, ScrollDelta, ScrollHandle, Window, div, img, px, relative,
};

use super::handle;
use crate::backend::{Account, Profile, Scan, Tile, TileKind, Tiles, Unread};
use crate::state::flow::Named;
use crate::state::profile::{
    self, Ending, Follow, Layout, Mark, Over, Showing, Side, Tab, TabLook,
};
use crate::theme::motion;
use crate::theme::tokens::{Rgb, frame, shape};
use crate::ui::assets;
use crate::ui::frame::clock;
use crate::ui::glow::{Fit, Glow, Key, Picture};
use crate::ui::lively::Lively;
use crate::ui::look::{Look, color, color_at, sp};
use crate::ui::parts::{self, Tone, icon};
use crate::ui::shell::{
    Further, Measured, Phase, PopupKind, ProfilePage, ReadDue, Shell, TabRead, eased,
};

/// The picture's size in the card above the posts, and in the card at the
/// left, in logical pixels.
const PICTURE: f32 = 132.0;
const PICTURE_SPLIT: f32 = 112.0;

/// The ring a story up draws around the picture, and the gap of the
/// panel's color between them, as Instagram draws them.
const RING: f32 = 3.0;
const RING_GAP: f32 = 3.0;

/// How far inside its button the picture is drawn: where its viewer grows
/// from and goes back to.
pub(crate) const AROUND_THE_PICTURE: f32 = RING + RING_GAP;

/// How far under its line's top the name's capitals start, at the default
/// text size: what the name is raised by, so their top is level with the
/// picture's. Measured on the page's pictures.
const NAME_ABOVE: f32 = 6.0;

/// How tall the lists' line is, its counts and its buttons alike, how far a
/// count's words are from its button's edge, and how far down in it they
/// start, so the numbers stand on the baseline of the buttons' words: that
/// one measured on the page's pictures.
const LISTS_LINE: f32 = 30.0;
const COUNT_PAD: f32 = 10.0;
const COUNT_DROP: f32 = 4.0;

/// How wide the card at the left is, at the default text size, and the
/// most of the page it takes, so the posts keep the larger part.
const CARD_WIDTH: f32 = 320.0;
const CARD_SHARE: f32 = 0.4;

/// The veil over a post under the pointer, white counts over it: black
/// under the numbers, so they read over the whitest picture (4.7 to 1 at
/// 0.55), and more where the system asks for more contrast or less
/// transparency.
const VEIL: f32 = 0.55;
const VEIL_OPAQUE: f32 = 0.8;
const INK: Rgb = Rgb(0xff, 0xff, 0xff);
const SHADE: Rgb = Rgb(0x00, 0x00, 0x00);

/// The widest the page is with the card above the posts, at the default
/// text size: past it, the page stays in the middle.
const STACKED_WIDTH: f32 = 980.0;

/// How far under the panel's top the picture is with the card above the
/// posts: as far as beside them, where the column's 18, the card's 8 and
/// the ring's room add up to it.
const STACKED_TOP: f32 = 32.0;

/// How wide a post of the grid may grow before the grid takes another
/// column.
const WIDEST_TILE: f32 = 260.0;

/// How long after one tile the next starts coming in, and the most any
/// waits: a long page comes in at once after its first rows.
const TILE_STAGGER: Duration = Duration::from_millis(28);
const TILE_STAGGER_MOST: Duration = Duration::from_millis(340);

/// How far a hidden or unread profile's part is from the page's top.
const STATUS_PAD: f32 = 48.0;

/// A highlight's cover: a rounded upright rectangle a little taller than
/// three by four.
const HIGHLIGHT_WIDTH: f32 = 72.0;
const HIGHLIGHT_HEIGHT: f32 = 100.0;
const HIGHLIGHT_RADIUS: f32 = 12.0;

/// How wide the page must be, at the default text size, for the bar to say
/// in words how the posts are shown: under it, the buttons alone.
const NAMED_VIEW_FROM: f32 = 440.0;

/// The same where the bar is the posts' alone, the card beside them: it
/// shares its line with nothing, and needs the room of its longest words
/// (Spanish's, some 125 pixels) and its buttons.
const NAMED_VIEW_ALONE_FROM: f32 = 300.0;

/// Why something of a profile was not read, said as what happened and what
/// to do.
pub fn unread_words(why: &Unread, look: &Look) -> String {
    match why {
        Unread::Hidden => look.tr("profile-private"),
        Unread::Paused(Some(until)) => {
            look.tr_with("error-paused-until", &[("time", &clock(*until))])
        }
        Unread::Paused(None) => look.tr("error-paused"),
        Unread::NoSession => look.tr("profile-no-session"),
        Unread::Nobody => look.tr("profile-nobody"),
        Unread::BlocksYou => look.tr("profile-blocks-you"),
        Unread::Elsewhere => look.tr("profile-walked-elsewhere"),
        Unread::Failed(_) => look.tr("profile-failed"),
    }
}

/// `count` with its thousands set apart as `language` writes them: a comma
/// in English, a point in Spanish from five digits on.
pub fn grouped(count: u64, language: &str) -> String {
    let digits = count.to_string();
    let (mark, from) = if language == "es" {
        ('.', 10_000)
    } else {
        (',', 1_000)
    };
    if count < from {
        return digits;
    }
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            out.push(mark);
        }
        out.push(digit);
    }
    out
}

/// An account as the picture parts draw it.
pub(crate) fn as_account(
    named: &Named,
    full_name: Option<&str>,
    picture: Option<std::path::PathBuf>,
) -> Account {
    Account {
        named: named.clone(),
        full_name: full_name.map(str::to_string),
        biography: None,
        picture,
        picture_kept_at: None,
        active: false,
    }
}

/// The username of `named`, or its number while none is known.
fn username(named: &Named) -> String {
    named
        .username
        .clone()
        .unwrap_or_else(|| named.pk.to_string())
}

/// What the page knows of its profile on this frame, taken out of the shell
/// so the parts can borrow it freely.
struct Shown {
    page: Entity<ProfilePage>,
    who: Named,
    profile: Option<Profile>,
    failed: Option<Unread>,
    tab: Tab,
    tab_from: (Tab, Instant),
    read: Option<TabRead>,
    /// The tab's first page the cache kept, shown until it is read.
    kept: Option<Tiles>,
    /// The scan stored of the account, read from the database alone.
    scan: Option<Scan>,
    /// How the tab reads on past its first page, and whether the band
    /// holds it back (a pause, no network).
    further: Further,
    held_back: bool,
    /// A follow or an unfollow is on its way.
    following_sent: bool,
    shown_since: Instant,
    read_at: Option<Instant>,
    highlights_since: Option<Instant>,
    scroll: ScrollHandle,
    card_scroll: ScrollHandle,
    highlights: ScrollHandle,
    picture_button: gpui_kit::FocusHandle,
    options_button: gpui_kit::FocusHandle,
    details_button: gpui_kit::FocusHandle,
    picture_drawn: Rc<Cell<Bounds<Pixels>>>,
    options_drawn: Rc<Cell<Bounds<Pixels>>>,
    picture_clip: Rc<Cell<Bounds<Pixels>>>,
    /// What opens each highlight and where its cover is drawn, in the
    /// highlights' order.
    highlight_spots: Vec<(gpui_kit::FocusHandle, Rc<Cell<Bounds<Pixels>>>)>,
    /// What the band takes its light from: the posts and the highlights'
    /// covers, as they go under it.
    glow: Glow,
}

/// The profile shown.
pub fn render(
    shell: &mut Shell,
    phase: Phase,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let look = Look::now(cx).clone();
    let Some(page_entity) = shell.profile_page() else {
        return div().into_any_element();
    };
    page_entity.update(cx, |page, cx| page.follow_the_focus(window, cx));
    let shown = {
        let page = page_entity.read(cx);
        Shown {
            page: page_entity.clone(),
            who: page.who.clone(),
            profile: page.profile.clone(),
            failed: page.failed.clone(),
            tab: page.tab,
            tab_from: page.tab_from,
            read: page.tabs.get(&page.tab).cloned(),
            kept: page.kept_tabs.get(&page.tab).cloned(),
            scan: page.scan.clone(),
            further: page.further.get(&page.tab).cloned().unwrap_or_default(),
            held_back: shell.reads_held_back(),
            following_sent: page.following_sent,
            shown_since: page.shown_since,
            read_at: page.read_at,
            highlights_since: page.highlights_since,
            scroll: page.scroll.clone(),
            card_scroll: page.card_scroll.clone(),
            highlights: page.highlights.clone(),
            picture_button: page.picture_button.clone(),
            options_button: page.options_button.clone(),
            details_button: page.details_button.clone(),
            picture_drawn: page.picture_drawn.clone(),
            options_drawn: page.options_drawn.clone(),
            picture_clip: page.picture_clip.clone(),
            highlight_spots: page.profile.as_ref().map_or_else(Vec::new, |profile| {
                profile
                    .highlights
                    .iter()
                    .map(|highlight| {
                        (
                            page.highlight_button(&highlight.id, cx),
                            page.highlight_drawn(&highlight.id),
                        )
                    })
                    .collect()
            }),
            glow: shell.glow.clone(),
        }
    };
    let layout = shell.pages.layout;
    let showing = shell.pages.showing;
    let showing_from = shell.pages.showing_from;
    let popup = shell.pages.popup.as_ref().map(|popup| popup.kind);

    // A layout changed comes in again, from a little under its place.
    let moved = look.moved(motion::ENTER, 10.0, 1.0);
    let settled = shell
        .pages
        .laid_out_at
        .map_or(1.0, |since| eased(since, moved.lasts, window));
    let (presence, rise) = (
        phase.presence * settled,
        phase.rise + moved.travels * (1.0 - settled),
    );

    // How wide the page is, and the posts have to be laid in.
    let scale = look.settings.text_scale();
    let page_room =
        f32::from(window.viewport_size().width) - frame::RAIL - frame::SIDE - 64.0 * scale;
    let page_room = match layout {
        Layout::Stacked => page_room.min(STACKED_WIDTH * scale),
        Layout::Split => page_room,
    };
    let card_width = (CARD_WIDTH * scale).min(page_room * CARD_SHARE);
    let room = match layout {
        Layout::Stacked => page_room,
        Layout::Split => page_room - card_width,
    };
    let columns = profile::columns(room, WIDEST_TILE);
    let tab_look = profile::tab_look(room, scale);

    let options = options(shell, &shown, popup, &look, window, cx);
    let tools = bar(
        layout,
        showing,
        showing_from,
        options,
        match layout {
            Layout::Stacked => page_room >= NAMED_VIEW_FROM * scale,
            Layout::Split => room >= NAMED_VIEW_ALONE_FROM * scale,
        },
        &look,
        window,
        cx,
    );
    let posts = posts(
        &shown,
        showing,
        showing_from,
        (columns, tab_look),
        &look,
        window,
        cx,
    );

    let page = match layout {
        Layout::Stacked => div()
            .id("profile")
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .px(sp(32.))
            .pt(sp(STACKED_TOP))
            .pb(sp(40.))
            .child(
                div()
                    .w_full()
                    .max_w(sp(STACKED_WIDTH))
                    .flex()
                    .flex_col()
                    .gap(sp(22.))
                    .child(card(
                        shell,
                        &shown,
                        layout,
                        popup,
                        Some(tools),
                        &look,
                        window,
                        cx,
                    ))
                    .child(posts),
            ),
        Layout::Split => {
            let stays = crate::ui::scroll::stays("profile-tools", window, cx);
            let bar = Scrollbar::vertical(&stays.under(&shown.scroll))
                .id("profile-scrollbar")
                // Shown while there is more than is in sight, never only while
                // scrolled: what is out of sight is never cut off without a sign.
                .mode(ScrollbarMode::Always)
                .viewport_from_layout()
                .styles(|styles| {
                    let palette = look.palette;
                    styles
                        .thumb(move |thumb| thumb.bg(color(palette.control_line)))
                        .thumb_hover(move |thumb| thumb.bg(color(palette.secondary)))
                        .thumb_active(move |thumb| thumb.bg(color(palette.secondary)))
                });
            let covered = stays.tall(sp(64.).to_pixels(window.rem_size()));
            // The bar is the posts' alone, over them, so the card starts
            // at the top of the page and the bar ends where the posts do.
            div()
                .id("profile")
                .size_full()
                .min_h_0()
                .flex()
                .flex_col()
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .child(
                            // The border is the column's, so the card's own
                            // box can reach past it for a focus ring.
                            div()
                                .flex_none()
                                .w(px(card_width))
                                .h_full()
                                .flex()
                                .flex_col()
                                .pt(sp(18.))
                                .border_r_1()
                                .border_color(color(look.palette.line))
                                .child(
                                    // Room above for a focus ring; the
                                    // padding below is room enough.
                                    div()
                                        .id("profile-card")
                                        .flex_1()
                                        .min_h_0()
                                        .overflow_y_scroll()
                                        .track_scroll(&shown.card_scroll)
                                        .pt(px(shape::FOCUS_ROOM))
                                        .mt(px(-shape::FOCUS_ROOM))
                                        .pl(sp(32.))
                                        .pr(sp(20.))
                                        .pb(sp(32.))
                                        .child(card(
                                            shell, &shown, layout, popup, None, &look, window, cx,
                                        )),
                                )
                                .children(crate::ui::scroll::edges(
                                    &shown.card_scroll,
                                    gpui_kit::Edges::default(),
                                    &look,
                                )),
                        )
                        .child(
                            // The tools stay over the posts, which show
                            // through them as they scroll under.
                            div()
                                .flex_1()
                                .min_w_0()
                                .h_full()
                                .relative()
                                .child(
                                    div()
                                        .size_full()
                                        .relative()
                                        .flex()
                                        .flex_col()
                                        .tab_group()
                                        .child(
                                            div()
                                                .id("profile-posts")
                                                .test_support()
                                                .flex_1()
                                                .min_h_0()
                                                .overflow_y_scroll()
                                                .track_scroll(&shown.scroll)
                                                .pt(covered)
                                                .px(sp(24.))
                                                .pb(sp(40.))
                                                .child(posts),
                                        )
                                        .children(stays.edges(&shown.scroll, &look))
                                        .child(
                                            div()
                                                .absolute()
                                                .top(covered)
                                                .bottom_0()
                                                .left_0()
                                                .right(px(6.))
                                                .child(bar),
                                        ),
                                )
                                .child(stays.over(
                                    div().px(sp(24.)).pt(sp(18.)).pb(sp(12.)).child(tools),
                                    &look,
                                )),
                        ),
                )
        }
    };

    // What the frame before measured of the posts' scroll: the whole
    // page's above them, their own beside the card.
    let scroll = match layout {
        Layout::Stacked => shell.scroll.clone(),
        Layout::Split => shown.scroll.clone(),
    };
    let seen = f32::from(scroll.bounds().size.height);
    let sizes = (
        -f32::from(scroll.offset().y),
        seen + f32::from(scroll.max_offset().y),
        seen,
    );
    let measured = Measured {
        tab: shown.tab,
        layout,
        showing,
        posts: match &shown.read {
            Some(TabRead::Read(tiles)) => tiles.tiles.len(),
            _ => 0,
        },
        window: window.viewport_size(),
        text_scale: look.settings.text_scale(),
    };
    let at_rest = shell.is_resting();
    page_entity.update(cx, |page, cx| {
        page.read_on_when_due(
            ReadDue {
                sizes,
                measured,
                settled: presence >= 1.0,
                held_back: shown.held_back,
                at_rest,
            },
            window,
            cx,
        );
    });

    page.relative()
        .top(px(rise))
        .opacity(presence)
        .into_any_element()
}

/// The bar, on one line: how the posts are shown, said in words when
/// `named` and chosen beside them, the layout, and the options. The way
/// back is the band's.
#[expect(
    clippy::too_many_arguments,
    reason = "the bar's state, the options built with their menu, and the view"
)]
fn bar(
    layout: Layout,
    showing: Showing,
    showing_from: Option<(Showing, Instant)>,
    options: Div,
    named: bool,
    look: &Look,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let grid = showing == Showing::Grid;
    let to_split = layout == Layout::Stacked;
    div()
        .id("profile-bar")
        .test_support()
        .flex()
        .flex_none()
        .items_center()
        .justify_end()
        .gap(sp(10.))
        .when(named, |bar| {
            bar.child(view_words(showing, showing_from, look, window))
        })
        .child(
            parts::segmented("profile-showing", look.tr("profile-showing"), look)
                .child(
                    showing_segment(Showing::Grid, grid, look).on_click(cx.listener(
                        |shell, _, _, cx| {
                            shell.show_posts_as(Showing::Grid, cx);
                        },
                    )),
                )
                .child(
                    showing_segment(Showing::List, !grid, look).on_click(cx.listener(
                        |shell, _, _, cx| {
                            shell.show_posts_as(Showing::List, cx);
                        },
                    )),
                ),
        )
        .child(
            layout_button(to_split, look)
                .on_click(cx.listener(|shell, _, _, cx| shell.change_the_layout(cx))),
        )
        .child(options)
        .into_any_element()
}

/// One of the two ways posts are shown, as a drawing with its tip.
fn showing_segment(showing: Showing, on: bool, look: &Look) -> Button {
    let (id, drawing) = match showing {
        Showing::Grid => ("profile-grid", assets::GRID),
        Showing::List => ("profile-list", assets::LIST),
    };
    parts::icon_segment(id, look.tr(id), drawing, on, look)
}

/// How tall the bar's buttons are: as tall as the choice of how posts are
/// shown beside them, its segments and its padding and outline, at any text
/// size.
fn bar_button_side(look: &Look) -> gpui_kit::Pixels {
    px(28. * look.settings.text_scale() + 8.)
}

/// What puts the card beside the posts, or above them.
fn layout_button(to_split: bool, look: &Look) -> Button {
    parts::icon_button(
        "profile-layout",
        look.tr(if to_split {
            "profile-layout-split"
        } else {
            "profile-layout-stacked"
        }),
        if to_split {
            assets::LAYOUT_SPLIT
        } else {
            assets::LAYOUT_STACKED
        },
        true,
        look,
    )
    .size(bar_button_side(look))
}

/// What opens the options, enabled once the profile is known.
fn options_button(enabled: bool, look: &Look) -> Button {
    parts::icon_button(
        "profile-options",
        look.tr("profile-options"),
        assets::MORE,
        enabled,
        look,
    )
    .size(bar_button_side(look))
}

/// The options' button, kept where it was drawn, with its menu when open.
fn options(
    shell: &Shell,
    shown: &Shown,
    popup: Option<PopupKind>,
    look: &Look,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Div {
    let button = options_button(shown.profile.is_some(), look)
        .track_focus(&shown.options_button)
        .aria_expanded(popup == Some(PopupKind::Options))
        .on_click(cx.listener(|shell, _, window, cx| {
            shell.open_a_popup(PopupKind::Options, window, cx);
        }));
    parts::drawn_at(
        &shown.options_drawn,
        popup == Some(PopupKind::Options),
        button,
    )
    .children(popup_menu(
        shell,
        PopupKind::Options,
        shown.options_drawn.get(),
        look,
        window,
        cx,
    ))
}

/// What a way of showing posts is called in words.
fn showing_words(showing: Showing, look: &Look) -> String {
    look.tr(match showing {
        Showing::Grid => "profile-showing-grid",
        Showing::List => "profile-showing-list",
    })
}

/// How the posts are shown, in words, crossing from the words of how they
/// were: the old ones leave upward and the new ones come from under them.
/// **As wide as the wider of the two at all times**, so nothing beside them
/// moves. Not a control: the buttons beside it carry the choice.
fn view_words(
    showing: Showing,
    from: Option<(Showing, Instant)>,
    look: &Look,
    window: &mut Window,
) -> AnyElement {
    let palette = look.palette;
    let moved = look.moved(motion::ENTER, 6.0, 1.0);
    let crossed = from.map_or(1.0, |(_, since)| eased(since, moved.lasts, window));
    let (leaving, coming) = profile::crossing(crossed);
    let words = |showing: Showing, shown: f32, rise: f32| {
        div()
            .absolute()
            .left_0()
            .right_0()
            .top(px(rise))
            .h_full()
            .flex()
            .items_center()
            .justify_end()
            .whitespace_nowrap()
            .opacity(shown)
            .child(showing_words(showing, look))
    };
    let other = match showing {
        Showing::Grid => Showing::List,
        Showing::List => Showing::Grid,
    };
    div()
        .id("profile-showing-words")
        .test_support()
        .aria_label(showing_words(showing, look))
        .relative()
        .flex_none()
        .h(sp(28.))
        .text_size(sp(13.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(color(palette.secondary))
        // Both, in no height: what holds the widest of them.
        .child(
            div()
                .flex()
                .flex_col()
                .h(px(0.))
                .overflow_hidden()
                .whitespace_nowrap()
                .child(showing_words(Showing::Grid, look))
                .child(showing_words(Showing::List, look)),
        )
        .when(leaving > 0.0, |held| {
            held.child(words(other, leaving, -moved.travels * (1.0 - leaving)))
        })
        .child(words(showing, coming, moved.travels * (1.0 - coming)))
        .into_any_element()
}

/// The card: the picture, the names, the bio, the counters and the
/// highlights; across the page, with the bar beside the names, or down its
/// left.
#[expect(
    clippy::too_many_arguments,
    reason = "the card's state, the bar it may hold, and the view"
)]
fn card(
    shell: &Shell,
    shown: &Shown,
    layout: Layout,
    popup: Option<PopupKind>,
    bar: Option<AnyElement>,
    look: &Look,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Div {
    let split = layout == Layout::Split;
    let named = shown
        .profile
        .as_ref()
        .map_or_else(|| shown.who.clone(), |profile| profile.named.clone());

    // What a read changed comes in: the ring, the counters, the highlights.
    let came = shown.read_at.map_or(1.0, |since| {
        eased(since, look.moved(motion::ENTER, 0.0, 1.0).lasts, window)
    });

    let picture = parts::drawn_at(
        &shown.picture_drawn,
        popup == Some(PopupKind::Picture),
        picture(
            shown,
            &named,
            split,
            popup,
            came,
            shell.picture_is_away(named.pk),
            look,
            cx,
        ),
    )
    .on_prepaint({
        // What the page's scrolling leaves in sight there: the picture
        // moves to its viewer only from a place all in sight.
        let clip = shown.picture_clip.clone();
        move |_, window, _| clip.set(window.content_mask().bounds)
    })
    .children(popup_menu(
        shell,
        PopupKind::Picture,
        shown.picture_drawn.get(),
        look,
        window,
        cx,
    ));
    let names = names(shell, shown, &named, look, cx);
    let about = about(shown, look);
    let counters = counters(shell, shown, &named, split, came, look, window, cx);
    // The highlights come in when a read changes them, not when it says
    // again what the cache kept.
    let highlights_came = shown.highlights_since.map_or(1.0, |since| {
        eased(since, look.moved(motion::ENTER, 0.0, 1.0).lasts, window)
    });
    let highlights = highlights(shown, highlights_came, look, window, cx);
    let failed = shown.failed.as_ref().map(|why| {
        let said = unread_words(why, look);
        div()
            .id("profile-failed")
            .test_support()
            .role(Role::Status)
            .aria_label(said.clone())
            .flex()
            .items_center()
            .gap(sp(8.))
            .text_size(sp(14.))
            .text_color(color(look.palette.error))
            .child(icon(assets::ERROR, 16.).text_color(color(look.palette.error)))
            .child(said)
    });

    // The ring's room round the picture reaches out past the card's edge,
    // so the picture itself lines up with the words under it.
    let picture = picture.ml(px(-AROUND_THE_PICTURE));
    if split {
        div()
            .flex()
            .flex_col()
            .gap(sp(16.))
            .pt(sp(8.))
            .child(div().flex().child(picture))
            .child(names)
            .children(failed)
            .children(about)
            .child(counters)
            .children(highlights)
    } else {
        div()
            .flex()
            .flex_col()
            .gap(sp(18.))
            .child(
                // From the top down, the name's capitals level with the
                // picture's top; the lists' line ends level with its foot
                // while what is said between them fits beside it, and
                // goes down with it past that.
                div()
                    .flex()
                    .items_start()
                    .gap(sp(28.))
                    .child(picture.mt(px(-AROUND_THE_PICTURE)))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .min_h(px(PICTURE))
                            .flex()
                            .flex_col()
                            .gap(sp(10.))
                            // The bar goes under the names when both do not
                            // fit on one line.
                            .child(
                                div()
                                    .flex()
                                    .flex_wrap()
                                    .items_start()
                                    .gap(sp(10.))
                                    .child(
                                        div()
                                            .flex_grow_1()
                                            .min_w_0()
                                            .mt(sp(-NAME_ABOVE))
                                            .child(names),
                                    )
                                    .children(bar.map(|bar| div().ml_auto().child(bar))),
                            )
                            .children(failed)
                            .children(about)
                            .child(div().mt_auto().child(counters)),
                    ),
            )
            .children(highlights)
    }
}

/// The picture: a button that opens it large, or, with a story up, asks
/// which. **The ring says a story is up and that is all**: nothing of the
/// story is read until its viewer opens.
#[expect(
    clippy::too_many_arguments,
    reason = "the picture's state, whether it is away in its viewer, and the view"
)]
fn picture(
    shown: &Shown,
    named: &Named,
    split: bool,
    popup: Option<PopupKind>,
    came: f32,
    away: bool,
    look: &Look,
    cx: &mut Context<Shell>,
) -> Button {
    let palette = look.palette;
    let size = if split { PICTURE_SPLIT } else { PICTURE };
    let story = shown
        .profile
        .as_ref()
        .is_some_and(|profile| profile.story_up);
    let account = as_account(
        named,
        shown
            .profile
            .as_ref()
            .and_then(|profile| profile.full_name.as_deref()),
        shown
            .profile
            .as_ref()
            .and_then(|profile| profile.picture.clone()),
    );
    let name = username(named);
    let label = if story {
        look.tr_with("profile-picture-story", &[("username", &name)])
    } else {
        look.tr_with("profile-picture-open", &[("username", &name)])
    };
    // The ring fades in once the read says a story is up.
    let (ring, gap) = (RING, RING_GAP);
    Button::new("profile-picture")
        .accessibility_label(label.clone())
        .tooltip(parts::tip(label))
        .disabled(shown.profile.is_none())
        .track_focus(&shown.picture_button)
        .when(story, |button| {
            button.aria_expanded(popup == Some(PopupKind::Picture))
        })
        .flex_none()
        .size(px(size + 2.0 * (ring + gap)))
        .p(px(0.))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .border(px(ring))
        .border_color(if story {
            color_at(palette.underline, came)
        } else {
            gpui_kit::transparent_black()
        })
        .focus_visible(parts::focus_ring(&palette))
        .cursor_pointer()
        .hover(|style| style.opacity(0.9))
        // Left out while the picture itself is on its way to its viewer or
        // back, so it is never drawn twice.
        .child(parts::avatar(&account, size, look, 1.0).opacity(if away { 0.0 } else { 1.0 }))
        .on_click(cx.listener(|shell, _, window, cx| shell.click_the_picture(window, cx)))
}

/// A small menu under what opened it, over everything else, walked with
/// the arrows: the story or the picture, or the options: the profile in
/// the person's own browser, "About this account", and what can be copied
/// of the account. **No write, and nothing read**. The
/// picture's starts at its left edge and the options' ends at their right
/// one.
fn popup_menu(
    shell: &Shell,
    kind: PopupKind,
    under: Bounds<Pixels>,
    look: &Look,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Option<AnyElement> {
    let popup = shell
        .pages
        .popup
        .as_ref()
        .filter(|popup| popup.kind == kind)?;
    let moved = look.moved(motion::INTERACTION, 6.0, 1.0);
    let came = eased(popup.since, moved.lasts, window);
    let item = |id: &'static str, label: String, drawing: &'static str| {
        parts::menu_item(id, label, drawing, look)
    };
    let username = shell.profile_page().and_then(|page| {
        page.read(cx)
            .profile
            .as_ref()
            .and_then(|profile| profile.named.username.clone())
    });
    let address = username.as_deref().and_then(crate::system::profile_address);
    let items: Vec<AnyElement> = match kind {
        PopupKind::Picture => vec![
            item(
                "profile-open-story",
                look.tr("profile-open-story"),
                assets::VIDEO,
            )
            .on_click(cx.listener(|shell, _, window, cx| shell.open_the_story(window, cx)))
            .into_any_element(),
            item(
                "profile-open-picture",
                look.tr("profile-open-picture"),
                assets::PHOTO,
            )
            .on_click(cx.listener(|shell, _, window, cx| shell.open_the_picture(window, cx)))
            .into_any_element(),
        ],
        PopupKind::Options => vec![
            item(
                "profile-open-browser",
                look.tr("profile-open-browser"),
                assets::BROWSER,
            )
            .disabled(address.is_none())
            .on_click(cx.listener(|shell, _, window, cx| {
                shell.open_in_the_browser(window, cx);
            }))
            .into_any_element(),
            item(
                "profile-about-open",
                look.tr("profile-about"),
                assets::PROFILE,
            )
            .on_click(cx.listener(|shell, _, window, cx| {
                shell.open_about_the_account(window, cx);
            }))
            .into_any_element(),
            parts::menu_separator(look).into_any_element(),
            item(
                "profile-copy-username",
                look.tr("profile-copy-username"),
                assets::COPY,
            )
            .disabled(username.is_none())
            .on_click(cx.listener(|shell, _, window, cx| {
                shell.copy_of_the_profile("username", window, cx);
            }))
            .into_any_element(),
            item(
                "profile-copy-link",
                look.tr("profile-copy-link"),
                assets::COPY,
            )
            .disabled(address.is_none())
            .on_click(cx.listener(|shell, _, window, cx| {
                shell.copy_of_the_profile("link", window, cx);
            }))
            .into_any_element(),
            item("profile-copy-id", look.tr("profile-copy-id"), assets::COPY)
                .on_click(cx.listener(|shell, _, window, cx| {
                    shell.copy_of_the_profile("id", window, cx);
                }))
                .into_any_element(),
        ],
    };
    let name = look.tr(match kind {
        PopupKind::Picture => "profile-picture-menu",
        PopupKind::Options => "profile-options-menu",
    });
    let menu = parts::menu("profile-menu", name, 250., look);
    let menu = parts::menu_arrows(
        menu,
        cx.listener(|shell, _: &crate::ui::MenuUp, window, cx| {
            shell.move_in_the_menu(false, window, cx);
        }),
        cx.listener(|shell, _: &crate::ui::MenuDown, window, cx| {
            shell.move_in_the_menu(true, window, cx);
        }),
    )
    .relative()
    .top(px(-moved.travels * (1.0 - came)))
    .opacity(came)
    .child(parts::menu_items("profile-menu-items", items, &popup.focus));
    let align = match kind {
        PopupKind::Picture => Align::Start,
        PopupKind::Options => Align::End,
    };
    Some(parts::menu_beside(
        under,
        Placement::Bottom,
        align,
        6.,
        POPUP_PRIORITY,
        menu,
    ))
}

/// The names: the real name large and the username beside it, underlined in
/// pink as the welcome has it, which a click copies; and the marks under
/// them. **The page's title**, where focus goes as it comes in.
fn names(
    shell: &Shell,
    shown: &Shown,
    named: &Named,
    look: &Look,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let palette = look.palette;
    let at = handle(named);
    let full = shown
        .profile
        .as_ref()
        .and_then(|profile| profile.full_name.clone())
        .filter(|name| !name.trim().is_empty());
    let verified = shown
        .profile
        .as_ref()
        .is_some_and(|profile| profile.is_verified);
    let private = shown
        .profile
        .as_ref()
        .is_some_and(|profile| profile.is_private);
    let heading = match &full {
        Some(full) => look.tr_with("profile-title", &[("name", full), ("account", &at)]),
        None => at.clone(),
    };
    let username = username_button(
        named,
        shown.profile.is_some(),
        if full.is_some() { 17. } else { 24. },
        look,
    )
    // GPUI's text tells the row no baseline, so the smaller words sit on
    // the name's line by a measured lift: 7 pixels at the default size.
    .when(full.is_some(), |button| button.relative().top(sp(-7.)))
    .on_click(cx.listener(|shell, _, window, cx| {
        shell.copy_of_the_profile("username", window, cx);
    }));
    let follow = follow_button(shown, named, look, cx);
    let marks: Vec<Div> = shown
        .profile
        .as_ref()
        .map(|profile| profile::marks(verified, private, profile.you_follow, profile.follows_you))
        .unwrap_or_default()
        .into_iter()
        .map(|mark| {
            let (id, tone) = match mark {
                Mark::Verified => ("profile-verified", Tone::Verified),
                Mark::Private => ("profile-private-mark", Tone::Plain),
                Mark::Friend => ("profile-friend", Tone::Friend),
                Mark::FollowsYou => ("profile-follows-you", Tone::Plain),
            };
            parts::badge(id, look.tr(id), tone, look)
        })
        .collect();
    div()
        .flex()
        .flex_col()
        .gap(sp(6.))
        .child(
            div()
                .id("title")
                .test_support()
                .role(Role::Heading)
                .aria_level(1)
                .aria_label(heading)
                .track_focus(&shell.title)
                .flex()
                .flex_wrap()
                .items_baseline()
                .gap_x(sp(12.))
                // The username's lift taken back where it wraps under the name.
                .gap_y(sp(2. + 7.))
                .children(full.map(|full| {
                    // Wraps in a narrow card rather than running past it.
                    div()
                        .max_w_full()
                        .font_weight(FontWeight::BOLD)
                        .text_size(sp(26.))
                        .line_height(sp(34.))
                        .text_color(color(palette.text))
                        .child(full)
                }))
                .child(username),
        )
        .when(follow.is_some() || !marks.is_empty(), |names| {
            names.child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(sp(6.))
                    .children(follow)
                    .children(marks),
            )
        })
        .into_any_element()
}

/// The button by another account's names: Follow, Follow back, Following
/// or Requested, once a read said how the viewer stands
/// (`profile::follow`). **Following and Requested ask before anything is
/// sent** (`Shell::press_follow`). Held back with every read in a pause or
/// with no network.
fn follow_button(
    shown: &Shown,
    named: &Named,
    look: &Look,
    cx: &mut Context<Shell>,
) -> Option<Button> {
    use crate::ui::parts::Kind;
    let button = shown
        .profile
        .as_ref()
        .and_then(crate::ui::shell::follow_button)?;
    let (words, kind, tip) = match button {
        Follow::Follow => ("profile-button-follow", Kind::Primary, "profile-follow-tip"),
        Follow::FollowBack => (
            "profile-button-follow-back",
            Kind::Primary,
            "profile-follow-tip",
        ),
        Follow::Following => (
            "profile-button-following",
            Kind::Secondary,
            "profile-unfollow-tip",
        ),
        Follow::Requested => (
            "profile-button-requested",
            Kind::Secondary,
            "profile-withdraw-tip",
        ),
    };
    let tip = if shown.held_back {
        look.tr("profile-follow-paused")
    } else {
        look.tr_with(tip, &[("account", &handle(named))])
    };
    Some(
        parts::button(
            "profile-follow",
            look.tr(words),
            kind,
            !shown.held_back,
            look,
        )
        .tooltip(parts::tip(tip))
        // On its way: dimmed, and a press waits for its answer.
        .when(shown.following_sent, |button| button.opacity(0.6))
        .on_click(cx.listener(|shell, _, window, cx| shell.press_follow(window, cx))),
    )
}

/// The question an unfollow or a withdrawal asks before anything is sent:
/// whose, and, for a private account or a request, that following it again
/// means asking again. **Only a yes sends it**; focus starts on "Cancel".
pub(crate) fn follow_question(
    shell: &mut Shell,
    look: &Look,
    window: &Window,
    cx: &mut Context<Shell>,
) -> Option<AnyElement> {
    use crate::ui::parts::Kind;
    use crate::ui::parts::dialog::{Dialog, paragraph};

    let asking = shell.pages.unfollowing.as_ref()?;
    let (focus, cancel) = (asking.focus.clone(), asking.cancel.clone());
    let account = handle(&asking.who);
    let (title, body, confirm) = match (asking.withdraw, asking.private) {
        (true, _) => (
            "profile-withdraw-title",
            "profile-withdraw-body",
            "profile-withdraw-confirm",
        ),
        (false, true) => (
            "profile-unfollow-title",
            "profile-unfollow-private-body",
            "profile-unfollow-confirm",
        ),
        (false, false) => (
            "profile-unfollow-title",
            "profile-unfollow-body",
            "profile-unfollow-confirm",
        ),
    };
    let title = look.tr_with(title, &[("account", &account)]);
    let body = look.tr(body);
    let answers = [
        parts::button(
            "profile-follow-cancel",
            look.tr("cancel"),
            Kind::Secondary,
            true,
            look,
        )
        .track_focus(&cancel)
        .on_click(cx.listener(|shell, _, window, cx| shell.keep_following(window, cx)))
        .into_any_element(),
        parts::button(
            "profile-follow-confirm",
            look.tr(confirm),
            Kind::Primary,
            true,
            look,
        )
        .on_click(cx.listener(|shell, _, window, cx| shell.unfollow_confirmed(window, cx)))
        .into_any_element(),
    ];
    Some(
        Dialog::new("profile-follow-question", title, &focus)
            .alert(body.clone())
            .drawing(assets::FOLLOWERS)
            .body([paragraph("profile-follow-question-body", body, look).into_any_element()])
            .answers(answers)
            .close(
                None,
                cx.listener(|shell, _, window, cx| shell.keep_following(window, cx)),
            )
            .outside(cx.listener(|shell, _, window, cx| shell.keep_following(window, cx)))
            .render(look, window),
    )
}

/// The @username, drawn `size` large, as what copies it once the profile is
/// known.
fn username_button(named: &Named, known: bool, size: f32, look: &Look) -> Button {
    let palette = look.palette;
    let copy = look.tr_with("profile-username-copy", &[("username", &username(named))]);
    Button::new("profile-username")
        .accessibility_label(copy.clone())
        .tooltip(parts::tip(copy))
        .disabled(!known || named.username.is_none())
        .min_h(px(shape::MIN_TARGET))
        .min_w(px(shape::MIN_TARGET))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(shape::CONTROL_RADIUS))
        .focus_visible(parts::focus_ring(&palette))
        .cursor_pointer()
        .child(
            parts::username(look)
                .font_weight(FontWeight::MEDIUM)
                .text_size(sp(size))
                .child(handle(named)),
        )
}

/// The bio, the category and the link the profile names: words to read,
/// none of them opened. Nothing where the profile names none, so no gap is
/// left for it.
fn about(shown: &Shown, look: &Look) -> Option<Div> {
    let palette = look.palette;
    let profile = shown.profile.as_ref();
    let category = profile.and_then(|profile| profile.category.clone());
    let bio = profile
        .and_then(|profile| profile.biography.clone())
        .filter(|bio| !bio.trim().is_empty());
    let link = profile.and_then(|profile| profile.external_url.clone());
    if category.is_none() && bio.is_none() && link.is_none() {
        return None;
    }
    let about = div()
        .flex()
        .flex_col()
        .gap(sp(4.))
        .children(category.map(|category| {
            div()
                .text_size(sp(13.))
                .text_color(color(palette.secondary))
                .child(parts::said("profile-category", category))
        }))
        .children(bio.map(|bio| {
            div()
                .text_size(sp(15.))
                .line_height(sp(22.))
                .text_color(color(palette.text))
                .child(parts::said("profile-bio", bio))
        }))
        .children(link.map(|link| {
            div()
                .text_size(sp(14.))
                .text_color(color(palette.emphasis))
                .truncate()
                .child(parts::said("profile-link", link))
        }));
    Some(about)
}

/// One of the two lists' counts: its number and its word beside it, a
/// button named `label`, its tooltip while it is disabled.
fn count_button(
    id: &'static str,
    number: String,
    word: String,
    label: String,
    enabled: bool,
    came: f32,
    look: &Look,
) -> Button {
    let palette = look.palette;
    Button::new(id)
        .accessibility_label(label.clone())
        .when(!enabled, |button| button.tooltip(parts::tip(label)))
        .disabled(!enabled)
        .flex()
        .items_baseline()
        .gap(sp(6.))
        .h(sp(LISTS_LINE))
        .px(sp(COUNT_PAD))
        .pt(sp(COUNT_DROP))
        .rounded(px(shape::CONTROL_RADIUS))
        .focus_visible(parts::focus_ring(&palette))
        .when(enabled, |button| {
            button.cursor_pointer().child(Lively::on_panel(&palette))
        })
        .child(
            div()
                .font_weight(FontWeight::BOLD)
                .text_size(sp(17.))
                .text_color(color(palette.text))
                .opacity(0.4 + 0.6 * came)
                .child(number),
        )
        .child(
            div()
                .text_size(sp(14.))
                .text_color(color(palette.secondary))
                .child(word),
        )
}

/// The two lists: their counts, each a button that opens its list, and
/// beside them the scan's button, or in its place the Stop of the scan
/// going, and what opens the scan's details. **One line that keeps its
/// height whatever a scan says**: what a scan crossed, where it is and how
/// it ended are in its details (`overlays::scan_details`), so nothing under
/// the line moves as a scan starts, goes or ends. With the card at the
/// left the buttons are a line of their own under the counts, always.
/// **A list a scan's job reads is not opened here** while it does.
#[expect(
    clippy::too_many_arguments,
    reason = "whose lists, how they are laid, and the view"
)]
fn counters(
    shell: &Shell,
    shown: &Shown,
    named: &Named,
    split: bool,
    came: f32,
    look: &Look,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    use crate::state::scan::Button as ScanButton;

    let palette = look.palette;
    let language = look.texts.language();
    let profile = shown.profile.as_ref();
    let open = profile.is_some_and(|profile| profile.visible == Some(true));
    let kept = shown.scan.as_ref();
    let row = shell.scan_row(named, profile, kept, cx);
    let own = shell
        .active()
        .is_none_or(|account| account.named.pk == named.pk);
    let now = crate::ui::now::of(cx);

    let mut counts: Vec<AnyElement> = Vec::new();
    for side in [Side::Followers, Side::Following] {
        let (id, count, word, label) = match side {
            Side::Followers => (
                "profile-followers",
                profile.and_then(|profile| profile.followers),
                "profile-followers",
                "profile-followers-open",
            ),
            Side::Following => (
                "profile-following",
                profile.and_then(|profile| profile.following),
                "profile-following",
                "profile-following-open",
            ),
        };
        let claimed = row.claimed.contains(&side);
        let number = count.map_or_else(|| "\u{2014}".to_string(), |n| grouped(n, language));
        // A count not known is said as many.
        let n = count.unwrap_or(0);
        let word = look.tr_count(word, n, &[]);
        let label = if claimed {
            format!("{number} {word}: {}", look.tr("profile-list-scanning"))
        } else {
            look.tr_count(label, n, &[("count", &number)])
        };
        counts.push(
            count_button(id, number, word, label, open && !claimed, came, look)
                .on_click(cx.listener(move |shell, _, window, cx| {
                    shell.open_a_list(side, window, cx);
                }))
                .into_any_element(),
        );
    }

    // The scan's button, or where the scan is.
    let reason = super::scanning::button_reason(&row.button, now, look);
    let (button_focus, stop_focus) = {
        let focus = &shell.scans.read(cx).focus;
        (focus.button.clone(), focus.stop.clone())
    };
    let scans = shell.scans.clone();
    let action: AnyElement = match &row.button {
        // In the scan's button's place and of its size, so the line is laid
        // the same while a scan goes: how far it is is the band's and the
        // details' to say.
        ScanButton::Going(phase) => {
            let mark = if phase.turns() {
                parts::ring(14., look, window)
            } else {
                icon(assets::PAUSED, 14.)
                    .text_color(color(palette.secondary))
                    .into_any_element()
            };
            if row.stoppable {
                let stop = look.tr("profile-scan-stop-open");
                let words = look.tr("profile-scan-stop");
                line_button("profile-scan-stop", words.clone(), true, look)
                    .child(mark)
                    .child(as_wide_as(words, look.tr("profile-scan")))
                    .track_focus(&stop_focus)
                    .accessibility_label(stop.clone())
                    .tooltip(parts::tip(stop))
                    .on_click(move |_, window, cx| {
                        scans.update(cx, |scans, cx| scans.stop_the_scan(window, cx));
                    })
                    .into_any_element()
            } else {
                div()
                    .h(sp(LISTS_LINE))
                    .flex()
                    .items_center()
                    .gap(sp(6.))
                    .text_size(sp(13.))
                    .text_color(color(palette.secondary))
                    .child(mark)
                    .child(look.tr("profile-scanning"))
                    .into_any_element()
            }
        }
        button => {
            let label = reason.unwrap_or_else(|| {
                if own {
                    look.tr("profile-scan-own-open")
                } else {
                    look.tr_with("profile-scan-open", &[("account", &handle(named))])
                }
            });
            let words = look.tr("profile-scan");
            let ink = if button.starts() {
                palette.text
            } else {
                palette.disabled_text
            };
            line_button("profile-scan", words.clone(), button.starts(), look)
                .child(icon(assets::RESUMING, 14.).text_color(color(ink)))
                .child(as_wide_as(words, look.tr("profile-scan-stop")))
                .track_focus(&button_focus)
                .accessibility_label(label.clone())
                .tooltip(parts::tip(label))
                .on_click(move |_, window, cx| {
                    scans.update(cx, |scans, cx| scans.press_scan(window, cx));
                })
                .into_any_element()
        }
    };

    // What the details say first is the button's name and its tip, so the
    // last scan is read without opening them.
    let said = super::scanning::scan_said(&row, kept, now, look);
    let words = look.tr("scan-details");
    let name = if said.words.is_empty() {
        look.tr("scan-details-open")
    } else {
        format!("{} {}", look.tr("scan-details-open"), said.words)
    };
    let details = line_button("profile-scan-details", words.clone(), true, look)
        .when(said.warned, |button| {
            button.child(icon(assets::ERROR, 14.).text_color(color(palette.error)))
        })
        .child(words)
        .track_focus(&shown.details_button)
        .accessibility_label(name.clone())
        .tooltip(parts::tip(name))
        .on_click(cx.listener(|shell, _, window, cx| {
            shell.open_the_scan_details(window, cx);
        }));

    // The counts' own padding reaches out past the card's edge, so their
    // numbers line up with the words above them.
    let counts = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(sp(6.))
        .ml(sp(-COUNT_PAD))
        .children(counts);
    let actions = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(sp(8.))
        .child(action)
        .child(details);
    div()
        .id("profile-lists")
        .test_support()
        .role(Role::Group)
        .aria_label(look.tr("profile-lists-card"))
        .w_full()
        .flex()
        .map(|lists| {
            if split {
                lists.flex_col().items_start().gap(sp(8.))
            } else {
                lists
                    .flex_wrap()
                    .items_center()
                    .gap_x(sp(18.))
                    .gap_y(sp(6.))
            }
        })
        .child(counts)
        .child(actions)
        .into_any_element()
}

/// `words`, in the room the wider of them and `other` takes: the scan's
/// button and its Stop are as wide as each other, so what stands after them
/// stays where it is when one takes the other's place.
fn as_wide_as(words: String, other: String) -> Div {
    div()
        .flex()
        .flex_col()
        .items_center()
        .child(words)
        .child(div().h(px(0.)).overflow_hidden().child(other))
}

/// A button of the lists' line: the scan's, or what opens its details.
fn line_button(id: &'static str, label: String, enabled: bool, look: &Look) -> Button {
    parts::plain_button(id, label, parts::Kind::Secondary, enabled, look)
        .h(sp(LISTS_LINE))
        .min_h(px(shape::MIN_TARGET))
        .px(sp(12.))
        .gap(sp(6.))
        .text_size(sp(13.))
}

/// The highlights in a row that scrolls sideways: their covers, rounded
/// upright rectangles, and their titles under them, each a button that
/// opens it in the story viewer. The wheel turned over them moves them
/// while they can move.
fn highlights(
    shown: &Shown,
    came: f32,
    look: &Look,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Option<AnyElement> {
    let palette = look.palette;
    let profile = shown.profile.as_ref()?;
    if profile.highlights.is_empty() {
        return None;
    }
    let handle = shown.highlights.clone();
    let moved = look.moved(motion::ENTER, 8.0, 1.0);
    let items = profile
        .highlights
        .iter()
        .enumerate()
        .map(|(at, highlight)| {
            // Each comes in a little after the one before it.
            let delay = Duration::from_millis(40) * at.min(10) as u32;
            let here = shown.highlights_since.map_or(1.0, |since| {
                let since = since + delay;
                if Instant::now() < since {
                    crate::ui::frames::ask(window);
                    0.0
                } else {
                    eased(since, moved.lasts, window)
                }
            });
            let letter: String = highlight
                .title
                .chars()
                .find(|c| c.is_alphanumeric())
                .map(|c| c.to_uppercase().collect())
                .unwrap_or_default();
            // **Given its proportions**: an image given none takes its own,
            // which win over its size, and a tall cover overflows its box.
            let (width, height) = (sp(HIGHLIGHT_WIDTH), sp(HIGHLIGHT_HEIGHT));
            let cover = div()
                .id(("profile-highlight-cover", at))
                .test_support()
                .flex_none()
                .w(width)
                .h(height)
                .rounded(px(HIGHLIGHT_RADIUS))
                .overflow_hidden()
                .child(match &highlight.cover {
                    Some(cover) => {
                        let letter = letter.clone();
                        img(cover.clone())
                            .w(width)
                            .h(height)
                            .aspect_ratio(HIGHLIGHT_WIDTH / HIGHLIGHT_HEIGHT)
                            .rounded(px(HIGHLIGHT_RADIUS))
                            .object_fit(ObjectFit::Cover)
                            .with_fallback(move || {
                                initial_tile(&letter, palette).into_any_element()
                            })
                            .id(("profile-highlight-picture", at))
                            .test_support()
                            .into_any_element()
                    }
                    None => initial_tile(&letter, palette).into_any_element(),
                });
            let cover = match &highlight.cover {
                Some(path) => shown.glow.under(
                    cover,
                    Key::highlight(path, at),
                    Picture::File(path.clone()),
                    Fit::Cover,
                    here * came,
                ),
                None => cover,
            };
            let label = look.tr_with("profile-highlight", &[("title", &highlight.title)]);
            let id = highlight.id.clone();
            let spot = shown.highlight_spots.get(at);
            let cover = match spot {
                Some((_, drawn)) => parts::drawn_at(drawn, false, cover).into_any_element(),
                None => cover.into_any_element(),
            };
            Button::new(("profile-highlight", at))
                .accessibility_label(label.clone())
                .tooltip(parts::tip(label))
                .when_some(spot, |button, (focus, _)| button.track_focus(focus))
                .flex_none()
                .w(sp(HIGHLIGHT_WIDTH))
                .h_auto()
                .p(px(0.))
                .rounded(px(HIGHLIGHT_RADIUS))
                .flex()
                .flex_col()
                .items_center()
                .gap(sp(6.))
                .relative()
                .top(px(moved.travels * (1.0 - here)))
                .opacity(here * came.max(0.0001))
                .focus_visible(parts::focus_ring(&palette))
                .cursor_pointer()
                .hover(|style| style.opacity(0.9))
                .on_click(cx.listener(move |shell, _, window, cx| {
                    shell.open_a_highlight(id.clone(), window, cx);
                }))
                .child(cover)
                .child(
                    div()
                        .w_full()
                        .text_center()
                        .text_size(sp(12.))
                        // A button's line is as tall as its text: the title
                        // keeps the page's.
                        .line_height(gpui_kit::phi())
                        .text_color(color(palette.text))
                        .truncate()
                        .child(highlight.title.clone()),
                )
        });
    Some(
        div()
            .id("profile-highlights")
            .test_support()
            .role(Role::Group)
            .aria_label(look.tr("profile-highlights"))
            .w_full()
            .flex()
            .gap(sp(12.))
            .py(sp(4.))
            .overflow_x_scroll()
            .track_scroll(&shown.highlights)
            .on_scroll(move |event, _, cx: &mut App| {
                // A wheel turns up and down: over the row, it moves it
                // sideways for as long as it can move, then lets the page
                // have it.
                let ScrollDelta::Lines(lines) = event.delta else {
                    return;
                };
                let most = f32::from(handle.max_offset().x);
                if most <= 0.0 || lines.y == 0.0 {
                    return;
                }
                let offset = handle.offset();
                let at = (f32::from(offset.x) + lines.y * 40.0).clamp(-most, 0.0);
                if (at - f32::from(offset.x)).abs() > 0.5 {
                    handle.set_offset(gpui_kit::point(px(at), offset.y));
                    cx.stop_propagation();
                }
            })
            .children(items)
            .into_any_element(),
    )
}

/// The first letter of a highlight with no cover, on a quiet tint.
fn initial_tile(letter: &str, palette: crate::theme::tokens::Palette) -> Div {
    div()
        .size_full()
        .rounded(px(HIGHLIGHT_RADIUS))
        .bg(color_at(palette.text, 0.07))
        .flex()
        .items_center()
        .justify_center()
        .font_weight(FontWeight::BOLD)
        .text_size(sp(20.))
        .text_color(color(palette.secondary))
        .child(letter.to_string())
}

/// What each tab is called: the posts with their total, when the profile
/// says it.
fn tab_name(tab: Tab, profile: Option<&Profile>, look: &Look) -> String {
    match tab {
        Tab::Posts => match profile.and_then(|profile| profile.posts) {
            Some(count) => look.tr_with(
                "profile-tab-posts-count",
                &[("count", &grouped(count, look.texts.language()))],
            ),
            None => look.tr("profile-tab-posts"),
        },
        Tab::Reels => look.tr("profile-tab-reels"),
        Tab::Reposts => look.tr("profile-tab-reposts"),
        Tab::Tagged => look.tr("profile-tab-tagged"),
    }
}

/// The drawing of each tab: the reels tab's is the Reels section's.
fn tab_icon(tab: Tab) -> &'static str {
    match tab {
        Tab::Posts => assets::GRID,
        Tab::Reels => assets::REELS,
        Tab::Reposts => assets::REPOST,
        Tab::Tagged => assets::MENTION,
    }
}

/// The tabs, with their underline sliding to the one chosen, and the posts
/// of that one, which come in whole from a little under where they are when
/// they are shown another way.
fn posts(
    shown: &Shown,
    showing: Showing,
    showing_from: Option<(Showing, Instant)>,
    (columns, tab_look): (usize, TabLook),
    look: &Look,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Div {
    let palette = look.palette;
    let at = |tab: Tab| Tab::ALL.iter().position(|each| *each == tab).unwrap_or(0) as f32;
    let slid = eased(
        shown.tab_from.1,
        look.moved(motion::INTERACTION, 1.0, 1.0).lasts,
        window,
    );
    let from = at(shown.tab_from.0);
    let under = from + (at(shown.tab) - from) * slid;
    let count = Tab::ALL.len() as f32;

    let tabs = div()
        .id("profile-tabs")
        .test_support()
        .role(Role::TabList)
        .aria_label(look.tr("profile-tabs"))
        .relative()
        .flex()
        .border_b_1()
        .border_color(color(palette.line))
        .children(Tab::ALL.iter().enumerate().map(|(index, tab)| {
            let tab = *tab;
            let on = tab == shown.tab;
            let name = tab_name(tab, shown.profile.as_ref(), look);
            // The rail's section is "Reels" already: a screen reader is told
            // whose these are.
            let said = match tab {
                Tab::Reels => look.tr("profile-tab-reels-said"),
                _ => name.clone(),
            };
            Button::new(("profile-tab", index))
                .role(Role::Tab)
                .accessibility_label(said)
                .aria_selected(on)
                .flex_1()
                .min_w_0()
                .min_h(sp(44.))
                .px(sp(4.))
                .flex()
                .items_center()
                .justify_center()
                .gap(sp(8.))
                .rounded_t(px(shape::CONTROL_RADIUS))
                .text_size(sp(14.))
                .font_weight(if on {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::NORMAL
                })
                .text_color(color(if on { palette.text } else { palette.secondary }))
                .focus_visible(parts::focus_ring(&palette))
                .cursor_pointer()
                .hover(move |style| style.text_color(color(palette.text)))
                // Short of room the drawings go first, then the names, which
                // wrap between their words and never inside one
                // (`profile::tab_look`).
                .map(|tab_button| {
                    let drawn = |size| {
                        icon(tab_icon(tab), size).text_color(color(if on {
                            palette.text
                        } else {
                            palette.secondary
                        }))
                    };
                    match tab_look {
                        TabLook::DrawingsAndNames => tab_button
                            .child(drawn(15.))
                            .child(div().min_w_0().text_center().child(name)),
                        TabLook::Names => {
                            tab_button.child(div().min_w_0().text_center().child(name))
                        }
                        TabLook::Drawings => tab_button.tooltip(parts::tip(name)).child(drawn(20.)),
                    }
                })
                .on_click({
                    let page = shown.page.clone();
                    let shell = cx.entity().downgrade();
                    move |_, window, cx| {
                        let asked = page.update(cx, |page, cx| page.choose_tab(tab, window, cx));
                        shell
                            .update(cx, |shell, cx| {
                                if asked {
                                    shell.engine_asked(cx);
                                }
                                shell.tell_the_band_about_the_page(cx);
                            })
                            .ok();
                    }
                })
        }))
        .child(
            div()
                .absolute()
                .bottom(px(-1.))
                .left(relative(under / count))
                .w(relative(1.0 / count))
                .h(px(2.))
                .bg(color(palette.underline)),
        );

    let moved = look.moved(motion::ENTER, 8.0, 1.0);
    let switched = showing_from.map_or(1.0, |(_, since)| eased(since, moved.lasts, window));
    div()
        .w_full()
        .flex()
        .flex_col()
        .gap(sp(14.))
        .child(tabs)
        .child(
            div()
                .w_full()
                .relative()
                .top(px(moved.travels * (1.0 - switched)))
                .opacity(switched)
                .child(tab_content(shown, showing, columns, look, window, cx)),
        )
}

/// What the chosen tab holds, or why it holds nothing yet.
fn tab_content(
    shown: &Shown,
    showing: Showing,
    columns: usize,
    look: &Look,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let visible = shown.profile.as_ref().and_then(|profile| profile.visible);
    let kept = shown.kept.as_ref().filter(|kept| !kept.tiles.is_empty());
    let further = &shown.further;
    let mut posts = |tiles: &Tiles, kept: bool, window: &mut Window| {
        let end = profile::ending(&profile::TabEnd {
            kept,
            more: tiles.more,
            next: tiles.next.is_some(),
            pages: further.pages(),
            pending: further.reading.is_some(),
            resting_until: further.resting_until,
            // The engine's clock, not the words' (`ui::now`): its rest
            // ends on it, as does the wait for the next page.
            now: snob_core::clock::now(),
            failed: further.failed.is_some(),
        });
        let since = Since {
            shown: shown.shown_since,
            came: if kept { &[] } else { &further.came },
        };
        let ending = ending(shown, end, tiles, look, window, cx);
        let spots = spots(shown, tiles, cx);
        match showing {
            Showing::Grid => grid(
                shown,
                tiles,
                &spots,
                (&since, columns),
                ending,
                look,
                window,
                cx,
            ),
            Showing::List => list(shown, tiles, &spots, &since, ending, look, window, cx),
        }
    };
    // What could not be read is said above what the cache kept of it.
    let mut failed = |said: AnyElement, window: &mut Window| match kept {
        Some(kept) => div()
            .w_full()
            .flex()
            .flex_col()
            .child(said)
            .child(posts(kept, true, window))
            .into_any_element(),
        None => said,
    };
    match (visible, &shown.read, &shown.failed) {
        (_, _, Some(_)) if shown.profile.is_none() => div().into_any_element(),
        (Some(false), _, _) => status(
            "profile-hidden",
            look.tr("profile-private"),
            Some(look.tr("profile-private-note")),
            look,
        ),
        // What the cache kept, while the tab is read again.
        (None, _, _) | (_, None | Some(TabRead::Reading), _) if let Some(kept) = kept => {
            posts(kept, true, window)
        }
        (None, _, _) | (_, None | Some(TabRead::Reading), _) => div()
            .id("profile-reading")
            .test_support()
            .role(Role::Status)
            .aria_label(look.tr("profile-reading"))
            .w_full()
            .flex()
            .justify_center()
            .pt(sp(STATUS_PAD))
            .child(parts::ring(26., look, window))
            .into_any_element(),
        (_, Some(TabRead::Failed(Unread::Failed(_))), _) => failed(
            status(
                "profile-tab-failed",
                look.tr("profile-posts-failed"),
                None,
                look,
            ),
            window,
        ),
        (_, Some(TabRead::Failed(why)), _) => failed(
            status("profile-tab-failed", unread_words(why, look), None, look),
            window,
        ),
        (_, Some(TabRead::Read(tiles)), _) if tiles.tiles.is_empty() => status(
            "profile-empty",
            look.tr(match shown.tab {
                Tab::Posts => "profile-no-posts",
                Tab::Reels => "profile-no-reels",
                Tab::Reposts => "profile-no-reposts",
                Tab::Tagged => "profile-no-tagged",
            }),
            None,
            look,
        ),
        (_, Some(TabRead::Read(tiles)), _) => posts(tiles, false, window),
    }
}

/// A sentence in the middle of where posts would be, and a quieter one
/// under it.
fn status(id: &'static str, said: String, note: Option<String>, look: &Look) -> AnyElement {
    let palette = look.palette;
    let whole = match &note {
        Some(note) => format!("{said} {note}"),
        None => said.clone(),
    };
    div()
        .id(id)
        .test_support()
        .role(Role::Status)
        .aria_label(whole)
        .w_full()
        .flex()
        .flex_col()
        .items_center()
        .gap(sp(6.))
        .pt(sp(STATUS_PAD))
        .text_center()
        .child(
            div()
                .font_weight(FontWeight::MEDIUM)
                .text_size(sp(16.))
                .text_color(color(palette.text))
                .child(said),
        )
        .children(note.map(|note| {
            div()
                .max_w(sp(420.))
                .text_size(sp(14.))
                .line_height(sp(20.))
                .text_color(color(palette.secondary))
                .child(note)
        }))
        .into_any_element()
}

/// Since when the posts of a tab come in: the first page since the posts
/// were shown, and each page past it since it came.
struct Since<'a> {
    shown: Instant,
    came: &'a [(usize, Instant)],
}

impl Since<'_> {
    /// Since when the post at `at` comes in, and how many come before it
    /// from then: a page that came after the posts were shown comes in from
    /// its first post, as the first page did.
    fn of(&self, at: usize) -> (usize, Instant) {
        match self.came.iter().rev().find(|(from, _)| *from <= at) {
            Some((from, came)) if *came > self.shown => (at - from, *came),
            _ => (at, self.shown),
        }
    }
}

/// How far the tile at `at` has come in, `since` the posts were shown: one
/// after the other, quickly.
fn tile_in(at: usize, since: Instant, look: &Look, window: &mut Window) -> f32 {
    let delay = (TILE_STAGGER * at as u32).min(TILE_STAGGER_MOST);
    let starts = since + delay;
    if Instant::now() < starts {
        crate::ui::frames::ask(window);
        return 0.0;
    }
    eased(starts, look.moved(motion::ENTER, 0.0, 1.0).lasts, window)
}

/// What a post is, in words.
fn kind_words(kind: TileKind, look: &Look) -> String {
    match kind {
        TileKind::Photo => look.tr("profile-photo"),
        TileKind::Video => look.tr("profile-video"),
        TileKind::Reel => look.tr("profile-reel"),
        TileKind::Carousel(count) => {
            look.tr_with("profile-carousel", &[("count", &count.to_string())])
        }
    }
}

/// Each count a post shows, in words, in the order they are drawn.
fn counts(over: Over, look: &Look) -> Vec<String> {
    [
        ("profile-likes", over.likes),
        ("profile-comments", over.comments),
        ("profile-plays", over.plays),
    ]
    .into_iter()
    .filter_map(|(id, count)| count.map(|count| counted(id, count, look)))
    .collect()
}

/// `count` in the words of `id`, its digits grouped as the language groups
/// them: a tile's counts and the post viewer's say each the same way.
pub(crate) fn counted(id: &'static str, count: u64, look: &Look) -> String {
    look.tr_count(
        id,
        count,
        &[("count", &grouped(count, look.texts.language()))],
    )
}

/// What a post is called, for whoever does not see its picture: what it
/// is, whose, the counts it shows over it on `tab`, which nobody has to
/// hover to hear, and its caption.
fn tile_label(tile: &Tile, tab: Tab, look: &Look) -> String {
    let mut label = kind_words(tile.kind, look);
    if tile.pinned {
        label = format!("{label}, {}", look.tr("profile-pinned"));
    }
    if tile.ai_label.is_some() {
        label = format!("{label}, {}", look.tr("profile-ai-label"));
    }
    if let Some(owner) = &tile.owner {
        label = format!("{label}, @{owner}");
    }
    for count in counts(profile::over(tile, tab), look) {
        label = format!("{label}, {count}");
    }
    match &tile.caption {
        Some(caption) if !caption.trim().is_empty() => format!("{label}: {caption}"),
        _ => label,
    }
}

/// The drawing that marks what a post is, over its corner.
fn kind_icon(kind: TileKind) -> Option<&'static str> {
    match kind {
        TileKind::Photo => None,
        TileKind::Video | TileKind::Reel => Some(assets::VIDEO),
        TileKind::Carousel(_) => Some(assets::CAROUSEL),
    }
}

/// A post's small picture filling its place, `shape` wide for its height,
/// or its kind's drawing while there is none. The picture lights the band
/// as it goes under it, as much as the post is `here`.
fn thumb(
    tile: &Tile,
    at: usize,
    shape: f32,
    here: f32,
    glow: &Glow,
    look: &Look,
) -> impl IntoElement {
    let palette = look.palette;
    let drawing = kind_icon(tile.kind).unwrap_or(assets::PHOTO);
    let empty = move || {
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .child(icon(drawing, 22.).text_color(color_at(palette.secondary, 0.7)))
    };
    let square = div()
        .id(("profile-thumb", at))
        .test_support()
        .size_full()
        .overflow_hidden()
        .rounded(px(4.))
        .bg(color_at(palette.text, 0.06))
        .child(match &tile.thumb {
            // As its place is: an image given no proportions takes its own,
            // and a reel's would run out of a square.
            Some(path) => img(path.clone())
                .size_full()
                .aspect_ratio(shape)
                .object_fit(ObjectFit::Cover)
                .with_fallback(move || empty().into_any_element())
                .id(("profile-thumb-picture", at))
                .test_support()
                .into_any_element(),
            None => empty().into_any_element(),
        });
    match &tile.thumb {
        Some(path) => glow.under(
            square,
            Key::post(path, at),
            Picture::File(path.clone()),
            Fit::Cover,
            here,
        ),
        None => square,
    }
}

/// What the page keeps of a post of the tab shown: what opens it, where
/// it was drawn, since when it shows its counts, and its picture blurred.
struct Spot {
    focus: FocusHandle,
    drawn: Rc<Cell<Bounds<Pixels>>>,
    over_since: Option<Instant>,
    blur: Option<Arc<RenderImage>>,
}

/// Each post of `tiles`' spot, in their order.
fn spots(shown: &Shown, tiles: &Tiles, cx: &App) -> Vec<Spot> {
    let page = shown.page.read(cx);
    tiles
        .tiles
        .iter()
        .map(|tile| Spot {
            focus: page.tile_button(shown.tab, &tile.code, cx),
            drawn: page.tile_drawn(shown.tab, &tile.code),
            over_since: page.over_since(shown.tab, &tile.code),
            blur: tile.thumb.as_deref().and_then(|thumb| page.blur_of(thumb)),
        })
        .collect()
}

/// What opens the post at `at` of `tab`: a press, Enter or Space, and
/// nothing under it. It holds the focus the page keeps for the post, where
/// focus goes back as what it opened closes.
fn tile_button(
    tile: &Tile,
    tab: Tab,
    at: usize,
    spot: &Spot,
    look: &Look,
    cx: &mut Context<Shell>,
) -> Button {
    Button::new(("profile-tile", at))
        .accessibility_label(tile_label(tile, tab, look))
        .track_focus(&spot.focus)
        .p(px(0.))
        .relative()
        .focus_visible(parts::focus_ring(&look.palette))
        .cursor_pointer()
        .on_click(cx.listener(move |shell, _, window, cx| {
            cx.stop_propagation();
            shell.open_the_post(tab, at, window, cx);
        }))
}

/// What a post of the grid shows over it, `shown` of the way in: its
/// picture blurred once it is, under a veil, and in its middle the counts
/// its tile holds (`state::profile::over`). Its words are the tile's name
/// already, so a screen reader is told nothing more.
fn tile_over(
    over: Over,
    at: usize,
    shown: f32,
    blur: Option<Arc<RenderImage>>,
    look: &Look,
) -> impl IntoElement {
    let language = look.texts.language();
    let veil = if look.translucent() {
        VEIL
    } else {
        VEIL_OPAQUE
    };
    let count = |id: &'static str, drawing: &'static str, count: u64| {
        div()
            .id((id, at))
            .test_support()
            .flex()
            .items_center()
            .gap(sp(6.))
            .child(icon(drawing, 18.).text_color(color(INK)))
            .child(grouped(count, language))
    };
    div()
        .id(("profile-tile-over", at))
        .test_support()
        .absolute()
        .inset_0()
        .rounded(px(4.))
        .overflow_hidden()
        .opacity(shown)
        .children(blur.map(|blur| {
            img(blur)
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .object_fit(ObjectFit::Cover)
                .id(("profile-tile-blur", at))
                .test_support()
        }))
        .child(div().absolute().inset_0().bg(color_at(SHADE, veil)))
        .child(
            div()
                .absolute()
                .inset_0()
                .p(sp(8.))
                .flex()
                .flex_wrap()
                .items_center()
                .content_center()
                .justify_center()
                .gap_x(sp(18.))
                .gap_y(sp(6.))
                .text_size(sp(15.))
                .font_weight(FontWeight::BOLD)
                .text_color(color(INK))
                .children(
                    over.likes
                        .map(|likes| count("profile-tile-likes", assets::HEART_FILLED, likes)),
                )
                .children(
                    over.comments
                        .map(|comments| count("profile-tile-comments", assets::COMMENT, comments)),
                )
                .children(
                    over.plays
                        .map(|plays| count("profile-tile-plays", assets::PLAY, plays)),
                ),
        )
}

/// The tiles of the tab shown and what is said under them, kept apart from
/// another tab's: what the pointer was over there is not over here.
fn tab_tiles(tab: Tab) -> gpui_kit::Stateful<Div> {
    let index = Tab::ALL.iter().position(|each| *each == tab).unwrap_or(0);
    div().id(("profile-tab-tiles", index)).w_full()
}

/// The posts of a tab as a grid, square or upright as the tab has them
/// (`Tab::tile_shape`), and what is said under them. Each opens its post;
/// the pointer over one, or keyboard focus on it, shows its counts over its
/// picture blurred, and asks nothing.
#[expect(
    clippy::too_many_arguments,
    reason = "the page, the posts, how they come in, and the view"
)]
fn grid(
    shown: &Shown,
    tiles: &Tiles,
    spots: &[Spot],
    (since, columns): (&Since<'_>, usize),
    ending: Option<AnyElement>,
    look: &Look,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let palette = look.palette;
    let moved = look.moved(motion::ENTER, 10.0, 0.96);
    let share = 1.0 / columns.max(1) as f32;
    let tab = shown.tab;
    let shape = tab.tile_shape();
    let fades = if look.settings.reduce_motion {
        Duration::ZERO
    } else {
        motion::INTERACTION
    };
    let items: Vec<AnyElement> = tiles
        .tiles
        .iter()
        .zip(spots)
        .enumerate()
        .map(|(at, (tile, spot))| {
            let (after, since) = since.of(at);
            let here = tile_in(after, since, look, window);
            let badge = kind_icon(tile.kind).map(|drawing| {
                div()
                    .absolute()
                    .top(px(8.))
                    .right(px(8.))
                    .p(px(3.))
                    .rounded_full()
                    .bg(color_at(palette.text, 0.55))
                    .child(icon(drawing, 12.).text_color(color(palette.panel)))
            });
            let over = spot.over_since.map(|since| {
                tile_over(
                    profile::over(tile, tab),
                    at,
                    eased(since, fades, window),
                    spot.blur.clone(),
                    look,
                )
            });
            let hover = {
                let page = shown.page.clone();
                let (code, thumb) = (tile.code.clone(), tile.thumb.clone());
                move |hovered: &bool, window: &mut Window, cx: &mut App| {
                    page.update(cx, |page, cx| {
                        page.hover_a_tile(tab, &code, thumb.clone(), *hovered, window, cx);
                    });
                }
            };
            let drawn = spot.drawn.clone();
            div()
                .w(relative(share))
                .p(px(2.))
                .relative()
                .top(px(moved.travels * (1.0 - here)))
                .opacity(here)
                .child(
                    tile_button(tile, tab, at, spot, look, cx)
                        .w_full()
                        .aspect_ratio(shape)
                        .rounded(px(4.))
                        .on_hover(hover)
                        .on_prepaint(move |bounds, _, _| drawn.set(bounds))
                        .child(thumb(tile, at, shape, here, &shown.glow, look))
                        .children(over)
                        .children(badge),
                )
                .into_any_element()
        })
        .collect();
    div()
        .id("profile-grid-posts")
        .test_support()
        .w_full()
        .child(
            tab_tiles(tab)
                .flex()
                .flex_wrap()
                .children(items)
                .children(ending),
        )
        .into_any_element()
}

/// The posts of a tab as a list: the small picture, the caption, and when
/// it was posted and the counts it shows; and what is said under them.
/// Each opens its post.
#[expect(
    clippy::too_many_arguments,
    reason = "the page, the posts, how they come in, and the view"
)]
fn list(
    shown: &Shown,
    tiles: &Tiles,
    spots: &[Spot],
    since: &Since<'_>,
    ending: Option<AnyElement>,
    look: &Look,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let palette = look.palette;
    let moved = look.moved(motion::ENTER, 8.0, 1.0);
    let tab = shown.tab;
    let items: Vec<AnyElement> = tiles
        .tiles
        .iter()
        .zip(spots)
        .enumerate()
        .map(|(at, (tile, spot))| {
            let (after, since) = since.of(at);
            let here = tile_in(after, since, look, window);
            let mut meta = Vec::new();
            if let Some(owner) = &tile.owner {
                meta.push(format!("@{owner}"));
            }
            if let Some(taken) = tile.taken_at {
                meta.push(day(taken));
            }
            meta.extend(counts(profile::over(tile, tab), look));
            let caption = tile
                .caption
                .clone()
                .filter(|caption| !caption.trim().is_empty())
                .unwrap_or_else(|| look.tr("profile-no-caption"));
            let drawn = spot.drawn.clone();
            tile_button(tile, tab, at, spot, look, cx)
                .w_full()
                .justify_start()
                .gap(sp(14.))
                .py(sp(10.))
                .border_b_1()
                .border_color(color(palette.line))
                .left(px(moved.travels * (1.0 - here)))
                .opacity(here)
                .child(
                    div()
                        .flex_none()
                        .size(sp(64.))
                        .relative()
                        .on_prepaint(move |bounds, _, _| drawn.set(bounds))
                        .child(thumb(tile, at, 1.0, here, &shown.glow, look)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap(sp(4.))
                        // A button's line is as tall as its text: the
                        // words keep the page's.
                        .line_height(gpui_kit::phi())
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(sp(6.))
                                .text_size(sp(12.))
                                .text_color(color(palette.secondary))
                                .children(kind_icon(tile.kind).map(|drawing| {
                                    icon(drawing, 12.).text_color(color(palette.secondary))
                                }))
                                .child(kind_words(tile.kind, look))
                                .when(tile.pinned, |row| {
                                    row.child("\u{b7}").child(look.tr("profile-pinned"))
                                })
                                .when(tile.ai_label.is_some(), |row| {
                                    row.child("\u{b7}").child(look.tr("profile-ai-label"))
                                }),
                        )
                        .child(
                            div()
                                .text_size(sp(14.))
                                .line_height(sp(20.))
                                .text_color(color(palette.text))
                                .line_clamp(2)
                                .child(caption),
                        )
                        .child(
                            div()
                                .text_size(sp(12.))
                                .text_color(color(palette.secondary))
                                .truncate()
                                .child(meta.join(" \u{b7} ")),
                        ),
                )
                .into_any_element()
        })
        .collect();
    div()
        .id("profile-list-posts")
        .test_support()
        .w_full()
        .child(
            tab_tiles(tab)
                .flex()
                .flex_col()
                .children(items)
                .children(ending),
        )
        .into_any_element()
}

/// A post's date, in the person's time.
fn day(at: snob_core::Epoch) -> String {
    crate::ui::now::on_the_clock(at)
        .strftime("%Y-%m-%d")
        .to_string()
}

/// What is said under a tab's posts (`profile::ending`): that only the
/// first page is shown, that the next is read or until when the engine
/// rests before it, that it failed with a button to ask again, or the end.
fn ending(
    shown: &Shown,
    end: Ending,
    tiles: &Tiles,
    look: &Look,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Option<AnyElement> {
    let palette = look.palette;
    let line = |id: &'static str, said: String| {
        div()
            .w_full()
            .pt(sp(18.))
            .text_center()
            .text_size(sp(13.))
            .text_color(color(palette.secondary))
            .child(parts::said(id, said))
            .into_any_element()
    };
    // How the tab reads on is a status, told as it changes.
    let status = |id: &'static str, said: String| {
        div()
            .id(id)
            .test_support()
            .role(Role::Status)
            .aria_label(said.clone())
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .gap(sp(10.))
            .pt(sp(18.))
            .text_center()
            .text_size(sp(13.))
            .text_color(color(palette.secondary))
            .child(said)
    };
    Some(match end {
        Ending::Nothing => return None,
        Ending::FirstPage => line(
            "profile-more",
            look.tr_with(
                "profile-first-page",
                &[("count", &tiles.tiles.len().to_string())],
            ),
        ),
        Ending::Reading => div()
            .id("profile-reading-more")
            .test_support()
            .role(Role::Status)
            .aria_label(look.tr("profile-reading-more"))
            .w_full()
            .flex()
            .justify_center()
            .pt(sp(18.))
            .child(parts::ring(22., look, window))
            .into_any_element(),
        // Words that stay still, so the app may rest through a rest.
        Ending::Resting(until) => status(
            "profile-resting",
            look.tr_with(
                "profile-resting",
                &[("time", &super::words::clock_words(until, look))],
            ),
        )
        .into_any_element(),
        Ending::Failed => {
            let said = match shown.further.failed.as_ref() {
                Some(Unread::Failed(_)) | None => look.tr("profile-more-failed"),
                Some(why) => unread_words(why, look),
            };
            status("profile-more-failed", said)
                .child(
                    parts::small_button(
                        "profile-more-again",
                        look.tr("profile-more-again"),
                        // It waits out a pause, or the network.
                        !shown.held_back,
                        look,
                    )
                    .on_click({
                        let page = shown.page.clone();
                        let shell = cx.entity().downgrade();
                        move |_, _, cx| {
                            let held_back = shell
                                .read_with(cx, |shell, _| shell.reads_held_back())
                                .unwrap_or(false);
                            page.update(cx, |page, cx| page.read_more_again(held_back, cx));
                        }
                    }),
                )
                .into_any_element()
        }
        Ending::MostPages => status(
            "profile-most-pages",
            look.tr_with(
                "profile-most-pages",
                &[(
                    "count",
                    &snob_engine::actions::posts::MOST_PAGES.to_string(),
                )],
            ),
        )
        .into_any_element(),
        Ending::Everything => {
            status("profile-all-read", look.tr("profile-all-read")).into_any_element()
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::Settings;

    #[test]
    fn a_count_sets_its_thousands_apart_as_its_language_writes_them() {
        assert_eq!(grouped(999, "en"), "999");
        assert_eq!(grouped(1_234, "en"), "1,234");
        assert_eq!(grouped(1_234_567, "en"), "1,234,567");
        assert_eq!(grouped(9_999, "es"), "9999");
        assert_eq!(grouped(12_345, "es"), "12.345");
        assert_eq!(grouped(0, "es"), "0");
    }

    #[test]
    fn every_reason_a_profile_was_not_read_is_said_in_words() {
        let look = Look::of(Settings::default(), false);
        for why in [
            Unread::Hidden,
            Unread::Paused(None),
            Unread::Paused(Some(snob_core::Epoch::new(1_800_000_000))),
            Unread::NoSession,
            Unread::Nobody,
            Unread::BlocksYou,
            Unread::Elsewhere,
            Unread::Failed("error".into()),
        ] {
            let said = unread_words(&why, &look);
            assert!(said.ends_with('.'), "{why:?}: {said}");
            assert!(!said.starts_with("profile-"), "{why:?} has no words");
        }
    }

    /// GPUI refuses a second tip on one control in a debug build (the
    /// assertion in gpui's `div.rs`): a button of the page that refuses one
    /// has its own. Each refusal prints its panic message.
    #[cfg(debug_assertions)]
    #[test]
    fn every_button_of_the_page_that_shows_no_words_has_its_tip() {
        let look = Look::of(Settings::default(), false);
        let has_a_tip = |button: Button| {
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
                drop(button.tooltip(parts::tip("another")));
            }))
            .is_err()
        };
        let me = Named {
            pk: 42.into(),
            username: Some("me".into()),
        };
        for (what, button) in [
            ("grid", showing_segment(Showing::Grid, true, &look)),
            ("list", showing_segment(Showing::List, false, &look)),
            ("layout", layout_button(true, &look)),
            ("the other layout", layout_button(false, &look)),
            ("options", options_button(true, &look)),
            ("username", username_button(&me, true, 17., &look)),
        ] {
            assert!(has_a_tip(button), "{what} has no tip");
        }
    }

    #[test]
    fn a_post_is_named_by_its_kind_its_owner_and_its_caption() {
        let look = Look::of(Settings::default(), false);
        let tile = Tile {
            code: "C".into(),
            kind: TileKind::Carousel(3),
            thumb: None,
            caption: Some("at the sea".into()),
            owner: Some("user1".into()),
            taken_at: None,
            likes: None,
            comments: None,
            plays: None,
            pinned: true,
            ai_label: None,
        };
        assert_eq!(
            tile_label(&tile, Tab::Posts, &look),
            "Carousel of 3, pinned, @user1: at the sea"
        );
        let labeled = Tile {
            ai_label: Some("AI_CREATED".into()),
            pinned: false,
            ..tile
        };
        assert_eq!(
            tile_label(&labeled, Tab::Posts, &look),
            "Carousel of 3, AI info, @user1: at the sea"
        );
    }

    #[test]
    fn a_post_s_name_says_the_counts_it_shows_over_it_without_hovering() {
        let look = Look::of(Settings::default(), false);
        let reel = Tile {
            code: "C".into(),
            kind: TileKind::Reel,
            thumb: None,
            caption: None,
            owner: None,
            taken_at: None,
            likes: Some(1_234),
            comments: Some(1),
            plays: Some(56_789),
            pinned: false,
            ai_label: None,
        };
        assert_eq!(
            tile_label(&reel, Tab::Reels, &look),
            "Reel, 1,234 likes, 1 comment, 56,789 plays"
        );
        assert_eq!(
            tile_label(&reel, Tab::Posts, &look),
            "Reel, 1,234 likes, 1 comment",
            "plays on the reels tab alone"
        );
        let hidden = Tile {
            likes: None,
            ..reel
        };
        assert_eq!(
            tile_label(&hidden, Tab::Reels, &look),
            "Reel, 1 comment, 56,789 plays",
            "hidden likes are left out"
        );
    }
}

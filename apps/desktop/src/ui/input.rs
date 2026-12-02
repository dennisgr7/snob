//! How the person last acted on the window: a press of the pointer, a key,
//! the wheel, the palette or the account's menu, kept as the window's
//! root hears it (`ui::frame`) for the control it reaches to be recorded
//! with (`snob_core::telemetry::How`). **What was pressed or typed is not
//! kept**, only which of those it was.
//!
//! [`act!`] is the one place a control's press is logged and recorded: its
//! `action` line, the same tokens as ever, and `Event::Action`.

use gpui_kit::prelude::*;
use gpui_kit::{App, DispatchPhase, Global, MouseDownEvent, canvas, div};
use snob_core::telemetry::How;

/// How the person last acted.
struct Last(How);

impl Global for Last {}

/// How the person last acted on the window; `Unknown` before anything.
pub fn how(cx: &App) -> How {
    cx.try_global::<Last>().map_or(How::Unknown, |last| last.0)
}

/// From now on the person acts by `how`.
pub fn acted_by(how: How, cx: &mut App) {
    cx.set_global(Last(how));
}

/// What hears a press of the pointer over the element it is put in, drawn
/// before what it holds so it hears first, as `pointer`; `anywhere` hears
/// one wherever it is. **A window-wide listener**: a control that takes the
/// press keeps it from what is behind it. Keys are heard by the window's
/// keystrokes ([`keys`]) and by what has a key context of its own.
pub fn heard(pointer: How, anywhere: bool) -> gpui_kit::Div {
    div().absolute().inset_0().child(
        canvas(
            |_, _, _| {},
            move |bounds, (), window, _| {
                window.on_mouse_event(move |event: &MouseDownEvent, phase, _, cx| {
                    if phase == DispatchPhase::Capture
                        && (anywhere || bounds.contains(&event.position))
                    {
                        acted_by(pointer, cx);
                    }
                });
            },
        )
        .size_full(),
    )
}

/// Hears every key typed in any window, before it does anything: the person
/// acts by keys.
pub fn keys(cx: &mut App) -> gpui_kit::Subscription {
    cx.intercept_keystrokes(|_, _, cx| acted_by(How::Key, cx))
}

/// Logs a control's press as its `action` line, with what else the line
/// says, and records it with how the person acted:
/// `act!(cx, backend, AppAction::Go)` or
/// `act!(cx, backend, AppAction::ChooseSet, set = set.as_str())`.
macro_rules! act {
    ($cx:expr, $backend:expr, $action:expr $(, $($field:tt)+)?) => {{
        let action: snob_core::telemetry::AppAction = $action;
        tracing::info!(action = action.as_str(), $($($field)+,)? "action");
        let how = $crate::ui::input::how($cx);
        $backend.record(snob_core::telemetry::Event::Action { action, how });
    }};
}

pub(crate) use act;

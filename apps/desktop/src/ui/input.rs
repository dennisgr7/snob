use gpui_kit::prelude::*;
use gpui_kit::{App, DispatchPhase, Global, MouseDownEvent, canvas, div};
use snob_core::telemetry::How;

struct Last(How);

impl Global for Last {}

pub fn how(cx: &App) -> How {
    cx.try_global::<Last>().map_or(How::Unknown, |last| last.0)
}

pub fn acted_by(how: How, cx: &mut App) {
    cx.set_global(Last(how));
}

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

pub fn keys(cx: &mut App) -> gpui_kit::Subscription {
    cx.intercept_keystrokes(|_, _, cx| acted_by(How::Key, cx))
}

macro_rules! act {
    ($cx:expr, $backend:expr, $action:expr $(, $($field:tt)+)?) => {{
        let action: snob_core::telemetry::AppAction = $action;
        tracing::info!(action = action.as_str(), $($($field)+,)? "action");
        let how = $crate::ui::input::how($cx);
        $backend.record(snob_core::telemetry::Event::Action { action, how });
    }};
}

pub(crate) use act;

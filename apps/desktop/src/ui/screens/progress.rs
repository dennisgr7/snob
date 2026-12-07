//! How far a first way in has come (`state::flow::onboarding`): its steps as
//! round marks joined by a line, the one it is on named under them. **One
//! progress bar to a screen reader**, its value the same words: no heading,
//! nothing to press.

use gpui_kit::base::TestSupportExt as _;
use gpui_kit::prelude::*;
use gpui_kit::{FontWeight, Role, div, px};

use crate::state::flow::{Progress, Step};
use crate::theme::tokens::shape;
use crate::ui::assets;
use crate::ui::look::{Look, color, sp};
use crate::ui::parts::icon;

/// The widest the bar is drawn.
const WIDE: f32 = 300.;

/// A step's mark: no target, so under the 24 of one, and three of them with
/// their lines fit in [`WIDE`].
const MARK: f32 = 22.;

/// Where the way in stands, in words: "Step 2 of 3: Sign in".
pub fn named(progress: Progress, look: &Look) -> String {
    let name = look.tr(match progress.step {
        Step::Choose => "onboarding-step-choose",
        Step::SignIn => "onboarding-step-sign-in",
        Step::Notice => "onboarding-step-notice",
    });
    look.tr_with(
        "onboarding-step",
        &[
            ("at", &progress.at.to_string()),
            ("of", &progress.of.to_string()),
            ("name", &name),
        ],
    )
}

/// The steps' bar, at most [`WIDE`] wide.
pub fn bar(progress: Progress, look: &Look) -> impl IntoElement + use<> {
    let palette = look.palette;
    let mut track = div().w_full().flex().items_center();
    for n in 1..=progress.of {
        if n > 1 {
            let walked = n - 1 <= progress.done;
            track = track.child(div().flex_1().h(px(2.)).rounded_full().bg(color(if walked {
                palette.accent
            } else {
                palette.line
            })));
        }
        let mark = div()
            .flex_none()
            .size(sp(MARK))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .text_size(sp(shape::MIN_TEXT));
        track = track.child(if n <= progress.done {
            mark.bg(color(palette.accent))
                .child(icon(assets::CHECK, 12.).text_color(color(palette.on_accent)))
        } else if n == progress.at {
            mark.border_2()
                .border_color(color(palette.accent))
                .font_weight(FontWeight::MEDIUM)
                .text_color(color(palette.text))
                .child(n.to_string())
        } else {
            mark.border_1()
                .border_color(color(palette.control_line))
                .text_color(color(palette.secondary))
                .child(n.to_string())
        });
    }
    let said = named(progress, look);
    div()
        .id("onboarding-progress")
        .test_support()
        .role(Role::ProgressIndicator)
        .aria_label(look.tr("onboarding-progress"))
        .aria_value(said.clone())
        .aria_min_numeric_value(0.0)
        .aria_max_numeric_value(f64::from(progress.of))
        .aria_numeric_value(f64::from(progress.done))
        .w_full()
        .max_w(sp(WIDE))
        .flex()
        .flex_col()
        .items_center()
        .gap(sp(8.))
        .child(track)
        .child(
            div()
                .w_full()
                .text_center()
                .text_size(sp(13.))
                .text_color(color(look.palette.secondary))
                .child(said),
        )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::prefs::{Appearance, ThemeChoice};
    use crate::system::Settings;

    #[test]
    fn the_steps_are_said_in_words_in_both_languages() {
        let english = Look::of(Settings::default(), false);
        let signing_in = Progress {
            step: Step::SignIn,
            at: 2,
            of: 3,
            done: 1,
        };
        assert_eq!(named(signing_in, &english), "Step 2 of 3: Sign in");

        let spanish = Look::chosen(
            Settings::default(),
            Appearance {
                theme: ThemeChoice::System,
                language: Some("es".into()),
            },
            false,
        );
        let notice = Progress {
            step: Step::Notice,
            at: 3,
            of: 3,
            done: 2,
        };
        assert_eq!(named(notice, &spanish), "Paso 3 de 3: Leer el aviso"); // i18n-allow
    }
}

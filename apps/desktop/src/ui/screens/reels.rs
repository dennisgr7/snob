//! The reels section: its title alone until the viewer lands.

use gpui_kit::{AnyElement, Context, IntoElement as _};

use super::home::page;
use crate::state::flow::Place;
use crate::ui::look::Look;
use crate::ui::shell::{Phase, Shell};

pub fn render(shell: &mut Shell, phase: Phase, cx: &mut Context<Shell>) -> AnyElement {
    let look = Look::now(cx).clone();
    let title = super::section_title(Place::Reels, &look);
    page(shell, title, phase, &look).into_any_element()
}

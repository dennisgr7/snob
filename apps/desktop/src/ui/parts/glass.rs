//! The glass what floats over the screen is drawn on (`tokens::Glass`):
//! frosted where the frame is translucent, the panel's own where it is
//! opaque (`Look::translucent`: more contrast, less transparency, the
//! battery saver). **One surface for a dialog, a menu, the palette, a list
//! of choices and a tip**, so none of them has a color of its own.
//!
//! GPUI blurs nothing behind an element, so the glass does not let what is
//! under it through: its fill is dense enough that nothing sharp reads
//! through it. What a dialog's or the palette's shows of the screen is the
//! light of the pictures under it, blurred, as the band shows those under
//! it ([`layer`], `ui::glow::frost`), and it is lit a little more at its
//! top ([`sheen`]). A menu, a list or a tip is small and brief, and lies
//! over what opened it: the same fill, no frost and no sheen.
//!
//! **The fill itself is one color**: GPUI dithers a gradient's alpha by
//! three levels of 255, which over the words under the glass let them show
//! through at twice what its alpha does. The sheen is a gradient laid over
//! the fill, whose dither only moves it between two near colors.

use gpui_kit::base::ElementExt as _;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::*;
use gpui_kit::{BoxShadow, Div, Hsla, div, linear_color_stop, linear_gradient, point, px};

use crate::theme::tokens::{self, Glass, shape};
use crate::ui::arrive::Arrival;
use crate::ui::lively::Lively;
use crate::ui::look::{Look, color, color_at};

/// The glass of the look in use.
pub fn of(look: &Look) -> Glass {
    if look.translucent() {
        Glass::of(look.scheme)
    } else {
        Glass::opaque(&look.palette)
    }
}

fn shadow(color: Hsla, y: f32, blur: f32, spread: f32) -> BoxShadow {
    BoxShadow {
        color,
        offset: point(px(0.), px(y)),
        blur_radius: px(blur),
        spread_radius: px(spread),
        inset: false,
    }
}

/// Its shadows, far then near, and its hairline of light.
pub fn shadows(g: &Glass) -> Vec<BoxShadow> {
    use tokens::glass::*;
    let (far, near) = (
        color_at(g.shade, g.far_alpha),
        color_at(g.shade, g.near_alpha),
    );
    let mut drawn = if g.alpha >= 1.0 {
        vec![
            shadow(far, OPAQUE_FAR_Y, OPAQUE_FAR_BLUR, OPAQUE_FAR_SPREAD),
            shadow(near, OPAQUE_NEAR_Y, OPAQUE_NEAR_BLUR, OPAQUE_NEAR_SPREAD),
        ]
    } else {
        vec![
            shadow(far, FAR_Y, FAR_BLUR, FAR_SPREAD),
            shadow(near, NEAR_Y, NEAR_BLUR, 0.0),
        ]
    };
    if g.light_alpha > 0.0 {
        drawn.push(BoxShadow {
            inset: true,
            ..shadow(color_at(g.light, g.light_alpha), LIGHT_Y, 0.0, 0.0)
        });
    }
    drawn
}

/// The light along the top of a dialog's glass, over its fill: the sheen
/// whole at its top, none at its foot. None where the glass is opaque.
pub fn sheen(g: &Glass) -> Option<Div> {
    (g.sheen != g.fill).then(|| {
        div()
            .absolute()
            .inset_0()
            .rounded(px(tokens::glass::RADIUS - 1.))
            .bg(linear_gradient(
                180.,
                linear_color_stop(color_at(g.sheen, 1.), 0.),
                linear_color_stop(color_at(g.sheen, 0.), 1.),
            ))
    })
}

/// `e` drawn on the glass with no veil under it, a menu's or a list's: its
/// fill, edge, corners, hairline and shadows, and the text's color. The
/// caller sets the size and the padding.
pub fn surface<E: Styled>(e: E, look: &Look) -> E {
    let g = of(look);
    e.bg(color_at(g.fill, g.bare_alpha))
        .border_1()
        .border_color(color_at(g.edge, g.edge_alpha))
        .rounded(px(tokens::glass::RADIUS))
        .text_color(color(look.palette.text))
        .shadow(shadows(&g))
}

/// The glass of a dialog or the palette alone, under what it holds: its
/// fill, its sheen, the frost of the pictures under it
/// (`ui::glow::frost`), then its hairline of light over them. Grown in from inside its place as it
/// arrives (`Arrival::grown`), so nothing it holds is laid out again, and
/// noted where it was drawn so it can leave a trace once the dialog is gone
/// (`arrive::noted`).
pub fn layer(key: &'static str, arrival: Arrival, look: &Look) -> Div {
    let grown = px(arrival.grown());
    let g = of(look);
    let (lit, under): (Vec<_>, Vec<_>) = shadows(&g).into_iter().partition(|shadow| shadow.inset);
    surface(div(), look)
        .bg(color_at(g.fill, g.alpha))
        .shadow(under)
        .absolute()
        .top(grown)
        .bottom(grown)
        .left(grown)
        .right(grown)
        .children(sheen(&g))
        .children(crate::ui::glow::frost(key, look, !arrival.arrived()))
        .when(!lit.is_empty(), |glass| {
            // Over the edge, as the glass's own would be.
            glass.child(
                div()
                    .absolute()
                    .top(px(-1.))
                    .bottom(px(-1.))
                    .left(px(-1.))
                    .right(px(-1.))
                    .rounded(px(tokens::glass::RADIUS))
                    .shadow(lit),
            )
        })
        .on_prepaint(move |bounds, window, _| {
            crate::ui::arrive::noted(key, bounds, g, window);
        })
}

/// The line between two parts of something on the glass: its own edge.
pub fn edge(look: &Look) -> Hsla {
    let g = of(look);
    color_at(g.edge, g.edge_alpha)
}

/// What a row chosen or under the pointer lays over the glass.
pub fn wash(look: &Look) -> Hsla {
    if look.translucent() {
        color_at(look.palette.text, of(look).wash)
    } else {
        color(look.palette.frame)
    }
}

/// What a control on the glass shows of the pointer: the text's color at
/// the glass's wash, or the frame's where the glass is the panel.
pub fn lively(look: &Look) -> Lively {
    if look.translucent() {
        Lively::tint(&look.palette, of(look).wash)
    } else {
        Lively::on_panel(&look.palette)
    }
}

/// A tip on the glass: smaller corners and shadow than a card's, since a
/// tip is not one.
pub fn tooltip(tip: Tooltip, look: &Look) -> Tooltip {
    let g = of(look);
    let mut drawn = vec![
        shadow(color_at(g.shade, g.far_alpha / 2.0), 6.0, 18.0, -4.0),
        shadow(
            color_at(g.shade, g.near_alpha),
            tokens::glass::NEAR_Y,
            tokens::glass::NEAR_BLUR,
            0.0,
        ),
    ];
    drawn.extend(shadows(&g).into_iter().filter(|shadow| shadow.inset));
    tip.bg(color_at(g.fill, g.bare_alpha))
        .border_color(color_at(g.edge, g.edge_alpha))
        .rounded(px(shape::CONTROL_RADIUS))
        .text_color(color(look.palette.text))
        .shadow(drawn)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::Settings;
    use crate::theme::tokens::{Palette, Scheme};

    #[test]
    fn the_glass_is_the_panel_where_the_frame_is_opaque() {
        let usual = Look::of(Settings::default(), false);
        assert_eq!(of(&usual), Glass::of(Scheme::Light));
        for settings in [
            Settings {
                more_contrast: true,
                ..Settings::default()
            },
            Settings {
                reduce_transparency: true,
                dark: true,
                ..Settings::default()
            },
        ] {
            let look = Look::of(settings, false);
            assert_eq!(of(&look), Glass::opaque(&look.palette));
            assert!(shadows(&of(&look)).iter().all(|shadow| !shadow.inset));
        }
        let dark = Look::of(
            Settings {
                dark: true,
                ..Settings::default()
            },
            false,
        );
        assert_eq!(of(&dark), Glass::of(Scheme::Dark));
        assert_ne!(of(&dark), Glass::opaque(&Palette::of(Scheme::Dark, false)));
        assert!(
            shadows(&of(&dark)).iter().any(|shadow| shadow.inset),
            "a hairline of light along its top"
        );
    }
}

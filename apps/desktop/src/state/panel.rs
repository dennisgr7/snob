//! How wide a panel at the right of a view is drawn, the automation
//! editor's panel of steps and a list's filters alike, and when a list's
//! filters are laid over its rows as a sheet instead: **a row is never
//! drawn under a docked panel**.

/// How wide a panel is at the default text size, and the most of its
/// view's width it takes.
pub const PANEL_WIDTH: f32 = 288.0;
pub const PANEL_SHARE: f32 = 0.4;

/// The narrowest a list is left beside a docked panel, at the default text
/// size.
pub const LIST_AT_LEAST: f32 = 360.0;

/// How wide the panel is drawn in a view `width` wide, its words `scale`
/// times their default size.
pub fn panel_width(width: f32, scale: f32) -> f32 {
    (PANEL_WIDTH * scale).min(width * PANEL_SHARE)
}

/// Whether a list's panel is docked beside its rows in a view `width` wide:
/// while the rows keep at least [`LIST_AT_LEAST`] at `scale`. Past it the
/// panel is a sheet over the rows.
pub fn docks(width: f32, scale: f32) -> bool {
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    width.is_finite() && width - panel_width(width, scale) >= LIST_AT_LEAST * scale
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_panel_takes_its_width_but_never_more_than_its_share_of_the_view() {
        assert_eq!(panel_width(1000.0, 1.0), PANEL_WIDTH);
        assert_eq!(panel_width(1000.0, 2.0), 400.0);
        assert_eq!(panel_width(500.0, 1.0), 200.0);
    }

    #[test]
    fn a_list_s_panel_docks_while_the_rows_keep_their_least_and_is_a_sheet_past_it() {
        assert!(docks(1000.0, 1.0));
        assert!(!docks(1000.0, 2.0), "twice the text in the usual window");
        // At 600 the panel takes its share, 240, and leaves the rows 360.
        assert!(docks(600.0, 1.0));
        assert!(!docks(590.0, 1.0));
        assert!(docks(LIST_AT_LEAST + PANEL_WIDTH, 1.0));
        assert!(!docks(f32::NAN, 1.0));
        assert!(
            docks(1000.0, f32::NAN),
            "an unknown scale is the default one"
        );
    }
}

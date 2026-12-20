pub const PANEL_WIDTH: f32 = 288.0;
pub const PANEL_SHARE: f32 = 0.4;

pub const LIST_AT_LEAST: f32 = 360.0;

pub fn panel_width(width: f32, scale: f32) -> f32 {
    (PANEL_WIDTH * scale).min(width * PANEL_SHARE)
}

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

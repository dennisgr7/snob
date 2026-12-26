pub const MAC: bool = cfg!(target_os = "macos");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scrolled {
    Moves,
    Zooms,
}

pub fn scrolled(mac: bool, command: bool) -> Scrolled {
    if mac && !command {
        Scrolled::Moves
    } else {
        Scrolled::Zooms
    }
}

pub fn drags(mac: bool, control: bool, command: bool) -> bool {
    control || (mac && command)
}

const PINCH_LEAST: f32 = 0.5;
const PINCH_MOST: f32 = 2.0;

pub fn pinched(delta: f32) -> f32 {
    if delta.is_finite() {
        (1.0 + delta).clamp(PINCH_LEAST, PINCH_MOST)
    } else {
        1.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_fingers_move_on_a_mac_and_the_wheel_zooms_elsewhere() {
        assert_eq!(scrolled(true, false), Scrolled::Moves);
        assert_eq!(scrolled(true, true), Scrolled::Zooms);
        assert_eq!(scrolled(false, false), Scrolled::Zooms);
        assert_eq!(scrolled(false, true), Scrolled::Zooms);
    }

    #[test]
    fn command_drags_on_a_mac_alone_and_control_everywhere() {
        assert!(drags(true, false, true) && drags(true, true, false));
        assert!(drags(false, true, false) && !drags(false, false, true));
        assert!(!drags(true, false, false) && !drags(false, false, false));
    }

    #[test]
    fn a_pinch_grows_by_what_it_says_and_never_turns_over() {
        assert!((pinched(0.1) - 1.1).abs() < 1e-6);
        assert!((pinched(-0.1) - 0.9).abs() < 1e-6);
        assert_eq!(pinched(-3.0), PINCH_LEAST);
        assert_eq!(pinched(9.0), PINCH_MOST);
        assert_eq!(pinched(f32::NAN), 1.0);
    }
}

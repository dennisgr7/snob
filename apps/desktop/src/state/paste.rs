use std::time::Duration;

use snob_core::session::{Session, SessionError, SessionOrigin};

pub const JUDGED_AFTER: Duration = Duration::from_millis(400);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Empty,
    Invalid,
    Valid,
}

const ANY_BROWSER: &str = "Mozilla/5.0";

pub fn judge(text: &str) -> Field {
    match Session::from_sessionid(text, ANY_BROWSER, SessionOrigin::Paste) {
        Ok(_) => Field::Valid,
        Err(SessionError::EmptySessionId) => Field::Empty,
        Err(_) => Field::Invalid,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_field_is_judged_as_the_command_line_judges_a_paste() {
        assert_eq!(judge(""), Field::Empty);
        assert_eq!(judge("   \n"), Field::Empty);
        assert_eq!(judge("42%3AAbCdEfGh%3A20"), Field::Valid);
        assert_eq!(judge("  42%3AAbCdEfGh%3A20\n"), Field::Valid);
        for wrong in ["hello", "sessionid", "abc%3A42"] {
            assert_eq!(judge(wrong), Field::Invalid, "{wrong}");
        }
    }
}

//! Switches read from the environment.

/// Whether a switch in the environment is on: set, and neither empty nor an
/// off value (`0`, `false`, `no`).
pub fn flag(name: &str) -> bool {
    is_on(std::env::var_os(name).as_deref())
}

/// Whether a switch in the environment is turned off on purpose: set to an
/// off value (`0`, `false`, `no`). Unset or empty is not.
pub fn switched_off(name: &str) -> bool {
    is_off(std::env::var_os(name).as_deref())
}

pub(crate) fn is_off(value: Option<&std::ffi::OsStr>) -> bool {
    value
        .and_then(|value| value.to_str())
        .map(str::trim)
        .is_some_and(|text| {
            text == "0" || text.eq_ignore_ascii_case("false") || text.eq_ignore_ascii_case("no")
        })
}

pub(crate) fn is_on(value: Option<&std::ffi::OsStr>) -> bool {
    let Some(value) = value else {
        return false;
    };
    if value.is_empty() {
        return false;
    }
    match value.to_str() {
        Some(text) => {
            let trimmed = text.trim();
            !trimmed.is_empty()
                && trimmed != "0"
                && !trimmed.eq_ignore_ascii_case("false")
                && !trimmed.eq_ignore_ascii_case("no")
        }
        None => true,
    }
}

#[cfg(test)]
mod tests {
    use super::{is_off, is_on};

    /// Only an off value turns a switch off: unset and empty leave it as the
    /// default.
    #[test]
    fn a_switch_is_off_only_when_it_says_so() {
        let off = |value: Option<&str>| is_off(value.map(std::ffi::OsStr::new));
        assert!(off(Some("0")));
        assert!(off(Some(" false ")));
        assert!(off(Some("NO")));
        assert!(!off(Some("1")));
        assert!(!off(Some("")));
        assert!(!off(None));
    }

    /// `=0`, `=false`, `=no` and an empty value leave a switch off, as unset does.
    #[test]
    fn a_switch_is_on_only_when_it_says_so() {
        let on = |value: Option<&str>| is_on(value.map(std::ffi::OsStr::new));
        assert!(on(Some("1")));
        assert!(on(Some("yes")));
        assert!(on(Some("true")));
        assert!(!on(Some("0")));
        assert!(!on(Some("false")));
        assert!(!on(Some("FALSE")));
        assert!(!on(Some("no")));
        assert!(!on(Some("No")));
        assert!(!on(Some("  ")));
        assert!(!on(Some("")));
        assert!(!on(None));
    }
}

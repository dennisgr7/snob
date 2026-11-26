//! Switches read from the environment.

/// Whether a switch in the environment is on: set, and neither empty nor an
/// off value (`0`, `false`, `no`).
pub fn flag(name: &str) -> bool {
    is_on(std::env::var_os(name).as_deref())
}

fn is_on(value: Option<&std::ffi::OsStr>) -> bool {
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
    use super::is_on;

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

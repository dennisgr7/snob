pub fn flag(name: &str) -> bool {
    is_on(std::env::var_os(name).as_deref())
}

pub fn switched_off(name: &str) -> bool {
    is_off(std::env::var_os(name).as_deref())
}

pub(crate) fn is_off(value: Option<&std::ffi::OsStr>) -> bool {
    value
        .and_then(|value| value.to_str())
        .map(str::trim)
        .is_some_and(is_an_off_word)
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
            !trimmed.is_empty() && !is_an_off_word(trimmed)
        }
        None => true,
    }
}

fn is_an_off_word(text: &str) -> bool {
    text == "0"
        || ["false", "no", "off"]
            .iter()
            .any(|word| text.eq_ignore_ascii_case(word))
}

#[cfg(test)]
mod tests {
    use super::{is_off, is_on};

    #[test]
    fn a_switch_is_off_only_when_it_says_so() {
        let off = |value: Option<&str>| is_off(value.map(std::ffi::OsStr::new));
        assert!(off(Some("0")));
        assert!(off(Some(" false ")));
        assert!(off(Some("NO")));
        assert!(off(Some("off")));
        assert!(off(Some(" OFF ")));
        assert!(!off(Some("1")));
        assert!(!off(Some("")));
        assert!(!off(None));
    }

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
        assert!(!on(Some("off")));
        assert!(!on(Some("Off")));
        assert!(!on(Some("  ")));
        assert!(!on(Some("")));
        assert!(!on(None));
    }
}

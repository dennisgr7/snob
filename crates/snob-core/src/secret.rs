use std::fmt;

use serde::{Deserialize, Serialize};
use zeroize::Zeroize;

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn expose(&self) -> &str {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl Drop for Secret {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("<hidden>")
    }
}

impl PartialEq for Secret {
    fn eq(&self, other: &Self) -> bool {
        crate::watch::sign::same(self.0.as_bytes(), other.0.as_bytes())
    }
}

impl Eq for Secret {}

impl From<String> for Secret {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl From<&str> for Secret {
    fn from(value: &str) -> Self {
        Self(value.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_never_shows_the_value() {
        let secret = Secret::new("71234567890%3AAbCdEfGhIjKl%3A20");
        assert_eq!(format!("{secret:?}"), "<hidden>");
        assert!(!format!("{secret:?}").contains("AbCdEfGh"));
    }

    #[test]
    fn debug_stays_hidden_inside_a_container() {
        let held = Some(Secret::new("AbCdEfGh"));
        assert!(!format!("{held:?}").contains("AbCdEfGh"));

        let pair = vec![Secret::new("one"), Secret::new("two")];
        assert_eq!(format!("{pair:?}"), "[<hidden>, <hidden>]");
    }

    #[test]
    fn it_serializes_as_the_plain_string() {
        let secret = Secret::new("value");
        assert_eq!(serde_json::to_string(&secret).unwrap(), r#""value""#);

        let back: Secret = serde_json::from_str(r#""value""#).unwrap();
        assert_eq!(back.expose(), "value");
    }

    #[test]
    fn the_value_is_still_readable_when_asked_for() {
        let secret = Secret::from("abc");
        assert_eq!(secret.expose(), "abc");
        assert!(!secret.is_empty());
        assert!(Secret::new("").is_empty());
    }

    #[test]
    fn two_secrets_are_equal_when_their_values_are() {
        assert_eq!(Secret::new("abc"), Secret::from("abc"));
        assert_ne!(Secret::new("abc"), Secret::new("abd"));
        assert_ne!(Secret::new("abc"), Secret::new("ab"));
    }
}

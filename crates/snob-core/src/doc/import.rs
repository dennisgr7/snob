//! What Instagram's "Download your information" archive holds of an
//! account's relationships: the document of `snob import dyi`. **Its keys
//! are `snob scan`'s**, so a script reading one reads the other; every name
//! is the export's, as its profile link spells it.

use serde::Serialize;

use super::{Document, json};

/// The archive's two lists and their crossings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Imported {
    /// Always `dyi`: where the lists came from.
    pub source: &'static str,
    pub counts: Counts,
    /// Followed, not following back.
    pub unfollowers: Vec<String>,
    /// Following, not followed back.
    pub fans: Vec<String>,
    /// Both ways.
    pub friends: Vec<String>,
    /// The form the archive was in (`JSON` or `HTML`), said to a person and
    /// no part of the contract.
    #[serde(skip)]
    pub form: &'static str,
}

/// How many of each.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Counts {
    pub followers: usize,
    pub following: usize,
    pub friends: usize,
    pub fans: usize,
    pub unfollowers: usize,
}

impl Document for Imported {
    const NAME: &'static str = "imported";
    fn to_json(&self) -> serde_json::Value {
        json(self)
    }
}

/// An archive of two followers and two followings, one of each crossing.
#[cfg(any(test, feature = "samples"))]
pub fn imported() -> Imported {
    Imported {
        source: "dyi",
        counts: Counts {
            followers: 2,
            following: 2,
            friends: 1,
            fans: 1,
            unfollowers: 1,
        },
        unfollowers: vec!["dan".into()],
        fans: vec!["ann".into()],
        friends: vec!["bob".into()],
        form: "JSON",
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn samples() -> Vec<super::Sample> {
    vec![(Imported::NAME, json(&imported()))]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_import_serializes_to_the_contract_shape() {
        insta::assert_snapshot!(
            Imported::NAME,
            serde_json::to_string_pretty(&imported().to_json()).unwrap()
        );
    }

    /// The form the archive was in is said, never written.
    #[test]
    fn the_form_is_no_key() {
        assert!(imported().to_json().get("form").is_none());
    }
}

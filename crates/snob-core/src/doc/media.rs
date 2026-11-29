//! Stories, a highlights tray, a highlight's items, a profile picture and a
//! file fetched from the CDN: the `--format json` documents of `snob
//! stories`, `snob highlights`, `snob pfp --json` and `snob fetch --json`, and
//! what an agent is handed for the same calls.
//!
//! **A listing's `url` is the signed address of the file**, which is what lets
//! another program fetch it and expires on its own; MCP's exit removes it for
//! an agent. A part an account keeps from the viewer is `null`.

use serde::Serialize;

use super::{Document, json};
use crate::Epoch;

/// What an account has up right now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Stories {
    /// As Instagram spells it, not as it was typed.
    pub username: String,
    /// Empty when nothing is up.
    pub stories: Vec<StoryRow>,
}

/// One story, by its place in the listing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StoryRow {
    /// Counted from 1, as `-d` takes it.
    pub number: usize,
    /// Instagram's id for it, as text.
    pub pk: String,
    /// `photo`, `video` or `unknown`.
    pub kind: String,
    pub taken_at: Epoch,
    pub expiring_at: Option<Epoch>,
    pub mentions: Vec<String>,
    pub url: Option<String>,
}

/// An account's highlights tray.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Tray {
    /// As Instagram spells it, not as it was typed.
    pub username: String,
    /// `null` when the account is private and the viewer does not follow
    /// it: not "has none", but "not shown".
    pub highlights: Option<Vec<TrayRow>>,
}

/// One highlight of the tray, by its place in it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TrayRow {
    /// Counted from 1, as `snob highlights <name> <number>` takes it.
    pub number: usize,
    /// `highlight:<id>`, the tray's own spelling.
    pub id: String,
    pub title: String,
    /// The count the tray declares; the browser's tray declares none.
    pub items: Option<u64>,
    pub created_at: Option<Epoch>,
    pub updated_at: Option<Epoch>,
}

/// What one highlight holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HighlightItems {
    pub username: String,
    pub highlight: HighlightRef,
    pub items: Vec<ItemRow>,
}

/// A highlight named by its place in the tray.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct HighlightRef {
    pub number: usize,
    pub id: String,
    pub title: String,
}

/// One item of a highlight: a story kept, which expires nowhere.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ItemRow {
    pub number: usize,
    pub pk: String,
    pub kind: String,
    pub taken_at: Epoch,
    pub mentions: Vec<String>,
    pub url: Option<String>,
}

/// An account's profile picture as it was fetched, and where it was saved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Picture {
    pub username: String,
    /// The full-size picture arrived, not the smaller one the profile page
    /// serves.
    pub full_size: bool,
    /// The size the full-size picture declared, when it declared one.
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub bytes: usize,
    /// `null` when it was not saved into a directory.
    pub saved: Option<SavedPicture>,
}

/// Where a profile picture was saved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SavedPicture {
    /// Absolute.
    pub directory: String,
    /// `<account>-<digest>.<extension>`: a changed picture is a new file.
    pub file: String,
    /// An earlier run saved the same picture, and it was not written again.
    pub already: bool,
}

/// One file fetched from the CDN into a directory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Fetched {
    /// Where it was saved.
    pub saved: String,
}

impl Document for Stories {
    const NAME: &'static str = "stories";
    fn to_json(&self) -> serde_json::Value {
        json(self)
    }
}

impl Document for Tray {
    const NAME: &'static str = "tray";
    fn to_json(&self) -> serde_json::Value {
        json(self)
    }
}

impl Document for HighlightItems {
    const NAME: &'static str = "highlight_items";
    fn to_json(&self) -> serde_json::Value {
        json(self)
    }
}

impl Document for Picture {
    const NAME: &'static str = "picture";
    fn to_json(&self) -> serde_json::Value {
        json(self)
    }
}

impl Document for Fetched {
    const NAME: &'static str = "fetched";
    fn to_json(&self) -> serde_json::Value {
        json(self)
    }
}

/// A photo tagging two accounts and a video tagging nobody, both expiring:
/// the listing `snob stories` pins.
#[cfg(any(test, feature = "samples"))]
pub fn stories() -> Stories {
    let row = |number: usize, kind: &str, mentions: &[&str]| StoryRow {
        number,
        pk: format!("30{}", mentions.len()),
        kind: kind.into(),
        taken_at: Epoch::new(1_773_576_000),
        expiring_at: Some(Epoch::new(1_773_662_400)),
        mentions: mentions.iter().map(ToString::to_string).collect(),
        url: Some(format!("https://cdn.example/{}", mentions.len())),
    };
    Stories {
        username: "someone".into(),
        stories: vec![row(1, "photo", &["a", "b"]), row(2, "video", &[])],
    }
}

/// A tray of two: one titled with its count declared, one untitled from the
/// browser's tray, which declares none.
#[cfg(any(test, feature = "samples"))]
pub fn tray() -> Tray {
    Tray {
        username: "someone".into(),
        highlights: Some(vec![
            TrayRow {
                number: 1,
                id: "highlight:1".into(),
                title: "trip".into(),
                items: Some(5),
                created_at: Some(Epoch::new(1_773_400_000)),
                updated_at: Some(Epoch::new(1_773_489_600)),
            },
            TrayRow {
                number: 2,
                id: "highlight:2".into(),
                title: String::new(),
                items: None,
                created_at: None,
                updated_at: None,
            },
        ]),
    }
}

/// What the second highlight of [`tray`]'s account holds.
#[cfg(any(test, feature = "samples"))]
pub fn highlight_items() -> HighlightItems {
    let row = |number: usize, kind: &str, mentions: &[&str]| ItemRow {
        number,
        pk: format!("40{number}"),
        kind: kind.into(),
        taken_at: Epoch::new(1_773_489_600),
        mentions: mentions.iter().map(ToString::to_string).collect(),
        url: Some(format!("https://cdn.example/item{number}.jpg")),
    };
    HighlightItems {
        username: "someone".into(),
        highlight: HighlightRef {
            number: 1,
            id: "highlight:1".into(),
            title: "trip".into(),
        },
        items: vec![row(1, "photo", &["a"]), row(2, "video", &[])],
    }
}

/// A full-size picture that declared its size, saved into a directory.
#[cfg(any(test, feature = "samples"))]
pub fn picture() -> Picture {
    Picture {
        username: "someone".into(),
        full_size: true,
        width: Some(1080),
        height: Some(1080),
        bytes: 123_456,
        saved: Some(SavedPicture {
            directory: "/home/me/pictures".into(),
            file: "someone-0123456789ab.jpg".into(),
            already: false,
        }),
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn samples() -> Vec<super::Sample> {
    vec![
        (Stories::NAME, json(&stories())),
        (Tray::NAME, json(&tray())),
        (
            "tray_hidden",
            json(&Tray {
                highlights: None,
                ..tray()
            }),
        ),
        (HighlightItems::NAME, json(&highlight_items())),
        (Picture::NAME, json(&picture())),
        (
            "picture_smaller",
            json(&Picture {
                full_size: false,
                width: None,
                height: None,
                saved: None,
                ..picture()
            }),
        ),
        (
            Fetched::NAME,
            json(&Fetched {
                saved: "/home/me/downloads/12345_n.jpg".into(),
            }),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Copied from the command line's
    /// `a_populated_story_listing_serializes_to_the_contract_shape`, the
    /// same bytes.
    #[test]
    fn a_populated_story_listing_serializes_to_the_contract_shape() {
        insta::assert_snapshot!(
            Stories::NAME,
            serde_json::to_string_pretty(&stories().to_json()).unwrap()
        );
    }

    #[test]
    fn a_tray_serializes_to_the_contract_shape() {
        insta::assert_snapshot!(
            Tray::NAME,
            serde_json::to_string_pretty(&tray().to_json()).unwrap()
        );
    }

    #[test]
    fn a_highlights_items_serialize_to_the_contract_shape() {
        insta::assert_snapshot!(
            HighlightItems::NAME,
            serde_json::to_string_pretty(&highlight_items().to_json()).unwrap()
        );
    }

    #[test]
    fn a_picture_serializes_to_the_contract_shape() {
        insta::assert_snapshot!(
            Picture::NAME,
            serde_json::to_string_pretty(&picture().to_json()).unwrap()
        );
    }

    #[test]
    fn a_fetched_file_serializes_to_the_contract_shape() {
        let fetched = Fetched {
            saved: "/home/me/downloads/12345_n.jpg".into(),
        };
        insta::assert_snapshot!(
            Fetched::NAME,
            serde_json::to_string_pretty(&fetched.to_json()).unwrap()
        );
    }

    /// A tray the viewer is not shown is `null`, never an empty list, which
    /// would say the account has none.
    #[test]
    fn a_tray_not_shown_is_null() {
        let hidden = Tray {
            username: "someone".into(),
            highlights: None,
        };
        assert_eq!(
            hidden.to_json(),
            serde_json::json!({"username": "someone", "highlights": null})
        );
        let none = Tray {
            username: "someone".into(),
            highlights: Some(Vec::new()),
        };
        assert_eq!(
            none.to_json(),
            serde_json::json!({"username": "someone", "highlights": []})
        );
    }
}

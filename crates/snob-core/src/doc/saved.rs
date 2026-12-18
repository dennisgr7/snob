//! What a download kept, and what it could not: the document of `snob post
//! -d --json`, `snob stories -d --json` and `snob highlights <name> <number>
//! -d --json`, and of an agent's downloads.
//!
//! **The document is kept whatever became of the files**: one that failed
//! makes the outcome an error (`not_all_saved`), and the document still says
//! what was saved, what failed and why, and what was left for a next run.
//! **Where the files are is told to a person alone**: an agent is told their
//! names (`AGENT_DROPS`).

use serde::Serialize;

use super::error::Reason;
use super::media::{HighlightRef, Tray};
use super::schema::{Described, array, boolean, integer, nullable, object, object_with, string};
use super::{Carry, Document, json};
use crate::outcome::Outcome;

/// A download told as one document: what it is of, then what became of
/// each file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Saved {
    #[serde(flatten)]
    pub about: About,
    #[serde(flatten)]
    pub report: Report,
}

/// What a download is of, beside its report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum About {
    /// A post's items: `{post: {..}}`.
    Post { post: PostRef },
    /// An account's stories: `{username}`.
    Stories { username: String },
    /// One highlight's items: `{username, highlight: {number, id, title}}`.
    Highlight {
        username: String,
        highlight: HighlightRef,
    },
}

/// What tells a post from every other.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PostRef {
    pub pk: String,
    pub code: String,
    pub url: String,
    pub owner: String,
    pub kind: String,
    pub taken_at: i64,
}

/// What became of each file of a download, in the order they were asked for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Report {
    /// Where the files are, absolute.
    // contract: absent for an agent, which is told no path on this computer.
    pub directory: String,
    pub saved: Vec<SavedFile>,
    pub failed: Vec<FailedFile>,
    /// Not started because a bound was reached: asking again saves them,
    /// since those already there are not fetched twice.
    pub left: Vec<LeftFile>,
    /// What this run fetched.
    pub bytes: u64,
}

/// A file there now, by its item's number in the listing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SavedFile {
    pub item: usize,
    pub pk: Option<String>,
    pub kind: Option<String>,
    /// Its name in [`Report::directory`].
    pub file: Option<String>,
    pub bytes: u64,
    /// An earlier run had saved it, and nothing was fetched.
    pub already: bool,
    // contract: absent on a story or a highlight's item that is no video
    // tried at its best; present on every item of a post. Then `null` when
    // it was saved as asked, and the sentence when a video was saved as the
    // app's smaller file instead.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<Option<String>>,
}

/// A file that could not be fetched, and why, in words that name no address.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FailedFile {
    pub item: usize,
    pub why: String,
}

/// A file not started, and the bound that stopped it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LeftFile {
    pub item: usize,
    pub why: Past,
}

/// Which bound of a download was reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Past {
    /// What it may fetch.
    Bytes,
    /// How long it may take.
    Time,
}

impl Report {
    /// How many files the download was asked for: saved, failed and left.
    pub fn asked(&self) -> usize {
        self.saved.len() + self.failed.len() + self.left.len()
    }

    /// The closing sentence a person is told of a download whose files did
    /// not all arrive: how many of how many `noun`, then each failure by its
    /// number. `None` when nothing failed.
    pub fn not_downloaded(&self, noun: &str) -> Option<String> {
        if self.failed.is_empty() {
            return None;
        }
        let mut failed = self.failed.clone();
        failed.sort_by_key(|row| row.item);
        let lines: Vec<String> = failed
            .iter()
            .map(|row| format!("{}: {}", row.item, row.why))
            .collect();
        Some(format!(
            "{} of {} {noun} could not be downloaded:\n{}",
            failed.len(),
            self.asked(),
            lines.join("\n")
        ))
    }
}

impl Saved {
    /// The sentence a download with a file that failed ends in: how many of
    /// how many. `None` when nothing failed.
    pub fn not_all_saved(&self) -> Option<String> {
        let failed = self.report.failed.len();
        if failed == 0 {
            return None;
        }
        let total = self.report.saved.len() + failed + self.report.left.len();
        Some(format!("{failed} of {total} files could not be downloaded"))
    }
}

impl Document for Saved {
    const NAME: &'static str = "saved";
    const AGENT_DROPS: &'static [&'static str] = &["directory"];
    const CARRY: Carry = Carry::Partial;
    fn outcome(&self) -> Outcome {
        if self.report.failed.is_empty() {
            Outcome::Ok
        } else {
            Outcome::Error
        }
    }
    fn reason(&self) -> Option<Reason> {
        (!self.report.failed.is_empty()).then_some(Reason::NotAllSaved)
    }
    fn said(&self) -> Option<String> {
        self.not_all_saved()
    }
    fn to_json(&self) -> serde_json::Value {
        json(self)
    }
}

/// One highlight's items saved, or, for an account that keeps its tray from
/// the viewer, the tray's own answer (`{username, highlights: null}`): the
/// document of `snob highlights <name> <number> -d --json` and
/// `snob_highlights_download`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum SavedHighlight {
    Saved(Saved),
    NotShown(Tray),
}

impl Document for SavedHighlight {
    const NAME: &'static str = "saved_highlight";
    const AGENT_DROPS: &'static [&'static str] = Saved::AGENT_DROPS;
    const CARRY: Carry = Carry::Partial;
    fn outcome(&self) -> Outcome {
        match self {
            Self::Saved(saved) => saved.outcome(),
            Self::NotShown(_) => Outcome::Ok,
        }
    }
    fn reason(&self) -> Option<Reason> {
        match self {
            Self::Saved(saved) => saved.reason(),
            Self::NotShown(_) => None,
        }
    }
    fn said(&self) -> Option<String> {
        match self {
            Self::Saved(saved) => saved.said(),
            Self::NotShown(_) => None,
        }
    }
    fn to_json(&self) -> serde_json::Value {
        json(self)
    }
}

/// Whole highlights saved from an account's tray (`snob highlights <name> -d`),
/// or, for an account that keeps its tray from the viewer, the tray's own answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum SavedTray {
    Saved(SavedTrayReport),
    NotShown(Tray),
}

/// What became of each whole highlight asked for from an account's tray.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SavedTrayReport {
    pub username: String,
    // contract: absent for an agent, which is told no path on this computer.
    pub directory: String,
    pub highlights: Vec<SavedTrayHighlight>,
    pub failed: Vec<String>,
    pub not_tried: Vec<usize>,
    pub asked: usize,
    pub bytes: u64,
    // contract: absent unless a refusal stopped the run early; carries the refusal's outcome.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stopped_by: Option<Outcome>,
}

/// One whole highlight inside [`SavedTrayReport`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SavedTrayHighlight {
    pub highlight: HighlightRef,
    pub empty: bool,
    #[serde(flatten)]
    pub report: Report,
}

impl SavedTrayReport {
    /// The closing sentence when any highlight failed or was left untried after a refusal.
    pub fn not_all_saved(&self) -> Option<String> {
        if self.failed.is_empty() {
            return None;
        }
        let mut lines = self.failed.clone();
        if !self.not_tried.is_empty() {
            let rest: Vec<String> = self.not_tried.iter().map(ToString::to_string).collect();
            lines.push(format!("not tried after that: {}", rest.join(", ")));
        }
        Some(format!(
            "{} of {} highlights could not be fully saved:\n{}",
            self.failed.len() + self.not_tried.len(),
            self.asked,
            lines.join("\n")
        ))
    }
}

impl Document for SavedTray {
    const NAME: &'static str = "saved_tray";
    const AGENT_DROPS: &'static [&'static str] = Saved::AGENT_DROPS;
    const CARRY: Carry = Carry::Partial;
    fn outcome(&self) -> Outcome {
        match self {
            Self::Saved(report) if !report.failed.is_empty() => {
                report.stopped_by.unwrap_or(Outcome::Error)
            }
            Self::Saved(_) | Self::NotShown(_) => Outcome::Ok,
        }
    }
    fn reason(&self) -> Option<Reason> {
        match self {
            Self::Saved(report) if !report.failed.is_empty() => Some(Reason::NotAllSaved),
            Self::Saved(_) | Self::NotShown(_) => None,
        }
    }
    fn said(&self) -> Option<String> {
        match self {
            Self::Saved(report) => report.not_all_saved(),
            Self::NotShown(_) => None,
        }
    }
    fn to_json(&self) -> serde_json::Value {
        json(self)
    }
}

/// Posts or one post's items saved from a profile's grid or tab (`snob posts -d`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum SavedPosts {
    Saved(Saved),
    Batch(SavedPostsBatch),
    Hidden { username: String, hidden: bool },
    Empty { username: String, what: String },
}

/// Whole posts saved together from a profile's grid or tab.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SavedPostsBatch {
    pub username: String,
    pub posts: Vec<PostRef>,
    #[serde(flatten)]
    pub report: Report,
}

impl SavedPostsBatch {
    pub fn not_all_saved(&self) -> Option<String> {
        let failed = self.report.failed.len();
        if failed == 0 {
            return None;
        }
        let total = self.report.saved.len() + failed + self.report.left.len();
        Some(format!("{failed} of {total} files could not be downloaded"))
    }
}

impl Document for SavedPosts {
    const NAME: &'static str = "saved_posts";
    const AGENT_DROPS: &'static [&'static str] = Saved::AGENT_DROPS;
    const CARRY: Carry = Carry::Partial;
    fn outcome(&self) -> Outcome {
        match self {
            Self::Saved(saved) => saved.outcome(),
            Self::Batch(batch) if !batch.report.failed.is_empty() => Outcome::Error,
            Self::Batch(_) | Self::Hidden { .. } | Self::Empty { .. } => Outcome::Ok,
        }
    }
    fn reason(&self) -> Option<Reason> {
        match self {
            Self::Saved(saved) => saved.reason(),
            Self::Batch(batch) if !batch.report.failed.is_empty() => Some(Reason::NotAllSaved),
            Self::Batch(_) | Self::Hidden { .. } | Self::Empty { .. } => None,
        }
    }
    fn said(&self) -> Option<String> {
        match self {
            Self::Saved(saved) => saved.said(),
            Self::Batch(batch) => batch.not_all_saved(),
            Self::Hidden { .. } | Self::Empty { .. } => None,
        }
    }
    fn to_json(&self) -> serde_json::Value {
        json(self)
    }
}

impl Described for Saved {
    fn schema() -> serde_json::Value {
        // Every field named: one added does not compile until it is
        // declared below.
        let _: fn(&Saved) = |Saved {
                                 about: _,
                                 report: _,
                             }| {};
        let _: fn(&Report) = |Report {
                                  directory: _,
                                  saved: _,
                                  failed: _,
                                  left: _,
                                  bytes: _,
                              }| {};
        let _: fn(&SavedFile) = |SavedFile {
                                     item: _,
                                     pk: _,
                                     kind: _,
                                     file: _,
                                     bytes: _,
                                     already: _,
                                     note: _,
                                 }| {};
        let _: fn(&PostRef) = |PostRef {
                                   pk: _,
                                   code: _,
                                   url: _,
                                   owner: _,
                                   kind: _,
                                   taken_at: _,
                               }| {};
        let _: fn(&About) = |about| match about {
            About::Post { post: _ } => {}
            About::Stories { username: _ } => {}
            About::Highlight {
                username: _,
                highlight: _,
            } => {}
        };
        // What it is of is one of a post, an account's stories or a
        // highlight's items: their keys are written by one alone.
        object_with(
            &[
                ("directory", string()),
                (
                    "saved",
                    array(object_with(
                        &[
                            ("item", integer()),
                            ("pk", nullable(string())),
                            ("kind", nullable(string())),
                            ("file", nullable(string())),
                            ("bytes", integer()),
                            ("already", boolean()),
                        ],
                        &[("note", nullable(string()))],
                    )),
                ),
                (
                    "failed",
                    array(object(&[("item", integer()), ("why", string())])),
                ),
                (
                    "left",
                    array(object(&[
                        ("item", integer()),
                        ("why", super::schema::tokens(&[Past::Bytes, Past::Time])),
                    ])),
                ),
                ("bytes", integer()),
            ],
            &[
                (
                    "post",
                    object(&[
                        ("pk", string()),
                        ("code", string()),
                        ("url", string()),
                        ("owner", string()),
                        ("kind", string()),
                        ("taken_at", integer()),
                    ]),
                ),
                ("username", string()),
                (
                    "highlight",
                    object(&[("number", integer()), ("id", string()), ("title", string())]),
                ),
            ],
        )
    }
}

impl Described for SavedHighlight {
    fn schema() -> serde_json::Value {
        let _: fn(&SavedHighlight) = |told| match told {
            SavedHighlight::Saved(_) | SavedHighlight::NotShown(_) => {}
        };
        serde_json::json!({
            "anyOf": [
                Saved::schema(),
                object(&[
                    ("username", string()),
                    ("highlights", serde_json::json!({ "type": "null" })),
                ]),
            ]
        })
    }
}

/// Two stories asked for: one saved now as its best tracks, one that failed,
/// and a third left at the bound of bytes.
#[cfg(any(test, feature = "samples"))]
pub fn stories() -> Saved {
    Saved {
        about: About::Stories {
            username: "someone".into(),
        },
        report: Report {
            directory: "/home/me/downloads".into(),
            saved: vec![SavedFile {
                item: 1,
                pk: Some("302".into()),
                kind: Some("video".into()),
                file: Some("someone-story-302.mp4".into()),
                bytes: 2_048,
                already: false,
                note: Some(None),
            }],
            failed: vec![FailedFile {
                item: 2,
                why: "the CDN answered 404".into(),
            }],
            left: vec![LeftFile {
                item: 3,
                why: Past::Bytes,
            }],
            bytes: 2_048,
        },
    }
}

/// A post's two items, one saved by an earlier run and one saved as the
/// app's smaller file.
#[cfg(any(test, feature = "samples"))]
pub fn post() -> Saved {
    let file = |item: usize, already: bool, note: Option<&str>| SavedFile {
        item,
        pk: Some(format!("50{item}")),
        kind: Some(if note.is_some() { "video" } else { "photo" }.into()),
        file: Some(format!("someone-ABC123-{item}.jpg")),
        bytes: 1_024,
        already,
        note: Some(note.map(ToString::to_string)),
    };
    Saved {
        about: About::Post {
            post: PostRef {
                pk: "3000000000000000001".into(),
                code: "ABC123".into(),
                url: "https://www.instagram.com/p/ABC123/".into(),
                owner: "someone".into(),
                kind: "carousel".into(),
                taken_at: 1_773_576_000,
            },
        },
        report: Report {
            directory: "/home/me/downloads".into(),
            saved: vec![
                file(1, true, None),
                file(2, false, Some("saved as the app's smaller file")),
            ],
            failed: Vec::new(),
            left: Vec::new(),
            bytes: 1_024,
        },
    }
}

/// One highlight's item saved.
#[cfg(any(test, feature = "samples"))]
pub fn highlight() -> Saved {
    Saved {
        about: About::Highlight {
            username: "someone".into(),
            highlight: HighlightRef {
                number: 1,
                id: "highlight:1".into(),
                title: "trip".into(),
            },
        },
        report: Report {
            directory: "/home/me/downloads".into(),
            saved: vec![SavedFile {
                item: 1,
                pk: Some("401".into()),
                kind: Some("photo".into()),
                file: Some("someone-highlight-401.jpg".into()),
                bytes: 512,
                already: false,
                note: None,
            }],
            failed: Vec::new(),
            left: vec![LeftFile {
                item: 2,
                why: Past::Time,
            }],
            bytes: 512,
        },
    }
}

/// A highlight's download of an account that keeps its tray from the
/// viewer: the tray's own answer.
#[cfg(any(test, feature = "samples"))]
pub fn highlight_not_shown() -> SavedHighlight {
    SavedHighlight::NotShown(Tray {
        username: "someone".into(),
        highlights: None,
    })
}

/// Whole highlights saved from a tray.
#[cfg(any(test, feature = "samples"))]
pub fn tray() -> SavedTray {
    SavedTray::Saved(SavedTrayReport {
        username: "someone".into(),
        directory: "/home/me/downloads".into(),
        highlights: vec![SavedTrayHighlight {
            highlight: HighlightRef {
                number: 1,
                id: "highlight:1".into(),
                title: "trip".into(),
            },
            empty: false,
            report: highlight().report,
        }],
        failed: Vec::new(),
        not_tried: Vec::new(),
        asked: 1,
        bytes: 512,
        stopped_by: None,
    })
}

/// Whole posts saved from a profile's grid.
#[cfg(any(test, feature = "samples"))]
pub fn posts_batch() -> SavedPosts {
    let saved = post();
    let About::Post { post: post_ref } = saved.about else {
        unreachable!("post sample is About::Post");
    };
    SavedPosts::Batch(SavedPostsBatch {
        username: "someone".into(),
        posts: vec![post_ref],
        report: saved.report,
    })
}

#[cfg(any(test, feature = "samples"))]
pub fn samples() -> Vec<super::Sample> {
    vec![
        (Saved::NAME, json(&stories())),
        ("saved_post", json(&post())),
        ("saved_highlight", json(&highlight())),
        (
            "saved_highlight_not_shown",
            json::<SavedHighlight>(&highlight_not_shown()),
        ),
        (SavedTray::NAME, json::<SavedTray>(&tray())),
        (SavedPosts::NAME, json::<SavedPosts>(&posts_batch())),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_download_of_stories_serializes_to_the_contract_shape() {
        insta::assert_snapshot!(
            Saved::NAME,
            serde_json::to_string_pretty(&stories().to_json()).unwrap()
        );
    }

    #[test]
    fn a_download_of_a_post_serializes_to_the_contract_shape() {
        insta::assert_snapshot!(
            "saved_post",
            serde_json::to_string_pretty(&post().to_json()).unwrap()
        );
    }

    #[test]
    fn a_download_of_a_highlight_serializes_to_the_contract_shape() {
        insta::assert_snapshot!(
            "saved_highlight",
            serde_json::to_string_pretty(&highlight().to_json()).unwrap()
        );
    }

    #[test]
    fn a_highlight_not_shown_serializes_to_the_contract_shape() {
        insta::assert_snapshot!(
            "saved_highlight_not_shown",
            serde_json::to_string_pretty(&highlight_not_shown().to_json()).unwrap()
        );
    }

    #[test]
    fn a_download_of_whole_highlights_serializes_to_the_contract_shape() {
        insta::assert_snapshot!(
            SavedTray::NAME,
            serde_json::to_string_pretty(&tray().to_json()).unwrap()
        );
    }

    #[test]
    fn a_download_of_grid_posts_serializes_to_the_contract_shape() {
        insta::assert_snapshot!(
            SavedPosts::NAME,
            serde_json::to_string_pretty(&posts_batch().to_json()).unwrap()
        );
    }

    /// Each schema takes every sample of its document, and what an agent is
    /// handed of one: no directory.
    #[test]
    fn each_schema_takes_its_samples() {
        use super::super::schema::accepts;
        for (name, sample) in samples() {
            if matches!(name, "saved_tray" | "saved_posts") {
                continue;
            }
            assert_eq!(
                accepts(&SavedHighlight::schema(), &sample),
                Ok(()),
                "{name}"
            );
            if name != "saved_highlight_not_shown" {
                assert_eq!(accepts(&Saved::schema(), &sample), Ok(()), "{name}");
            }
        }
        assert_eq!(<Saved as Document>::AGENT_DROPS, ["directory"]);
        assert!(accepts(&Saved::schema(), &highlight_not_shown().to_json()).is_err());
        let told = SavedHighlight::Saved(highlight());
        assert_eq!(told.to_json(), highlight().to_json());
        assert_eq!(told.outcome(), Outcome::Ok);
        assert_eq!(
            SavedHighlight::Saved(stories()).reason(),
            Some(Reason::NotAllSaved)
        );
        assert_eq!(
            SavedHighlight::Saved(stories()).said(),
            stories().not_all_saved()
        );
        assert_eq!(highlight_not_shown().said(), None);
    }

    /// A file that failed makes the download an error the document is kept
    /// in, with its own reason; a file left at a bound does not.
    #[test]
    fn a_failed_file_is_not_all_saved_and_a_left_one_is_not_a_failure() {
        let failed = stories();
        assert_eq!(failed.outcome(), Outcome::Error);
        assert_eq!(failed.reason(), Some(Reason::NotAllSaved));
        assert_eq!(<Saved as Document>::CARRY, Carry::Partial);
        assert_eq!(
            failed.not_all_saved().as_deref(),
            Some("1 of 3 files could not be downloaded")
        );

        let left = highlight();
        assert_eq!(left.outcome(), Outcome::Ok);
        assert_eq!(left.reason(), None);
        assert_eq!(left.not_all_saved(), None);
    }

    /// A row's `note` is there only where a video was tried at its best or
    /// the file is a post's, and is `null` when it was saved as asked.
    #[test]
    fn a_note_is_absent_null_or_the_sentence() {
        let json = post().to_json();
        assert_eq!(json["saved"][0]["note"], serde_json::Value::Null);
        assert!(json["saved"][0].as_object().unwrap().contains_key("note"));
        assert_eq!(json["saved"][1]["note"], "saved as the app's smaller file");
        let json = highlight().to_json();
        assert!(!json["saved"][0].as_object().unwrap().contains_key("note"));
    }
}

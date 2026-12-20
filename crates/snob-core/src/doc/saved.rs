use serde::Serialize;

use super::error::Reason;
use super::media::{HighlightRef, Tray};
use super::schema::{Described, array, boolean, integer, nullable, object, object_with, string};
use super::{Carry, Document, json};
use crate::outcome::Outcome;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Saved {
    #[serde(flatten)]
    pub about: About,
    #[serde(flatten)]
    pub report: Report,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum About {
    Post {
        post: PostRef,
    },
    Stories {
        username: String,
    },
    Highlight {
        username: String,
        highlight: HighlightRef,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PostRef {
    pub pk: String,
    pub code: String,
    pub url: String,
    pub owner: String,
    pub kind: String,
    pub taken_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Report {
    // contract: absent for an agent, which is told no path on this computer.
    pub directory: String,
    pub saved: Vec<SavedFile>,
    pub failed: Vec<FailedFile>,
    pub left: Vec<LeftFile>,
    pub bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SavedFile {
    pub item: usize,
    pub pk: Option<String>,
    pub kind: Option<String>,
    pub file: Option<String>,
    pub bytes: u64,
    pub already: bool,
    // contract: absent on a story or a highlight's item that is no video
    // tried at its best; present on every item of a post. Then `null` when
    // it was saved as asked, and the sentence when a video was saved as the
    // app's smaller file instead.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<Option<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FailedFile {
    pub item: usize,
    pub why: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LeftFile {
    pub item: usize,
    pub why: Past,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Past {
    Bytes,
    Time,
}

impl Report {
    pub fn asked(&self) -> usize {
        self.saved.len() + self.failed.len() + self.left.len()
    }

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

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum SavedTray {
    Saved(SavedTrayReport),
    NotShown(Tray),
}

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

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SavedTrayHighlight {
    pub highlight: HighlightRef,
    pub empty: bool,
    #[serde(flatten)]
    pub report: Report,
}

impl SavedTrayReport {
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(untagged)]
pub enum SavedPosts {
    Saved(Saved),
    Batch(SavedPostsBatch),
    Hidden { username: String, hidden: bool },
    Empty { username: String, what: String },
}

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

#[cfg(any(test, feature = "samples"))]
pub fn highlight_not_shown() -> SavedHighlight {
    SavedHighlight::NotShown(Tray {
        username: "someone".into(),
        highlights: None,
    })
}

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

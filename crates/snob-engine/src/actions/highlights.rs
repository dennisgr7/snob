//! The reels an account kept on its profile (`snob highlights`, the row of
//! them on a profile's page): the tray and what one of its entries holds,
//! one read for every front.
//!
//! **Reading a highlight does not mark it as seen**
//! (`crates/snob-core/tests/no_seen.rs`). **A private account the viewer does
//! not follow is told apart from an account with nothing kept**: its tray is
//! never asked for ([`Fetched::Hidden`]). **On an empty tray a highlight's
//! number is set aside** and the tray is the answer ([`Tray::shown`]).

use std::path::Path;

use anyhow::Result;
use snob_core::doc::Document;
use snob_core::doc::media as doc;
use snob_core::model::printable;
use snob_core::{Epoch, Pk};
use snob_ig::model::WebProfileInfo;

use crate::actions::lists::target;
use crate::actions::media::{self, Holder, Story, story_from};
use crate::foundations::exit::ExitError;
use crate::foundations::host;
use crate::session::app::Acting;
use snob_core::outcome::Outcome;

/// One highlight as the tray lists it: the cover the profile shows, not yet
/// its items.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Highlight {
    /// `highlight:<id>`, the spelling the items are fetched with.
    pub id: String,
    /// Filtered: it came off somebody else's profile. Empty when the
    /// highlight has none, which happens.
    pub title: String,
    /// The count the tray declares; the browser's tray declares none.
    pub declared_items: Option<u64>,
    pub created_at: Option<Epoch>,
    /// When something was last added to it.
    pub updated_at: Option<Epoch>,
    /// Its cover's address, for a view to draw ([`cover_of`]). Not in the
    /// JSON contract.
    pub cover: Option<String>,
}

/// An account's tray.
#[derive(Debug, Clone)]
pub struct Tray {
    /// As Instagram spells it, not as it was typed.
    pub username: String,
    pub entries: Vec<Highlight>,
}

/// What the tray's read could see.
#[derive(Debug, Clone)]
pub enum Fetched {
    Tray(Tray),
    /// Private, and the viewer does not follow it.
    Hidden {
        username: String,
    },
}

/// What a read of a tray with a highlight's number shows ([`Tray::shown`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shown<'a> {
    /// The tray: no number was asked for, or the tray is empty.
    Tray,
    /// What highlight `number` holds.
    Entry { number: usize, entry: &'a Highlight },
}

/// What a read of an account's highlights answers: its tray, or what one
/// of its highlights holds, for a front that draws them, each with the
/// small pictures read beside it when asked for, which are no part of the
/// document.
#[derive(Debug, Clone)]
pub enum Listed {
    /// The tray as the viewer is shown it, a cover's picture for each
    /// highlight.
    Tray {
        fetched: Fetched,
        /// As `media::small_pictures` hands them out.
        pictures: Vec<serde_json::Value>,
    },
    /// What highlight `number` of `tray` holds, a picture for each item.
    Items {
        tray: Tray,
        number: usize,
        items: Vec<Story>,
        pictures: Vec<serde_json::Value>,
    },
}

impl Listed {
    pub fn pictures(&self) -> &[serde_json::Value] {
        match self {
            Listed::Tray { pictures, .. } | Listed::Items { pictures, .. } => pictures,
        }
    }
}

impl Document for Listed {
    const NAME: &'static str = "highlights";
    /// The tray's document (`doc::Tray`), or the highlight's
    /// (`doc::HighlightItems`).
    fn to_json(&self) -> serde_json::Value {
        match self {
            Listed::Tray { fetched, .. } => fetched.document().to_json(),
            Listed::Items {
                tray,
                number,
                items,
                ..
            } => match tray.entry(*number) {
                Ok((number, entry)) => tray.items_document(number, entry, items).to_json(),
                // Built with a number its tray has (`read`).
                Err(_) => tray.document().to_json(),
            },
        }
    }
}

/// The highlights of the account `typed` names, as `viewer` is shown them:
/// its tray, or with `number` what that highlight holds ([`Tray::shown`]),
/// refused when the tray has some and not that one, before anything more is
/// asked for. `None` when `stop` was raised between two reads.
pub async fn read(
    app: &Acting,
    typed: &str,
    viewer: Pk,
    known: Option<Pk>,
    number: Option<usize>,
    stop: impl Fn() -> bool,
) -> Result<Option<Listed>> {
    let fetched = tray(app, typed, viewer, known).await?;
    if stop() {
        return Ok(None);
    }
    let Fetched::Tray(tray) = &fetched else {
        return Ok(Some(Listed::Tray {
            fetched,
            pictures: Vec::new(),
        }));
    };
    match tray.shown(number)? {
        Shown::Tray => Ok(Some(Listed::Tray {
            fetched,
            pictures: Vec::new(),
        })),
        Shown::Entry { number, entry } => {
            let items = items(app, tray, entry).await?;
            if stop() {
                return Ok(None);
            }
            Ok(Some(Listed::Items {
                tray: tray.clone(),
                number,
                items,
                pictures: Vec::new(),
            }))
        }
    }
}

/// `listed` with a small picture beside each thing it lists: a highlight's
/// cover, an item's thumbnail.
pub async fn pictured(app: &Acting, listed: Listed) -> Result<Listed> {
    let numbered = |addresses: Vec<Option<String>>| {
        addresses
            .into_iter()
            .enumerate()
            .map(|(index, address)| (index + 1, address))
            .collect::<Vec<_>>()
    };
    Ok(match listed {
        Listed::Tray {
            fetched: Fetched::Tray(tray),
            ..
        } => {
            let covers = numbered(tray.entries.iter().map(|e| e.cover.clone()).collect());
            Listed::Tray {
                pictures: crate::actions::media::small_pictures(app, covers).await?,
                fetched: Fetched::Tray(tray),
            }
        }
        Listed::Items {
            tray,
            number,
            items,
            ..
        } => {
            let thumbs = numbered(items.iter().map(|story| story.thumb.clone()).collect());
            Listed::Items {
                pictures: crate::actions::media::small_pictures(app, thumbs).await?,
                tray,
                number,
                items,
            }
        }
        hidden @ Listed::Tray { .. } => hidden,
    })
}

impl Fetched {
    /// What the read saw, as the tray's document: `null` highlights for an
    /// account that keeps them from the viewer.
    pub fn document(&self) -> doc::Tray {
        match self {
            Fetched::Tray(tray) => tray.document(),
            Fetched::Hidden { username } => doc::Tray {
                username: username.clone(),
                highlights: None,
            },
        }
    }
}

impl Tray {
    /// The tray as its document: each entry by its number, from 1.
    pub fn document(&self) -> doc::Tray {
        doc::Tray {
            username: self.username.clone(),
            highlights: Some(
                self.entries
                    .iter()
                    .enumerate()
                    .map(|(index, entry)| doc::TrayRow {
                        number: index + 1,
                        id: entry.id.clone(),
                        title: entry.title.clone(),
                        items: entry.declared_items,
                        created_at: entry.created_at,
                        updated_at: entry.updated_at,
                    })
                    .collect(),
            ),
        }
    }

    /// What highlight `number`, `entry`, holds, as its document.
    pub fn items_document(
        &self,
        number: usize,
        entry: &Highlight,
        items: &[Story],
    ) -> doc::HighlightItems {
        doc::HighlightItems {
            username: self.username.clone(),
            highlight: doc::HighlightRef {
                number,
                id: entry.id.clone(),
                title: entry.title.clone(),
            },
            items: items
                .iter()
                .enumerate()
                .map(|(index, story)| doc::ItemRow {
                    number: index + 1,
                    pk: story.pk.clone(),
                    kind: story.kind.label().to_string(),
                    taken_at: story.taken_at,
                    mentions: story.mentions.clone(),
                    url: story.url.clone(),
                })
                .collect(),
        }
    }

    /// What a read of this tray with `number`, a highlight's, shows: **an
    /// empty tray whatever number was asked for**, since the account has
    /// none, which is no failure; otherwise the highlight, refused when the
    /// tray has no such number, before anything more is asked for.
    pub fn shown(&self, number: Option<usize>) -> Result<Shown<'_>> {
        match number {
            None => Ok(Shown::Tray),
            Some(_) if self.entries.is_empty() => Ok(Shown::Tray),
            Some(number) => {
                let (number, entry) = self.entry(number)?;
                Ok(Shown::Entry { number, entry })
            }
        }
    }

    /// Highlight `number`, for a download of what it holds: refused when
    /// the tray has no such number, **an empty tray included**, since a
    /// download asked for that one highlight's files and there are none.
    pub fn entry(&self, number: usize) -> Result<(usize, &Highlight)> {
        number
            .checked_sub(1)
            .and_then(|index| self.entries.get(index))
            .map(|entry| (number, entry))
            .ok_or_else(|| self.holder().no_such(number))
    }

    /// What a selection of whole highlights numbers, and the sentence for
    /// one the tray does not have.
    pub fn holder(&self) -> Holder<'_> {
        Holder::Tray {
            username: &self.username,
            highlights: self.entries.len(),
        }
    }

    /// The same for the `items` highlight `number` holds.
    pub fn items_holder(&self, number: usize, items: &[Story]) -> Holder<'_> {
        Holder::Highlight {
            username: &self.username,
            number,
            items: items.len(),
        }
    }
}

/// `someone-2`, the stem every file of highlight `number` is named under
/// by a person's `-d`, so that `-d 3` inside it, a whole highlight's
/// download and D in a view write the very same name.
pub fn stem_of(tray: &Tray, number: usize) -> String {
    format!("{}-{number}", printable(&tray.username))
}

/// The sentence for highlight `number` of `tray` answering with nothing.
pub fn empty_highlight(tray: &Tray, number: usize) -> String {
    let title = number
        .checked_sub(1)
        .and_then(|index| tray.entries.get(index))
        .map(titled)
        .unwrap_or_default();
    format!(
        "highlight {number} of @{} {title}is empty.",
        printable(&tray.username)
    )
}

/// `("Trip") `, or nothing for an untitled highlight: a parenthetical that
/// can sit in the middle of a sentence either way.
pub fn titled(entry: &Highlight) -> String {
    if entry.title.is_empty() {
        String::new()
    } else {
        format!("(\"{}\") ", entry.title)
    }
}

/// Whole highlights of `tray`, by their numbers in it, each read and then
/// saved as `stories -d all` saves a tray (`media::download_many`), into
/// `destination`, said as each one starts.
///
/// **A step between two highlights**, as between the pages of a list: each
/// is one request, and a download of every highlight is one action. **A hard
/// stop on the first refusal** (`media::is_a_refusal`), the highlight's read
/// or one of its files: a failure worth retrying fails its highlight and the
/// next one is read, anything else ends the run and the highlights not tried
/// are said, never asked for.
pub async fn save_highlights(
    app: &Acting,
    tray: &Tray,
    numbers: &[usize],
    destination: Option<&Path>,
) -> Result<Outcome> {
    let mut failed: Vec<String> = Vec::new();
    let mut not_tried: &[usize] = &[];
    let mut stopped_by = None;
    for (at, &number) in numbers.iter().enumerate() {
        if app.cancel().is_canceled() {
            return Err(ExitError::new(Outcome::Interrupted, "stopped").into());
        }
        if at > 0 && app.step_between().await {
            return Err(ExitError::new(Outcome::Interrupted, "stopped").into());
        }
        let (_, entry) = tray.entry(number)?;
        let saved = match items(app, tray, entry).await {
            Ok(items) if items.is_empty() => {
                host::info(&empty_highlight(tray, number));
                continue;
            }
            Ok(items) => {
                host::info(&format!(
                    "Highlight {number} {}- {}",
                    titled(entry),
                    match items.len() {
                        1 => "1 item".to_string(),
                        n => format!("{n} items"),
                    }
                ));
                let all: Vec<usize> = (1..=items.len()).collect();
                media::download_many(
                    app,
                    stem_of(tray, number),
                    items,
                    all,
                    destination,
                    &media::Videos::Compat { say_how: false },
                )
                .await
                .map(|_| ())
            }
            Err(e) => Err(e),
        };
        let Err(e) = saved else { continue };
        // The person, not the server: stopped as the downloads stop.
        if media::was_canceled(&e) {
            return Err(e);
        }
        failed.push(format!("highlight {number}: {e}"));
        // **Past a failure, not past a refusal**, whether the highlight's
        // read or one of its files met it.
        if media::is_a_refusal(&e) {
            stopped_by = Some(crate::foundations::exit::exit_code_for(&e));
            not_tried = &numbers[at + 1..];
            break;
        }
    }
    if failed.is_empty() {
        return Ok(Outcome::Ok);
    }
    Err(ExitError::new(
        stopped_by.unwrap_or(Outcome::Error),
        media::not_saved(&failed, not_tried, numbers.len()),
    )
    .into())
}

/// The tray of the account `typed` names: its profile, then its tray.
pub async fn tray(app: &Acting, typed: &str, viewer: Pk, known: Option<Pk>) -> Result<Fetched> {
    let info = app
        .client()
        .profile_named(target::clean(typed), known)
        .await?;
    // A private account serves its reels only to its followers, and asking
    // would spend a request on an empty answer and then say "none" for an
    // account that has some.
    if !target::shown_to(&info, viewer) {
        return Ok(Fetched::Hidden {
            username: info.username,
        });
    }
    Ok(Fetched::Tray(Tray {
        entries: entries(app, &info).await?,
        username: info.username,
    }))
}

/// The tray of the account `info` is, which shows it to the viewer
/// (`target::shown_to`, the caller's to check).
///
/// **A profile that says it has none is not asked**: zero is an answer it
/// already gave, and the tray would spend a request on an empty list.
pub(crate) async fn entries(app: &Acting, info: &WebProfileInfo) -> Result<Vec<Highlight>> {
    if info.highlight_reel_count == Some(0) {
        return Ok(Vec::new());
    }
    let tray = app
        .client()
        .highlights_tray(info.id, &info.username)
        .await?;
    Ok(tray
        .into_iter()
        .map(|h| Highlight {
            cover: cover_of(&h),
            id: h.id,
            title: printable(h.title.as_deref().unwrap_or("")),
            declared_items: h.media_count,
            created_at: h.created_at,
            updated_at: h.updated_timestamp,
        })
        .collect())
}

/// The items of `entry`, one of `tray`'s; none when it no longer exists.
pub async fn items(app: &Acting, tray: &Tray, entry: &Highlight) -> Result<Vec<Story>> {
    let ids: Vec<String> = tray.entries.iter().map(|e| e.id.clone()).collect();
    let Some(reel) = app
        .client()
        .highlight(&entry.id, &ids, &tray.username)
        .await?
    else {
        return Ok(Vec::new());
    };
    Ok(reel.items.iter().map(story_from).collect())
}

/// The address of `highlight`'s cover, the square picture the profile
/// shows above its title, as the tray hands it out
/// (`cover_media.cropped_image_version`, on the REST and GraphQL trays
/// alike).
pub fn cover_of(highlight: &snob_ig::model::Highlight) -> Option<String> {
    highlight
        .cover_media
        .as_ref()?
        .cropped_image_version
        .as_ref()
        .map(|v| v.url.clone())
        .filter(|url| !url.is_empty())
}

/// A tray of two, one titled with its count declared and one untitled:
/// snob-core's sample as the engine holds it.
#[cfg(any(test, feature = "samples"))]
pub fn populated_tray() -> Listed {
    let entry = |id: &str, title: &str, declared_items, created_at, updated_at| Highlight {
        id: id.into(),
        title: title.into(),
        declared_items,
        created_at,
        updated_at,
        cover: Some("https://cdn.example/cover.jpg".into()),
    };
    Listed::Tray {
        fetched: Fetched::Tray(Tray {
            username: "someone".into(),
            entries: vec![
                entry(
                    "highlight:1",
                    "trip",
                    Some(5),
                    Some(Epoch::new(1_773_400_000)),
                    Some(Epoch::new(1_773_489_600)),
                ),
                entry("highlight:2", "", None, None, None),
            ],
        }),
        pictures: Vec::new(),
    }
}

/// What the first highlight of [`populated_tray`] holds: snob-core's sample
/// as the engine holds it.
#[cfg(any(test, feature = "samples"))]
pub fn populated_items() -> Listed {
    use crate::actions::media::Kind;
    let Listed::Tray {
        fetched: Fetched::Tray(tray),
        ..
    } = populated_tray()
    else {
        unreachable!("a tray that is shown");
    };
    let story = |number: usize, kind, mentions: &[&str]| Story {
        pk: format!("40{number}"),
        kind,
        taken_at: Epoch::new(1_773_489_600),
        expiring_at: None,
        url: Some(format!("https://cdn.example/item{number}.jpg")),
        mentions: mentions.iter().map(ToString::to_string).collect(),
        thumb: Some("https://cdn.example/thumb.jpg".into()),
        best: None,
    };
    Listed::Items {
        tray,
        number: 1,
        items: vec![story(1, Kind::Photo, &["a"]), story(2, Kind::Video, &[])],
        pictures: Vec::new(),
    }
}

/// Read by no code: it exists for the documents guard (`snob-core`'s
/// `tests/documents.rs`), which wants a sample beside every `impl Document`,
/// this engine value's included.
#[cfg(any(test, feature = "samples"))]
pub fn samples() -> Vec<snob_core::doc::Sample> {
    let tray: Listed = populated_tray();
    vec![
        ("highlights", tray.to_json()),
        ("highlights_items", populated_items().to_json()),
        (
            "highlights_hidden",
            Listed::Tray {
                fetched: Fetched::Hidden {
                    username: "someone".into(),
                },
                pictures: Vec::new(),
            }
            .to_json(),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions::media::Kind;

    /// What a front is handed prints the tray's document or the
    /// highlight's, snob-core's own samples: a cover, a thumbnail and the
    /// pictures read beside them are no part of either.
    #[test]
    fn the_tray_and_a_highlights_items_serialize_to_the_contract_shape() {
        let tray = populated_tray();
        assert_eq!(tray.to_json(), doc::tray().to_json());
        insta::assert_snapshot!(
            "tray",
            serde_json::to_string_pretty(&tray.to_json()).unwrap()
        );
        let items = populated_items();
        assert_eq!(items.to_json(), doc::highlight_items().to_json());
        insta::assert_snapshot!(
            "items",
            serde_json::to_string_pretty(&items.to_json()).unwrap()
        );
        assert_eq!(samples()[2].1["highlights"], serde_json::Value::Null);
    }

    fn entry(id: &str, title: &str) -> Highlight {
        Highlight {
            id: id.into(),
            title: title.into(),
            declared_items: None,
            created_at: None,
            updated_at: None,
            cover: None,
        }
    }

    fn tray_of(entries: Vec<Highlight>) -> Tray {
        Tray {
            username: "someone".into(),
            entries,
        }
    }

    /// A highlight's number on an account with none is answered with the
    /// empty tray, on every front, whatever the number; on a tray that has
    /// some, a number past it is refused. A download of one highlight's
    /// files is refused on an empty tray, with the same sentence.
    #[test]
    fn an_empty_tray_with_a_number_is_one_answer() {
        let empty = tray_of(Vec::new());
        for number in [None, Some(1), Some(9)] {
            assert_eq!(empty.shown(number).unwrap(), Shown::Tray, "{number:?}");
        }
        assert_eq!(
            empty.entry(1).unwrap_err().to_string(),
            "there is no highlight 1: @someone has no highlights"
        );

        let two = tray_of(vec![entry("highlight:1", "trip"), entry("highlight:2", "")]);
        assert_eq!(two.shown(None).unwrap(), Shown::Tray);
        assert_eq!(
            two.shown(Some(2)).unwrap(),
            Shown::Entry {
                number: 2,
                entry: &two.entries[1]
            }
        );
        for asked in [0, 3] {
            assert_eq!(
                two.shown(Some(asked)).unwrap_err().to_string(),
                format!("there is no highlight {asked}: @someone has 2 highlights")
            );
            assert_eq!(
                two.entry(asked).unwrap_err().to_string(),
                format!("there is no highlight {asked}: @someone has 2 highlights")
            );
        }
        assert_eq!(two.entry(1).unwrap(), (1, &two.entries[0]));
    }

    /// The tray, a hidden one and a highlight's items, built by the engine:
    /// snob-core's samples, the covers and thumbnails left out of them.
    #[test]
    fn the_tray_and_its_items_are_the_contracts_documents() {
        let tray = tray_of(vec![
            Highlight {
                declared_items: Some(5),
                created_at: Some(Epoch::new(1_773_400_000)),
                updated_at: Some(Epoch::new(1_773_489_600)),
                cover: Some("https://cdn.example/cover.jpg".into()),
                ..entry("highlight:1", "trip")
            },
            entry("highlight:2", ""),
        ]);
        assert_eq!(tray.document(), doc::tray());
        assert_eq!(Fetched::Tray(tray.clone()).document(), doc::tray());
        let hidden = Fetched::Hidden {
            username: "someone".into(),
        };
        assert_eq!(
            hidden.document().to_json(),
            serde_json::json!({"username": "someone", "highlights": null})
        );

        let item = |number: usize, kind, mentions: &[&str]| Story {
            pk: format!("40{number}"),
            kind,
            taken_at: Epoch::new(1_773_489_600),
            expiring_at: Some(Epoch::new(1_773_662_400)),
            url: Some(format!("https://cdn.example/item{number}.jpg")),
            mentions: mentions.iter().map(ToString::to_string).collect(),
            thumb: Some("https://cdn.example/thumb.jpg".into()),
            best: None,
        };
        let items = [item(1, Kind::Photo, &["a"]), item(2, Kind::Video, &[])];
        assert_eq!(
            tray.items_document(1, &tray.entries[0], &items),
            doc::highlight_items()
        );
        assert_eq!(
            tray.items_holder(1, &items).no_such(5).to_string(),
            "there is no item 5: highlight 1 of @someone holds 2 items"
        );
    }

    /// A highlight's cover is the tray's cropped picture, and nothing when
    /// the tray gives none or an empty address.
    #[test]
    fn a_highlights_cover_is_its_cropped_picture() {
        let tray: snob_ig::model::HighlightsTray = serde_json::from_value(serde_json::json!({
            "tray": [
                {"id": "highlight:1", "cover_media": {"cropped_image_version":
                    {"url": "https://x.cdninstagram.com/cover.jpg", "width": 150, "height": 150}}},
                {"id": "highlight:2", "cover_media": null},
                {"id": "highlight:3", "cover_media": {"cropped_image_version": {"url": ""}}},
            ]
        }))
        .unwrap();
        let covers: Vec<Option<String>> = tray.tray.iter().map(cover_of).collect();
        assert_eq!(
            covers,
            [
                Some("https://x.cdninstagram.com/cover.jpg".to_string()),
                None,
                None
            ]
        );
    }
}

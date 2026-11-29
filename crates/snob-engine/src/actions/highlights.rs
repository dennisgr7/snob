//! The reels an account kept on its profile (`snob highlights`, the row of
//! them on a profile's page): the tray and what one of its entries holds,
//! one read for every front.
//!
//! **Reading a highlight does not mark it as seen**
//! (`crates/snob-core/tests/no_seen.rs`). **A private account the viewer does
//! not follow is told apart from an account with nothing kept**: its tray is
//! never asked for ([`Fetched::Hidden`]). **On an empty tray a highlight's
//! number is set aside** and the tray is the answer ([`Tray::shown`]).

use anyhow::Result;
use snob_core::doc::media as doc;
use snob_core::model::printable;
use snob_core::{Epoch, Pk};
use snob_ig::client::IgClient;
use snob_ig::model::WebProfileInfo;

use crate::actions::lists::target;
use crate::actions::media::{Holder, Story, story_from};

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

/// The tray of the account `typed` names: its profile, then its tray.
pub async fn tray(
    client: &IgClient,
    typed: &str,
    viewer: Pk,
    known: Option<Pk>,
) -> Result<Fetched> {
    let info = client.profile_named(target::clean(typed), known).await?;
    // A private account serves its reels only to its followers, and asking
    // would spend a request on an empty answer and then say "none" for an
    // account that has some.
    if !target::shown_to(&info, viewer) {
        return Ok(Fetched::Hidden {
            username: info.username,
        });
    }
    Ok(Fetched::Tray(Tray {
        entries: entries(client, &info).await?,
        username: info.username,
    }))
}

/// The tray of the account `info` is, which shows it to the viewer
/// (`target::shown_to`, the caller's to check).
///
/// **A profile that says it has none is not asked**: zero is an answer it
/// already gave, and the tray would spend a request on an empty list.
pub(crate) async fn entries(client: &IgClient, info: &WebProfileInfo) -> Result<Vec<Highlight>> {
    if info.highlight_reel_count == Some(0) {
        return Ok(Vec::new());
    }
    let tray = client.highlights_tray(info.id, &info.username).await?;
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
pub async fn items(client: &IgClient, tray: &Tray, entry: &Highlight) -> Result<Vec<Story>> {
    let ids: Vec<String> = tray.entries.iter().map(|e| e.id.clone()).collect();
    let Some(reel) = client.highlight(&entry.id, &ids, &tray.username).await? else {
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

#[cfg(test)]
mod tests {
    use snob_core::doc::Document as _;

    use super::*;
    use crate::actions::media::Kind;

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

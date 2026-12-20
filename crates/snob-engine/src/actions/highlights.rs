use anyhow::Result;
use snob_core::doc::Document;
use snob_core::doc::media as doc;
use snob_core::model::printable;
use snob_core::{Epoch, Pk};
use snob_ig::model::WebProfileInfo;

use crate::actions::lists::target;
use crate::actions::media::{Holder, Story, story_from};
use crate::session::app::Acting;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Highlight {
    pub id: String,
    pub title: String,
    pub declared_items: Option<u64>,
    pub created_at: Option<Epoch>,
    pub updated_at: Option<Epoch>,
    pub cover: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Tray {
    pub username: String,
    pub entries: Vec<Highlight>,
}

#[derive(Debug, Clone)]
pub enum Fetched {
    Tray(Tray),
    Hidden { username: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shown<'a> {
    Tray,
    Entry { number: usize, entry: &'a Highlight },
}

#[derive(Debug, Clone)]
pub enum Listed {
    Tray {
        fetched: Fetched,
        pictures: Vec<serde_json::Value>,
    },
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
                Err(_) => tray.document().to_json(),
            },
        }
    }
}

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

    pub fn entry(&self, number: usize) -> Result<(usize, &Highlight)> {
        number
            .checked_sub(1)
            .and_then(|index| self.entries.get(index))
            .map(|entry| (number, entry))
            .ok_or_else(|| self.holder().no_such(number))
    }

    pub fn holder(&self) -> Holder<'_> {
        Holder::Tray {
            username: &self.username,
            highlights: self.entries.len(),
        }
    }

    pub fn items_holder(&self, number: usize, items: &[Story]) -> Holder<'_> {
        Holder::Highlight {
            username: &self.username,
            number,
            items: items.len(),
        }
    }
}

pub fn stem_of(tray: &Tray, number: usize) -> String {
    format!("{}-{number}", printable(&tray.username))
}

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

pub fn titled(entry: &Highlight) -> String {
    if entry.title.is_empty() {
        String::new()
    } else {
        format!("(\"{}\") ", entry.title)
    }
}

pub async fn tray(app: &Acting, typed: &str, viewer: Pk, known: Option<Pk>) -> Result<Fetched> {
    let info = app
        .client()
        .profile_named(target::clean(typed), known)
        .await?;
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

pub fn cover_of(highlight: &snob_ig::model::Highlight) -> Option<String> {
    highlight
        .cover_media
        .as_ref()?
        .cropped_image_version
        .as_ref()
        .map(|v| v.url.clone())
        .filter(|url| !url.is_empty())
}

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
        viewed: Default::default(),
    };
    Listed::Items {
        tray,
        number: 1,
        items: vec![story(1, Kind::Photo, &["a"]), story(2, Kind::Video, &[])],
        pictures: Vec::new(),
    }
}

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
            viewed: Default::default(),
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

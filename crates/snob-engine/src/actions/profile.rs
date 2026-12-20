use std::path::PathBuf;

use anyhow::{Result, anyhow};
use serde::Serialize;
use snob_core::doc::{self, Document};
use snob_core::model::{User, printable};
use snob_core::outcome::Outcome;
use snob_core::{Epoch, Pk};
use snob_ig::error::IgError;
use snob_ig::model::web::RouteAnswer;
use snob_ig::model::{Via, WebProfileInfo};
use snob_ig::pace::Pace;

use crate::actions::highlights::{self, Highlight};
use crate::actions::lists::target;
use crate::actions::media::{self, Story};
use crate::actions::stories;
use crate::foundations::exit::ExitError;
use crate::session::app::Acting;
use crate::session::cache::Drawing;

const MUTUAL_PAGE_CAP: usize = 10;

#[derive(Debug)]
pub struct Profile {
    pub pk: Pk,
    pub username: String,
    pub full_name: Option<String>,
    pub biography: Option<String>,
    pub external_url: Option<String>,
    pub is_private: bool,
    pub is_verified: bool,
    pub category: Option<String>,
    pub followers: Option<u64>,
    pub following: Option<u64>,
    pub posts: Option<u64>,
    pub relation: Option<Relation>,
    pub mutual: Option<Mutual>,
    pub highlights: Visibility<Vec<Highlight>>,
    pub pfp_url: Option<String>,
    pub pfp_full_size: Option<String>,
    pub pfp_small: Option<String>,
    pub pfp_anonymous: bool,
    pub story_up: bool,
    pub stories: Option<Visibility<Vec<Story>>>,
    pub read_at: Epoch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Relation {
    pub you_follow: bool,
    pub follows_you: bool,
    pub you_requested: bool,
    pub they_requested: bool,
}

#[derive(Debug, Default)]
pub struct Mutual {
    pub count: u64,
    pub preview: Vec<String>,
    pub people: Vec<User>,
    pub complete: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Visibility<T> {
    Shown(T),
    Hidden,
}

impl Profile {
    pub fn stories_up(&self) -> Option<Visibility<usize>> {
        Some(match self.stories.as_ref()? {
            Visibility::Shown(items) => Visibility::Shown(items.len()),
            Visibility::Hidden => Visibility::Hidden,
        })
    }

    pub fn document(&self) -> doc::profile::Profile {
        let highlights = match &self.highlights {
            Visibility::Shown(list) => Some(
                list.iter()
                    .enumerate()
                    .map(|(index, h)| doc::profile::HighlightRow {
                        number: index + 1,
                        id: h.id.clone(),
                        title: h.title.clone(),
                        items: h.declared_items,
                        updated_at: h.updated_at,
                    })
                    .collect(),
            ),
            Visibility::Hidden => None,
        };
        let stories_up = match self.stories_up() {
            Some(Visibility::Shown(n)) => Some(n),
            Some(Visibility::Hidden) | None => None,
        };
        doc::profile::Profile {
            username: self.username.clone(),
            full_name: self.full_name.clone(),
            biography: self.biography.clone(),
            external_url: self.external_url.clone(),
            private: self.is_private,
            verified: self.is_verified,
            category: self.category.clone(),
            counts: doc::profile::Counts {
                followers: self.followers,
                following: self.following,
                posts: self.posts,
            },
            relation: self.relation.map(|r| doc::profile::Relation {
                you_follow: r.you_follow,
                follows_you: r.follows_you,
                you_requested: r.you_requested,
                they_requested: r.they_requested,
            }),
            followed_by: self.mutual.as_ref().map(|m| doc::profile::FollowedBy {
                count: m.count,
                accounts: m.people.clone(),
                complete: m.complete,
            }),
            highlights,
            stories_up,
            hidden: !matches!(self.highlights, Visibility::Shown(_)),
            read_at: self.read_at,
        }
    }
}

impl Document for Profile {
    const NAME: &'static str = "profile";
    fn to_json(&self) -> serde_json::Value {
        doc::json(&self.document())
    }
}

#[derive(Debug)]
pub struct Read {
    pub profile: Profile,
    pub requests: u32,
}

impl Document for Read {
    const NAME: &'static str = "profile";
    fn to_json(&self) -> serde_json::Value {
        self.profile.to_json()
    }
}

#[derive(Debug)]
pub struct Page {
    pub read: Read,
    pub picture: Option<PathBuf>,
    pub covers: Vec<(String, Option<PathBuf>)>,
}

impl Document for Page {
    const NAME: &'static str = "profile";
    fn to_json(&self) -> serde_json::Value {
        self.read.to_json()
    }
}

pub async fn page(app: &Acting, read: Read) -> Page {
    let keeper = app.cache();
    let profile = &read.profile;
    let picture = match &keeper {
        Some(keeper) => {
            keeper
                .small_picture(
                    app,
                    profile.pk,
                    profile.pfp_small.as_deref(),
                    profile.pfp_anonymous,
                )
                .await
        }
        None => None,
    };
    let mut covers = Vec::new();
    if let Visibility::Shown(tray) = &profile.highlights {
        for highlight in tray {
            let cover = match (&keeper, highlight.cover.as_deref()) {
                (Some(keeper), Some(address)) => {
                    keeper
                        .fetch_drawing(app, Drawing::Cover, &highlight.id, address)
                        .await
                }
                _ => None,
            };
            covers.push((highlight.id.clone(), cover));
        }
    }
    Page {
        read,
        picture,
        covers,
    }
}

pub async fn largest(app: &Acting, pk: Pk) -> Option<PathBuf> {
    let paths = app.app_paths()?;
    let viewer = app.viewer().pk;
    let key = pk.to_string();
    if let Some(kept) = crate::session::cache::drawing(paths, viewer, Drawing::Largest, &key) {
        return Some(kept);
    }
    let small = || crate::session::cache::picture(paths, viewer, pk);
    let Some((username, at)) = crate::session::cache::largest_at(paths, viewer, pk) else {
        return small();
    };
    let kept = match (
        picture(app, pk, &username, at.fallback, at.full_size).await,
        app.cache(),
    ) {
        (Ok(picture), Some(keeper)) => keeper.drawing(Drawing::Largest, &key, &picture.bytes),
        (Ok(_), None) => None,
        (Err(_), _) => {
            tracing::debug!("the largest picture was not fetched");
            None
        }
    };
    kept.or_else(small)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MutualPolicy {
    WalkNow,
    Defer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reads {
    pub mutual: MutualPolicy,
    pub stories: bool,
}

impl Reads {
    pub fn all(mutual: MutualPolicy) -> Self {
        Self {
            mutual,
            stories: true,
        }
    }
}

pub async fn read(app: &Acting, typed: &str, reads: Reads, known: Option<Pk>) -> Result<Profile> {
    let name = target::clean(typed);
    let info = match app.profile_named(name, known).await {
        Err(missing @ IgError::NotFound { what: Some(_) })
            if snob_ig::allowlist::profile_name(name) =>
        {
            return Err(not_shown(app, name, missing).await);
        }
        read => read?,
    };
    let profile = of(app, info, app.viewer().pk, reads).await?;
    if let Some(keeper) = app.cache() {
        keeper.tray(profile.pk, &profile.highlights);
    }
    Ok(profile)
}

async fn not_shown(app: &Acting, name: &str, missing: IgError) -> anyhow::Error {
    let shown = printable(name);
    match app.client().signed_out(name).await {
        Ok(RouteAnswer::Pk(_)) => ExitError::new(
            Outcome::Error,
            format!(
                "the account \"{shown}\" blocks you: Instagram shows its profile to anybody \
                 signed out, and nothing of it to you"
            ),
        )
        .with_reason("blocks_viewer")
        .into(),
        Ok(RouteAnswer::NoProfile) => ExitError::new(
            Outcome::Error,
            format!(
                "the account \"{shown}\" does not exist, or is deactivated: nobody signed out \
                 is shown it either"
            ),
        )
        .with_reason("no_such_account")
        .into(),
        Err(
            e @ (IgError::Canceled
            | IgError::InCooldown { .. }
            | IgError::Budget(_)
            | IgError::WaitTooLong { .. }),
        ) => e.into(),
        Err(IgError::BrowserOnly { .. }) => missing.into(),
        told => {
            if let Err(e) = &told {
                tracing::debug!(error = %e, "the signed-out look failed");
            }
            ExitError::new(
                Outcome::Error,
                format!("the account \"{shown}\" does not exist, or is not shown to you"),
            )
            .with_hint(
                "whether it blocks you could not be told: Instagram showed nothing to read to \
                 anybody signed out",
            )
            .with_reason("no_such_account")
            .into()
        }
    }
}

pub async fn fetch(
    app: &Acting,
    typed: &str,
    viewer: Pk,
    reads: Reads,
    known: Option<Pk>,
) -> Result<Profile> {
    let info = app
        .client()
        .profile_named(target::clean(typed), known)
        .await?;
    of(app, info, viewer, reads).await
}

async fn of(app: &Acting, info: WebProfileInfo, viewer: Pk, reads: Reads) -> Result<Profile> {
    let own = info.id == viewer;
    let is_private = info.is_private.unwrap_or(false);
    let you_follow = info.followed_by_viewer.unwrap_or(false);

    let visible = target::shown_to(&info, viewer);

    let relation = (!own).then(|| Relation {
        you_follow,
        follows_you: info.follows_viewer.unwrap_or(false),
        you_requested: info.requested_by_viewer.unwrap_or(false),
        they_requested: info.has_requested_viewer.unwrap_or(false),
    });

    let mutual_count = info.mutual.as_ref().map(|m| m.count).unwrap_or(0);
    let mutual_preview: Vec<String> = info
        .mutual
        .as_ref()
        .map(|m| m.names().map(printable).collect())
        .unwrap_or_default();
    let mutual = if own {
        None
    } else {
        Some(match reads.mutual {
            MutualPolicy::WalkNow => {
                mutuals(app, info.id, &info.username, mutual_count, mutual_preview).await?
            }
            MutualPolicy::Defer => Mutual {
                count: mutual_count,
                preview: mutual_preview,
                people: Vec::new(),
                complete: false,
            },
        })
    };

    let highlights = if visible {
        Visibility::Shown(highlights::entries(app, &info).await?)
    } else {
        Visibility::Hidden
    };

    let story_up = visible && info.latest_reel_media.is_some_and(|at| at > 0);
    let stories = if !reads.stories {
        None
    } else if visible && info.latest_reel_media == Some(0) {
        Some(Visibility::Shown(Vec::new()))
    } else if visible {
        Some(Visibility::Shown(
            stories::of(app, info.id, &info.username).await?,
        ))
    } else {
        Some(Visibility::Hidden)
    };

    let text = sanitize(&info);
    Ok(Profile {
        pk: info.id,
        username: text.username,
        full_name: text.full_name,
        biography: text.biography,
        external_url: text.external_url,
        is_private,
        is_verified: info.is_verified.unwrap_or(false),
        category: text.category,
        followers: info.follower_count(),
        following: info.following_count(),
        posts: info.posts.map(|e| e.count),
        relation,
        mutual,
        highlights,
        pfp_url: info
            .profile_pic_url_hd
            .clone()
            .or(info.profile_pic_url.clone()),
        pfp_full_size: full_size_of(&info),
        pfp_small: info.profile_pic_url.clone(),
        pfp_anonymous: info.anonymous_picture == Some(true),
        story_up,
        stories,
        read_at: snob_core::clock::now(),
    })
}

pub async fn mutuals(
    app: &Acting,
    pk: Pk,
    username: &str,
    count: u64,
    preview: Vec<String>,
) -> Result<Mutual> {
    if count == 0 {
        return Ok(Mutual {
            count,
            preview,
            people: Vec::new(),
            complete: true,
        });
    }

    let client = app.client();
    if crate::actions::lists::rest_before_a_page(app, "the list").await? {
        return Err(snob_ig::error::IgError::Canceled.into());
    }
    if client.dwell_before_a_list(&Pace::default()).await {
        return Err(snob_ig::error::IgError::Canceled.into());
    }
    client.open_list(username, true).await?;

    let mut people: Vec<User> = Vec::new();
    let mut cursor: Option<String> = None;
    let mut complete = false;
    for page_number in 0..MUTUAL_PAGE_CAP {
        if page_number > 0
            && (crate::actions::lists::rest_before_a_page(app, "the list").await?
                || client.step_between(&Pace::default()).await)
        {
            return Err(snob_ig::error::IgError::Canceled.into());
        }
        let page = client
            .mutual_followers_page(pk, username, cursor.as_deref())
            .await?;
        people.extend(page.users.iter().map(User::from));
        client
            .pacer()
            .page_walked(&Pace::default(), snob_core::clock::now_ms())
            .await?;
        match page.next_max_id.filter(|c| !c.is_empty()) {
            Some(next) => cursor = Some(next),
            None => {
                complete = true;
                break;
            }
        }
    }
    Ok(Mutual {
        count,
        preview,
        people,
        complete,
    })
}

pub struct Picture {
    pub username: String,
    pub url: String,
    pub bytes: Vec<u8>,
    pub source: Source,
}

impl Picture {
    pub fn extension(&self) -> &'static str {
        media::extension_of(&self.bytes)
    }

    pub fn document(&self, saved: Option<doc::media::SavedPicture>) -> doc::media::Picture {
        let (width, height) = match &self.source {
            Source::FullSize { size: Some((w, h)) } => (Some(*w), Some(*h)),
            _ => (None, None),
        };
        doc::media::Picture {
            username: self.username.clone(),
            full_size: matches!(self.source, Source::FullSize { .. }),
            width,
            height,
            bytes: self.bytes.len(),
            saved,
        }
    }
}

#[derive(Debug)]
pub struct Pictured {
    pub picture: Picture,
    pub saved: Option<doc::media::SavedPicture>,
}

impl Document for Pictured {
    const NAME: &'static str = "picture";
    fn to_json(&self) -> serde_json::Value {
        self.picture.document(self.saved.clone()).to_json()
    }
}

impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Picture")
            .field("username", &self.username)
            .field("url", &self.url)
            .field("bytes", &self.bytes.len())
            .field("source", &self.source)
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    FullSize { size: Option<(u32, u32)> },
    Smaller { why: Option<String> },
}

pub(crate) struct Sanitized {
    pub(crate) username: String,
    pub(crate) full_name: Option<String>,
    pub(crate) biography: Option<String>,
    pub(crate) external_url: Option<String>,
    pub(crate) category: Option<String>,
}

pub(crate) fn sanitize(info: &WebProfileInfo) -> Sanitized {
    let said = |text: Option<&str>| text.map(printable).filter(|s| !s.is_empty());
    Sanitized {
        username: printable(&info.username),
        full_name: said(info.full_name.as_deref()),
        biography: info
            .biography
            .as_deref()
            .map(|bio| bio.lines().map(printable).collect::<Vec<_>>().join("\n"))
            .filter(|s| !s.trim().is_empty()),
        external_url: said(info.external_url.as_deref()),
        category: said(info.category_name.as_deref()),
    }
}

pub async fn picture_named(app: &Acting, typed: &str, known: Option<Pk>) -> Result<Picture> {
    let profile = app
        .client()
        .profile_named(target::clean(typed), known)
        .await?;
    picture_of(app, profile).await
}

pub(crate) async fn picture_of(app: &Acting, profile: WebProfileInfo) -> Result<Picture> {
    if profile.anonymous_picture == Some(true) {
        return Err(no_picture(&profile.username));
    }
    let full_size = full_size_of(&profile);
    picture(
        app,
        profile.id,
        &profile.username,
        profile.profile_pic_url_hd.or(profile.profile_pic_url),
        full_size,
    )
    .await
}

pub fn full_size_of(profile: &WebProfileInfo) -> Option<String> {
    if profile.via == Via::Graph {
        profile.profile_pic_url_hd.clone()
    } else {
        None
    }
}

pub fn no_picture(username: &str) -> anyhow::Error {
    anyhow!("@{} has no profile picture", printable(username))
}

pub async fn picture(
    app: &Acting,
    pk: Pk,
    username: &str,
    fallback: Option<String>,
    full_size: Option<String>,
) -> Result<Picture> {
    let client = app.client();
    if let Some(url) = full_size {
        let bytes = client.download(&url).await?;
        return Ok(Picture {
            username: username.to_string(),
            url,
            bytes,
            source: Source::FullSize { size: None },
        });
    }
    let (full_size, why_not) = if client.has_page() {
        (
            None,
            Some("the profile named no full-size picture".to_string()),
        )
    } else {
        match client.user_info(pk).await {
            Ok(info) => (info.and_then(|i| i.hd_profile_pic_url_info), None),
            Err(e) => (None, Some(e.to_string())),
        }
    };

    let (url, source) = match full_size {
        Some(p) => (
            p.url,
            Source::FullSize {
                size: p.width.zip(p.height),
            },
        ),
        None => match fallback {
            Some(url) => (url, Source::Smaller { why: why_not }),
            None => return Err(no_picture(username)),
        },
    };

    let bytes = client.download(&url).await?;
    Ok(Picture {
        username: username.to_string(),
        url,
        bytes,
        source,
    })
}

#[cfg(any(test, feature = "samples"))]
pub fn populated() -> Profile {
    let friend = |pk: u64, name: &str| User {
        pk: Pk::new(pk),
        username: name.into(),
        full_name: Some("Friend Name".into()),
        is_private: Some(false),
        is_verified: Some(true),
        pfp_url: Some("https://cdn.example/friend.jpg".into()),
        pfp_anonymous: None,
        you_follow: None,
        you_requested: None,
    };
    Profile {
        pk: Pk::new(7),
        username: "someone".into(),
        full_name: Some("Some One".into()),
        biography: Some("first line\nsecond line".into()),
        external_url: Some("https://example.test/me".into()),
        is_private: true,
        is_verified: false,
        category: Some("Photographer".into()),
        followers: Some(244),
        following: Some(319),
        posts: Some(0),
        relation: Some(Relation {
            you_follow: true,
            follows_you: true,
            you_requested: false,
            they_requested: false,
        }),
        mutual: Some(Mutual {
            count: 33,
            preview: ["ana", "luis", "eva"].map(String::from).to_vec(),
            people: vec![
                friend(10, "pat"),
                friend(11, "ana"),
                friend(12, "luis"),
                friend(13, "eva"),
            ],
            complete: false,
        }),
        highlights: Visibility::Shown(vec![Highlight {
            id: "highlight:1".into(),
            title: "trip".into(),
            declared_items: Some(5),
            created_at: None,
            updated_at: Some(Epoch::new(1_773_489_600)),
            cover: Some("https://cdn.example/cover.jpg".into()),
        }]),
        pfp_url: Some("https://cdn.example/pfp.jpg".into()),
        pfp_full_size: Some("https://cdn.example/pfp-full.jpg".into()),
        pfp_small: None,
        pfp_anonymous: false,
        story_up: true,
        stories: Some(Visibility::Shown(vec![Story {
            pk: "1".into(),
            kind: media::Kind::Photo,
            taken_at: Epoch::new(1_773_576_000),
            expiring_at: Some(Epoch::new(1_773_662_400)),
            url: Some("https://cdn.example/story.jpg".into()),
            mentions: vec!["friend".into()],
            thumb: Some("https://cdn.example/story-thumb.jpg".into()),
            best: None,
            viewed: media::Viewed::default(),
        }])),
        read_at: Epoch::new(1_773_576_000),
    }
}

#[cfg(any(test, feature = "samples"))]
pub fn samples() -> Vec<doc::Sample> {
    let read = Read {
        profile: populated(),
        requests: 4,
    };
    let pictured: Pictured = populated_picture();
    let page = Page {
        read: Read {
            profile: populated(),
            requests: 4,
        },
        picture: Some(PathBuf::from("/home/me/cache/pictures/7.jpg")),
        covers: Vec::new(),
    };
    vec![
        (Profile::NAME, populated().to_json()),
        ("profile_read", read.to_json()),
        ("profile_page", page.to_json()),
        ("picture", pictured.to_json()),
    ]
}

#[cfg(any(test, feature = "samples"))]
pub fn populated_picture() -> Pictured {
    Pictured {
        picture: Picture {
            username: "someone".into(),
            url: "https://cdn.example/picture.jpg".into(),
            bytes: vec![0; 123_456],
            source: Source::FullSize {
                size: Some((1080, 1080)),
            },
        },
        saved: Some(doc::media::SavedPicture {
            directory: Some("/home/me/pictures".into()),
            file: "someone-0123456789ab.jpg".into(),
            already: false,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(feature = "testing")]
    #[tokio::test]
    async fn a_profile_not_shown_is_looked_at_signed_out() {
        use snob_core::doc::error::Reason;
        use snob_core::session::{Session, SessionOrigin};
        use snob_fake_ig::world::{ME, SOMEONE, World};

        let world = World::new();
        world.blocks_the_viewer(SOMEONE);
        let server = world.serve_web().await;
        let session = Session::from_sessionid(
            &format!("{ME}%3Ablocks%3A20"),
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36              (KHTML, like Gecko) Chrome/138.0.0.0 Safari/537.36",
            SessionOrigin::Paste,
        )
        .unwrap();
        let tab = snob_fake_ig::tab::TestTab::new(&world, &session);
        let client = snob_ig::client::IgClient::new(session, snob_ig::pace::Pacer::unlimited())
            .unwrap()
            .with_base_url(server.uri().parse().unwrap())
            .with_page(std::sync::Arc::new(tab));
        let app = Acting::for_test(
            client,
            crate::store::db::Store::in_memory().unwrap(),
            crate::session::app::Viewer {
                pk: Pk::new(ME),
                username: Some("me".into()),
            },
        );
        let reads = Reads::all(MutualPolicy::Defer);
        let reason = |error: &anyhow::Error| crate::foundations::exit::Failure::read(error).reason;

        let blocked = read(&app, "someone", reads, None).await.unwrap_err();
        assert_eq!(reason(&blocked), Some(Reason::BlocksViewer), "{blocked:#}");
        assert!(blocked.to_string().contains("blocks you"), "{blocked:#}");

        let nobody = read(&app, "nobody.at.all", reads, None).await.unwrap_err();
        assert_eq!(reason(&nobody), Some(Reason::NoSuchAccount), "{nobody:#}");
        assert!(nobody.to_string().contains("deactivated"), "{nobody:#}");
    }

    #[test]
    fn a_populated_profile_serializes_to_the_contract_shape() {
        insta::assert_snapshot!(serde_json::to_string_pretty(&populated().to_json()).unwrap());
    }

    #[test]
    fn a_fetched_picture_serializes_to_the_contract_shape() {
        let pictured = populated_picture();
        assert_eq!(pictured.to_json(), doc::media::picture().to_json());
        insta::assert_snapshot!(serde_json::to_string_pretty(&pictured.to_json()).unwrap());
        let smaller = Picture {
            source: Source::Smaller { why: None },
            ..pictured.picture
        };
        let told = smaller.document(None);
        assert!(!told.full_size);
        assert_eq!((told.width, told.height, told.saved), (None, None, None));
    }

    #[test]
    fn the_populated_profile_is_the_documents_own_sample() {
        assert_eq!(populated().document(), doc::profile::populated());
    }

    #[test]
    fn a_part_kept_back_is_null_and_said() {
        let mut profile = populated();
        profile.highlights = Visibility::Hidden;
        profile.stories = Some(Visibility::Hidden);
        let json = profile.to_json();
        assert!(json["highlights"].is_null(), "{json}");
        assert!(json["stories_up"].is_null(), "{json}");
        assert_eq!(json["hidden"], true, "{json}");

        profile.highlights = Visibility::Shown(Vec::new());
        profile.stories = None;
        let json = profile.to_json();
        assert_eq!(json["highlights"], serde_json::json!([]), "{json}");
        assert!(json["stories_up"].is_null(), "{json}");
        assert_eq!(json["hidden"], false, "{json}");
    }

    #[test]
    fn a_read_prints_its_profile() {
        let read = Read {
            profile: populated(),
            requests: 9,
        };
        assert_eq!(read.to_json(), read.profile.to_json());
        assert_eq!(samples().len(), 4);
    }

    #[test]
    fn a_page_prints_its_profile_and_no_path() {
        let page = Page {
            read: Read {
                profile: populated(),
                requests: 2,
            },
            picture: Some(PathBuf::from("/home/me/cache/pictures/7.jpg")),
            covers: vec![("highlight:1".into(), Some(PathBuf::from("/home/me/c.jpg")))],
        };
        assert_eq!(page.to_json(), page.read.profile.to_json());
        assert!(!page.to_json().to_string().contains("/home/me"));
    }
}

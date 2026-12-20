use anyhow::Result;
use snob_core::Epoch;
use snob_core::model::post::{AccountRef, Music, Place};
use snob_core::model::printable;
use snob_ig::error::IgError;
use snob_ig::model::post::{LikedBy, Media, Named as NamedAccount};
use snob_ig::pace::{PAGES_PER_SITTING, Pace};
use snob_ig::shortcode::{self, CommentPk, MediaPk, Opens, Shortcode};

use crate::actions::media::{Best, Kind, Named};
use crate::foundations::exit::ExitError;
use crate::session::app::Acting;
use snob_core::outcome::Outcome;

mod comments;
mod document;
mod grid;
pub mod likers;
pub mod save;
pub mod viewer;

pub use comments::{
    CommentLine, Comments, MOST_COMMENT_PAGES, MOST_THREADS, Thread, first_comments, more_comments,
    read_on, read_thread, read_threads, replies_under, threads_to_read,
};
pub use document::{
    Listed, Page, comment_document, comment_json, fetched_document, grid_document, post_document,
    post_json, post_page, thread_document,
};
#[cfg(any(test, feature = "samples"))]
pub use document::{populated_listed, populated_page, samples};
pub use grid::{
    After, Fetched, Grid, GridRead, UNTIL_PAGES, fetch_grid, first_page, more, page_after,
    pages_to_read, reached, read_grid, read_pages, read_tab,
};
pub use likers::{LIKERS_AT_MOST, likers, refuse_short_day};
pub use save::{
    Kept, KeptPost, Opened, Videos, fetched_item, files_of, keep_item, keep_post,
    save_batch_with_mode, save_telling, save_told, save_told_with_mode,
};

pub const MAX_POST_BYTES: usize = 128 * 1024 * 1024;

pub const MOST_PAGES: u32 = PAGES_PER_SITTING;

const SITE: &str = "https://www.instagram.com";

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct PostQuery {
    pub comments: u32,
    pub replies: usize,
    pub replies_of: Vec<CommentPk>,
}

impl Default for PostQuery {
    fn default() -> Self {
        Self {
            comments: 1,
            replies: 0,
            replies_of: Vec::new(),
        }
    }
}

impl PostQuery {
    pub fn checked(mut self) -> Result<Self> {
        let mut seen = std::collections::HashSet::with_capacity(self.replies_of.len());
        self.replies_of.retain(|comment| seen.insert(*comment));
        if self.comments == 0 {
            return Err(ExitError::new(
                Outcome::Error,
                "0 pages of comments were asked for, and a read of a post reads 1 at least; \
                 nothing was sent",
            )
            .into());
        }
        if self.comments > MOST_COMMENT_PAGES {
            return Err(ExitError::new(
                Outcome::Error,
                format!(
                    "{} pages of comments were asked for, and one read of a post reads \
                     {MOST_COMMENT_PAGES} at most; nothing was sent",
                    self.comments
                ),
            )
            .into());
        }
        let threads = self.replies.saturating_add(self.replies_of.len());
        if threads > MOST_THREADS {
            return Err(ExitError::new(
                Outcome::Error,
                format!(
                    "{threads} threads of replies were asked for, and one read of a post reads \
                     {MOST_THREADS} at most; nothing was sent"
                ),
            )
            .into());
        }
        Ok(self)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PostKind {
    Photo,
    Video,
    Reel,
    Carousel(usize),
}

impl PostKind {
    pub fn label(self) -> String {
        match self {
            Self::Photo => "photo".into(),
            Self::Video => "video".into(),
            Self::Reel => "reel".into(),
            Self::Carousel(n) => format!("{n} items"),
        }
    }

    fn word(self) -> &'static str {
        match self {
            Self::Photo => "photo",
            Self::Video => "video",
            Self::Reel => "reel",
            Self::Carousel(_) => "carousel",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Item {
    pub kind: Kind,
    pub url: Option<String>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub pk: Option<String>,
    pub alt: Option<String>,
    pub duration: Option<f64>,
    pub best: Option<Best>,
    pub thumb: Option<String>,
    pub sound: Option<bool>,
    pub tags: Vec<Tag>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Tag {
    pub pk: Option<String>,
    pub username: String,
    pub at: Option<(f64, f64)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    CoAuthor,
    Tagged,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Person {
    pub pk: Option<String>,
    pub username: String,
    pub picture: Option<String>,
    pub role: Role,
}

#[derive(Debug, Clone)]
pub struct Post {
    pub pk: MediaPk,
    pub code: String,
    pub owner: String,
    pub opens: Opens,
    pub asked_from: Opens,
    pub kind: PostKind,
    pub taken_at: Epoch,
    pub caption: Vec<String>,
    pub location: Option<String>,
    pub likes: Option<u64>,
    pub likes_hidden: bool,
    pub comments: Option<u64>,
    pub plays: Option<u64>,
    pub views: Option<u64>,
    pub tagged: Vec<String>,
    pub mentions: Vec<String>,
    pub with: Vec<String>,
    pub liked_by: Option<LikedBy>,
    pub items: Vec<Item>,
    pub owner_pk: Option<String>,
    pub tagged_accounts: Vec<AccountRef>,
    pub with_accounts: Vec<AccountRef>,
    pub people: Vec<Person>,
    pub likers_known: Vec<AccountRef>,
    pub reposts: Option<u64>,
    pub shares: Option<u64>,
    pub plays_instagram: Option<u64>,
    pub plays_facebook: Option<u64>,
    pub duration: Option<f64>,
    pub music: Option<Music>,
    pub place: Option<Place>,
    pub pinned: bool,
    pub paid_partnership: bool,
    pub caption_edited: bool,
    pub notes: Vec<String>,
    pub ai_label: Option<String>,
}

impl Post {
    pub fn from_media(media: &Media, owner: &str) -> Self {
        let code = media
            .code
            .clone()
            .filter(|code| shortcode::pk_of(code).is_some())
            .unwrap_or_else(|| shortcode::code_of(media.pk));
        let reel = media.product_type.as_deref() == Some("clips");
        let items: Vec<Item> = media
            .items()
            .into_iter()
            .map(|item| {
                let video = item.is_video();
                let (width, height) = if video {
                    let best = item
                        .video_versions
                        .iter()
                        .max_by_key(|v| (v.width.unwrap_or(0), v.height.unwrap_or(0)));
                    (best.and_then(|v| v.width), best.and_then(|v| v.height))
                } else {
                    let largest = item.image_versions2.as_ref().and_then(|c| {
                        c.candidates
                            .iter()
                            .max_by_key(|v| (v.width.unwrap_or(0), v.height.unwrap_or(0)))
                    });
                    (
                        item.original_width.or(largest.and_then(|v| v.width)),
                        item.original_height.or(largest.and_then(|v| v.height)),
                    )
                };
                Item {
                    kind: if video { Kind::Video } else { Kind::Photo },
                    url: (!video || !item.video_versions.is_empty())
                        .then(|| item.best_url().map(str::to_string))
                        .flatten(),
                    width,
                    height,
                    pk: digits(&item.pk.to_string()),
                    alt: item
                        .accessibility_caption
                        .as_deref()
                        .map(printable)
                        .filter(|alt| !alt.trim().is_empty()),
                    duration: seconds(item.video_duration),
                    best: best_of(item, width),
                    thumb: thumb_of(item),
                    sound: if video { item.has_audio } else { None },
                    tags: tags_of(item, video),
                }
            })
            .collect();
        let kind = if !media.carousel_media.is_empty() {
            PostKind::Carousel(items.len())
        } else if reel {
            PostKind::Reel
        } else if media.is_video() {
            PostKind::Video
        } else {
            PostKind::Photo
        };
        let owner = printable(media.owner().unwrap_or(owner));
        let owner_pk = media
            .user
            .as_ref()
            .and_then(|u| u.pk.as_deref())
            .and_then(digits);
        Self {
            pk: media.pk,
            opens: if reel { Opens::Reel } else { Opens::Post },
            asked_from: Opens::Post,
            code,
            people: people_of(media, &owner, owner_pk.as_deref()),
            owner,
            kind,
            taken_at: media.taken_at,
            caption: media
                .caption_text()
                .lines()
                .map(printable)
                .filter(|line| !line.trim().is_empty())
                .collect(),
            location: media
                .location
                .as_ref()
                .and_then(|l| l.name.as_deref())
                .map(printable)
                .filter(|name| !name.is_empty()),
            likes: media.like_count,
            likes_hidden: media.like_and_view_counts_disabled == Some(true),
            comments: media.comment_count,
            plays: media.plays(),
            views: media.views(),
            tagged: media.tagged().iter().map(|n| printable(n)).collect(),
            mentions: media.mentioned(),
            with: media.with().iter().map(|n| printable(n)).collect(),
            liked_by: media.liked_by().map(|l| LikedBy {
                name: printable(&l.name),
                others: l.others,
            }),
            items,
            owner_pk,
            tagged_accounts: media.tagged_accounts().iter().map(account).collect(),
            with_accounts: media.with_accounts().iter().map(account).collect(),
            likers_known: media.known_likers().iter().map(account).collect(),
            reposts: media.media_repost_count,
            shares: media
                .reshare_count
                .filter(|_| media.share_count_disabled != Some(true)),
            plays_instagram: media.ig_play_count,
            plays_facebook: media.fb_play_count,
            duration: seconds(media.video_duration),
            music: media.music().map(|music| Music {
                kind: if music.licensed { "song" } else { "original" }.to_string(),
                title: music.title.as_deref().map(printable),
                artist: music.artist.as_deref().map(printable),
                artist_username: music.artist_username.as_deref().map(printable),
            }),
            place: media.location.as_ref().map(|l| Place {
                pk: l.pk.as_deref().and_then(digits),
                name: l.name.as_deref().map(printable),
                lat: l.lat.filter(|lat| lat.is_finite()),
                lng: l.lng.filter(|lng| lng.is_finite()),
            }),
            pinned: media.pinned(),
            paid_partnership: media.is_paid_partnership == Some(true),
            caption_edited: media.caption_is_edited == Some(true),
            notes: media.notes().into_iter().map(printable).collect(),
            ai_label: media.ai_label().map(str::to_string),
        }
    }

    pub fn posted(&self) -> String {
        if self.taken_at == Epoch::default() {
            "-".to_string()
        } else {
            crate::foundations::sentences::dated(self.taken_at)
        }
    }

    pub fn page(&self) -> String {
        shortcode::page_of(&self.code, self.asked_from)
    }

    pub fn link(&self) -> String {
        format!("{SITE}{}", shortcode::page_of(&self.code, self.opens))
    }

    pub fn headline(&self) -> &str {
        self.caption.first().map_or("", String::as_str)
    }

    pub fn liked_line(&self) -> Option<String> {
        let names: Vec<&str> = self
            .likers_known
            .iter()
            .map(|a| a.username.as_str())
            .collect();
        let Some((last, first)) = names.split_last() else {
            if self.likes_hidden {
                return None;
            }
            return self.likes.map(|n| match n {
                1 => "1 like".to_string(),
                n => format!("{} likes", grouped(n)),
            });
        };
        let listed = names.join(", ");
        let others = if self.likes_hidden {
            None
        } else {
            self.likes.map(|n| n.saturating_sub(names.len() as u64))
        };
        Some(match others {
            Some(0) if first.is_empty() => format!("Liked by {last}"),
            Some(0) => format!("Liked by {} and {last}", first.join(", ")),
            Some(1) => format!("Liked by {listed} and 1 other"),
            Some(n) => format!("Liked by {listed} and {} others", grouped(n)),
            None => format!("Liked by {listed} and others"),
        })
    }

    pub fn stem(&self, index: usize) -> String {
        let code = self.code.get(..11).unwrap_or(&self.code);
        let base = format!("{}-{code}", printable(&self.owner));
        if self.items.len() > 1 {
            format!("{base}-{}", index + 1)
        } else {
            base
        }
    }

    pub fn thumbs(&self) -> Vec<(usize, Option<String>)> {
        self.items
            .iter()
            .enumerate()
            .map(|(index, item)| (index + 1, item.thumb.clone()))
            .collect()
    }

    pub fn file(&self, index: usize) -> Named {
        let item = self.items.get(index);
        Named {
            number: index + 1,
            stem: self.stem(index),
            url: item.and_then(|item| item.url.clone()),
            what: format!("item {}", index + 1),
            cap: MAX_POST_BYTES,
            best: item.and_then(|item| item.best.clone()),
            ffmpeg: None,
        }
    }

    #[must_use]
    pub fn refresh_from(&self, media: &Media) -> Self {
        let mut fresh = Self::from_media(media, &self.owner);
        fresh.opens = self.opens;
        fresh.asked_from = self.asked_from;
        fresh.pinned = self.pinned;
        fresh.views = fresh.views.or(self.views);
        fresh.ai_label = fresh.ai_label.or_else(|| self.ai_label.clone());
        fresh.notes = self.notes.clone();
        fresh
    }
}

fn thumb_of(item: &Media) -> Option<String> {
    crate::actions::media::thumb_among(&item.image_versions2.as_ref()?.candidates)
}

fn best_of(item: &Media, width: Option<u32>) -> Option<Best> {
    crate::actions::media::wider_tracks(item.video_dash_manifest.as_deref(), width)
}

pub fn grouped(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

pub fn length(seconds: f64) -> String {
    let whole = seconds.max(0.0) as u64;
    let (hours, minutes, seconds) = (whole / 3600, whole / 60 % 60, whole % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

pub fn music_line(music: &Music) -> Option<String> {
    let what = if music.kind == "song" {
        "Music"
    } else {
        "Sound"
    };
    let parts: Vec<&str> = [music.title.as_deref(), music.artist.as_deref()]
        .into_iter()
        .flatten()
        .filter(|part| !part.trim().is_empty())
        .collect();
    (!parts.is_empty()).then(|| format!("{what}: {}", parts.join(" · ")))
}

fn digits(pk: &str) -> Option<String> {
    (!pk.is_empty() && pk.bytes().all(|b| b.is_ascii_digit())).then(|| pk.to_string())
}

fn seconds(duration: Option<f64>) -> Option<f64> {
    duration.filter(|d| d.is_finite() && *d >= 0.0)
}

fn account(named: &NamedAccount) -> AccountRef {
    AccountRef {
        pk: named.pk.as_deref().and_then(digits),
        username: printable(&named.username),
    }
}

fn same_account(a: (Option<&str>, &str), b: (Option<&str>, &str)) -> bool {
    match (a.0, b.0) {
        (Some(one), Some(other)) => one == other,
        _ => a.1.eq_ignore_ascii_case(b.1),
    }
}

fn tags_of(item: &Media, video: bool) -> Vec<Tag> {
    let mut tags: Vec<Tag> = Vec::new();
    for tag in item.usertags.iter().flat_map(|t| t.tagged.iter()) {
        let Some(user) = tag.user.as_ref() else {
            continue;
        };
        let Some(username) = user.username.as_deref().map(printable) else {
            continue;
        };
        let pk = user.pk.as_deref().and_then(digits);
        if username.trim().is_empty()
            || tags
                .iter()
                .any(|t| same_account((t.pk.as_deref(), &t.username), (pk.as_deref(), &username)))
        {
            continue;
        }
        tags.push(Tag {
            pk,
            username,
            at: tag.position.filter(|_| !video),
        });
    }
    tags
}

fn people_of(media: &Media, owner: &str, owner_pk: Option<&str>) -> Vec<Person> {
    let coauthors = media
        .coauthor_producers
        .iter()
        .map(|account| (account, Role::CoAuthor));
    let tagged = std::iter::once(media)
        .chain(media.carousel_media.iter())
        .flat_map(|m| m.usertags.iter().flat_map(|t| t.tagged.iter()))
        .filter_map(|tag| tag.user.as_ref())
        .map(|account| (account, Role::Tagged));
    let mut people: Vec<Person> = Vec::new();
    for (account, role) in coauthors.chain(tagged) {
        let Some(username) = account.username.as_deref().map(printable) else {
            continue;
        };
        let pk = account.pk.as_deref().and_then(digits);
        let picture = account
            .profile_pic_url
            .clone()
            .filter(|url| !url.is_empty());
        if username.trim().is_empty() || same_account((owner_pk, owner), (pk.as_deref(), &username))
        {
            continue;
        }
        match people
            .iter_mut()
            .find(|p| same_account((p.pk.as_deref(), &p.username), (pk.as_deref(), &username)))
        {
            Some(known) => {
                known.pk = known.pk.take().or(pk);
                known.picture = known.picture.take().or(picture);
            }
            None => people.push(Person {
                pk,
                username,
                picture,
                role,
            }),
        }
    }
    people
}

pub async fn filled(app: &Acting, posts: Vec<Post>) -> Result<Option<Vec<Post>>> {
    let client = app.client();
    let mut filled = Vec::with_capacity(posts.len());
    for post in posts {
        if client.step_between(&Pace::default()).await {
            return Ok(None);
        }
        let fresh = client.media_info(post.pk, &post.page()).await?;
        filled.push(match fresh {
            Some(media) => post.refresh_from(&media),
            None => post,
        });
    }
    Ok(Some(filled))
}

pub async fn open(app: &Acting, post: &Post) -> Result<(Post, Comments)> {
    let client = app.client();
    let page = post.page();
    let mut comments = Comments::default();
    comments.take(&client.media_comments(post.pk, None, &page).await?);
    let fresh = client.media_info(post.pk, &page).await?;
    let post = fresh
        .as_ref()
        .map(|media| post.refresh_from(media))
        .unwrap_or_else(|| post.clone());
    Ok((post, comments))
}

pub async fn open_link(app: &Acting, link: &Shortcode) -> Result<(Post, Result<Comments>)> {
    let page = link.page();
    let first = match app.client().media_comments(link.pk(), None, &page).await {
        Ok(first) => Ok(first),
        Err(error) if matches!(error, IgError::NotFound { .. }) || error.worth_a_second_route() => {
            Err(error)
        }
        Err(error) => return Err(error.into()),
    };
    let post = post_of_link(app, link).await?;
    let comments = first.map_err(anyhow::Error::from).map(|first| {
        let mut comments = Comments::default();
        comments.take(&first);
        comments
    });
    Ok((post, comments))
}

pub async fn fetch_link(app: &Acting, link: &Shortcode) -> Result<Post> {
    post_of_link(app, link).await
}

async fn post_of_link(app: &Acting, link: &Shortcode) -> Result<Post> {
    let media = app.client().media_info(link.pk(), &link.page()).await?;
    let media = media.ok_or_else(|| {
        ExitError::new(
            Outcome::Error,
            format!(
                "no post answers to {}: it was deleted, or it is not shown to you",
                link.code()
            ),
        )
    })?;
    let mut post = Post::from_media(&media, "");
    post.opens = link.opens();
    post.asked_from = link.opens();
    post.code = link.code().to_string();
    Ok(post)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::ffmpeg::Ffmpeg;
    use serde_json::Value;

    fn media(json: &str) -> Media {
        serde_json::from_str(json).unwrap()
    }

    fn thumb_among(candidates: &str) -> Option<String> {
        let json = format!(
            r#"{{"pk":"9","media_type":1,"image_versions2":{{"candidates":{candidates}}}}}"#
        );
        Post::from_media(&media(&json), "x").items[0].thumb.clone()
    }

    #[test]
    fn the_thumbnail_is_the_narrowest_picture_wide_enough() {
        let picked = thumb_among(
            r#"[{"url":"https://x.cdninstagram.com/1440.jpg","width":1440},
                {"url":"https://x.cdninstagram.com/640.jpg","width":640},
                {"url":"https://x.cdninstagram.com/320.jpg","width":320},
                {"url":"https://x.cdninstagram.com/150.jpg","width":150}]"#,
        );
        assert_eq!(
            picked.as_deref(),
            Some("https://x.cdninstagram.com/640.jpg")
        );
    }

    #[test]
    fn with_none_wide_enough_the_thumbnail_is_the_widest() {
        let picked = thumb_among(
            r#"[{"url":"https://x.cdninstagram.com/150.jpg","width":150},
                {"url":"https://x.cdninstagram.com/240.jpg","width":240}]"#,
        );
        assert_eq!(
            picked.as_deref(),
            Some("https://x.cdninstagram.com/240.jpg")
        );
    }

    #[test]
    fn of_two_thumbnails_alike_the_first_listed_is_taken() {
        let wide = thumb_among(
            r#"[{"url":"https://x.cdninstagram.com/a.jpg","width":800},
                {"url":"https://x.cdninstagram.com/b.jpg","width":800}]"#,
        );
        assert_eq!(wide.as_deref(), Some("https://x.cdninstagram.com/a.jpg"));
        let narrow = thumb_among(
            r#"[{"url":"https://x.cdninstagram.com/c.jpg","width":200},
                {"url":"https://x.cdninstagram.com/d.jpg","width":200}]"#,
        );
        assert_eq!(narrow.as_deref(), Some("https://x.cdninstagram.com/c.jpg"));
    }

    #[test]
    fn a_carousel_handed_over_without_its_items_is_drawn_from_its_own_pictures() {
        let post = Post::from_media(
            &media(
                r#"{"pk":"6","media_type":8,"carousel_media_count":3,
                "image_versions2":{"candidates":[{"url":"https://x.cdninstagram.com/post.jpg","width":640}]}}"#,
            ),
            "x",
        );
        assert_eq!(post.items.len(), 1);
        assert_eq!(
            post.items[0].thumb.as_deref(),
            Some("https://x.cdninstagram.com/post.jpg")
        );
    }

    #[test]
    fn a_videos_thumbnail_is_its_cover_and_each_item_has_its_own() {
        let post = Post::from_media(
            &media(
                r#"{"pk":"5","media_type":8,
                "image_versions2":{"candidates":[{"url":"https://x.cdninstagram.com/post.jpg","width":640}]},
                "carousel_media":[
                  {"pk":"51","media_type":1,
                   "image_versions2":{"candidates":[{"url":"https://x.cdninstagram.com/one.jpg","width":640}]}},
                  {"pk":"52","media_type":2,
                   "video_versions":[{"url":"https://x.cdninstagram.com/two.mp4","width":720}],
                   "image_versions2":{"candidates":[{"url":"https://x.cdninstagram.com/cover.jpg","width":640}]}},
                  {"pk":"53","media_type":1}
                ]}"#,
            ),
            "x",
        );
        let thumbs: Vec<Option<&str>> = post.items.iter().map(|i| i.thumb.as_deref()).collect();
        assert_eq!(
            thumbs,
            [
                Some("https://x.cdninstagram.com/one.jpg"),
                Some("https://x.cdninstagram.com/cover.jpg"),
                None,
            ]
        );
    }

    #[test]
    fn the_thumbnail_stays_out_of_the_json() {
        for (post, number) in golden_posts() {
            let json = serde_json::to_string(&post_json(&post, number)).unwrap();
            assert!(!json.contains("thumb"));
        }
    }

    fn collaboration() -> Post {
        Post::from_media(
            &media(
                r#"{"pk":"7","media_type":8,"user":{"pk":"1","username":"Owner"},
                "coauthor_producers":[{"pk":"2","username":"partner","profile_pic_url":"https://cdn.test/2.jpg"},
                  {"username":"OWNER"},{"pk":"2","username":"partner"}],
                "usertags":{"in":[{"user":{"username":"early"}}]},
                "carousel_media":[
                  {"pk":"71","media_type":1,"usertags":{"in":[
                    {"user":{"pk":"3","username":"friend"},"position":[0.2,0.8]},
                    {"user":{"pk":"2","username":"partner"},"position":[0.5,0.5]},
                    {"user":{"username":"owner"},"position":[0.1,0.1]},
                    {"user":{"pk":"3","username":"Friend"},"position":[0.9,0.9]},
                    {"user":{"pk":"4"}},
                    {"user":null}]}},
                  {"pk":"72","media_type":2,"video_versions":[{"url":"https://x.cdninstagram.com/v.mp4"}],
                   "usertags":{"in":[{"user":{"username":"FRIEND","profile_pic_url":"https://cdn.test/3.jpg"},"position":[0.4,0.4]},
                     {"user":{"pk":"5","username":"filmed"},"position":[0.3,0.3]}]}}
                ]}"#,
            ),
            "x",
        )
    }

    #[test]
    fn a_posts_people_are_its_coauthors_then_its_tags_each_once_and_never_its_owner() {
        let post = collaboration();
        let people: Vec<(Option<&str>, &str, Option<&str>, Role)> = post
            .people
            .iter()
            .map(|p| {
                (
                    p.pk.as_deref(),
                    p.username.as_str(),
                    p.picture.as_deref(),
                    p.role,
                )
            })
            .collect();
        assert_eq!(
            people,
            [
                (
                    Some("2"),
                    "partner",
                    Some("https://cdn.test/2.jpg"),
                    Role::CoAuthor
                ),
                (None, "early", None, Role::Tagged),
                (
                    Some("3"),
                    "friend",
                    Some("https://cdn.test/3.jpg"),
                    Role::Tagged
                ),
                (Some("5"), "filmed", None, Role::Tagged),
            ]
        );
        assert_eq!(post.with, ["partner", "OWNER", "partner"], "unchanged");
        assert_eq!(
            post.tagged,
            ["early", "friend", "partner", "owner", "filmed"]
        );
        let alone = Post::from_media(&media(r#"{"pk":"8","user":{"username":"a"}}"#), "a");
        assert!(alone.people.is_empty());
    }

    #[test]
    fn each_item_keeps_its_own_tags_and_a_video_tag_has_no_place() {
        let post = collaboration();
        type Tag<'a> = (Option<&'a str>, &'a str, Option<(f64, f64)>);
        let tags = |index: usize| -> Vec<Tag<'_>> {
            post.items[index]
                .tags
                .iter()
                .map(|t| (t.pk.as_deref(), t.username.as_str(), t.at))
                .collect()
        };
        assert_eq!(
            tags(0),
            [
                (Some("3"), "friend", Some((0.2, 0.8))),
                (Some("2"), "partner", Some((0.5, 0.5))),
                (None, "owner", Some((0.1, 0.1))),
            ]
        );
        assert_eq!(
            tags(1),
            [(None, "FRIEND", None), (Some("5"), "filmed", None)]
        );
    }

    #[test]
    fn a_posts_people_and_tags_stay_out_of_the_json() {
        let post = collaboration();
        let json = serde_json::to_string(&post_json(&post, None)).unwrap();
        for absent in ["people", "position", "cdn.test", "\"tags\"", "role"] {
            assert!(!json.contains(absent), "{absent} in {json}");
        }
        for (post, number) in golden_posts() {
            let json = serde_json::to_string(&post_json(&post, number)).unwrap();
            assert!(!json.contains("people") && !json.contains("\"tags\""));
        }
    }

    #[test]
    fn a_carousel_is_its_items_and_names_each_file() {
        let post = Post::from_media(
            &media(
                r#"{"pk":"3995556159532654737","code":"DdzEShhEWCRnxelCuqsxG5vhMRx3FuF81XXoEM0","media_type":8,
                "caption":{"text":"first line\n\nsecond with @friend"},"like_count":80,"top_likers":["close"],
                "carousel_media":[
                  {"pk":"1","media_type":1,"original_width":1080,"original_height":1350,
                   "image_versions2":{"candidates":[{"url":"https://x.cdninstagram.com/a.jpg","width":1080,"height":1350}]}},
                  {"pk":"2","media_type":2,"video_versions":[{"url":"https://x.cdninstagram.com/b.mp4","width":720,"height":1280}]}
                ]}"#,
            ),
            "someone",
        );
        assert_eq!(post.kind, PostKind::Carousel(2));
        assert_eq!(post.kind.label(), "2 items");
        assert_eq!(post.owner, "someone");
        assert_eq!(post.caption, ["first line", "second with @friend"]);
        assert_eq!(post.mentions, ["friend"]);
        assert_eq!(post.stem(0), "someone-DdzEShhEWCR-1");
        assert_eq!(post.stem(1), "someone-DdzEShhEWCR-2");
        assert_eq!(post.items[1].kind, Kind::Video);
        assert_eq!(post.items[1].width, Some(720));
        assert_eq!(
            post.liked_line().as_deref(),
            Some("Liked by close and 79 others")
        );
        assert_eq!(
            post.link(),
            "https://www.instagram.com/p/DdzEShhEWCRnxelCuqsxG5vhMRx3FuF81XXoEM0/"
        );
    }

    #[test]
    fn a_reel_is_one_file_named_without_a_number() {
        let post = Post::from_media(
            &media(
                r#"{"pk":"3900000000000000011","product_type":"clips","media_type":2,"like_count":2000,
                "like_and_view_counts_disabled":false,"play_count":4017638,
                "user":{"username":"thegrefg"},
                "video_versions":[{"url":"https://x.cdninstagram.com/r.mp4","width":720,"height":1280}]}"#,
            ),
            "",
        );
        assert_eq!(post.kind, PostKind::Reel);
        assert_eq!(post.code, "DYflVZABgAL", "made from the pk when absent");
        assert_eq!(post.page(), "/p/DYflVZABgAL/");
        assert_eq!(post.link(), "https://www.instagram.com/reel/DYflVZABgAL/");
        assert_eq!(post.stem(0), "thegrefg-DYflVZABgAL");
        assert_eq!(post.liked_line().as_deref(), Some("2,000 likes"));
        assert_eq!(post.plays, Some(4_017_638));
        let json = post_json(&post, Some(3));
        assert_eq!(json["number"], 3);
        assert_eq!(json["kind"], "reel");
        assert_eq!(json["items"][0]["kind"], "video");
    }

    #[test]
    fn hidden_likes_are_not_counted() {
        let post = Post::from_media(
            &media(r#"{"pk":"1","like_count":5,"like_and_view_counts_disabled":true}"#),
            "x",
        );
        assert_eq!(post.liked_line(), None);
        let named = Post::from_media(
            &media(
                r#"{"pk":"1","like_count":5,"like_and_view_counts_disabled":true,"top_likers":["a"]}"#,
            ),
            "x",
        );
        assert_eq!(named.liked_line().as_deref(), Some("Liked by a and others"));
        assert_eq!(post_json(&post, None)["likes"], Value::Null);
    }

    fn golden_posts() -> [(Post, Option<usize>); 4] {
        let photo = Post::from_media(
            &media(
                r#"{"pk":"3995556159532654737","code":"DdzEShhEWCR","media_type":1,"taken_at":1790000000,
                "caption":{"text":"a line\nwith @friend"},"like_count":80,"comment_count":4,
                "top_likers":["close"],"location":{"name":"Somewhere"},
                "user":{"username":"owner.one"},
                "usertags":{"in":[{"user":{"username":"tagged.one"}}]},
                "coauthor_producers":[{"username":"with.one"}],
                "original_width":1080,"original_height":1350,
                "image_versions2":{"candidates":[{"url":"https://x.cdninstagram.com/a.jpg","width":1080,"height":1350}]}}"#,
            ),
            "",
        );
        let carousel = Post::from_media(
            &media(
                r#"{"pk":"2","media_type":8,"taken_at":1790000001,"like_count":5,
                "carousel_media":[
                  {"pk":"21","media_type":1,"original_width":1080,"original_height":1080,
                   "image_versions2":{"candidates":[{"url":"https://x.cdninstagram.com/c.jpg","width":1080,"height":1080}]}},
                  {"pk":"22","media_type":2,"video_versions":[{"url":"https://x.cdninstagram.com/d.mp4","width":720,"height":1280}]}
                ]}"#,
            ),
            "owner.two",
        );
        let reel = Post::from_media(
            &media(
                r#"{"pk":"3","product_type":"clips","media_type":2,"taken_at":1790000002,"like_count":3,
                "like_and_view_counts_disabled":true,"play_count":1234,"comment_count":0,
                "top_likers":["close"],
                "video_versions":[{"url":"https://x.cdninstagram.com/r.mp4","width":720,"height":1280}]}"#,
            ),
            "owner.three",
        );
        let bare = Post::from_media(&media(r#"{"pk":"4"}"#), "owner.four");
        [
            (photo, Some(1)),
            (carousel, Some(2)),
            (reel, None),
            (bare, None),
        ]
    }

    fn only_the_keys_of(printed: &Value, golden: &Value) -> Value {
        match (printed, golden) {
            (Value::Object(printed), Value::Object(golden)) => Value::Object(
                golden
                    .iter()
                    .map(|(key, old)| {
                        let new = printed.get(key).cloned().unwrap_or(Value::Null);
                        (key.clone(), only_the_keys_of(&new, old))
                    })
                    .collect(),
            ),
            (Value::Array(printed), Value::Array(golden)) => Value::Array(
                printed
                    .iter()
                    .zip(golden.iter().chain(std::iter::repeat(&Value::Null)))
                    .map(|(new, old)| only_the_keys_of(new, old))
                    .collect(),
            ),
            (printed, _) => printed.clone(),
        }
    }

    #[test]
    fn a_post_serializes_to_the_keys_it_always_had() {
        let golden = [
            r#"{"caption":"a line\nwith @friend","code":"DdzEShhEWCR","comments":4,"items":[{"height":1350,"kind":"photo","number":1,"url":"https://x.cdninstagram.com/a.jpg","width":1080}],"kind":"photo","liked_by":{"name":"close","others":79},"likes":80,"location":"Somewhere","mentions":["friend"],"number":1,"owner":"owner.one","pk":"3995556159532654737","plays":null,"tagged":["tagged.one"],"taken_at":1790000000,"url":"https://www.instagram.com/p/DdzEShhEWCR/","with":["with.one"]}"#,
            r#"{"caption":"","code":"AAAAAAAAAAC","comments":null,"items":[{"height":1080,"kind":"photo","number":1,"url":"https://x.cdninstagram.com/c.jpg","width":1080},{"height":1280,"kind":"video","number":2,"url":"https://x.cdninstagram.com/d.mp4","width":720}],"kind":"carousel","liked_by":null,"likes":5,"location":null,"mentions":[],"number":2,"owner":"owner.two","pk":"2","plays":null,"tagged":[],"taken_at":1790000001,"url":"https://www.instagram.com/p/AAAAAAAAAAC/","with":[]}"#,
            r#"{"caption":"","code":"AAAAAAAAAAD","comments":0,"items":[{"height":1280,"kind":"video","number":1,"url":"https://x.cdninstagram.com/r.mp4","width":720}],"kind":"reel","liked_by":{"name":"close","others":null},"likes":null,"location":null,"mentions":[],"owner":"owner.three","pk":"3","plays":1234,"tagged":[],"taken_at":1790000002,"url":"https://www.instagram.com/reel/AAAAAAAAAAD/","with":[]}"#,
            r#"{"caption":"","code":"AAAAAAAAAAE","comments":null,"items":[{"height":null,"kind":"photo","number":1,"url":null,"width":null}],"kind":"photo","liked_by":null,"likes":null,"location":null,"mentions":[],"owner":"owner.four","pk":"4","plays":null,"tagged":[],"taken_at":0,"url":"https://www.instagram.com/p/AAAAAAAAAAE/","with":[]}"#,
        ];
        for ((post, number), golden) in golden_posts().into_iter().zip(golden) {
            let old: Value = serde_json::from_str(golden).unwrap();
            let kept = only_the_keys_of(&post_json(&post, number), &old);
            assert_eq!(serde_json::to_string(&kept).unwrap(), golden);
        }
    }

    #[test]
    fn a_comment_serializes_to_the_keys_it_always_had() {
        let reply = CommentLine {
            author: "replier".into(),
            text: "a reply".into(),
            at: Epoch::new(1_790_000_010),
            likes: 0,
            replies_count: 0,
            replies: Vec::new(),
            pk: Some("18000000000000002".into()),
            author_pk: Some("2".into()),
            author_picture: Some("https://cdn.test/replier.jpg".into()),
            more_replies: None,
            edited: None,
        };
        let comment = CommentLine {
            author: "commenter".into(),
            text: "a comment".into(),
            at: Epoch::new(1_790_000_005),
            likes: 7,
            replies_count: 3,
            replies: vec![reply],
            pk: Some("18000000000000001".into()),
            author_pk: None,
            author_picture: None,
            more_replies: None,
            edited: Some(true),
        };
        let golden = concat!(
            r#"{"author":"commenter","created_at":1790000005,"likes":7,"replies":3,"#,
            r#""shown_replies":[{"author":"replier","created_at":1790000010,"likes":0,"#,
            r#""replies":0,"shown_replies":[],"text":"a reply"}],"text":"a comment"}"#
        );
        let printed = comment_json(&comment);
        let old: Value = serde_json::from_str(golden).unwrap();
        assert_eq!(
            serde_json::to_string(&only_the_keys_of(&printed, &old)).unwrap(),
            golden
        );
        assert_eq!(printed["pk"], "18000000000000001");
        assert_eq!(printed["author_pk"], Value::Null);
        assert_eq!(printed["shown_replies"][0]["author_pk"], "2");
        assert_eq!(printed["edited"], true);
        assert_eq!(printed["shown_replies"][0]["edited"], Value::Null);
        assert!(
            !printed.to_string().contains("cdn.test"),
            "an author's picture is the viewer's alone: {printed}"
        );
    }

    #[test]
    fn the_liked_line_names_up_to_three_and_counts_the_rest() {
        let liked = |likes: u64, faces: &str| {
            Post::from_media(
                &media(&format!(
                    r#"{{"pk":"1","like_count":{likes},"facepile_top_likers":[{faces}]}}"#
                )),
                "x",
            )
            .liked_line()
        };
        let three =
            r#"{"pk":"1","username":"a"},{"pk":"2","username":"b"},{"pk":"3","username":"c"}"#;
        assert_eq!(
            liked(1_003, three).as_deref(),
            Some("Liked by a, b, c and 1,000 others")
        );
        assert_eq!(
            liked(4, three).as_deref(),
            Some("Liked by a, b, c and 1 other")
        );
        assert_eq!(liked(3, three).as_deref(), Some("Liked by a, b and c"));
        assert_eq!(
            liked(1, r#"{"pk":"1","username":"a"}"#).as_deref(),
            Some("Liked by a")
        );
        assert_eq!(liked(5, "").as_deref(), Some("5 likes"));
    }

    #[test]
    fn a_hidden_like_count_is_never_read_as_three() {
        let post = Post::from_media(
            &media(
                r#"{"pk":"1","like_count":3,"like_and_view_counts_disabled":true,
                "facepile_top_likers":[{"pk":"2","username":"a"}]}"#,
            ),
            "x",
        );
        assert_eq!(post.liked_line().as_deref(), Some("Liked by a and others"));
        let json = post_json(&post, None);
        assert_eq!(json["likes"], Value::Null);
        assert_eq!(json["likes_hidden"], true);
        assert!(!json.to_string().contains(":3"), "{json}");
    }

    #[test]
    fn a_post_carries_what_its_answer_says_beside_the_old_keys() {
        let post = Post::from_media(
            &media(
                r#"{"pk":"5","product_type":"clips","media_type":2,"like_count":10,
                "user":{"pk":"42","username":"owner"},
                "coauthor_producers":[{"pk":"7","username":"with.one"}],
                "usertags":{"in":[{"user":{"pk":8,"username":"tagged.one"}}]},
                "facepile_top_likers":[{"pk":"9","username":"liker"}],
                "media_repost_count":4,"reshare_count":6,"share_count_disabled":false,
                "play_count":100,"ig_play_count":90,"fb_play_count":10,"video_duration":42.7,
                "clips_metadata":{"original_sound_info":{"original_audio_title":"Original audio",
                  "ig_artist":{"username":"owner"}}},
                "location":{"pk":"77","name":"Somewhere","lat":28.1,"lng":-15.4},
                "timeline_pinned_user_ids":[42],"is_paid_partnership":true,"caption_is_edited":true,
                "ai_label_info":{"gen_ai_detection_method":"AI_EDITED","subtitle_text":"x"},
                "accessibility_caption":"A view",
                "video_versions":[{"url":"https://x.cdninstagram.com/r.mp4","width":720,"height":1280}]}"#,
            ),
            "",
        );
        let json = post_json(&post, None);
        assert_eq!(json["owner_pk"], "42");
        assert_eq!(
            json["with_accounts"],
            serde_json::json!([{"pk": "7", "username": "with.one"}])
        );
        assert_eq!(
            json["tagged_accounts"],
            serde_json::json!([{"pk": "8", "username": "tagged.one"}])
        );
        assert_eq!(
            json["likers_known"],
            serde_json::json!([{"pk": "9", "username": "liker"}])
        );
        assert_eq!(json["reposts"], 4);
        assert_eq!(json["shares"], 6);
        assert_eq!(json["plays"], 100);
        assert_eq!(json["views"], Value::Null, "a reel counts plays");
        assert_eq!(json["plays_instagram"], 90);
        assert_eq!(json["plays_facebook"], 10);
        assert_eq!(json["duration"], 42.7);
        assert_eq!(json["music"]["kind"], "original");
        assert_eq!(json["music"]["title"], "Original audio");
        assert_eq!(json["place"]["pk"], "77");
        assert_eq!(json["place"]["lat"], 28.1);
        assert_eq!(json["location"], "Somewhere");
        assert_eq!(json["pinned"], true);
        assert_eq!(json["paid_partnership"], true);
        assert_eq!(json["caption_edited"], true);
        assert_eq!(json["ai_label"], "AI_EDITED");
        assert!(!json.to_string().contains("subtitle"), "{json}");
        assert_eq!(
            post_json(&Post::from_media(&media(r#"{"pk":"1"}"#), "x"), None)["ai_label"],
            Value::Null
        );
        assert_eq!(json["items"][0]["pk"], "5");
        assert_eq!(json["items"][0]["alt"], "A view");
        assert_eq!(json["items"][0]["duration"], 42.7);
        assert_eq!(json["likes_hidden"], false);

        let viewed = Post::from_media(
            &media(r#"{"pk":"7","product_type":"feed","media_type":2,"view_count":1234}"#),
            "x",
        );
        let viewed = post_json(&viewed, None);
        assert_eq!(viewed["views"], 1234);
        assert_eq!(viewed["plays"], Value::Null);

        let off = Post::from_media(
            &media(r#"{"pk":"6","reshare_count":6,"share_count_disabled":true}"#),
            "x",
        );
        assert_eq!(post_json(&off, None)["shares"], Value::Null);
        let odd = Post::from_media(&media(r#"{"pk":"6","user":{"pk":"4a2"}}"#), "x");
        assert_eq!(post_json(&odd, None)["owner_pk"], Value::Null);
    }

    #[test]
    fn a_length_reads_as_the_player_shows_it() {
        assert_eq!(length(0.0), "0:00");
        assert_eq!(length(42.7), "0:42");
        assert_eq!(length(62.0), "1:02");
        assert_eq!(length(3_723.0), "1:02:03");
        assert_eq!(length(-5.0), "0:00");
    }

    #[test]
    fn a_music_line_says_what_plays() {
        let music = |kind: &str, title: Option<&str>, artist: Option<&str>| Music {
            kind: kind.into(),
            title: title.map(str::to_string),
            artist: artist.map(str::to_string),
            artist_username: None,
        };
        assert_eq!(
            music_line(&music("song", Some("A Song"), Some("Singer"))).as_deref(),
            Some("Music: A Song · Singer")
        );
        assert_eq!(
            music_line(&music("original", Some("Original audio"), None)).as_deref(),
            Some("Sound: Original audio")
        );
        assert_eq!(music_line(&music("song", None, Some(" "))), None);
    }

    #[test]
    fn a_video_is_saved_at_its_best_only_when_asked_and_wider() {
        let manifest = |width: u32| {
            format!(
                concat!(
                    r#"<MPD><Representation bandwidth="1" mimeType="video/mp4" width="{w}" height="1920">"#,
                    r#"<BaseURL>https://x.fbcdn.net/v</BaseURL></Representation>"#,
                    r#"<Representation bandwidth="1" mimeType="audio/mp4">"#,
                    r#"<BaseURL>https://x.fbcdn.net/a</BaseURL></Representation></MPD>"#
                ),
                w = width
            )
        };
        let reel = |width: u32| {
            Post::from_media(
                &media(
                    &serde_json::json!({
                        "pk": "5", "media_type": 2,
                        "video_versions": [{"url": "https://x.cdninstagram.com/r.mp4", "width": 720, "height": 1280}],
                        "video_dash_manifest": manifest(width),
                    })
                    .to_string(),
                ),
                "x",
            )
        };
        let wider = reel(1080);
        let best = wider.items[0].best.as_ref().expect("wider than 720");
        assert_eq!(best.video.url, "https://x.fbcdn.net/v");
        assert_eq!(
            best.audio.as_ref().map(|a| a.url.as_str()),
            Some("https://x.fbcdn.net/a")
        );
        assert!(reel(720).items[0].best.is_none(), "not wider");

        let compat = Videos::Compat { say_how: false }.prepare(vec![wider.file(0)]);
        assert!(compat[0].best.is_none() && compat[0].ffmpeg.is_none());
        let ffmpeg =
            std::sync::Arc::new(Ffmpeg::find(Some(&std::env::current_exe().unwrap())).unwrap());
        let at_best = Videos::Best(ffmpeg).prepare(vec![wider.file(0)]);
        assert!(at_best[0].best.is_some() && at_best[0].ffmpeg.is_some());
    }

    fn query(replies: usize, replies_of: &[u64]) -> PostQuery {
        PostQuery {
            comments: 1,
            replies,
            replies_of: replies_of
                .iter()
                .map(|pk| CommentPk::parse(&pk.to_string()).unwrap())
                .collect(),
        }
    }

    #[test]
    fn x_twice_and_nine_replies_are_accepted() {
        let checked = query(9, &[7, 7]).checked().expect("ten threads");
        assert_eq!(checked.replies, 9);
        assert_eq!(checked.replies_of, query(0, &[7]).replies_of);
        assert!(query(10, &[]).checked().is_ok());
        assert!(query(0, &[1, 2, 3, 1, 2, 3]).checked().is_ok());
    }

    #[test]
    fn a_read_that_asks_for_more_than_it_takes_is_refused_in_one_sentence() {
        let refused = query(9, &[7, 8]).checked().unwrap_err();
        assert_eq!(
            refused.to_string(),
            "11 threads of replies were asked for, and one read of a post reads 10 at most; \
             nothing was sent"
        );
        assert_eq!(
            crate::foundations::exit::exit_code_for(&refused),
            Outcome::Error
        );
        assert!(query(usize::MAX, &[1]).checked().is_err());
        let pages = PostQuery {
            comments: MOST_COMMENT_PAGES + 1,
            ..PostQuery::default()
        };
        assert_eq!(
            pages.checked().unwrap_err().to_string(),
            "21 pages of comments were asked for, and one read of a post reads 20 at most; \
             nothing was sent"
        );
        let none = PostQuery {
            comments: 0,
            ..PostQuery::default()
        };
        assert_eq!(
            none.checked().unwrap_err().to_string(),
            "0 pages of comments were asked for, and a read of a post reads 1 at least; \
             nothing was sent"
        );
        let most = PostQuery {
            comments: MOST_COMMENT_PAGES,
            ..query(MOST_THREADS, &[])
        };
        assert_eq!(most.clone().checked().unwrap(), most);
    }

    #[test]
    fn a_checked_query_keeps_the_first_naming_of_each_comment() {
        let checked = query(0, &[3, 1, 3, 2, 1]).checked().unwrap();
        assert_eq!(checked.replies_of, query(0, &[3, 1, 2]).replies_of);
    }

    #[test]
    fn numbers_are_grouped_in_threes() {
        assert_eq!(grouped(0), "0");
        assert_eq!(grouped(999), "999");
        assert_eq!(grouped(1_000), "1,000");
        assert_eq!(grouped(4_017_638), "4,017,638");
    }

    #[test]
    fn refreshing_a_post_keeps_its_tab_notes_views_and_ai_label() {
        let mut post = Post::from_media(&media(r#"{"pk":"5","media_type":1}"#), "x");
        post.opens = Opens::Reel;
        post.asked_from = Opens::Reel;
        post.pinned = true;
        post.views = Some(120);
        post.ai_label = Some("Generated by AI".into());
        post.notes = vec!["repost note".into()];

        let refreshed = post.refresh_from(&media(r#"{"pk":"5","media_type":1,"like_count":7}"#));
        assert_eq!(refreshed.likes, Some(7));
        assert_eq!(refreshed.opens, Opens::Reel);
        assert_eq!(refreshed.asked_from, Opens::Reel);
        assert!(refreshed.pinned);
        assert_eq!(refreshed.views, Some(120));
        assert_eq!(refreshed.ai_label.as_deref(), Some("Generated by AI"));
        assert_eq!(refreshed.notes, ["repost note"]);
    }
}

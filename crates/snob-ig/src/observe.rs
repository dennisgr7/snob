//! Who is told how each request to Instagram went: an [`Observer`] a host
//! hands the [`crate::pace::Pacer`] (`Pacer::observed_by`), and through it
//! every client and CDN client built on that pacer.
//!
//! **An observer only watches.** It is told after a request went and before
//! its answer is handed on, and nothing it does can send, repeat, delay or
//! refuse anything: it has no way back into the client. What it is told is
//! the call by its name in snob's vocabulary ([`Op`], never a path or a
//! variable), the status, how long the answer took, its size, the page of a
//! walk it belongs to, the body to read for its structure, and the error a
//! refusal is. A refused intent and a cooldown send nothing, and tell
//! nothing. The names are [`op_of`]'s, held to the calls by a test.

use std::time::Duration;

use snob_core::budget::Via;
use snob_core::telemetry::Op;

use crate::allowlist::{Operation, Rest};
use crate::error::IgError;
use crate::web::{Ask, ReelsAsk};

/// One request that went to Instagram, and what came back.
#[derive(Clone, Copy)]
pub struct Asked<'a> {
    pub op: Op,
    pub via: Via,
    /// 0 when no status came back: the network, or a redirect not followed.
    pub status: u16,
    /// From the request to its answer's headers, when timed.
    pub waited: Option<Duration>,
    /// The length of the body read.
    pub bytes: u64,
    /// The page of a walk the request belongs to (`Pacer::walking_page`).
    pub page: Option<u16>,
    /// The body, to be read for its structure alone. `None` when none was
    /// read: an error before it, or a body over the ceiling.
    pub body: Option<&'a str>,
    /// What the answer is when it is a failure, classified but not acted on
    /// here: the client acts on it as it always did.
    pub error: Option<&'a IgError>,
}

impl Asked<'_> {
    /// A request named `op` that came back `status`, with nothing else said
    /// yet.
    pub fn of(op: Op, via: Via, status: u16) -> Self {
        Self {
            op,
            via,
            status,
            waited: None,
            bytes: 0,
            page: None,
            body: None,
            error: None,
        }
    }
}

/// One file fetched from the CDN, once its download ended.
#[derive(Debug, Clone, Copy)]
pub struct Fetched {
    pub status: u16,
    pub bytes: u64,
    pub took: Duration,
    pub ok: bool,
}

/// Told about requests as they go. **Never blocks**: it is called on the
/// request's own task, between the answer and whoever waits for it.
pub trait Observer: Send + Sync {
    fn asked(&self, asked: &Asked<'_>);
    /// An answer whose body did not read as what `op` answers.
    fn undecoded(&self, op: Op, body: &str);
    /// A push-back that started a cooldown of at least `for_how_long`.
    fn cooled(&self, cause: &IgError, for_how_long: Duration);
    /// A wait the budget imposed before a request.
    fn waited(&self, owed: Duration);
    fn fetched(&self, fetched: &Fetched);
}

/// The name `ask` is recorded under: never anything it carries.
pub fn op_of(ask: &Ask) -> Op {
    match ask {
        Ask::Viewer => Op::Viewer,
        Ask::Tray => Op::Tray,
        Ask::Home { .. } => Op::Home,
        Ask::Pk { .. } => Op::PkOfName,
        Ask::Document { .. } => Op::Document,
        Ask::Query { operation, .. } => op_of_operation(*operation),
        Ask::Rest { read, .. } => op_of_rest(read),
        Ask::Navigation { .. } => Op::Navigation,
        Ask::Statuses { .. } => Op::ShowMany,
        Ask::Write { mutation, .. } => op_of_operation(Operation::of_write(*mutation)),
        Ask::Asset { .. } => Op::Asset,
        Ask::Reels(ReelsAsk::Home) => op_of_operation(Operation::ClipsHome),
        Ask::Reels(ReelsAsk::Page(_)) => op_of_operation(Operation::ClipsHomePage),
        Ask::Reels(ReelsAsk::Navigation) => Op::ReelsNavigation,
        Ask::Reels(ReelsAsk::Info(_)) => Op::MediaInfo,
        Ask::Reels(ReelsAsk::Comments(comments)) => op_of_operation(comments.operation()),
        Ask::Played(_) | Ask::StoryPlayed(_) => Op::PlayReport,
        Ask::StorySeen(_) => Op::StorySeen,
        Ask::SignedOut { .. } => Op::SignedOutProfile,
    }
}

/// A GraphQL operation's name. No wildcard: a new operation does not
/// compile until it has one.
pub fn op_of_operation(operation: Operation) -> Op {
    match operation {
        Operation::ProfilePage => Op::ProfilePage,
        Operation::HoverCard => Op::HoverCard,
        Operation::HighlightsTray => Op::HighlightsTray,
        Operation::HighlightsPage => Op::HighlightsPage,
        Operation::ReelGallery => Op::ReelGallery,
        Operation::ReelGalleryPage => Op::ReelGalleryPage,
        Operation::ReelStandalone => Op::ReelStandalone,
        Operation::StoriesTray => Op::StoriesTray,
        Operation::NoteBubble => Op::NoteBubble,
        Operation::SchoolPartnerBadge => Op::SchoolPartnerBadge,
        Operation::ProfilePosts => Op::ProfilePosts,
        Operation::ProfilePostsPage => Op::ProfilePostsPage,
        Operation::ProfileReels => Op::ProfileReels,
        Operation::ProfileReelsPage => Op::ProfileReelsPage,
        Operation::ProfileTagged => Op::ProfileTagged,
        Operation::ProfileTaggedPage => Op::ProfileTaggedPage,
        Operation::ProfileReposts => Op::ProfileReposts,
        Operation::ProfileRepostsPage => Op::ProfileRepostsPage,
        Operation::PostLikers => Op::PostLikers,
        Operation::ClipsHome => Op::ReelsHome,
        Operation::ClipsHomePage => Op::ReelsPage,
        Operation::ClipsSeedMedia => Op::ReelsSeed,
        Operation::ReelCommentsHeader => Op::ReelsCommentsHeader,
        Operation::ReelComments => Op::ReelsComments,
        Operation::ReelCommentsPage => Op::ReelsCommentsPage,
        Operation::ReelReplies => Op::ReelsReplies,
        Operation::Follow => Op::Follow,
        Operation::Unfollow => Op::Unfollow,
        Operation::LikeReel => Op::LikeReel,
        Operation::UnlikeReel => Op::UnlikeReel,
        Operation::HomeFeedPage => Op::HomeFeedPage,
        Operation::LikePost => Op::LikePost,
        Operation::UnlikePost => Op::UnlikePost,
        Operation::SavePost => Op::SavePost,
        Operation::UnsavePost => Op::UnsavePost,
        Operation::Repost => Op::Repost,
        Operation::UndoRepost => Op::UndoRepost,
        Operation::LikeStory => Op::LikeStory,
        Operation::StorySeen => Op::StorySeen,
        Operation::UnlikeStory => Op::UnlikeStory,
    }
}

/// A REST read's name, without the account or post it names.
pub fn op_of_rest(read: &Rest) -> Op {
    match read {
        Rest::Followers(_) => Op::Followers,
        Rest::Following(_) => Op::Following,
        Rest::MutualFollowers(_) => Op::MutualFollowers,
        Rest::MediaInfo(_) => Op::MediaInfo,
        Rest::Comments(_) => Op::Comments,
        Rest::Likers(_) => Op::Likers,
        Rest::Replies(..) => Op::Replies,
    }
}

/// The name of a request sent without a browser, from the name its time is
/// written down under (`transport::named`): `None` is a document.
pub(crate) fn op_named(name: Option<&str>) -> Op {
    let Some(name) = name else {
        return Op::Document;
    };
    if let Some(operation) = Operation::ALL
        .iter()
        .find(|operation| operation.friendly_name() == name)
    {
        return op_of_operation(*operation);
    }
    match name {
        "pk" => Op::PkOfName,
        "navigation" => Op::Navigation,
        "show_many" => Op::ShowMany,
        "graphql" => Op::Graphql,
        "followers" => Op::Followers,
        "following" => Op::Following,
        "mutual_followers" => Op::MutualFollowers,
        "media_info" => Op::MediaInfo,
        "comments" => Op::Comments,
        _ => Op::Other,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use snob_core::Pk;

    use super::*;
    use crate::shortcode::{CommentPk, MediaPk};

    /// Every call snob may send has a name of its own in the vocabulary, and
    /// no two share one: the operations, the REST reads, the writes and the
    /// other asks. What is never sent as a call of its own is listed.
    #[test]
    fn every_call_has_its_telemetry_name() {
        let mut named = BTreeSet::new();
        for operation in Operation::ALL {
            let op = op_of_operation(operation);
            assert_ne!(op, Op::Other, "{operation:?}");
            assert!(named.insert(op), "{operation:?} shares {op:?}");
            // A post's like and its undo go by a reel's names, and are
            // sent only from snob's browser, where the ask names them.
            let first = Operation::named(operation.friendly_name()).expect("named");
            assert_eq!(
                op_named(Some(operation.friendly_name())),
                op_of_operation(first)
            );
        }
        let media = MediaPk::new(7);
        for read in [
            Rest::Followers(Pk::new(1)),
            Rest::Following(Pk::new(1)),
            Rest::MutualFollowers(Pk::new(1)),
            Rest::MediaInfo(media),
            Rest::Comments(media),
            Rest::Likers(media),
            Rest::Replies(media, CommentPk::new(8)),
        ] {
            let op = op_of_rest(&read);
            assert!(named.insert(op), "{read:?} shares {op:?}");
        }
        for ask in [
            Ask::Viewer,
            Ask::Tray,
            Ask::Home {
                tray: true,
                feed: false,
            },
            Ask::Pk { name: "x".into() },
            Ask::Document { path: "/".into() },
            Ask::Navigation { route: "/".into() },
            Ask::Statuses { pks: Vec::new() },
            Ask::Asset { url: "x".into() },
            Ask::Reels(ReelsAsk::Navigation),
            Ask::SignedOut { name: "x".into() },
        ] {
            let op = op_of(&ask);
            assert!(named.insert(op), "{ask:?} shares {op:?}");
        }
        // A play report is made only from a reel a clips answer served
        // (`model::clips::ServedReel`), so its arm is read, not run.
        assert!(named.insert(Op::PlayReport));
        // What a request sent without a browser may be written down under,
        // beside the calls above: a GraphQL path it could not name, and
        // anything else.
        named.insert(op_named(Some("graphql")));
        named.insert(op_named(Some("no such call")));
        let missing: Vec<&str> = Op::ALL
            .iter()
            .filter(|op| !named.contains(op))
            .map(|op| op.as_str())
            .collect();
        assert!(missing.is_empty(), "never told: {missing:?}");
        assert_eq!(named.len(), Op::ALL.len());
    }

    #[test]
    fn a_request_without_a_browser_is_named_as_its_time_is() {
        assert_eq!(op_named(None), Op::Document);
        assert_eq!(op_named(Some("followers")), Op::Followers);
        assert_eq!(op_named(Some("show_many")), Op::ShowMany);
        assert_eq!(op_named(Some("other")), Op::Other);
    }
}

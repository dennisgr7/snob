//! A reel's comments as the Reels section's panel reads them, as `/reels/`
//! does (the recordings of 2026-11-21, the spec's C.6):
//!
//! - **Opened with the popover's count and the first page**, from the reel's
//!   own address, under the feed's route ([`Comments::open`]).
//! - **A next page is asked as the person nears the panel's end**, after the
//!   cursor the page before handed out, **handed back as it came**
//!   ([`Comments::nearing`]). No cap of snob's: the comments end where
//!   Instagram says they do.
//! - **A thread's first page of replies** when the person opens it
//!   ([`Comments::replies`]); its next page is not asked, its shape never
//!   having been recorded (the spec's B.2.7), and the thread says whether
//!   Instagram has more.
//! - **One request in flight at a time**, paid as the person's pace in
//!   `IgClient::ask_page` (`Pacer::clear_for_the_person`): no wait, budget,
//!   sitting or cap of snob's.
//! - **Reading marks nothing**: the comment impression the web logs stays
//!   shut, by the tab's guard (`guard::EVENTS`) and the allowlist.
//! - **Every string another person wrote goes through `printable`** before
//!   it is handed out ([`ReelComment`]).
//!
//! A push-back, a cooldown, a dead session or a cancel stops the panel:
//! nothing more is wanted of it. The cooldown it started stops the rest of
//! the section, which asks the budget before anything is sent (the spec's
//! C.7).

use snob_core::Pk;
use snob_core::model::printable;
use snob_ig::client::IgClient;
use snob_ig::error::IgError;
use snob_ig::model::clips::ServedReel;
use snob_ig::model::comments::{CommentsCursor, CommentsHeader, CommentsPage, RelayComment};
use snob_ig::shortcode::{CommentPk, MediaPk};

use super::feed::stops;
use super::reel::Reel;

/// How many comments held after the last one the panel shows leave the
/// next page to be asked. No recording measured how near its end the web
/// asks; this keeps a page in hand as the person reads.
pub const LEFT_WHEN_ASKED: usize = 5;

/// One comment or reply, every string another person wrote made printable.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReelComment {
    pub pk: CommentPk,
    pub text: String,
    /// Who wrote it, when the answer named them.
    pub username: Option<String>,
    pub user_pk: Option<Pk>,
    pub is_verified: bool,
    /// The address of its author's small picture on the CDN.
    pub picture: Option<String>,
    /// Seconds since the epoch.
    pub created_at: Option<i64>,
    pub likes: Option<u64>,
    /// How many replies it has, as Instagram counts them; 0 on a reply.
    pub replies: u64,
    pub edited: bool,
}

impl ReelComment {
    fn of(comment: RelayComment) -> Self {
        let user = comment.user.unwrap_or_default();
        Self {
            pk: comment.pk,
            text: printable(comment.text.as_deref().unwrap_or_default()),
            username: user.username.as_deref().map(printable),
            user_pk: user.pk,
            is_verified: user.is_verified.unwrap_or(false),
            picture: user.profile_pic_url,
            created_at: comment.created_at,
            likes: comment.likes,
            replies: comment.child_comment_count.unwrap_or(0),
            edited: comment.is_edited.unwrap_or(false),
        }
    }
}

/// A thread's first page of replies.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Thread {
    pub replies: Vec<ReelComment>,
    /// Whether Instagram said it holds more than this page, which is not
    /// read.
    pub more: bool,
}

/// What the panel wants sent, which [`Want::send`] sends and
/// [`Comments::answered`] takes the answer of.
#[derive(Debug, Clone)]
pub struct Want {
    reel: ServedReel,
    from: String,
    read: Read,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Read {
    Open,
    After(CommentsCursor),
    Replies(CommentPk),
}

/// The answer to a [`Want`].
#[derive(Debug)]
pub enum Answer {
    Opened(CommentsHeader, CommentsPage),
    Page(CommentsPage),
    Replies(CommentsPage),
}

impl Want {
    /// The address it is asked from: its reel's.
    pub fn from(&self) -> &str {
        &self.from
    }

    /// Sends it from the reels tab of `client`'s browser: the popover's
    /// count then the first page, a next page, or a thread.
    pub async fn send(&self, client: &IgClient) -> Result<Answer, IgError> {
        match &self.read {
            Read::Open => {
                let header = client.reel_comments_header(&self.reel, &self.from).await?;
                let first = client.reel_comments(&self.reel, None, &self.from).await?;
                Ok(Answer::Opened(header, first))
            }
            Read::After(after) => client
                .reel_comments(&self.reel, Some(after), &self.from)
                .await
                .map(Answer::Page),
            Read::Replies(comment) => client
                .reel_replies(&self.reel, *comment, &self.from)
                .await
                .map(Answer::Replies),
        }
    }
}

/// One reel's comments, as far as the panel has read them.
#[derive(Debug)]
pub struct Comments {
    reel: ServedReel,
    from: String,
    count: Option<u64>,
    disabled: bool,
    comments: Vec<ReelComment>,
    cursor: Option<CommentsCursor>,
    has_next_page: bool,
    threads: Vec<(CommentPk, Thread)>,
    opened: bool,
    in_flight: bool,
    stopped: bool,
}

impl Comments {
    /// The comments of `reel`, a reel the feed served, read from its own
    /// address.
    pub fn new(reel: &Reel) -> Self {
        Self {
            reel: reel.served().clone(),
            from: reel.address(),
            count: None,
            disabled: false,
            comments: Vec::new(),
            cursor: None,
            has_next_page: false,
            threads: Vec::new(),
            opened: false,
            in_flight: false,
            stopped: false,
        }
    }

    /// The reel they are of.
    pub fn reel(&self) -> MediaPk {
        self.reel.pk()
    }

    /// How many comments Instagram says the reel has.
    pub fn count(&self) -> Option<u64> {
        self.count
    }

    /// Whether its author turned comments off.
    pub fn disabled(&self) -> bool {
        self.disabled
    }

    /// The comments read, in the order Instagram served them, each once.
    pub fn comments(&self) -> &[ReelComment] {
        &self.comments
    }

    /// The thread under `comment`, once read.
    pub fn thread(&self, comment: CommentPk) -> Option<&Thread> {
        self.threads
            .iter()
            .find(|(pk, _)| *pk == comment)
            .map(|(_, thread)| thread)
    }

    /// Whether a request is in flight.
    pub fn loading(&self) -> bool {
        self.in_flight
    }

    /// Whether nothing more will be read: the last page said so, or a
    /// push-back, a cooldown, a dead session or a cancel stopped the panel.
    pub fn ended(&self) -> bool {
        self.stopped || (self.opened && !(self.has_next_page && self.cursor.is_some()))
    }

    /// The popover's count and the first page, once, unless one is in
    /// flight or the panel stopped.
    pub fn open(&mut self) -> Option<Want> {
        if self.opened {
            return None;
        }
        self.want(Read::Open)
    }

    /// The next page, when the panel shows the comment at `at` and at most
    /// [`LEFT_WHEN_ASKED`] held comments follow it, a cursor is held, the
    /// last page said there is a next, and none is in flight.
    pub fn nearing(&mut self, at: usize) -> Option<Want> {
        let left = self.comments.len().saturating_sub(at.saturating_add(1));
        if !self.opened || left > LEFT_WHEN_ASKED || !self.has_next_page {
            return None;
        }
        let after = self.cursor.clone()?;
        self.want(Read::After(after))
    }

    /// The first page of the replies under `comment`, once per thread: a
    /// comment read here that Instagram says has replies.
    pub fn replies(&mut self, comment: CommentPk) -> Option<Want> {
        let threaded = self
            .comments
            .iter()
            .any(|held| held.pk == comment && held.replies > 0);
        if !threaded || self.thread(comment).is_some() {
            return None;
        }
        self.want(Read::Replies(comment))
    }

    /// Takes in the answer to `want`. A push-back, a cooldown, a dead
    /// session or a cancel stops the panel; any failure is handed back, and
    /// what failed otherwise may be asked again.
    pub fn answered(
        &mut self,
        want: &Want,
        answer: Result<Answer, IgError>,
    ) -> Result<(), IgError> {
        self.in_flight = false;
        match (&want.read, answer) {
            (Read::Open, Ok(Answer::Opened(header, first))) => {
                self.opened = true;
                self.count = header.comment_count;
                self.disabled = header.comments_disabled.unwrap_or(false);
                self.take(first);
                Ok(())
            }
            (Read::After(_), Ok(Answer::Page(page))) => {
                self.take(page);
                Ok(())
            }
            (Read::Replies(comment), Ok(Answer::Replies(page))) => {
                let thread = Thread {
                    replies: page
                        .comments
                        .into_iter()
                        .filter(|reply| reply.parent.is_none_or(|parent| parent == *comment))
                        .map(ReelComment::of)
                        .collect(),
                    more: page.has_next_page,
                };
                self.threads.push((*comment, thread));
                Ok(())
            }
            (_, Ok(_)) => Err(IgError::Decode(
                "the answer to another of a reel's comment calls".into(),
            )),
            (_, Err(error)) => {
                if stops(&error) {
                    self.stopped = true;
                }
                Err(error)
            }
        }
    }

    /// Sends `want` from `client`'s reels tab and takes in its answer.
    pub async fn fill(&mut self, client: &IgClient, want: Want) -> Result<(), IgError> {
        let answer = want.send(client).await;
        self.answered(&want, answer)
    }

    fn want(&mut self, read: Read) -> Option<Want> {
        if self.in_flight || self.stopped {
            return None;
        }
        self.in_flight = true;
        Some(Want {
            reel: self.reel.clone(),
            from: self.from.clone(),
            read,
        })
    }

    /// A page's comments after those held, each once by its pk, and its
    /// cursor, kept exactly as it came.
    fn take(&mut self, page: CommentsPage) {
        for comment in page.comments {
            if !self.comments.iter().any(|held| held.pk == comment.pk) {
                self.comments.push(ReelComment::of(comment));
            }
        }
        self.cursor = page.end_cursor;
        self.has_next_page = page.has_next_page;
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};
    use snob_ig::allowlist::Operation;
    use snob_ig::model::clips::Connection;

    use super::*;

    /// A reel as a page of the feed served it, every value invented.
    fn reel() -> Reel {
        let answer = json!({ "data": { Operation::ClipsHome.root_field(): {
            "edges": [{ "node": { "media": {
                "pk": "3100000000000000011", "code": "DAbCdEfGhIj", "product_type": "clips",
            }}}],
        }}});
        let page = Connection::of(&answer).expect("a page");
        Reel::new(page.items.into_iter().next().expect("a reel"), 1)
    }

    /// A page of comments `from..to`, each with `replies` replies, a next
    /// page after it when `more`.
    fn page(from: u64, to: u64, replies: u64, more: bool) -> CommentsPage {
        let edges: Vec<Value> = (from..to)
            .map(|n| {
                json!({ "node": {
                    "pk": (18_000_000_000_000_000 + n).to_string(),
                    "text": format!("comment {n}"),
                    "child_comment_count": replies,
                    "user": { "pk": "4000000001", "username": "someone" },
                }, "cursor": null })
            })
            .collect();
        CommentsPage::comments_of(&json!({ "data": { "comments_media": { "comments_connection": {
            "edges": edges,
            "page_info": { "end_cursor": format!("{{\"server_cursor\":\"QVFI+{to}==\"}}"), "has_next_page": more },
        }}}}))
        .expect("a page")
    }

    fn header(count: u64) -> CommentsHeader {
        CommentsHeader {
            pk: Some(MediaPk::new(3_100_000_000_000_000_011)),
            comment_count: Some(count),
            comments_disabled: None,
        }
    }

    /// The panel opened with `first`.
    fn opened(first: CommentsPage) -> Comments {
        let mut comments = Comments::new(&reel());
        let want = comments.open().expect("the opening");
        assert!(comments.open().is_none(), "one at a time");
        comments
            .answered(&want, Ok(Answer::Opened(header(40), first)))
            .unwrap();
        comments
    }

    fn after_of(want: &Want) -> &str {
        match &want.read {
            Read::After(after) => after.as_str(),
            other => panic!("a next page was wanted, not {other:?}"),
        }
    }

    /// A next page is asked only as the panel nears the end of the comments
    /// held, after the cursor the page before handed out, byte for byte,
    /// one at a time and from the reel's own address; the comments end
    /// where the last page says.
    #[test]
    fn a_next_page_is_asked_only_as_the_panel_nears_its_end() {
        let mut comments = opened(page(0, 15, 0, true));
        assert_eq!(comments.count(), Some(40));
        assert!(comments.open().is_none(), "opened once");
        for at in 0..(15 - LEFT_WHEN_ASKED - 1) {
            assert!(comments.nearing(at).is_none(), "at {at}");
        }
        let want = comments
            .nearing(15 - LEFT_WHEN_ASKED - 1)
            .expect("near the end");
        assert_eq!(after_of(&want), r#"{"server_cursor":"QVFI+15=="}"#);
        assert_eq!(want.from(), reel().address());
        assert!(comments.nearing(14).is_none(), "one in flight");
        assert!(comments.loading());
        comments
            .answered(&want, Ok(Answer::Page(page(15, 25, 0, false))))
            .unwrap();
        assert_eq!(comments.comments().len(), 25);
        assert!(comments.ended());
        assert!(comments.nearing(24).is_none(), "nothing past the end");
    }

    /// A comment served again by a later page is held once.
    #[test]
    fn a_comment_served_twice_is_held_once() {
        let mut comments = opened(page(0, 10, 0, true));
        let want = comments.nearing(9).unwrap();
        comments
            .answered(&want, Ok(Answer::Page(page(5, 12, 0, false))))
            .unwrap();
        let pks: Vec<u64> = comments.comments().iter().map(|c| c.pk.get()).collect();
        let every: Vec<u64> = (0..12).map(|n| 18_000_000_000_000_000 + n).collect();
        assert_eq!(pks, every);
    }

    /// A thread's replies are asked once, and only under a comment held
    /// that Instagram says has some.
    #[test]
    fn a_thread_is_read_once_and_only_where_there_are_replies() {
        let mut comments = opened(page(0, 3, 2, false));
        let first = comments.comments()[0].pk;
        assert!(
            comments.replies(CommentPk::new(17)).is_none(),
            "no such comment"
        );
        let want = comments.replies(first).expect("a thread");
        assert!(
            comments.replies(comments.comments()[1].pk).is_none(),
            "one in flight"
        );
        let replies = CommentsPage::replies_of(&json!({ "data": { "fetch__XIGComment": {
            "child_comments_connection": {
                "edges": [
                    { "node": { "pk": "18100000000000001", "text": "a reply", "parent_comment_id": first.to_string() } },
                    { "node": { "pk": "18100000000000002", "text": "another's", "parent_comment_id": "18000000000000099" } },
                ],
                "page_info": { "end_cursor": "AQHTinvented", "has_next_page": true },
            }
        }}}))
        .unwrap();
        comments
            .answered(&want, Ok(Answer::Replies(replies)))
            .unwrap();
        let thread = comments.thread(first).unwrap();
        assert_eq!(
            thread.replies.len(),
            1,
            "a reply to another comment is left out"
        );
        assert!(thread.more, "Instagram's word that it holds more");
        assert!(comments.replies(first).is_none(), "read once");

        let mut none = opened(page(0, 3, 0, false));
        let pk = none.comments()[0].pk;
        assert!(none.replies(pk).is_none(), "no replies to read");
    }

    /// What another person wrote is handed out printable: a comment's text
    /// and its author's name lose the characters that drive a terminal or
    /// reorder a line.
    #[test]
    fn every_string_another_person_wrote_is_made_printable() {
        let first = CommentsPage::comments_of(
            &json!({ "data": { "comments_media": { "comments_connection": {
                "edges": [{ "node": {
                    "pk": "18000000000000001",
                    "text": "an \u{202e}invented\u{1b}[2J comment",
                    "user": { "pk": "4000000001", "username": "some\u{200f}one" },
                }}],
                "page_info": { "end_cursor": null, "has_next_page": false },
            }}}}),
        )
        .unwrap();
        let comments = opened(first);
        let comment = &comments.comments()[0];
        assert!(!comment.text.contains('\u{202e}') && !comment.text.contains('\u{1b}'));
        assert_eq!(comment.username.as_deref(), Some("someone"));
    }

    /// A push-back, a cooldown, a dead session or a cancel stops the panel:
    /// nothing more is wanted of it. Another failure may be asked again.
    #[test]
    fn a_push_back_stops_the_panel_and_another_failure_does_not() {
        let mut comments = opened(page(0, 10, 1, true));
        let want = comments.nearing(9).unwrap();
        let error = comments
            .answered(
                &want,
                Err(IgError::PageNotReady("the visit, which is over".into())),
            )
            .unwrap_err();
        assert!(matches!(error, IgError::PageNotReady(_)));
        assert!(!comments.ended());
        let want = comments.nearing(9).expect("asked again");
        let error = comments
            .answered(&want, Err(IgError::RateLimited))
            .unwrap_err();
        assert!(matches!(error, IgError::RateLimited));
        assert!(comments.ended());
        assert!(comments.nearing(9).is_none());
        assert!(comments.replies(comments.comments()[0].pk).is_none());
    }

    /// Against the fake Instagram, from a tab: the comments opened, paged
    /// and threaded as the reels surface does, from the reel's address
    /// under the feed's route, charging nothing; and a push-back starting
    /// the cooldown and stopping the section.
    #[cfg(feature = "testing")]
    mod on_the_fake {
        use std::sync::Arc;
        use std::sync::atomic::Ordering;

        use snob_core::budget::RateBudget;
        use snob_fake_ig::clips::{
            COMMENTS_ON_A_REEL, REPLIES_IN_A_THREAD, comment_pk, reel_code, reel_pk,
        };
        use snob_fake_ig::world::World;

        use super::*;
        use crate::reels::feed::tests::on_the_fake::{Kept, entered_on, go_to};

        #[tokio::test]
        async fn the_comments_open_as_the_reels_surface_opens_them() {
            let world = World::new();
            let budget = Arc::new(Kept::default());
            let (mut feed, client, server) = entered_on(&world, Arc::clone(&budget)).await;
            go_to(&mut feed, &client, 1).await;
            let mut comments = Comments::new(&feed.loaded()[1]);
            let open = comments.open().unwrap();
            comments.fill(&client, open).await.unwrap();
            assert_eq!(comments.count(), Some(COMMENTS_ON_A_REEL as u64));
            let mut at = 0;
            while at < comments.comments().len() {
                if let Some(want) = comments.nearing(at) {
                    comments.fill(&client, want).await.unwrap();
                }
                at += 1;
            }
            assert!(comments.ended());
            let read: Vec<u64> = comments.comments().iter().map(|c| c.pk.get()).collect();
            let every: Vec<u64> = (0..COMMENTS_ON_A_REEL).map(|i| comment_pk(1, i)).collect();
            assert_eq!(read, every, "each comment once, in order");
            assert!(!comments.comments()[1].text.contains('\u{202e}'));

            let threaded = comments.comments()[0].pk;
            let want = comments.replies(threaded).unwrap();
            comments.fill(&client, want).await.unwrap();
            let thread = comments.thread(threaded).unwrap();
            assert_eq!(thread.replies.len(), REPLIES_IN_A_THREAD);
            assert!(thread.more);

            let wrong = world.audit(&server, &[]).await;
            assert!(wrong.is_empty(), "{wrong:?}");
            let calls = world.comment_calls();
            let operations: Vec<Operation> = calls.iter().map(|call| call.operation).collect();
            assert_eq!(
                operations,
                [
                    Operation::ReelCommentsHeader,
                    Operation::ReelComments,
                    Operation::ReelCommentsPage,
                    Operation::ReelCommentsPage,
                    Operation::ReelReplies,
                ]
            );
            for call in &calls {
                assert!(!call.apps);
                assert_eq!(call.route.as_deref(), Some(snob_ig::graphql::CLIPS_ROUTE));
                assert!(
                    call.referrer
                        .ends_with(&format!("/reels/{}/", reel_code(1))),
                    "{}",
                    call.referrer
                );
            }
            assert_eq!(calls[0].media_id, Some(reel_pk(1).to_string()));
            assert_eq!(calls[4].parent, Some(comment_pk(1, 0).to_string()));
            assert_eq!(budget.charged.load(Ordering::SeqCst), 0, "nothing charged");
            assert!(
                world
                    .clips_calls()
                    .iter()
                    .all(|call| call.first_page || call.after.is_some()),
                "no comment call is taken for the feed's"
            );
        }

        #[tokio::test]
        async fn a_push_back_on_a_comment_page_starts_the_cooldown_and_stops_the_section() {
            let world = World::new();
            let budget = Arc::new(Kept::default());
            let (mut feed, client, server) = entered_on(&world, Arc::clone(&budget)).await;
            go_to(&mut feed, &client, 0).await;
            let mut comments = Comments::new(&feed.loaded()[0]);
            let open = comments.open().unwrap();
            comments.fill(&client, open).await.unwrap();
            world.push_back_on_comments(true);
            let want = comments.nearing(9).unwrap();
            let error = comments.fill(&client, want).await.unwrap_err();
            assert!(matches!(error, IgError::RateLimited), "{error:?}");
            assert!(budget.cooldown().unwrap().is_some(), "the cooldown began");
            assert!(comments.ended(), "the panel stopped");
            let sent = server.received_requests().await.unwrap().len();
            world.push_back_on_comments(false);
            assert!(comments.nearing(9).is_none());
            assert!(comments.replies(comments.comments()[0].pk).is_none());

            // The feed's next page goes nowhere: the cooldown stops it
            // before anything is sent, and it stops for good.
            let mut at = 1;
            let error = loop {
                let (_, want) = feed.make_current(at).unwrap();
                if let Some(want) = want {
                    break feed.fill(&client, want).await.unwrap_err();
                }
                at += 1;
            };
            assert!(matches!(error, IgError::InCooldown { .. }), "{error:?}");
            assert!(feed.ended());
            assert_eq!(server.received_requests().await.unwrap().len(), sent);
            assert_eq!(world.comment_calls().len(), 2 + 1);
        }
    }
}

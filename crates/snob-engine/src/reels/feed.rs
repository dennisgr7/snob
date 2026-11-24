//! The feed the viewer moves through, as instagram.com's reels page keeps it
//! (the recordings of 2026-11-21 and 2026-11-22, the spec's B.1):
//!
//! - **Entered from home**: the container's first page of two, then the
//!   navigation to `/reels/` ([`Entry`]).
//! - **A page is asked the moment a reel made current leaves at most two
//!   loaded after it**, a cursor is held, the last page said there is a
//!   next, and none is in flight ([`Feed::make_current`]); so the visit's
//!   first page goes as its first reel is made current. No cap of snob's:
//!   the feed ends where Instagram says it does.
//! - **Each page names the reels made current since the one before**: from
//!   the reel current when the last page was asked, through the current one,
//!   none twice ([`NextPage`]). Time watched counts for nothing.
//! - **The cursor goes back exactly as it came**, and a reel served twice in
//!   a visit is kept once, by its pk.
//! - **A visit is the reels tab's life**: a page the tab says it can no
//!   longer send (another document, a browser started since) starts another
//!   visit, whose reels go after those loaded, deduped by pk, its list of
//!   reels shown started over. **A page names only reels its own visit
//!   served, and is asked only from one**, as a reload leaves the web
//!   nothing of the visit before: a reel of an earlier visit made current
//!   is shown and named by no page.
//!
//! A push-back stops the feed: nothing more is wanted of it.

use snob_ig::client::IgClient;
use snob_ig::error::IgError;
use snob_ig::model::clips::{Connection, Cursor, ServedReel};

use super::reel::Reel;
use super::shown::ShownReel;

/// How many loaded reels after the current one leave a page to be asked
/// (2026-11-22: the address change that left two after it, 2 to 3 ms
/// before the page).
pub const LEFT_WHEN_ASKED: usize = 2;

/// The feed of one visit or more, and where the viewer is in it.
#[derive(Debug, Default)]
pub struct Feed {
    loaded: Vec<Reel>,
    cursor: Option<Cursor>,
    has_next_page: bool,
    current: Option<usize>,
    /// The reels made current since the last page was asked, the one current
    /// then first; empty at a visit's start.
    since_last_page: Vec<ShownReel>,
    in_flight: bool,
    /// Whether a visit is under way: its container and navigation went out.
    entered: bool,
    /// A push-back, a cooldown or a cancel was met: nothing more is wanted.
    stopped: bool,
    /// The visit whose container was answered last, counted from 1.
    visit: u32,
}

/// What the feed wants sent, which [`Want::send`] sends and
/// [`Feed::answered`] takes the answer of.
#[derive(Debug)]
pub enum Want {
    Entry(Entry),
    Page(NextPage),
}

/// A visit's start: the container from home, then the navigation to the
/// feed. Its answer is the container's first page.
#[derive(Debug)]
pub struct Entry(());

/// The next page: after the cursor the last page handed out, naming the
/// reels made current since the page before, from the current reel's
/// address.
#[derive(Debug)]
pub struct NextPage {
    after: Cursor,
    shown: Vec<ShownReel>,
    from: String,
}

impl NextPage {
    /// The cursor it is asked after, as the last page handed it out.
    pub fn after(&self) -> &Cursor {
        &self.after
    }

    /// The reels it names as shown, in the order they were made current.
    pub fn shown(&self) -> &[ShownReel] {
        &self.shown
    }

    /// The address it is asked from: the current reel's.
    pub fn from(&self) -> &str {
        &self.from
    }
}

impl Want {
    /// Sends it from the reels tab of `client`'s browser.
    pub async fn send(&self, client: &IgClient) -> Result<Connection, IgError> {
        match self {
            Self::Entry(_) => {
                let first = client.clips_home("/").await?;
                client.reels_navigation().await?;
                Ok(first)
            }
            Self::Page(page) => {
                let shown: Vec<&ServedReel> = page.shown.iter().map(ShownReel::served).collect();
                client.clips_page(&page.after, &shown, &page.from).await
            }
        }
    }
}

impl Feed {
    pub fn new() -> Self {
        Self::default()
    }

    /// The visit's start, when none is under way or wanted.
    pub fn start(&mut self) -> Option<Want> {
        self.entry()
    }

    /// The reels loaded, in the feed's order.
    pub fn loaded(&self) -> &[Reel] {
        &self.loaded
    }

    /// Where the viewer is.
    pub fn current(&self) -> Option<usize> {
        self.current
    }

    /// Whether the feed has nothing more to page: its last page said so,
    /// or a push-back stopped it.
    pub fn ended(&self) -> bool {
        self.stopped || (self.entered && !(self.has_next_page && self.cursor.is_some()))
    }

    /// Whether the viewer may go to the reel at `at`: it is loaded.
    pub fn has(&self, at: usize) -> bool {
        at < self.loaded.len()
    }

    /// Makes the reel at `at` current, as the viewer shows it: hands on its
    /// token as a [`ShownReel`], adds it to the reels the next page names
    /// (once, and only when the visit under way served it), and wants the
    /// next page at once when at most [`LEFT_WHEN_ASKED`] loaded reels
    /// follow it. `None` when no reel is at `at`.
    ///
    /// The reels tab is moved to the reel's address when a call names it
    /// (`headless::answer`); a `pushState` sends nothing.
    pub fn make_current(&mut self, at: usize) -> Option<(ShownReel, Option<Want>)> {
        let reel = self.loaded.get(at)?;
        let shown = ShownReel::made_current(reel.served());
        let from = reel.address();
        let of_this_visit = reel.visit == self.visit;
        if self.current != Some(at) {
            self.current = Some(at);
            if of_this_visit && !self.since_last_page.contains(&shown) {
                self.since_last_page.push(shown.clone());
            }
        }
        let near_the_end = self.loaded.len() - at - 1 <= LEFT_WHEN_ASKED;
        if !near_the_end || self.in_flight || self.stopped {
            return Some((shown, None));
        }
        if !self.entered {
            return Some((shown, self.entry()));
        }
        if !of_this_visit || self.since_last_page.is_empty() {
            return Some((shown, None));
        }
        let want = match &self.cursor {
            Some(after) if self.has_next_page => {
                let page = NextPage {
                    after: after.clone(),
                    shown: std::mem::replace(&mut self.since_last_page, vec![shown.clone()]),
                    from,
                };
                self.in_flight = true;
                Some(Want::Page(page))
            }
            _ => None,
        };
        Some((shown, want))
    }

    /// Takes in the answer to `want`, and says what is wanted next at once:
    /// another visit, when the tab said the one a page was asked of is over.
    pub fn answered(
        &mut self,
        want: &Want,
        answer: Result<Connection, IgError>,
    ) -> Result<Option<Want>, IgError> {
        self.in_flight = false;
        match (want, answer) {
            (Want::Entry(_), Ok(first)) => {
                self.entered = true;
                self.visit += 1;
                self.since_last_page.clear();
                self.take(first);
                Ok(None)
            }
            (Want::Page(_), Ok(page)) => {
                self.take(page);
                Ok(None)
            }
            (Want::Page(_), Err(IgError::PageNotReady(why))) => {
                tracing::debug!(%why, "the reels tab's visit is over; another starts");
                self.entered = false;
                Ok(self.entry())
            }
            (_, Err(error)) => {
                if stops(&error) {
                    self.stopped = true;
                }
                Err(error)
            }
        }
    }

    /// Sends `want` and every want its answer leads to at once, from
    /// `client`'s reels tab.
    pub async fn fill(&mut self, client: &IgClient, want: Want) -> Result<(), IgError> {
        let mut want = want;
        loop {
            let answer = want.send(client).await;
            match self.answered(&want, answer)? {
                Some(next) => want = next,
                None => return Ok(()),
            }
        }
    }

    /// Another visit's start, unless one is in flight or the feed stopped.
    fn entry(&mut self) -> Option<Want> {
        if self.entered || self.in_flight || self.stopped {
            return None;
        }
        self.in_flight = true;
        Some(Want::Entry(Entry(())))
    }

    /// A page's reels after those loaded, each once by its pk, a reel an
    /// earlier visit loaded marked as this one's too, and its cursor, kept
    /// exactly as it came.
    fn take(&mut self, page: Connection) {
        for item in page.items {
            if item.media.product_type.as_deref() != Some(snob_ig::model::clips::REEL) {
                continue;
            }
            match self
                .loaded
                .iter_mut()
                .find(|kept| kept.pk() == item.media.pk)
            {
                Some(kept) => kept.visit = self.visit,
                None => self.loaded.push(Reel::new(item, self.visit)),
            }
        }
        self.cursor = page.end_cursor;
        self.has_next_page = page.has_next_page;
    }

    /// The address of the reel current, where a read of the section's
    /// comes from; `None` before one is.
    pub fn current_address(&self) -> Option<String> {
        self.loaded.get(self.current?).map(Reel::address)
    }

    /// Puts back the reel at `at` with its addresses read again
    /// (`fetch::refreshed`); nothing when another reel is there.
    pub fn put_back(&mut self, at: usize, reel: Reel) {
        if let Some(kept) = self.loaded.get_mut(at)
            && kept.pk() == reel.pk()
        {
            *kept = reel;
        }
    }
}

/// Whether `error` stops the feed: a push-back, a cooldown, a dead session
/// or a cancel, after which nothing of the section is sent.
fn stops(error: &IgError) -> bool {
    snob_ig::error::cooldown_for(error).is_some()
        || matches!(
            error,
            IgError::InCooldown { .. }
                | IgError::Canceled
                | IgError::SessionExpired
                | IgError::SignedOutHere
        )
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};
    use snob_ig::allowlist::Operation;

    use super::*;

    /// A page of `pks`, each a reel unless named in `not_reels`, its cursor
    /// `cursor`.
    fn page(pks: &[u64], not_reels: &[u64], cursor: &str, more: bool) -> Connection {
        let edges: Vec<Value> = pks
            .iter()
            .map(|pk| {
                let kind = if not_reels.contains(pk) { "feed" } else { "clips" };
                json!({ "node": { "media": { "pk": pk.to_string(), "product_type": kind, "media_type": 2 } } })
            })
            .collect();
        Connection::of(&json!({
            "data": { Operation::ClipsHome.root_field(): {
                "edges": edges,
                "page_info": { "end_cursor": cursor, "has_next_page": more },
            }}
        }))
        .expect("a page")
    }

    /// A feed entered with the container's `pks`.
    fn entered(pks: &[u64]) -> Feed {
        let mut feed = Feed::new();
        let want = feed.start().expect("a visit's start");
        assert!(matches!(want, Want::Entry(_)));
        assert!(feed.start().is_none(), "one at a time");
        let next = feed
            .answered(&want, Ok(page(pks, &[], "QVFIafter-the-container==", true)))
            .unwrap();
        assert!(next.is_none());
        feed
    }

    fn the_page(want: Option<Want>) -> NextPage {
        match want {
            Some(Want::Page(page)) => page,
            other => panic!("a page was wanted, not {other:?}"),
        }
    }

    fn pks(shown: &[ShownReel]) -> Vec<u64> {
        shown.iter().map(|s| s.pk().get()).collect()
    }

    /// The cursor goes back byte for byte as the page handed it out, and a
    /// reel a later page serves again, or an item that is not a reel, is not
    /// added twice or at all.
    #[test]
    fn the_feed_hands_its_cursor_back_as_it_came_and_dedupes_by_pk() {
        let mut feed = entered(&[11, 12]);
        let (_, want) = feed.make_current(0).unwrap();
        let asked = the_page(want);
        assert_eq!(asked.after().as_str(), "QVFIafter-the-container==");
        let want = Want::Page(asked);
        feed.answered(
            &want,
            Ok(page(
                &[12, 13, 14, 11, 15, 16],
                &[15],
                "QVFI+/second=",
                true,
            )),
        )
        .unwrap();
        let loaded: Vec<u64> = feed.loaded().iter().map(|r| r.pk().get()).collect();
        assert_eq!(loaded, [11, 12, 13, 14, 16]);
        assert!(feed.make_current(1).unwrap().1.is_none());
        let (_, want) = feed.make_current(2).unwrap();
        assert_eq!(the_page(want).after().as_str(), "QVFI+/second=");
    }

    /// A page is asked the moment the reel made current leaves two loaded
    /// after it, not before, and not again while one is in flight; the
    /// visit's first goes with its first reel.
    #[test]
    fn a_page_is_asked_when_two_reels_are_left() {
        let mut feed = entered(&[1, 2]);
        let (_, first) = feed.make_current(0).unwrap();
        let first = Want::Page(the_page(first));
        let (_, none) = feed.make_current(1).unwrap();
        assert!(none.is_none(), "one in flight");
        feed.answered(&first, Ok(page(&[3, 4, 5, 6, 7], &[], "c2", true)))
            .unwrap();
        // Seven loaded: from the fifth on, two or fewer follow.
        for at in 2..4 {
            assert!(feed.make_current(at).unwrap().1.is_none(), "at {at}");
        }
        let (_, want) = feed.make_current(4).unwrap();
        assert!(
            matches!(want, Some(Want::Page(_))),
            "two left after the fifth"
        );
    }

    /// Each page names the reels made current from the one current when the
    /// last page was asked through the current one, a reel gone back to
    /// once only.
    #[test]
    fn each_page_lists_from_the_last_pages_current_reel_through_the_current_one() {
        let mut feed = entered(&[1, 2]);
        let first = Want::Page(the_page(feed.make_current(0).unwrap().1));
        let Want::Page(asked) = &first else {
            unreachable!()
        };
        assert_eq!(pks(asked.shown()), [1], "the visit's first reel");
        feed.make_current(1).unwrap();
        feed.answered(&first, Ok(page(&[3, 4, 5, 6, 7], &[], "c2", true)))
            .unwrap();
        feed.make_current(2).unwrap();
        feed.make_current(1).unwrap();
        feed.make_current(2).unwrap();
        feed.make_current(3).unwrap();
        let second = the_page(feed.make_current(4).unwrap().1);
        assert_eq!(pks(second.shown()), [1, 2, 3, 4, 5]);
        assert_eq!(second.from(), feed.loaded()[4].address());
        let second = Want::Page(second);
        feed.answered(&second, Ok(page(&[8, 9], &[], "c3", true)))
            .unwrap();
        // 9 loaded: the seventh made current leaves two after it.
        feed.make_current(5).unwrap();
        let third = the_page(feed.make_current(6).unwrap().1);
        assert_eq!(
            pks(third.shown()),
            [5, 6, 7],
            "from the last page's current reel"
        );
    }

    /// The feed ends where Instagram says it does, and asks nothing more.
    #[test]
    fn the_feed_ends_where_the_last_page_says() {
        let mut feed = entered(&[1, 2]);
        let first = Want::Page(the_page(feed.make_current(0).unwrap().1));
        feed.answered(&first, Ok(page(&[3], &[], "c2", false)))
            .unwrap();
        assert!(feed.ended());
        assert!(feed.make_current(2).unwrap().1.is_none());
    }

    /// A page the tab says it can no longer send starts another visit, whose
    /// reels go after those loaded, once each, with no reel yet named as
    /// shown in it; a push-back stops the feed.
    #[test]
    fn a_visit_that_ended_starts_another_and_a_push_back_stops_the_feed() {
        let mut feed = entered(&[1, 2]);
        let first = Want::Page(the_page(feed.make_current(0).unwrap().1));
        let again = feed
            .answered(&first, Err(IgError::PageNotReady("over".into())))
            .unwrap();
        let again = again.expect("another visit");
        assert!(matches!(again, Want::Entry(_)));
        feed.answered(&again, Ok(page(&[2, 3, 4], &[], "v2", true)))
            .unwrap();
        let loaded: Vec<u64> = feed.loaded().iter().map(|r| r.pk().get()).collect();
        assert_eq!(loaded, [1, 2, 3, 4]);
        let next = the_page(feed.make_current(2).unwrap().1);
        assert_eq!(pks(next.shown()), [3], "started over in the new visit");

        let next = Want::Page(next);
        let error = feed.answered(&next, Err(IgError::RateLimited)).unwrap_err();
        assert!(matches!(error, IgError::RateLimited));
        assert!(feed.ended());
        assert!(feed.make_current(3).unwrap().1.is_none());
        assert!(feed.start().is_none());
    }

    /// Once a visit ended, the reels an earlier one served are shown and
    /// named by no page of the next, which is asked only from a reel of its
    /// own and names that visit's first reel first, as a reload's would; a
    /// reel the new container served again is the new visit's.
    #[test]
    fn a_new_visit_names_only_the_reels_it_served() {
        let mut feed = entered(&[1, 2]);
        let first = Want::Page(the_page(feed.make_current(0).unwrap().1));
        let again = feed
            .answered(&first, Err(IgError::PageNotReady("over".into())))
            .unwrap()
            .expect("another visit");
        feed.answered(&again, Ok(page(&[5, 1, 6], &[], "v2", true)))
            .unwrap();
        let loaded: Vec<u64> = feed.loaded().iter().map(|r| r.pk().get()).collect();
        assert_eq!(loaded, [1, 2, 5, 6]);

        let (shown, want) = feed.make_current(1).unwrap();
        assert_eq!(shown.pk().get(), 2, "shown all the same");
        assert!(want.is_none(), "no page from a reel of the visit before");
        let next = the_page(feed.make_current(2).unwrap().1);
        assert_eq!(pks(next.shown()), [5], "the new visit's first reel");
        assert_eq!(next.after().as_str(), "v2");

        let next = Want::Page(next);
        feed.answered(&next, Ok(page(&[7, 8, 9], &[], "v2-2", true)))
            .unwrap();
        // 7 loaded: the fifth made current leaves two after it.
        feed.make_current(0).unwrap();
        feed.make_current(1).unwrap();
        feed.make_current(3).unwrap();
        let after = the_page(feed.make_current(4).unwrap().1);
        assert_eq!(
            pks(after.shown()),
            [5, 1, 6, 7],
            "the reel served again is the visit's, the other is not"
        );
    }

    /// The fake's feed read to its end from a tab, a reel made current at a
    /// time: entered once, its three next pages each asked after the cursor
    /// the page before handed out, from the reel current then, naming the
    /// reels made current since the last page's, as the fake's reading of
    /// the recordings wants them; nothing of the app's.
    #[cfg(feature = "testing")]
    #[tokio::test]
    async fn the_fake_feed_is_read_to_its_end_a_reel_at_a_time() {
        use snob_fake_ig::clips::{REELS_IN_THE_FEED, reel_pk};
        use snob_fake_ig::world::{ME, World};

        let world = World::new();
        let server = world.serve_web().await;
        let session = snob_core::session::Session::from_sessionid(
            &format!("{ME}%3Afeed%3A20"),
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
             (KHTML, like Gecko) Chrome/138.0.0.0 Safari/537.36",
            snob_core::session::SessionOrigin::Paste,
        )
        .unwrap();
        let tab = snob_fake_ig::tab::TestTab::new(&world, &session);
        let client = IgClient::new(session, snob_ig::pace::Pacer::unlimited())
            .unwrap()
            .with_base_url(server.uri().parse().unwrap())
            .with_page(std::sync::Arc::new(tab));

        let mut feed = Feed::new();
        let start = feed.start().unwrap();
        feed.fill(&client, start).await.unwrap();
        let mut at = 0;
        while feed.has(at) {
            let (shown, want) = feed.make_current(at).unwrap();
            assert_eq!(shown.pk().get(), reel_pk(at));
            if let Some(want) = want {
                feed.fill(&client, want).await.unwrap();
            }
            at += 1;
        }
        assert_eq!(feed.loaded().len(), REELS_IN_THE_FEED);
        assert!(feed.ended());

        let calls = world.clips_calls();
        assert!(calls.iter().all(|call| !call.apps));
        let named = |from: usize, to: usize| -> Vec<String> {
            (from..=to).map(|n| reel_pk(n).to_string()).collect()
        };
        let pages: Vec<&snob_fake_ig::clips::ClipsCall> =
            calls.iter().filter(|call| !call.first_page).collect();
        assert_eq!(pages.len(), 3);
        assert_eq!(pages[0].shown, named(0, 0));
        assert_eq!(pages[1].shown, named(0, 14));
        assert_eq!(pages[2].shown, named(14, 29));
        for (page, n) in pages.iter().zip([0, 14, 29]) {
            let code = snob_fake_ig::clips::reel_code(n);
            assert!(
                page.referrer.ends_with(&format!("/reels/{code}/")),
                "{}",
                page.referrer
            );
            assert_eq!(page.route.as_deref(), Some(snob_ig::graphql::CLIPS_ROUTE));
        }
        assert_eq!(world.navigations(), [snob_ig::allowlist::REELS]);
    }

    proptest::proptest! {
        /// Whatever the viewer does, every reel a page names was made current
        /// in the viewer, and none is named twice by one page.
        #[test]
        fn every_reel_a_page_names_was_made_current_in_the_viewer(
            moves in proptest::collection::vec(0usize..40, 1..120),
        ) {
            let mut feed = entered(&[1, 2]);
            let mut made_current = std::collections::HashSet::new();
            let mut next_pk = 3;
            for at in moves {
                let at = at % feed.loaded().len();
                let (shown, want) = feed.make_current(at).unwrap();
                made_current.insert(shown.pk().get());
                if let Some(Want::Page(page)) = want {
                    let named = pks(page.shown());
                    for pk in &named {
                        proptest::prop_assert!(made_current.contains(pk));
                    }
                    let mut once = named.clone();
                    once.sort_unstable();
                    once.dedup();
                    proptest::prop_assert_eq!(once.len(), named.len());
                    let fresh: Vec<u64> = (next_pk..next_pk + 5).collect();
                    next_pk += 5;
                    feed.answered(&Want::Page(page), Ok(super::tests::page(&fresh, &[], "c", true)))
                        .unwrap();
                }
            }
        }

        /// Whatever the viewer does and however often a visit ends, every
        /// page names at least one reel, each served by its own visit and
        /// made current since that visit began, none twice.
        #[test]
        fn every_page_names_reels_its_own_visit_served_and_showed(
            moves in proptest::collection::vec((0usize..40, 0u8..4), 1..150),
        ) {
            use std::collections::HashSet;

            let mut feed = entered(&[1, 2]);
            let mut served: HashSet<u64> = HashSet::from([1, 2]);
            let mut shown: HashSet<u64> = HashSet::new();
            let mut next_pk = 3;
            for (at, outcome) in moves {
                let at = at % feed.loaded().len();
                let (current, want) = feed.make_current(at).unwrap();
                shown.insert(current.pk().get());
                let Some(Want::Page(page)) = want else {
                    continue;
                };
                let named = pks(page.shown());
                proptest::prop_assert!(!named.is_empty());
                for pk in &named {
                    proptest::prop_assert!(served.contains(pk), "{} not served in {:?}", pk, named);
                    proptest::prop_assert!(shown.contains(pk), "{} not shown in {:?}", pk, named);
                }
                let once: HashSet<&u64> = named.iter().collect();
                proptest::prop_assert_eq!(once.len(), named.len());
                if outcome == 0 {
                    let again = feed
                        .answered(&Want::Page(page), Err(IgError::PageNotReady("over".into())))
                        .unwrap()
                        .expect("another visit");
                    // The next visit's container serves a reel loaded before
                    // and a fresh one.
                    let container = [feed.loaded()[0].pk().get(), next_pk];
                    next_pk += 1;
                    feed.answered(&again, Ok(super::tests::page(&container, &[], "v", true)))
                        .unwrap();
                    served = HashSet::from(container);
                    shown.clear();
                } else {
                    let fresh: Vec<u64> = (next_pk..next_pk + 5).collect();
                    next_pk += 5;
                    feed.answered(&Want::Page(page), Ok(super::tests::page(&fresh, &[], "c", true)))
                        .unwrap();
                    served.extend(fresh);
                }
            }
        }
    }
}

use snob_ig::error::IgError;
use snob_ig::model::clips::{Connection, Cursor, ServedReel};

use snob_ig::shortcode::MediaPk;
use snob_ig::web::PlayStart;

use super::played::PlayStarted;
use super::reel::Reel;
use super::shown::ShownReel;
use crate::session::app::Acting;

pub const LEFT_WHEN_ASKED: usize = 2;

#[derive(Debug, Default)]
pub struct Feed {
    loaded: Vec<Reel>,
    cursor: Option<Cursor>,
    has_next_page: bool,
    current: Option<usize>,
    since_last_page: Vec<ShownReel>,
    in_flight: bool,
    entered: bool,
    stopped: bool,
    visit: u32,
    owed: Option<MediaPk>,
}

#[derive(Debug)]
pub enum Want {
    Entry(Entry),
    Page(NextPage),
}

#[derive(Debug)]
pub struct Entry(());

#[derive(Debug)]
pub struct NextPage {
    after: Cursor,
    shown: Vec<ShownReel>,
    from: String,
}

impl NextPage {
    pub fn after(&self) -> &Cursor {
        &self.after
    }

    pub fn shown(&self) -> &[ShownReel] {
        &self.shown
    }

    pub fn from(&self) -> &str {
        &self.from
    }
}

impl Want {
    pub async fn send(&self, app: &Acting) -> Result<Connection, IgError> {
        let client = app.client();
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

    pub fn start(&mut self) -> Option<Want> {
        self.entry()
    }

    pub fn loaded(&self) -> &[Reel] {
        &self.loaded
    }

    pub fn current(&self) -> Option<usize> {
        self.current
    }

    pub fn ended(&self) -> bool {
        self.stopped || (self.entered && !(self.has_next_page && self.cursor.is_some()))
    }

    pub fn has(&self, at: usize) -> bool {
        at < self.loaded.len()
    }

    pub fn make_current(&mut self, at: usize) -> Option<(ShownReel, Option<Want>)> {
        let reel = self.loaded.get(at)?;
        let shown = ShownReel::made_current(reel.served());
        let from = reel.address();
        let of_this_visit = reel.visit == self.visit;
        if self.current != Some(at) {
            self.current = Some(at);
            self.owed = of_this_visit.then(|| shown.pk());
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

    pub fn presented(&mut self, reel: &ShownReel, start: PlayStart) -> Option<PlayStarted> {
        let at = self.current?;
        let current = self.loaded.get(at)?;
        if current.pk() != reel.pk() || self.owed != Some(reel.pk()) {
            return None;
        }
        self.owed = None;
        if self.stopped || !self.entered || current.visit != self.visit {
            return None;
        }
        PlayStarted::new(reel, start, current.address())
    }

    pub fn reported(&mut self, sent: Result<(), IgError>) -> Result<(), IgError> {
        if let Err(error) = &sent
            && stops(error)
        {
            self.stopped = true;
        }
        sent
    }

    pub async fn play(
        &mut self,
        app: &Acting,
        reel: &ShownReel,
        start: PlayStart,
    ) -> Result<bool, IgError> {
        let Some(play) = self.presented(reel, start) else {
            return Ok(false);
        };
        let sent = play.send(app).await;
        self.reported(sent).map(|()| true)
    }

    pub async fn fill(&mut self, app: &Acting, want: Want) -> Result<(), IgError> {
        let mut want = want;
        loop {
            let answer = want.send(app).await;
            match self.answered(&want, answer)? {
                Some(next) => want = next,
                None => return Ok(()),
            }
        }
    }

    fn entry(&mut self) -> Option<Want> {
        if self.entered || self.in_flight || self.stopped {
            return None;
        }
        self.in_flight = true;
        Some(Want::Entry(Entry(())))
    }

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

    pub fn current_address(&self) -> Option<String> {
        self.loaded.get(self.current?).map(Reel::address)
    }

    pub fn put_back(&mut self, at: usize, reel: Reel) {
        if let Some(kept) = self.loaded.get_mut(at)
            && kept.pk() == reel.pk()
        {
            *kept = reel;
        }
    }
}

pub(super) fn stops(error: &IgError) -> bool {
    error.stops_a_batch()
}

#[cfg(test)]
pub(super) mod tests {
    use serde_json::{Value, json};
    use snob_ig::allowlist::Operation;

    use super::*;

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

    #[test]
    fn a_page_is_asked_when_two_reels_are_left() {
        let mut feed = entered(&[1, 2]);
        let (_, first) = feed.make_current(0).unwrap();
        let first = Want::Page(the_page(first));
        let (_, none) = feed.make_current(1).unwrap();
        assert!(none.is_none(), "one in flight");
        feed.answered(&first, Ok(page(&[3, 4, 5, 6, 7], &[], "c2", true)))
            .unwrap();
        for at in 2..4 {
            assert!(feed.make_current(at).unwrap().1.is_none(), "at {at}");
        }
        let (_, want) = feed.make_current(4).unwrap();
        assert!(
            matches!(want, Some(Want::Page(_))),
            "two left after the fifth"
        );
    }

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
        feed.make_current(5).unwrap();
        let third = the_page(feed.make_current(6).unwrap().1);
        assert_eq!(
            pks(third.shown()),
            [5, 6, 7],
            "from the last page's current reel"
        );
    }

    #[test]
    fn the_feed_ends_where_the_last_page_says() {
        let mut feed = entered(&[1, 2]);
        let first = Want::Page(the_page(feed.make_current(0).unwrap().1));
        feed.answered(&first, Ok(page(&[3], &[], "c2", false)))
            .unwrap();
        assert!(feed.ended());
        assert!(feed.make_current(2).unwrap().1.is_none());
    }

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
        let client = snob_ig::client::IgClient::new(session, snob_ig::pace::Pacer::unlimited())
            .unwrap()
            .with_base_url(server.uri().parse().unwrap())
            .with_page(std::sync::Arc::new(tab));
        let app = Acting::for_test_in_memory(
            client,
            crate::session::app::Viewer {
                pk: snob_core::Pk::new(ME),
                username: None,
            },
        )
        .unwrap();

        let mut feed = Feed::new();
        let start = feed.start().unwrap();
        feed.fill(&app, start).await.unwrap();
        let mut at = 0;
        while feed.has(at) {
            let (shown, want) = feed.make_current(at).unwrap();
            assert_eq!(shown.pk().get(), reel_pk(at));
            if let Some(want) = want {
                feed.fill(&app, want).await.unwrap();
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

    fn muted_from(start_ms: u64) -> PlayStart {
        PlayStart {
            muted: true,
            start_ms,
            played_ms: 0,
        }
    }

    #[test]
    fn a_play_start_is_owed_once_each_time_a_reel_is_made_current() {
        let mut feed = entered(&[1, 2]);
        let (first, _) = feed.make_current(0).unwrap();
        let play = feed.presented(&first, muted_from(0)).expect("owed");
        assert_eq!(play.reel().pk().get(), 1);
        assert_eq!(play.from(), feed.loaded()[0].address());
        assert!(feed.presented(&first, muted_from(0)).is_none(), "a loop");
        assert!(
            feed.presented(&first, muted_from(4_000)).is_none(),
            "a resume"
        );
        let (second, _) = feed.make_current(1).unwrap();
        assert!(
            feed.presented(&first, muted_from(0)).is_none(),
            "not current"
        );
        feed.make_current(1).unwrap();
        assert!(feed.presented(&second, muted_from(0)).is_some());
        let (first, _) = feed.make_current(0).unwrap();
        let (second, _) = feed.make_current(1).unwrap();
        assert!(
            feed.presented(&first, muted_from(0)).is_none(),
            "left before its first frame"
        );
        assert!(feed.presented(&second, muted_from(0)).is_some(), "a return");

        let mut feed = entered(&[1, 2]);
        let first = Want::Page(the_page(feed.make_current(0).unwrap().1));
        let again = feed
            .answered(&first, Err(IgError::PageNotReady("over".into())))
            .unwrap()
            .expect("another visit");
        feed.answered(&again, Ok(page(&[5, 6], &[], "v2", true)))
            .unwrap();
        let (before, _) = feed.make_current(1).unwrap();
        assert!(
            feed.presented(&before, muted_from(0)).is_none(),
            "a reel of the visit before"
        );
        let (fresh, _) = feed.make_current(2).unwrap();
        assert!(feed.presented(&fresh, muted_from(0)).is_some());
    }

    #[test]
    fn a_play_start_not_reported_at_its_first_frame_is_reported_by_no_later_one() {
        let mut feed = entered(&[1, 2]);
        let first = Want::Page(the_page(feed.make_current(0).unwrap().1));
        let again = feed
            .answered(&first, Err(IgError::PageNotReady("over".into())))
            .unwrap()
            .expect("another visit");
        let (second, want) = feed.make_current(1).unwrap();
        assert!(want.is_none(), "the visit's start is in flight");
        assert!(
            feed.presented(&second, muted_from(0)).is_none(),
            "no visit under way"
        );
        feed.answered(&again, Ok(page(&[2, 7], &[], "v2", true)))
            .unwrap();
        assert!(
            feed.presented(&second, muted_from(0)).is_none(),
            "its loop, once the next visit served it again"
        );
        let (third, _) = feed.make_current(2).unwrap();
        assert!(feed.presented(&third, muted_from(0)).is_some());
    }

    #[test]
    fn a_push_back_on_a_report_stops_the_feed() {
        let mut feed = entered(&[1, 2, 3, 4, 5, 6]);
        let (first, _) = feed.make_current(0).unwrap();
        let play = feed.presented(&first, muted_from(0)).unwrap();
        drop(play);
        let error = feed.reported(Err(IgError::RateLimited)).unwrap_err();
        assert!(matches!(error, IgError::RateLimited));
        assert!(feed.ended());
        let (next, want) = feed.make_current(4).unwrap();
        assert!(want.is_none());
        assert!(feed.presented(&next, muted_from(0)).is_none());
    }

    #[cfg(feature = "testing")]
    pub(in crate::reels) mod on_the_fake {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::{Arc, Mutex};
        use std::time::Duration;

        use snob_core::EpochMs;
        use snob_core::budget::{RateBudget, RateBudgetError};
        use snob_fake_ig::clips::{PlayReport, reel_code, reel_pk};
        use snob_fake_ig::world::{ME, World};
        use snob_ig::pace::Pacer;

        use super::*;

        #[derive(Default)]
        pub(in crate::reels) struct Kept {
            cooldown: Mutex<Option<EpochMs>>,
            pub(in crate::reels) charged: AtomicUsize,
        }

        impl RateBudget for Kept {
            fn reserve(&self) -> std::result::Result<Duration, RateBudgetError> {
                self.charged.fetch_add(1, Ordering::SeqCst);
                Ok(Duration::ZERO)
            }
            fn reserve_write(&self) -> std::result::Result<Duration, RateBudgetError> {
                self.charged.fetch_add(1, Ordering::SeqCst);
                Ok(Duration::ZERO)
            }
            fn cooldown(&self) -> std::result::Result<Option<EpochMs>, RateBudgetError> {
                Ok(*self.cooldown.lock().unwrap())
            }
            fn start_cooldown(
                &self,
                _: &str,
                _: Duration,
            ) -> std::result::Result<EpochMs, RateBudgetError> {
                let until = EpochMs::new(i64::MAX / 2);
                *self.cooldown.lock().unwrap() = Some(until);
                Ok(until)
            }
        }

        pub(in crate::reels) async fn entered_on(
            world: &World,
            budget: Arc<Kept>,
        ) -> (Feed, Acting, wiremock::MockServer) {
            let server = world.serve_web().await;
            let session = snob_core::session::Session::from_sessionid(
                &format!("{ME}%3Aplays%3A20"),
                "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
                 (KHTML, like Gecko) Chrome/138.0.0.0 Safari/537.36",
                snob_core::session::SessionOrigin::Paste,
            )
            .unwrap();
            let tab = snob_fake_ig::tab::TestTab::new(world, &session);
            let client = snob_ig::client::IgClient::new(session, Pacer::new(budget))
                .unwrap()
                .with_base_url(server.uri().parse().unwrap())
                .with_page(Arc::new(tab));
            let app = Acting::for_test_in_memory(
                client,
                crate::session::app::Viewer {
                    pk: snob_core::Pk::new(ME),
                    username: None,
                },
            )
            .unwrap();
            let mut feed = Feed::new();
            let start = feed.start().unwrap();
            feed.fill(&app, start).await.unwrap();
            (feed, app, server)
        }

        pub(in crate::reels) async fn go_to(feed: &mut Feed, app: &Acting, at: usize) -> ShownReel {
            let (shown, want) = feed.make_current(at).unwrap();
            if let Some(want) = want {
                feed.fill(app, want).await.unwrap();
            }
            shown
        }

        fn reels_of(reports: &[PlayReport]) -> Vec<u64> {
            reports.iter().map(|r| r.vi.parse().unwrap()).collect()
        }

        #[tokio::test]
        async fn a_reel_is_reported_once_per_play_start() {
            let world = World::new();
            let budget = Arc::new(Kept::default());
            let (mut feed, client, server) = entered_on(&world, Arc::clone(&budget)).await;
            for at in 0..3 {
                let shown = go_to(&mut feed, &client, at).await;
                assert!(
                    feed.play(&client, &shown, muted_from(at as u64))
                        .await
                        .unwrap()
                );
            }
            let wrong = world.audit(&server, &[]).await;
            assert!(wrong.is_empty(), "{wrong:?}");
            let reports = world.play_reports();
            assert_eq!(reels_of(&reports), [reel_pk(0), reel_pk(1), reel_pk(2)]);
            for (at, report) in reports.iter().enumerate() {
                assert!(!report.apps);
                assert!(report.muted);
                assert_eq!(report.start_ms, at as u64);
                assert_eq!(report.played_ms, 0);
                assert_eq!(report.route.as_deref(), Some(snob_ig::graphql::CLIPS_ROUTE));
                assert!(
                    report
                        .referrer
                        .ends_with(&format!("/reels/{}/", reel_code(at))),
                    "{}",
                    report.referrer
                );
            }
            let ids: std::collections::HashSet<&str> =
                reports.iter().map(|r| r.si.as_str()).collect();
            assert_eq!(ids.len(), 3, "a play id new for each play start");
            assert_eq!(budget.charged.load(Ordering::SeqCst), 0, "nothing charged");
        }

        #[tokio::test]
        async fn a_loop_reports_nothing() {
            let world = World::new();
            let (mut feed, client, _server) = entered_on(&world, Arc::new(Kept::default())).await;
            let shown = go_to(&mut feed, &client, 0).await;
            assert!(feed.play(&client, &shown, muted_from(0)).await.unwrap());
            for _ in 0..3 {
                assert!(!feed.play(&client, &shown, muted_from(0)).await.unwrap());
            }
            assert_eq!(reels_of(&world.play_reports()), [reel_pk(0)]);
        }

        #[tokio::test]
        async fn a_mute_sends_nothing_and_the_next_report_carries_the_choice() {
            let world = World::new();
            let (mut feed, client, server) = entered_on(&world, Arc::new(Kept::default())).await;
            let shown = go_to(&mut feed, &client, 0).await;
            assert!(feed.play(&client, &shown, muted_from(0)).await.unwrap());
            let before = server.received_requests().await.unwrap().len();
            let unmuted = PlayStart {
                muted: false,
                start_ms: 1_200,
                played_ms: 0,
            };
            assert!(!feed.play(&client, &shown, unmuted).await.unwrap());
            assert_eq!(
                server.received_requests().await.unwrap().len(),
                before,
                "the unmute sent nothing"
            );
            let next = go_to(&mut feed, &client, 1).await;
            let from_the_top = PlayStart {
                start_ms: 0,
                ..unmuted
            };
            assert!(feed.play(&client, &next, from_the_top).await.unwrap());
            let muted: Vec<bool> = world.play_reports().iter().map(|r| r.muted).collect();
            assert_eq!(muted, [true, false]);
        }

        #[tokio::test]
        async fn a_resume_after_a_pause_reports_nothing() {
            let world = World::new();
            let (mut feed, client, _server) = entered_on(&world, Arc::new(Kept::default())).await;
            let shown = go_to(&mut feed, &client, 0).await;
            assert!(feed.play(&client, &shown, muted_from(0)).await.unwrap());
            for resumed_at in [5_000, 30_000] {
                assert!(
                    !feed
                        .play(&client, &shown, muted_from(resumed_at))
                        .await
                        .unwrap()
                );
            }
            assert_eq!(world.play_reports().len(), 1);
        }

        #[tokio::test]
        async fn a_reel_flicked_before_its_first_frame_is_listed_and_not_reported() {
            let world = World::new();
            let (mut feed, client, _server) = entered_on(&world, Arc::new(Kept::default())).await;
            let first = go_to(&mut feed, &client, 0).await;
            assert!(feed.play(&client, &first, muted_from(0)).await.unwrap());
            go_to(&mut feed, &client, 1).await;
            for at in 2..=14 {
                let shown = go_to(&mut feed, &client, at).await;
                assert!(feed.play(&client, &shown, muted_from(0)).await.unwrap());
            }
            let reported = reels_of(&world.play_reports());
            assert!(!reported.contains(&reel_pk(1)), "{reported:?}");
            assert_eq!(reported.len(), 14);
            let pages: Vec<_> = world
                .clips_calls()
                .into_iter()
                .filter(|call| !call.first_page)
                .collect();
            let listed = &pages.last().unwrap().shown;
            assert!(listed.contains(&reel_pk(1).to_string()), "{listed:?}");
        }

        #[tokio::test]
        async fn a_return_is_a_new_play_start_and_is_listed_once() {
            let world = World::new();
            let (mut feed, client, _server) = entered_on(&world, Arc::new(Kept::default())).await;
            for at in [0, 1, 2, 1] {
                let shown = go_to(&mut feed, &client, at).await;
                assert!(feed.play(&client, &shown, muted_from(0)).await.unwrap());
            }
            for at in 3..=14 {
                go_to(&mut feed, &client, at).await;
            }
            let reports = world.play_reports();
            assert_eq!(
                reels_of(&reports),
                [reel_pk(0), reel_pk(1), reel_pk(2), reel_pk(1)]
            );
            assert_ne!(reports[1].si, reports[3].si, "a new play id");
            let pages: Vec<_> = world
                .clips_calls()
                .into_iter()
                .filter(|call| !call.first_page)
                .collect();
            let listed = &pages.last().unwrap().shown;
            let once = listed
                .iter()
                .filter(|pk| **pk == reel_pk(1).to_string())
                .count();
            assert_eq!(once, 1, "{listed:?}");
        }

        #[tokio::test]
        async fn a_push_back_on_a_play_report_starts_the_cooldown_and_stops_the_feed() {
            let world = World::new();
            let budget = Arc::new(Kept::default());
            let (mut feed, client, server) = entered_on(&world, Arc::clone(&budget)).await;
            let shown = go_to(&mut feed, &client, 0).await;
            world.push_back_on_play_reports(true);
            let error = feed.play(&client, &shown, muted_from(0)).await.unwrap_err();
            assert!(matches!(error, IgError::RateLimited), "{error:?}");
            assert!(budget.cooldown().unwrap().is_some(), "the cooldown began");
            assert!(feed.ended(), "the feed stopped");
            let sent = server.received_requests().await.unwrap().len();
            world.push_back_on_play_reports(false);
            for at in 1..=14 {
                let (next, want) = feed.make_current(at).unwrap();
                assert!(want.is_none(), "no page after a push-back");
                assert!(!feed.play(&client, &next, muted_from(0)).await.unwrap());
            }
            assert_eq!(server.received_requests().await.unwrap().len(), sent);
            assert_eq!(world.play_reports().len(), 1);
        }

        #[tokio::test]
        async fn nothing_is_sent_in_a_cooldown_not_even_a_play_report() {
            let world = World::new();
            let budget = Arc::new(Kept::default());
            let (mut feed, client, server) = entered_on(&world, Arc::clone(&budget)).await;
            let shown = go_to(&mut feed, &client, 0).await;
            budget.start_cooldown("elsewhere", Duration::ZERO).unwrap();
            let sent = server.received_requests().await.unwrap().len();
            let error = feed.play(&client, &shown, muted_from(0)).await.unwrap_err();
            assert!(matches!(error, IgError::InCooldown { .. }), "{error:?}");
            assert!(feed.ended());
            let (next, want) = feed.make_current(1).unwrap();
            assert!(want.is_none());
            assert!(!feed.play(&client, &next, muted_from(0)).await.unwrap());
            assert_eq!(server.received_requests().await.unwrap().len(), sent);
            assert!(world.play_reports().is_empty());
        }
    }
}

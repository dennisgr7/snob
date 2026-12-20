use anyhow::Result;
use snob_ig::client::ReelDocument;
use snob_ig::error::IgError;
use snob_ig::graphql::{DocIds, Mutation};
use snob_ig::model::clips::{LikedReel, Seed};
use snob_ig::shortcode::{MediaPk, Opens, Shortcode};

use snob_core::doc::writes::{Liked, Reel};

use crate::actions::writes::facts;
use crate::actions::writes::follow::{Cleared, Gate, RememberedIds, viewer_ref, write_gate};
use crate::agents::mcp_acts::WaitKind;
use crate::foundations::exit::ExitError;
use crate::session::app::{Acting, Viewer};

pub use snob_core::doc::writes::{LikeOutcome as Outcome, LikeVerb as Verb};

pub const NOTHING_SENT: &str = crate::actions::writes::follow::NOTHING_SENT;

pub fn reel_code(typed: &str) -> Result<String, String> {
    let typed = typed.trim();
    let bare = !typed.contains('/') && !typed.contains('.');
    let not_a_reel = || {
        "that is not a reel: give a reel's link (instagram.com/reel/<code>/) or its code"
            .to_string()
    };
    let parsed = Shortcode::parse(typed).map_err(|_| not_a_reel())?;
    if !bare && parsed.opens() != Opens::Reel {
        return Err(not_a_reel());
    }
    let code = parsed.code().to_string();
    snob_ig::web::reels_address(&format!("{}{code}/", snob_ig::allowlist::REELS))
        .then_some(code)
        .ok_or_else(not_a_reel)
}

pub fn address_of(code: &str) -> String {
    format!("{}{code}/", snob_ig::allowlist::REELS)
}

#[derive(Debug, Clone)]
pub struct Done {
    pub code: String,
    pub pk: MediaPk,
    pub outcome: Outcome,
    pub liked: Option<bool>,
}

#[derive(Debug, Clone)]
pub struct ByLink {
    pub code: String,
    pub reel: LikedReel,
    pub has_liked: Option<bool>,
    bundles: Vec<String>,
}

pub async fn reel_by_link(app: &Acting, code: &str) -> Result<ByLink> {
    let ReelDocument { seed, bundles } = app.client().reel_by_link(code).await?;
    let seed = seed.ok_or_else(|| {
        ExitError::new(
            snob_core::outcome::Outcome::Error,
            format!("the page of {code} shows no reel, so nothing was sent"),
        )
    })?;
    is_a_reel(code, &seed)?;
    if Shortcode::parse(code).ok().map(|parsed| parsed.pk()) != Some(seed.pk) {
        return Err(ExitError::new(
            snob_core::outcome::Outcome::Error,
            format!("the page of {code} shows another post, so nothing was sent"),
        )
        .into());
    }
    let reel = seed.liked().ok_or_else(|| {
        ExitError::new(
            snob_core::outcome::Outcome::Error,
            format!(
                "the page of {code} did not hand out what a like sends back, so nothing was sent"
            ),
        )
    })?;
    Ok(ByLink {
        code: code.to_string(),
        reel,
        has_liked: seed.has_liked,
        bundles,
    })
}

pub fn is_a_reel(code: &str, seed: &Seed) -> Result<()> {
    if seed.is_a_reel() {
        return Ok(());
    }
    Err(ExitError::new(
        snob_core::outcome::Outcome::Error,
        format!("{code} is a post, not a reel: snob likes a reel alone, so nothing was sent"),
    )
    .with_reason("not_a_reel")
    .into())
}

pub async fn write(app: &mut Acting, verb: Verb, reel: ByLink, confirmed: bool) -> Result<Done> {
    let done = |outcome, liked| Done {
        code: reel.code.clone(),
        pk: reel.reel.pk(),
        outcome,
        liked,
    };
    if let Some(settled) = already_done(verb, reel.has_liked) {
        return Ok(done(settled, reel.has_liked));
    }
    if !confirmed && !app.confirm(question(verb, &reel.code, None)).await? {
        return Ok(done(Outcome::Declined, reel.has_liked));
    }
    let ids = RememberedIds { db: app.db() };
    let liked = app
        .client()
        .like_from_the_page(
            &reel.reel,
            verb == Verb::Like,
            &address_of(&reel.code),
            &reel.bundles,
            &ids,
        )
        .await?;
    Ok(done(outcome(verb, liked), Some(liked)))
}

pub fn question(verb: Verb, code: &str, budget: Option<facts::Budget>) -> String {
    let (first, effect) = match verb {
        Verb::Like => (
            format!("Like the reel {code} on Instagram?"),
            Some(facts::LIKE_EFFECT),
        ),
        Verb::Unlike => (
            format!("Take back your like of the reel {code} on Instagram?"),
            None,
        ),
    };
    facts::question(
        first,
        effect
            .map(str::to_string)
            .into_iter()
            .chain(budget.map(facts::budget_said)),
    )
}

pub fn liked(verb: Verb, done: &Done, viewer: &Viewer) -> Liked {
    Liked {
        action: verb,
        reel: Reel {
            code: done.code.clone(),
            pk: done.pk.get().to_string(),
        },
        outcome: done.outcome,
        changed: done.outcome.changed(),
        liked: done.liked,
        viewer: viewer_ref(viewer),
    }
}

pub(crate) fn clear_ahead(gate: &Gate<'_>, verb: Verb) -> Result<Cleared> {
    gate.clear(
        verb.present(),
        Some(&|| no_browser(verb)),
        WaitKind::Request,
    )
}

pub fn no_browser(verb: Verb) -> anyhow::Error {
    ExitError::new(
        snob_core::outcome::Outcome::Error,
        format!(
            "a reel's {} goes from snob's browser alone, which this run does not use, so nothing was sent",
            verb.present()
        ),
    )
    .with_hint("unset SNOB_NO_BROWSER")
    .into()
}

pub(crate) fn not_a_reel(why: String) -> anyhow::Error {
    ExitError::new(
        snob_core::outcome::Outcome::Error,
        format!("{why}; nothing was sent"),
    )
    .into()
}

fn already_done(verb: Verb, has_liked: Option<bool>) -> Option<Outcome> {
    match (verb, has_liked) {
        (Verb::Like, Some(true)) => Some(Outcome::AlreadyLiked),
        (Verb::Unlike, Some(false)) => Some(Outcome::NotLiked),
        _ => None,
    }
}

fn outcome(verb: Verb, liked: bool) -> Outcome {
    match (verb, liked) {
        (Verb::Like, true) => Outcome::Liked,
        (Verb::Unlike, false) => Outcome::Unliked,
        _ => Outcome::Unchanged,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct HeartState {
    said: Option<bool>,
    wanted: Option<bool>,
    sent: Option<bool>,
}

impl HeartState {
    pub fn new(said: Option<bool>) -> Self {
        Self {
            said,
            wanted: None,
            sent: None,
        }
    }

    pub fn shows(&self) -> bool {
        self.wanted.or(self.said).unwrap_or(false)
    }

    pub fn said(&self) -> Option<bool> {
        self.said
    }

    pub fn in_flight(&self) -> bool {
        self.sent.is_some()
    }

    pub fn press(&mut self, liked: bool) -> Option<bool> {
        self.wanted = Some(liked);
        self.next()
    }

    pub fn answered(&mut self, said: Result<bool, ()>) -> Option<bool> {
        let sent = self.sent.take();
        match said {
            Ok(liked) => {
                self.said = Some(liked);
                if self.wanted == sent {
                    self.wanted = None;
                }
                self.next()
            }
            Err(()) => {
                self.refused();
                None
            }
        }
    }

    pub fn refused(&mut self) {
        self.wanted = None;
        self.sent = None;
    }

    fn next(&mut self) -> Option<bool> {
        let wanted = self.wanted?;
        if self.sent.is_some() || Some(wanted) == self.said {
            return None;
        }
        self.sent = Some(wanted);
        Some(wanted)
    }
}

#[derive(Debug, Clone)]
pub struct Heart {
    reel: LikedReel,
    address: String,
    state: HeartState,
}

#[derive(Debug, Clone)]
pub struct Press {
    reel: LikedReel,
    address: String,
    pub liked: bool,
}

impl Heart {
    pub fn new(reel: LikedReel, address: String, said: Option<bool>) -> Self {
        Self {
            reel,
            address,
            state: HeartState::new(said),
        }
    }

    pub fn shows(&self) -> bool {
        self.state.shows()
    }

    pub fn said(&self) -> Option<bool> {
        self.state.said()
    }

    pub fn in_flight(&self) -> bool {
        self.state.in_flight()
    }

    pub fn press(&mut self, liked: bool) -> Option<Press> {
        self.state.press(liked).map(|liked| Press {
            reel: self.reel.clone(),
            address: self.address.clone(),
            liked,
        })
    }

    pub fn answered(&mut self, said: &Result<bool, IgError>) -> Option<Press> {
        self.state
            .answered(said.as_ref().copied().map_err(|_| ()))
            .map(|liked| Press {
                reel: self.reel.clone(),
                address: self.address.clone(),
                liked,
            })
    }

    pub fn refused(&mut self) {
        self.state.refused();
    }
}

pub async fn send(
    app: &Acting,
    press: Press,
) -> Result<tokio::sync::oneshot::Receiver<Result<bool, IgError>>> {
    let verb = if press.liked {
        Verb::Like
    } else {
        Verb::Unlike
    };
    write_gate(app, verb.present(), None)?;
    let client = app.client_shared();
    let ids = Known::of(&RememberedIds { db: app.db() });
    let (said, hears) = tokio::sync::oneshot::channel();
    tokio::spawn(async move {
        let liked = client
            .like_from_the_page(&press.reel, press.liked, &press.address, &[], &ids)
            .await;
        let _ = said.send(liked);
    });
    Ok(hears)
}

struct Known(Vec<(String, String)>);

impl Known {
    fn of(remembered: &dyn DocIds) -> Self {
        Self(
            [Mutation::LikeReel, Mutation::UnlikeReel]
                .into_iter()
                .filter_map(|mutation| {
                    let name = mutation.friendly_name();
                    Some((name.to_string(), remembered.get(name)?))
                })
                .collect(),
        )
    }
}

impl DocIds for Known {
    fn get(&self, friendly_name: &str) -> Option<String> {
        self.0
            .iter()
            .find(|(name, _)| name == friendly_name)
            .map(|(_, doc_id)| doc_id.clone())
    }

    fn put(&self, _: &str, _: &str) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_reels_link_or_a_bare_code_names_a_reel() {
        let code = snob_ig::shortcode::code_of(MediaPk::new(3_100_000_000_000_000_011));
        for typed in [
            code.clone(),
            format!("https://www.instagram.com/reel/{code}/"),
            format!("instagram.com/reels/{code}/"),
            format!("www.instagram.com/reel/{code}/?igsh=x"),
        ] {
            assert_eq!(reel_code(&typed).as_deref(), Ok(code.as_str()), "{typed}");
        }
        for typed in [
            format!("https://www.instagram.com/p/{code}/"),
            format!("instagram.com/tv/{code}/"),
            format!("instagram.com/stories/someone/{code}/"),
            format!("https://example.com/reel/{code}/"),
            "https://www.instagram.com/reel/notacode/".to_string(),
            "-AAAAAAAAAAA".to_string(),
            "".to_string(),
            "someone".to_string(),
        ] {
            assert!(reel_code(&typed).is_err(), "{typed}");
        }
    }

    #[test]
    fn a_like_that_would_change_nothing_is_answered_from_the_page() {
        assert_eq!(
            already_done(Verb::Like, Some(true)),
            Some(Outcome::AlreadyLiked)
        );
        assert_eq!(
            already_done(Verb::Unlike, Some(false)),
            Some(Outcome::NotLiked)
        );
        assert_eq!(already_done(Verb::Like, Some(false)), None);
        assert_eq!(already_done(Verb::Like, None), None);
        assert_eq!(already_done(Verb::Unlike, None), None);
        assert_eq!(outcome(Verb::Like, true), Outcome::Liked);
        assert_eq!(outcome(Verb::Unlike, false), Outcome::Unliked);
        assert_eq!(outcome(Verb::Like, false), Outcome::Unchanged);
        assert!(!Outcome::Unchanged.changed());
    }

    fn a_reel(n: u64) -> LikedReel {
        let pk = MediaPk::new(3_100_000_000_000_000_000 + n);
        let root = snob_ig::allowlist::Operation::ClipsSeedMedia.root_field();
        let seed = serde_json::json!({ "data": { root: {
            "pk": pk.get().to_string(),
            "code": snob_ig::shortcode::code_of(pk),
            "product_type": "clips",
            "has_liked": false,
            "organic_tracking_token": "invented-token",
        } } });
        Seed::read(&seed.to_string())
            .and_then(|seed| seed.liked())
            .expect("a reel's seed")
    }

    #[test]
    fn presses_while_a_like_is_in_flight_send_one_more_at_most() {
        let mut heart = Heart::new(a_reel(1), "/reels/x/".into(), Some(false));
        assert!(!heart.shows());
        let first = heart.press(true).expect("the first press goes");
        assert!(first.liked);
        assert!(heart.in_flight() && heart.shows());
        for liked in [false, true, false, true, false] {
            assert!(heart.press(liked).is_none(), "one in flight at a time");
        }
        assert!(!heart.shows(), "it shows the last press");
        let undo = heart
            .answered(&Ok(true))
            .expect("the last press differs from the answer");
        assert!(!undo.liked);
        assert!(heart.press(true).is_none() && heart.press(false).is_none());
        assert!(heart.answered(&Ok(false)).is_none(), "nothing left to send");
        assert!(!heart.in_flight());

        let like = heart.press(true).expect("a press");
        assert!(like.liked);
        assert!(heart.press(false).is_none());
        assert!(heart.answered(&Ok(false)).is_none());
        assert_eq!(heart.said(), Some(false));

        heart.press(true).expect("a press");
        assert!(heart.press(false).is_none());
        assert!(heart.press(true).is_none());
        assert!(heart.answered(&Err(IgError::RateLimited)).is_none());
        assert!(!heart.shows() && !heart.in_flight());
    }

    #[test]
    fn a_like_answered_as_unchanged_is_not_sent_again() {
        let mut heart = Heart::new(a_reel(2), "/reels/x/".into(), Some(false));
        assert!(heart.press(true).expect("a press").liked);
        assert!(heart.answered(&Ok(false)).is_none(), "not sent again");
        assert!(!heart.in_flight() && !heart.shows());
        assert!(heart.press(true).is_some(), "the person's next press goes");
        assert!(heart.answered(&Ok(true)).is_none());
        assert!(heart.shows() && !heart.in_flight());
    }

    #[test]
    fn a_press_refused_before_it_was_sent_leaves_the_heart_free_to_press_again() {
        let mut heart = Heart::new(a_reel(3), "/reels/x/".into(), Some(false));
        heart.press(true).expect("a press");
        heart.refused();
        assert!(!heart.in_flight() && !heart.shows());
        assert!(heart.press(true).is_some(), "a later press goes");
    }

    #[test]
    fn the_question_names_the_reel_by_its_code_alone() {
        assert_eq!(
            question(Verb::Like, "DAbCdEfGhIj", None),
            "Like the reel DAbCdEfGhIj on Instagram? Its author will be notified."
        );
        assert_eq!(
            question(Verb::Unlike, "DAbCdEfGhIj", None),
            "Take back your like of the reel DAbCdEfGhIj on Instagram?"
        );
        assert_eq!(
            question(
                Verb::Like,
                "DAbCdEfGhIj",
                Some(facts::Budget { left: 3, of: 10 })
            ),
            "Like the reel DAbCdEfGhIj on Instagram? Its author will be notified. Agents' \
             writes left on this account today, this one included: 3 of 10."
        );
    }

    #[cfg(feature = "testing")]
    mod on_the_fake {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::{Arc, Mutex};
        use std::time::Duration;

        use snob_core::budget::{RateBudget, RateBudgetError};
        use snob_core::{EpochMs, Pk};
        use snob_fake_ig::clips::{reel_code, reel_pk};
        use snob_fake_ig::world::{ME, World};
        use snob_ig::client::IgClient;
        use snob_ig::pace::Pacer;

        use super::super::*;

        #[derive(Default)]
        struct Kept {
            cooldown: Mutex<Option<EpochMs>>,
            charged: AtomicUsize,
            writes: AtomicUsize,
        }

        impl RateBudget for Kept {
            fn reserve(&self) -> std::result::Result<Duration, RateBudgetError> {
                self.charged.fetch_add(1, Ordering::SeqCst);
                Ok(Duration::ZERO)
            }
            fn reserve_write(&self) -> std::result::Result<Duration, RateBudgetError> {
                self.charged.fetch_add(1, Ordering::SeqCst);
                self.writes.fetch_add(1, Ordering::SeqCst);
                Ok(Duration::from_secs(15 * 60))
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

        async fn app_on(world: &World, budget: Arc<Kept>) -> (Acting, wiremock::MockServer) {
            let server = world.serve_web().await;
            let session = snob_core::session::Session::from_sessionid(
                &format!("{ME}%3Alikes%3A20"),
                "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
                 (KHTML, like Gecko) Chrome/138.0.0.0 Safari/537.36",
                snob_core::session::SessionOrigin::Paste,
            )
            .unwrap();
            let tab = snob_fake_ig::tab::TestTab::new(world, &session);
            let client = IgClient::new(session, Pacer::new(budget))
                .unwrap()
                .with_base_url(server.uri().parse().unwrap())
                .with_page(Arc::new(tab));
            let app = Acting::for_test(
                client,
                crate::store::db::Store::in_memory().unwrap(),
                crate::session::app::Viewer {
                    pk: Pk::new(ME),
                    username: Some("me".into()),
                },
            );
            (app, server)
        }

        fn link(n: usize) -> String {
            format!(
                "https://www.instagram.com/reel/{}/?igsh=c2hhcmVk",
                reel_code(n)
            )
        }

        async fn by_link(app: &mut Acting, verb: Verb, typed: &str) -> Result<Done> {
            let code = super::super::reel_code(typed).map_err(not_a_reel)?;
            write_gate(app, verb.present(), Some(&|| no_browser(verb)))?;
            let reel = reel_by_link(app, &code).await?;
            write(app, verb, reel, true).await
        }

        async fn sent(server: &wiremock::MockServer) -> usize {
            server.received_requests().await.unwrap_or_default().len()
        }

        #[tokio::test]
        async fn a_like_by_link_goes_out_in_the_for_you_shape() {
            let world = World::new();
            let (mut app, _server) = app_on(&world, Arc::default()).await;
            let done = by_link(&mut app, Verb::Like, &link(3)).await.unwrap();
            assert_eq!(done.outcome, Outcome::Liked);
            assert_eq!(done.liked, Some(true));
            assert_eq!(done.code, reel_code(3));
            assert_eq!(done.pk.get(), reel_pk(3));
            assert!(world.is_liked(reel_pk(3)));

            let done = by_link(&mut app, Verb::Unlike, &reel_code(3))
                .await
                .unwrap();
            assert_eq!(done.outcome, Outcome::Unliked);
            assert!(!world.is_liked(reel_pk(3)));

            let likes = world.likes();
            assert_eq!(likes.len(), 2, "{likes:?}");
            for (like, wanted) in likes.iter().zip([true, false]) {
                assert_eq!(like.like, wanted);
                assert!(!like.apps, "snob's own");
                assert_eq!(like.media_id, reel_pk(3).to_string());
                assert_eq!(
                    like.actor_id,
                    snob_fake_ig::world::fbid(ME),
                    "the document's actor"
                );
                assert_eq!(like.client_mutation_id, "1");
                assert_eq!(like.route.as_deref(), Some(snob_ig::graphql::CLIPS_ROUTE));
                assert!(
                    like.referrer.ends_with(&address_of(&reel_code(3))),
                    "{}",
                    like.referrer
                );
            }
            assert_eq!(likes[0].container_module.as_deref(), Some("reels_tab"));
            assert_eq!(likes[1].container_module, None);
        }

        #[tokio::test]
        async fn a_post_link_is_refused_and_nothing_is_sent() {
            let world = World::new();
            let (mut app, server) = app_on(&world, Arc::default()).await;
            let code = reel_code(3);
            for typed in [
                format!("https://www.instagram.com/p/{code}/"),
                format!("instagram.com/tv/{code}/"),
                format!("https://www.instagram.com/stories/someone/{}/", reel_pk(3)),
            ] {
                let error = by_link(&mut app, Verb::Like, &typed).await.unwrap_err();
                assert!(error.to_string().contains("not a reel"), "{error}");
            }
            assert_eq!(sent(&server).await, 0);
            assert!(world.likes().is_empty());
        }

        #[tokio::test]
        async fn an_item_that_is_not_a_reel_is_refused_before_the_like_is_armed() {
            let world = World::new();
            world.serve_as_a_post(3);
            let (mut app, _server) = app_on(&world, Arc::default()).await;
            let error = by_link(&mut app, Verb::Like, &link(3)).await.unwrap_err();
            let refused = error.downcast_ref::<ExitError>().expect("an exit error");
            assert_eq!(refused.reason(), Some("not_a_reel"), "{error}");
            assert!(world.likes().is_empty());
            assert!(!world.is_liked(reel_pk(3)));
            by_link(&mut app, Verb::Like, &link(4)).await.unwrap();
            assert!(world.is_liked(reel_pk(4)));
        }

        #[tokio::test]
        async fn a_like_waits_for_no_write_bucket() {
            let world = World::new();
            let budget = Arc::new(Kept::default());
            let (mut app, server) = app_on(&world, Arc::clone(&budget)).await;
            let code = super::super::reel_code(&link(3)).unwrap();
            let reel = reel_by_link(&app, &code).await.unwrap();
            let charged = budget.charged.load(Ordering::SeqCst);
            assert!(charged > 0, "the reel's page is paid");
            let before = sent(&server).await;
            let done = write(&mut app, Verb::Like, reel, true).await.unwrap();
            assert_eq!(done.outcome, Outcome::Liked);
            assert_eq!(budget.writes.load(Ordering::SeqCst), 0, "no write bucket");
            assert_eq!(
                budget.charged.load(Ordering::SeqCst),
                charged,
                "nothing charged"
            );
            assert!(sent(&server).await > before, "the like went");
        }

        #[tokio::test]
        async fn a_like_in_flight_is_not_abandoned_when_the_screen_is_left() {
            let world = World::new();
            let (app, _server) = app_on(&world, Arc::default()).await;
            let read = reel_by_link(&app, &reel_code(3)).await.unwrap();
            let mut heart = Heart::new(read.reel, address_of(&read.code), read.has_liked);
            let press = heart.press(true).expect("a press");
            world.hold_likes(Some(Duration::from_millis(300)));
            let answer = send(&app, press).await.unwrap();
            drop((heart, answer, app));
            for _ in 0..100 {
                if world.is_liked(reel_pk(3)) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
            assert!(world.is_liked(reel_pk(3)), "the like went all the same");
            assert_eq!(world.likes().len(), 1);
        }

        #[tokio::test]
        async fn a_push_back_on_a_like_starts_the_cooldown_and_it_is_not_sent_again() {
            let world = World::new();
            let budget = Arc::new(Kept::default());
            let (mut app, server) = app_on(&world, Arc::clone(&budget)).await;
            world.push_back_on_likes(true);
            let error = by_link(&mut app, Verb::Like, &link(3)).await.unwrap_err();
            assert!(budget.cooldown.lock().unwrap().is_some(), "{error}");
            assert_eq!(world.likes().len(), 1, "sent once");
            let before = sent(&server).await;
            assert!(by_link(&mut app, Verb::Like, &link(4)).await.is_err());
            assert_eq!(sent(&server).await, before, "nothing more sent");
            assert_eq!(world.likes().len(), 1);
        }

        #[tokio::test]
        async fn a_like_pressed_in_a_cooldown_is_refused() {
            let world = World::new();
            let budget = Arc::new(Kept::default());
            let (mut app, server) = app_on(&world, Arc::clone(&budget)).await;
            let read = reel_by_link(&app, &reel_code(3)).await.unwrap();
            let mut heart = Heart::new(read.reel, address_of(&read.code), read.has_liked);
            budget.start_cooldown("elsewhere", Duration::ZERO).unwrap();
            let before = sent(&server).await;

            let press = heart.press(true).expect("a press");
            assert!(send(&app, press).await.is_err());
            heart.refused();
            assert!(!heart.shows(), "it shows what Instagram last said");
            assert!(by_link(&mut app, Verb::Like, &link(3)).await.is_err());

            assert_eq!(sent(&server).await, before);
            assert!(world.likes().is_empty());
        }
    }
}

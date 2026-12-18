//! Reels feed asks, pagination, navigation, info, and reel address parsing.

use serde::{Deserialize, Serialize};

use crate::allowlist;
use crate::model::clips::{Cursor, ServedReel};
use crate::shortcode::{MediaPk, Shortcode};

use super::vars::flags_of;
use super::{Ask, ReelsAsk};

/// The key of the reels feed's next page that names the reels shown since
/// the page before: **its one spelling**, which every other file names
/// through this constant (`crates/snob-core/tests/no_seen.rs`, `OPENINGS`).
pub const SEEN_REELS: &str = "seen_reels";

/// A served reel's info read again. Made only by [`reel_info`], from a
/// [`ServedReel`], so the person's pace never reads any other post's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReelInfo {
    pk: MediaPk,
}

impl ReelInfo {
    pub fn pk(&self) -> MediaPk {
        self.pk
    }
}

/// A next page of the feed: after the cursor the last page handed out, with
/// the reels shown since that page. Made only by [`clips_page`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NextPage {
    after: String,
    shown: Vec<MediaPk>,
}

impl NextPage {
    pub fn after(&self) -> &str {
        &self.after
    }

    /// In the order they were made current.
    pub fn shown(&self) -> &[MediaPk] {
        &self.shown
    }

    /// The variables as the app sends them (5 of 5 pages of 2026-11-22):
    /// `after`, `before`, `data` with the list of reels shown as a compact
    /// JSON string, `first` 10, `last`, and the three flags.
    pub fn variables(&self) -> String {
        let shown: Vec<serde_json::Value> = self
            .shown
            .iter()
            .map(|pk| serde_json::json!({ "id": pk.to_string() }))
            .collect();
        let list = serde_json::Value::from(shown).to_string();
        format!(
            r#"{{"after":{},"before":null,"data":{{"container_module":{},{}:{}}},"first":10,"last":null,{}}}"#,
            serde_json::Value::from(self.after.as_str()),
            serde_json::Value::from(allowlist::CLIPS_MODULE),
            serde_json::Value::from(SEEN_REELS),
            serde_json::Value::from(list),
            clips_flags(),
        )
    }
}

/// The feed's first page: two reels, as every entry recorded asked them.
pub fn clips_home() -> Ask {
    Ask::Reels(ReelsAsk::Home)
}

/// The container's variables, exactly as recorded (2026-11-21, 2026-11-22).
pub fn clips_home_variables() -> String {
    format!(
        r#"{{"data":{{"container_module":{}}},"first":2,"useChannelsPagination":false,{}}}"#,
        serde_json::Value::from(allowlist::CLIPS_MODULE),
        clips_flags(),
    )
}

fn clips_flags() -> String {
    flags_of(&allowlist::CLIPS_FLAGS)
}

/// The feed's page after `after`, naming `shown`, the reels made current
/// since the last page in that order, **a reel named twice kept once, at its
/// first**. The one builder of that list: `shown` can only be reels a clips
/// answer served ([`ServedReel`]).
pub fn clips_page(after: &Cursor, shown: &[&ServedReel]) -> Ask {
    let mut pks: Vec<MediaPk> = Vec::with_capacity(shown.len());
    for reel in shown {
        if !pks.contains(&reel.pk()) {
            pks.push(reel.pk());
        }
    }
    Ask::Reels(ReelsAsk::Page(NextPage {
        after: after.as_str().to_string(),
        shown: pks,
    }))
}

/// The app's router moving to `/reels/`, which the web sends between the
/// container and the first reel's address (4 of 4 entries recorded).
pub fn reels_navigation() -> Ask {
    Ask::Reels(ReelsAsk::Navigation)
}

/// `reel`'s info, the REST read a post's is, from the reels tab.
pub fn reel_info(reel: &ServedReel) -> Ask {
    Ask::Reels(ReelsAsk::Info(ReelInfo { pk: reel.pk() }))
}

/// Whether `path` is `/reels/<code>/`, the address of a reel made current in
/// the feed.
pub fn reels_address(path: &str) -> bool {
    path.strip_prefix(allowlist::REELS)
        .and_then(|rest| rest.strip_suffix('/'))
        .is_some_and(|code| {
            !code.contains('/') && Shortcode::parse(code).is_ok_and(|parsed| parsed.code() == code)
        })
}

#[cfg(test)]
mod tests {
    use super::super::FEED_ROUTE;
    use super::super::fixtures::{app, page};
    use super::super::test_support::{
        BY_PK, ORIGIN, PROFILE, VIEWER, call, field_of, query, reels_call, served, variables_of,
    };
    use super::super::{Seen, Unbuilt, build_call};
    use super::*;
    use crate::allowlist::{Operation, Rediscovered};
    use crate::client::page::{Method, Tab};
    use crate::graphql::{self, CLIPS_ROUTE, Mutation, PROFILE_ROUTE};

    /// A reel served with an invented tracking token, as a like names it.
    fn liked_reel() -> crate::model::clips::LikedReel {
        crate::model::clips::Connection::read(concat!(
            r#"{"data":{"xdt_api__v1__clips__home__connection_v2":{"edges":["#,
            r#"{"node":{"media":{"pk":"3100000000000000011","code":"DAbCdEfGhIj","product_type":"clips","organic_tracking_token":"invented-token"}}}"#,
            r#"],"page_info":{"end_cursor":"c","has_next_page":true}}}}"#
        ))
        .unwrap()
        .items[0]
        .liked()
        .unwrap()
    }

    /// The like's ask, as `IgClient::like_from_the_page` makes it.
    fn like_ask(mutation: Mutation) -> Ask {
        let reel = liked_reel();
        Ask::Write {
            mutation,
            variables: graphql::variables(mutation, graphql::Target::Reel(&reel)).unwrap(),
            doc_id: mutation.seed_doc_id().into(),
            route: mutation.route().into(),
        }
    }

    /// A like and its undo go out from the reel's address under the reels
    /// feed's route, as the web's "for you" sends them: the page's actor,
    /// the document's count of mutations from 1, the like alone naming its
    /// container, and the reels tab's alone.
    #[test]
    fn a_like_is_built_as_the_web_sends_it() {
        let (page, mut app) = (page(), app());
        let from = "/reels/DAbCdEfGhIj/";
        let mut built = Vec::new();
        for mutation in [Mutation::LikeReel, Mutation::UnlikeReel] {
            let call = reels_call(like_ask(mutation), from);
            assert_eq!(call.ask.tab(), Tab::Reels);
            assert_eq!(
                call.ask.liked(),
                Some(MediaPk::new(3_100_000_000_000_000_011))
            );
            let request = build_call(&call, &page, &mut app, VIEWER, &Seen::default()).unwrap();
            assert_eq!(
                field_of(&request, "fb_api_req_friendly_name").as_deref(),
                Some(mutation.friendly_name())
            );
            assert_eq!(
                field_of(&request, "doc_id").as_deref(),
                Some(mutation.seed_doc_id())
            );
            assert_eq!(field_of(&request, "__crn").as_deref(), Some(CLIPS_ROUTE));
            assert_eq!(
                field_of(&request, "av").as_deref(),
                Some("17841400000000001")
            );
            assert_eq!(request.referrer, format!("{ORIGIN}{from}"));
            let found = Rediscovered::default();
            assert_eq!(allowlist::refused_from(Tab::Reels, &request, &found), None);
            assert!(allowlist::refused_from(Tab::Account, &request, &found).is_some());
            built.push(variables_of(&request));
        }
        assert_eq!(
            built,
            [
                r#"{"input":{"actor_id":"17841400000000001","client_mutation_id":"1","container_module":"reels_tab","media_id":"3100000000000000011","tracking_token":"invented-token"}}"#,
                r#"{"input":{"actor_id":"17841400000000001","client_mutation_id":"2","media_id":"3100000000000000011","tracking_token":"invented-token"}}"#,
            ]
        );
        // Another document counts from 1 again.
        let mut fresh = super::super::fixtures::app();
        let again = build_call(
            &reels_call(like_ask(Mutation::LikeReel), from),
            &page,
            &mut fresh,
            VIEWER,
            &Seen::default(),
        )
        .unwrap();
        assert!(variables_of(&again).contains(r#""client_mutation_id":"1""#));
    }

    /// A like is asked in its asked half's form under its own route alone:
    /// a half naming an actor, another key, the unlike's half for a like or
    /// a follow's route is refused where the intent is checked, nothing
    /// built and no count taken.
    #[test]
    fn a_like_asked_otherwise_is_refused_before_it_is_built() {
        let (page, mut app) = (page(), app());
        let half = |mutation| match like_ask(mutation) {
            Ask::Write { variables, .. } => variables,
            _ => unreachable!(),
        };
        let asked = |mutation, variables: String, route: &str| Ask::Write {
            mutation,
            variables,
            doc_id: Mutation::LikeReel.seed_doc_id().into(),
            route: route.into(),
        };
        let whole =
            graphql::with_the_actor(Mutation::LikeReel, &half(Mutation::LikeReel), "1", 1).unwrap();
        for refused in [
            asked(Mutation::LikeReel, whole, CLIPS_ROUTE),
            asked(Mutation::LikeReel, half(Mutation::UnlikeReel), CLIPS_ROUTE),
            asked(Mutation::UnlikeReel, half(Mutation::LikeReel), CLIPS_ROUTE),
            asked(Mutation::LikeReel, half(Mutation::LikeReel), PROFILE_ROUTE),
            asked(
                Mutation::LikeReel,
                half(Mutation::LikeReel).replace(r#""media_id""#, r#""extra":"1","media_id""#),
                CLIPS_ROUTE,
            ),
            asked(
                Mutation::LikeReel,
                r#"{"target_user_id":"7"}"#.into(),
                CLIPS_ROUTE,
            ),
        ] {
            assert!(allowlist::refused_ask(&refused).is_some(), "{refused:?}");
            let call = reels_call(refused, "/reels/DAbCdEfGhIj/");
            assert!(build_call(&call, &page, &mut app, VIEWER, &Seen::default()).is_err());
        }
        assert_eq!(app.mutations_count(), 0, "no count taken");
    }

    /// The feed's container goes out from the page being left with the
    /// recorded variables; a page from the reel current, under the feed's
    /// route; the navigation to `/reels/` from `/reels/`.
    #[test]
    fn the_feeds_calls_are_built_as_the_app_sends_them() {
        let (page, mut app) = (page(), app());
        let home = build_call(
            &reels_call(clips_home(), "/"),
            &page,
            &mut app,
            VIEWER,
            &Seen::default(),
        )
        .unwrap();
        assert_eq!(
            field_of(&home, "fb_api_req_friendly_name").as_deref(),
            Some("PolarisClipsTabDesktopContainerQuery")
        );
        assert_eq!(
            field_of(&home, "doc_id").as_deref(),
            Some("29389886087287073")
        );
        assert_eq!(field_of(&home, "__crn").as_deref(), Some(FEED_ROUTE));
        assert_eq!(home.referrer, "https://www.instagram.com/");
        assert_eq!(
            variables_of(&home),
            concat!(
                r#"{"data":{"container_module":"clips_tab_desktop_page"},"first":2,"useChannelsPagination":false,"#,
                r#""__relay_internal__pv__PolarisReelsRecoDebugOverlayEnabledrelayprovider":false,"#,
                r#""__relay_internal__pv__PolarisThreadsStyleCommentsEnabledrelayprovider":false,"#,
                r#""__relay_internal__pv__PolarisShortDramaEnabledrelayprovider":true}"#
            )
        );

        let feed = served();
        let first = feed.items[0].served();
        let second = feed.items[1].served();
        let cursor = feed.end_cursor.as_ref().unwrap();
        let next = build_call(
            &reels_call(
                clips_page(cursor, &[first, second, first]),
                "/reels/DAbCdEfGhIk/",
            ),
            &page,
            &mut app,
            VIEWER,
            &Seen::default(),
        )
        .unwrap();
        assert_eq!(
            field_of(&next, "doc_id").as_deref(),
            Some("40197976026515010")
        );
        assert_eq!(field_of(&next, "__crn").as_deref(), Some(CLIPS_ROUTE));
        assert_eq!(
            next.referrer,
            "https://www.instagram.com/reels/DAbCdEfGhIk/"
        );
        let list = serde_json::Value::from(SEEN_REELS);
        assert_eq!(
            variables_of(&next),
            format!(
                concat!(
                    r#"{{"after":"QVFI+invented==","before":null,"data":{{"container_module":"clips_tab_desktop_page","#,
                    r#"{}:"[{{\"id\":\"3100000000000000011\"}},{{\"id\":\"3100000000000000012\"}}]"}},"#,
                    r#""first":10,"last":null,"#,
                    r#""__relay_internal__pv__PolarisReelsRecoDebugOverlayEnabledrelayprovider":false,"#,
                    r#""__relay_internal__pv__PolarisThreadsStyleCommentsEnabledrelayprovider":false,"#,
                    r#""__relay_internal__pv__PolarisShortDramaEnabledrelayprovider":true}}"#
                ),
                list
            ),
            "the cursor as it came, each reel once, at its first"
        );

        let navigation = build_call(
            &reels_call(reels_navigation(), "/"),
            &page,
            &mut app,
            VIEWER,
            &Seen::default(),
        )
        .unwrap();
        assert_eq!(navigation.url, "https://www.instagram.com/ajax/navigation/");
        assert_eq!(
            field_of(&navigation, "route_url").as_deref(),
            Some("/reels/")
        );
        assert_eq!(field_of(&navigation, "__crn").as_deref(), Some(CLIPS_ROUTE));
        assert_eq!(navigation.referrer, "https://www.instagram.com/reels/");

        let info = build_call(
            &reels_call(reel_info(first), "/reels/DAbCdEfGhIj/"),
            &page,
            &mut app,
            VIEWER,
            &Seen::default(),
        )
        .unwrap();
        assert_eq!(
            info.url,
            "https://www.instagram.com/api/v1/media/3100000000000000011/info/"
        );
        assert_eq!(info.method, Method::Get);
    }

    /// The feed's calls are the reels tab's: what the account's tab would
    /// send of them is refused, and a query of them is never built.
    #[test]
    fn the_feeds_calls_are_the_reels_tabs_alone() {
        use crate::allowlist::{refused, refused_from};

        let (page, mut app) = (page(), app());
        let feed = served();
        let cursor = feed.end_cursor.as_ref().unwrap();
        for (ask, referrer) in [
            (clips_home(), "/"),
            (
                clips_page(cursor, &[feed.items[0].served()]),
                "/reels/DAbCdEfGhIj/",
            ),
            (reels_navigation(), "/"),
        ] {
            assert_eq!(ask.tab(), Tab::Reels);
            let request = build_call(
                &reels_call(ask, referrer),
                &page,
                &mut app,
                VIEWER,
                &Seen::default(),
            )
            .unwrap();
            assert_eq!(
                refused_from(Tab::Reels, &request, &Rediscovered::default()),
                None
            );
            assert!(refused(&request).is_some(), "{}", request.url);
        }
        for operation in [
            Operation::ClipsHome,
            Operation::ClipsHomePage,
            Operation::ClipsSeedMedia,
        ] {
            let built = build_call(
                &call(query(operation, &clips_home_variables())),
                &page,
                &mut app,
                VIEWER,
                &Seen::default(),
            );
            assert!(
                matches!(built, Err(Unbuilt::NotAllowed(_))),
                "{operation:?}"
            );
        }
        assert_eq!(query(PROFILE, BY_PK).tab(), Tab::Account);
    }

    /// A page that names no reel, or one cut past what a page may name, is
    /// not built: the allowlist holds the list to its recorded form.
    #[test]
    fn a_page_naming_no_reel_is_not_built() {
        let (page, mut app) = (page(), app());
        let feed = served();
        let cursor = feed.end_cursor.as_ref().unwrap();
        let built = build_call(
            &reels_call(clips_page(cursor, &[]), "/reels/DAbCdEfGhIj/"),
            &page,
            &mut app,
            VIEWER,
            &Seen::default(),
        );
        assert!(matches!(built, Err(Unbuilt::NotAllowed(_))), "{built:?}");
    }
}

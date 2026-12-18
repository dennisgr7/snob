//! What a command may ask the browser tab for (`Ask` and `ReelsAsk`).

use serde::{Deserialize, Serialize};
use snob_core::Pk;

use crate::allowlist::{Operation, Rest};
use crate::client::page::Tab;
use crate::graphql::Mutation;
use crate::shortcode::MediaPk;

use super::comments::CommentsAsk;
use super::looked::{StoryPlayed, StorySeen};
use super::play::{Played, UNIFIED_CVC};
use super::reels::{NextPage, ReelInfo, reels_address};
use super::{BULK_ROUTE_DEFINITIONS, NAVIGATION, SHOW_MANY};

/// What a command may ask the tab for: a member of [`crate::allowlist`], never
/// a request. The process holding the browser builds the request from the
/// page's values right before sending it ([`super::build_call`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ask {
    /// Who the tab's document was served to. Nothing is sent.
    Viewer,
    /// The reels the story gallery opens over, of the home document's
    /// stories tray (`model::web::tray_ids`). Nothing is sent.
    Tray,
    /// What the tab's document preloads of the home page: its stories tray,
    /// its feed's first page, both or neither, as asked (`model::home`), as
    /// text, with the path the tab is at and when its document was loaded.
    /// Nothing is sent.
    Home { tray: bool, feed: bool },
    /// The pk behind a name: the route definitions, or the profile document
    /// when the app has made no route call to copy.
    Pk { name: String },
    /// The tab loads `path`, the home page or a profile, or from the reels
    /// tab a reel's own document (`/reels/<code>/`). The answer carries the
    /// document's bundles, never its HTML: the first half of a write; a
    /// reel's, the reel it preloads too ([`super::Told::Reel`]).
    Document { path: String },
    /// A read of the registry's. A write here is refused.
    Query {
        operation: Operation,
        variables: String,
    },
    Rest {
        read: Rest,
        query: Vec<(String, String)>,
    },
    /// The app's router moving to `route`, a [`crate::allowlist::list_route`].
    /// The tab itself does not move.
    Navigation { route: String },
    /// `friendships/show_many` for the accounts a list page just listed. A read.
    Statuses { pks: Vec<Pk> },
    /// One of the writes, under the `doc_id` found for it: a follow or
    /// an unfollow right after the [`Ask::Document`] of the profile it is
    /// made from; a reel's like or its undo from the reels tab, at the reel's
    /// address, on the document that served it (a reel's document, or the
    /// feed's); a post's like, its save, its repost or their undoing from the
    /// home tab,
    /// on `/`, naming a post the home feed served there.
    Write {
        mutation: Mutation,
        variables: String,
        doc_id: String,
        route: String,
    },
    /// A file from the CDN, fetched by the tab; the answer carries it as
    /// base64 ([`super::Told::Asset`]). Never a video.
    Asset { url: String },
    /// A call of the desktop app's Reels section, asked of the reels tab
    /// alone ([`Tab::Reels`]) and paid as the person's pace
    /// (`Pacer::clear_for_the_person`).
    Reels(ReelsAsk),
    /// The play report of a reel the desktop app's Reels viewer started
    /// playing ([`super::played`]): from the reels tab alone, armed as a write is,
    /// and paid as the person's pace.
    Played(Played),
    /// A story of Home's tray seen, with Incognito off ([`super::story_seen`]):
    /// from the home tab alone, at the story's own address, armed as a
    /// write is, and paid as the person's pace.
    StorySeen(StorySeen),
    /// A story video's play report, as [`Ask::StorySeen`] is sent
    /// ([`super::story_played`]).
    StoryPlayed(StoryPlayed),
    /// A profile's document, `/<name>/`, as it is served to nobody signed
    /// in: loaded in a tab of its own, in a browser context with no cookies
    /// and no scripts, closed once read. Answered with the pk the document
    /// names, if any ([`super::Told::Pk`]); sends nothing else.
    SignedOut { name: String },
}

/// The Reels section's calls (`crate::client::page::Tab::Reels`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReelsAsk {
    /// The feed's first page, two reels ([`super::clips_home`]), from the page being
    /// left as the section is entered.
    Home,
    /// A next page ([`super::clips_page`]).
    Page(NextPage),
    /// The app's router moving to `/reels/` on the way in
    /// ([`super::reels_navigation`]).
    Navigation,
    /// A reel's info again, for addresses that are about to lapse
    /// ([`super::reel_info`]).
    Info(ReelInfo),
    /// One of a reel's comment calls, as its comments are read
    /// ([`super::reel_comments_header`], [`super::reel_comments`],
    /// [`super::reel_comments_after`], [`super::reel_replies`]).
    Comments(CommentsAsk),
}

impl Ask {
    /// The path the ask's answer is read as having come from.
    pub fn endpoint(&self) -> String {
        match self {
            Self::Viewer | Self::Tray | Self::Home { .. } => "/".into(),
            Self::Pk { .. } => BULK_ROUTE_DEFINITIONS.into(),
            Self::Document { path } => path.clone(),
            Self::Query { operation, .. } => operation.path().into(),
            Self::Rest { read, .. } => read.path(),
            Self::Navigation { .. } => NAVIGATION.into(),
            Self::Statuses { .. } => SHOW_MANY.into(),
            Self::Write { mutation, .. } => Operation::of_write(*mutation).path().into(),
            Self::Asset { url } => url.clone(),
            Self::Reels(ReelsAsk::Home) => Operation::ClipsHome.path().into(),
            Self::Reels(ReelsAsk::Page(_)) => Operation::ClipsHomePage.path().into(),
            Self::Reels(ReelsAsk::Navigation) => NAVIGATION.into(),
            Self::Reels(ReelsAsk::Info(info)) => Rest::MediaInfo(info.pk()).path(),
            Self::Reels(ReelsAsk::Comments(comments)) => comments.operation().path().into(),
            Self::Played(_) | Self::StoryPlayed(_) => UNIFIED_CVC.into(),
            Self::StorySeen(_) => Operation::StorySeen.path().into(),
            Self::SignedOut { name } => format!("/{name}/"),
        }
    }

    /// Whether it changes something at Instagram: **one handed to a browser is
    /// sent whoever stops waiting for its answer**, where a read given up is
    /// not.
    pub fn writes(&self) -> bool {
        matches!(self, Self::Write { .. } | Self::StorySeen(_))
    }

    /// Which tab asks it: the Reels section's calls, a reel's like and its
    /// undo, and a reel's document the reels tab; who the document was
    /// served to, what the home document preloads, the home document
    /// itself, the feed's next page, a post's writes, a story's like and its
    /// undo and the story gallery over the home tray the home tab; everything else the account's. **Who the document
    /// was served to is read off whichever tab holds one** (the browser's
    /// owner decides): the home tab only when neither does.
    pub fn tab(&self) -> Tab {
        match self {
            Self::Reels(_) | Self::Played(_) => Tab::Reels,
            Self::Write { mutation, .. } if mutation.of_a_reel() => Tab::Reels,
            Self::Write { mutation, .. } if mutation.of_a_post() => Tab::Home,
            Self::Write { mutation, .. } if mutation.of_a_story() => Tab::Home,
            Self::StorySeen(_) | Self::StoryPlayed(_) => Tab::Home,
            Self::Document { path } if reels_address(path) => Tab::Reels,
            Self::Viewer | Self::Tray | Self::Home { .. } => Tab::Home,
            Self::Document { path } if path == "/" => Tab::Home,
            Self::Query { operation, .. } if operation.of_home() => Tab::Home,
            _ => Tab::Account,
        }
    }

    /// The post a post's write names, from its asked half; `None` for any
    /// other ask.
    pub fn posted_to(&self) -> Option<MediaPk> {
        let Self::Write {
            mutation,
            variables,
            ..
        } = self
        else {
            return None;
        };
        if !mutation.of_a_post() {
            return None;
        }
        let variables: serde_json::Value = serde_json::from_str(variables).ok()?;
        let id = variables.get("input")?.get("media_id")?.as_str()?;
        id.parse().ok().map(MediaPk::new)
    }

    /// The story a story's like or its undo names, from its asked half;
    /// `None` for any other ask.
    pub fn story_liked(&self) -> Option<MediaPk> {
        let Self::Write {
            mutation,
            variables,
            ..
        } = self
        else {
            return None;
        };
        if !mutation.of_a_story() {
            return None;
        }
        let variables: serde_json::Value = serde_json::from_str(variables).ok()?;
        let id = variables.get("input")?.get("media_id")?.as_str()?;
        id.parse().ok().map(MediaPk::new)
    }

    /// The reel a like or its undo names, from its asked half; `None` for
    /// any other ask.
    pub fn liked(&self) -> Option<MediaPk> {
        let Self::Write {
            mutation,
            variables,
            ..
        } = self
        else {
            return None;
        };
        if !mutation.of_a_reel() {
            return None;
        }
        let variables: serde_json::Value = serde_json::from_str(variables).ok()?;
        let id = variables.get("input")?.get("media_id")?.as_str()?;
        id.parse().ok().map(MediaPk::new)
    }
}

#[cfg(test)]
mod tests {
    use super::super::fixtures::{app, page};
    use super::super::test_support::{BY_PK, PROFILE, VIEWER, call, context, query, write};
    use super::super::{Missing, Seen, Told, Unbuilt, build_call, made_from};
    use super::*;
    use crate::client::page::PageResponse;
    use crate::model::web::RouteAnswer;

    /// The gaps only the app's calls fill are the ones worth waiting for;
    /// the document's own values are there or never will be.
    #[test]
    fn only_the_apps_calls_are_waited_on() {
        for waits in [
            Missing::RELAY_CALL,
            Missing::ROUTE_CALL,
            Missing::WEB_SESSION,
            Missing::RELAY_TOKEN_SENT,
        ] {
            assert!(waits.waits_on_the_app(), "{waits}");
        }
        for now in [
            "the viewer",
            "SiteData",
            "LSD",
            "the Relay token",
            "the Bloks version",
        ] {
            assert!(!Missing(now).waits_on_the_app(), "{now}");
        }
    }

    /// Every ask that sends something, sent from the page as it was asked:
    /// on the origin, from the referrer, and past the allowlist.
    #[test]
    fn every_ask_that_sends_builds_a_request_the_allowlist_lets_out() {
        use crate::allowlist::refused;

        let pk = Pk::new(2_345_678_901);
        let asks = [
            query(PROFILE, BY_PK),
            query(Operation::HoverCard, r#"{"userID":"2345678901"}"#),
            query(Operation::ReelGallery, BY_PK),
            Ask::Rest {
                read: Rest::Followers(pk),
                query: vec![
                    ("count".into(), "12".into()),
                    ("search_surface".into(), "follow_list_page".into()),
                ],
            },
            Ask::Rest {
                read: Rest::MutualFollowers(pk),
                query: vec![("page_size".into(), "12".into())],
            },
            Ask::Pk {
                name: "someone".into(),
            },
            write(Mutation::Follow),
            write(Mutation::Unfollow),
        ];
        let (page, mut app) = (page(), app());
        for ask in asks {
            let endpoint = ask.endpoint();
            let request =
                build_call(&call(ask), &page, &mut app, VIEWER, &Seen::default()).unwrap();
            assert_eq!(refused(&request), None, "{endpoint}");
            let url = url::Url::parse(&request.url).unwrap();
            assert_eq!(url.path(), endpoint);
            assert_eq!(request.referrer, "https://www.instagram.com/someone/");
            assert!(!request.navigate);
        }
    }

    #[test]
    fn a_name_is_asked_as_its_route() {
        let (page, mut app) = (page(), app());
        let ask = Ask::Pk {
            name: "some.one_else".into(),
        };
        let request = build_call(&call(ask), &page, &mut app, VIEWER, &Seen::default()).unwrap();
        assert_eq!(
            request.url,
            "https://www.instagram.com/ajax/bulk-route-definitions/"
        );
        let body = request.body.unwrap();
        assert!(
            body.starts_with("route_urls%5B0%5D=%2Fsome.one_else%2F&routing_namespace="),
            "{body}"
        );
    }

    /// A write goes out under the number found for it, on the route it is
    /// made from.
    #[test]
    fn a_write_carries_its_doc_id_and_route() {
        let (page, mut app) = (page(), app());
        let request = build_call(
            &call(write(Mutation::Follow)),
            &page,
            &mut app,
            VIEWER,
            &Seen::default(),
        )
        .unwrap();
        let form: Vec<(String, String)> =
            url::form_urlencoded::parse(request.body.unwrap().as_bytes())
                .into_owned()
                .collect();
        let field = |name: &str| {
            form.iter()
                .find(|(n, _)| n == name)
                .map(|(_, v)| v.as_str())
        };
        assert_eq!(form.len(), 29);
        assert_eq!(field("doc_id"), Some("1000000000000003"));
        assert_eq!(
            field("__crn"),
            Some("comet.igweb.PolarisProfilePostsTabRoute")
        );
        assert_eq!(
            field("fb_api_req_friendly_name"),
            Some("usePolarisFollowMutation")
        );
        assert_eq!(
            field("variables"),
            Some(r#"{"target_user_id":"2345678901"}"#)
        );
        assert_eq!(request.url, "https://www.instagram.com/api/graphql");
    }

    /// A write named as a query is refused where the intent is checked, and
    /// where it is built, whichever is reached: nothing builds it without
    /// the other.
    #[test]
    fn a_query_of_a_write_is_never_built() {
        for mutation in Mutation::ALL {
            let operation = Operation::of_write(mutation);
            let ask = query(operation, BY_PK);
            let (page, mut app) = (page(), app());
            let refused = build_call(
                &call(ask.clone()),
                &page,
                &mut app,
                VIEWER,
                &Seen::default(),
            );
            assert_eq!(
                refused.unwrap_err(),
                Unbuilt::NotAllowed("POST /api/graphql".into())
            );
            let before = app.next_req_count();
            let built = context(&page, &mut app).build(&ask, "/someone/", &Seen::default());
            assert_eq!(
                built.unwrap_err(),
                Unbuilt::NotAllowed("POST /api/graphql".into())
            );
            assert_eq!(app.next_req_count(), before, "no number taken");
        }
    }

    /// What the tab answers itself is never a request.
    #[test]
    fn the_asks_the_tab_answers_are_not_built() {
        for ask in [
            Ask::Viewer,
            Ask::Tray,
            Ask::Home {
                tray: true,
                feed: true,
            },
            Ask::Document {
                path: "/someone/".into(),
            },
            Ask::Asset {
                url: "https://scontent.cdninstagram.com/v/a.jpg".into(),
            },
        ] {
            let (page, mut app) = (page(), app());
            let built = build_call(
                &call(ask.clone()),
                &page,
                &mut app,
                VIEWER,
                &Seen::default(),
            );
            assert!(matches!(built, Err(Unbuilt::NotAllowed(_))), "{ask:?}");
            let built = context(&page, &mut app).build(&ask, "/", &Seen::default());
            assert!(matches!(built, Err(Unbuilt::NotAllowed(_))), "{ask:?}");
        }
    }

    /// The story viewers' reads keep the page they were asked from, wherever
    /// the tab is: the app sends the gallery from the home page and the
    /// standalone reel from the profile whose ring was clicked. A profile's
    /// own query is made from where the tab is.
    #[test]
    fn the_story_viewers_reads_keep_the_page_they_were_asked_from() {
        let mut gallery = call(query(Operation::ReelGallery, BY_PK));
        gallery.referrer = "/".into();
        assert_eq!(made_from(&gallery, "/someone/").referrer, "/");
        let standalone = call(query(Operation::ReelStandalone, BY_PK));
        assert_eq!(made_from(&standalone, "/").referrer, "/someone/");
        let profile = call(query(PROFILE, BY_PK));
        assert_eq!(made_from(&profile, "/").referrer, "/");
    }

    /// A document signed out, or served to another account, sends nothing
    /// as this one; one whose viewer was not read waits on nothing.
    #[test]
    fn a_page_not_logged_in_as_the_account_builds_nothing() {
        let ask = query(Operation::HoverCard, BY_PK);
        let mut signed_out = page();
        signed_out.viewer = None;
        signed_out.signed_out = true;
        let mut app = app();
        let before = app.next_req_count();
        assert_eq!(
            build_call(
                &call(ask.clone()),
                &signed_out,
                &mut app,
                VIEWER,
                &Seen::default()
            )
            .unwrap_err(),
            Unbuilt::LoggedOut
        );
        assert_eq!(
            build_call(
                &call(ask.clone()),
                &page(),
                &mut app,
                Pk::new(43),
                &Seen::default()
            )
            .unwrap_err(),
            Unbuilt::LoggedOut
        );
        let mut unread = page();
        unread.viewer = None;
        let missing =
            build_call(&call(ask), &unread, &mut app, VIEWER, &Seen::default()).unwrap_err();
        assert_eq!(missing, Unbuilt::Missing(Missing("the viewer")));
        assert!(!Missing("the viewer").waits_on_the_app());
        assert_eq!(app.next_req_count(), before);
    }

    /// What the owner's socket carries reads back as it was written.
    #[test]
    fn asks_and_answers_read_back_as_written() {
        let pk = Pk::new(2_345_678_901);
        for ask in [
            Ask::Viewer,
            Ask::Tray,
            Ask::Home {
                tray: true,
                feed: true,
            },
            Ask::Pk {
                name: "someone".into(),
            },
            Ask::Document {
                path: "/someone/".into(),
            },
            Ask::Asset {
                url: "https://scontent.cdninstagram.com/v/a.jpg".into(),
            },
            query(Operation::HighlightsTray, BY_PK),
            Ask::Rest {
                read: Rest::Following(pk),
                query: vec![("count".into(), "12".into())],
            },
            write(Mutation::Unfollow),
        ] {
            let call = call(ask);
            let json = serde_json::to_string(&call).unwrap();
            assert_eq!(
                serde_json::from_str::<super::super::Call>(&json).unwrap(),
                call
            );
        }

        let answer = PageResponse {
            status: 200,
            body: "{}".into(),
            ..PageResponse::default()
        };
        let told = [
            Told::Answer(answer.clone()),
            Told::Viewer(page().viewer.unwrap()),
            Told::Tray(Some(vec!["1".into(), "2".into()])),
            Told::Tray(None),
            Told::Pk {
                answer: answer.clone(),
                pk: RouteAnswer::Pk(pk),
            },
            Told::Pk {
                answer: answer.clone(),
                pk: RouteAnswer::NoProfile,
            },
            Told::Document {
                answer: answer.clone(),
                bundles: vec!["https://static.cdninstagram.com/rsrc.php/a.js".into()],
            },
            Told::Asset(answer),
        ];
        for told in told {
            let json = serde_json::to_string(&told).unwrap();
            let back: Told = serde_json::from_str(&json).unwrap();
            assert_eq!(serde_json::to_string(&back).unwrap(), json);
        }
    }

    /// Both are asked by intent, and an intent the tab cannot fill sends
    /// nothing: the token comes from what the app sent, through [`Seen`].
    #[test]
    fn the_list_asks_are_built_from_the_intent() {
        let (page, mut app) = (page(), app());
        let navigation = Ask::Navigation {
            route: "/someone/".into(),
        };
        let request =
            build_call(&call(navigation), &page, &mut app, VIEWER, &Seen::default()).unwrap();
        assert_eq!(request.url, "https://www.instagram.com/ajax/navigation/");
        assert_eq!(request.referrer, "https://www.instagram.com/someone/");

        let statuses = Ask::Statuses {
            pks: vec![Pk::new(7)],
        };
        let unbuilt = build_call(
            &call(statuses.clone()),
            &page,
            &mut app,
            VIEWER,
            &Seen::default(),
        );
        assert_eq!(
            unbuilt.unwrap_err(),
            Unbuilt::Missing(Missing::REST_TOKEN_SENT)
        );
        let seen = Seen {
            rest_token: Some("rest:token"),
            ..Seen::default()
        };
        let request = build_call(&call(statuses), &page, &mut app, VIEWER, &seen).unwrap();
        assert_eq!(
            request.url,
            "https://www.instagram.com/api/v1/friendships/show_many/"
        );
        assert_eq!(request.referrer, "https://www.instagram.com/someone/");
        assert!(crate::allowlist::refused(&request).is_none());

        // A route snob does not read from is refused before it is built.
        let elsewhere = Ask::Navigation {
            route: "/stories/someone/".into(),
        };
        let refused = build_call(&call(elsewhere), &page, &mut app, VIEWER, &Seen::default());
        assert!(matches!(refused, Err(Unbuilt::NotAllowed(_))));
    }
}

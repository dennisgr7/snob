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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ask {
    Viewer,
    Tray,
    Home {
        tray: bool,
        feed: bool,
    },
    Pk {
        name: String,
    },
    Document {
        path: String,
    },
    Query {
        operation: Operation,
        variables: String,
    },
    Rest {
        read: Rest,
        query: Vec<(String, String)>,
    },
    Navigation {
        route: String,
    },
    Statuses {
        pks: Vec<Pk>,
    },
    Write {
        mutation: Mutation,
        variables: String,
        doc_id: String,
        route: String,
    },
    Asset {
        url: String,
    },
    Reels(ReelsAsk),
    Played(Played),
    StorySeen(StorySeen),
    StoryPlayed(StoryPlayed),
    SignedOut {
        name: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReelsAsk {
    Home,
    Page(NextPage),
    Navigation,
    Info(ReelInfo),
    Comments(CommentsAsk),
}

impl Ask {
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

    pub fn writes(&self) -> bool {
        matches!(self, Self::Write { .. } | Self::StorySeen(_))
    }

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

        let elsewhere = Ask::Navigation {
            route: "/stories/someone/".into(),
        };
        let refused = build_call(&call(elsewhere), &page, &mut app, VIEWER, &Seen::default());
        assert!(matches!(refused, Err(Unbuilt::NotAllowed(_))));
    }
}

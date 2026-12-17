//! Query variable builders and order-preserving variable template merging.

use std::fmt;

use serde::{Deserialize, Serialize};
use snob_core::Pk;

use crate::shortcode::MediaPk;

/// `flags` as the variables close with them, compact.
pub(super) fn flags_of(flags: &[(&str, bool)]) -> String {
    flags
        .iter()
        .map(|(name, value)| format!("{}:{value}", serde_json::Value::from(*name)))
        .collect::<Vec<_>>()
        .join(",")
}

/// The variables of the app's profile query for `pk`, as sent in the capture
/// of 2026-11-13 (seven flags; five on 2026-10-01). [`super::Seen::variables`]
/// replaces the flags with the app's own once it has sent a query.
pub fn profile_variables(pk: Pk) -> String {
    format!(
        concat!(
            r#"{{"enable_integrity_filters":true,"id":"{}","#,
            r#""__relay_internal__pv__PolarisCannesGuardianExperienceEnabledrelayprovider":true,"#,
            r#""__relay_internal__pv__PolarisCASB976ProfileEnabledrelayprovider":false,"#,
            r#""__relay_internal__pv__PolarisProfileInformTreatmentBannerEnabledrelayprovider":false,"#,
            r#""__relay_internal__pv__PolarisWebSchoolsEnabledrelayprovider":false,"#,
            r#""__relay_internal__pv__PolarisProfileRingsGradientEnabledrelayprovider":true,"#,
            r#""__relay_internal__pv__PolarisRepostsConsumptionEnabledrelayprovider":true,"#,
            r#""__relay_internal__pv__PolarisShortDramaEnabledrelayprovider":true}}"#
        ),
        pk
    )
}

/// The variables of the app's highlights viewer: `reel` opened over
/// `reel_ids`, a window of three after and two before (every highlights page
/// call of the captures of 2026-11-13, 2026-11-14 and 2026-11-21; none since).
pub fn highlight_variables(reel: &str, reel_ids: &[String]) -> String {
    format!(
        concat!(
            r#"{{"initial_reel_id":{},"reel_ids":{},"first":3,"last":2,"#,
            r#""__relay_internal__pv__PolarisCommunityNoteStoriesLabelEnabledrelayprovider":true}}"#
        ),
        serde_json::Value::from(reel),
        serde_json::Value::from(reel_ids.to_vec()),
    )
}

/// The variables of the story viewer opened from the home tray: the
/// highlights viewer's window, with the legal report's flag last (both
/// gallery calls of the capture of 2026-12-17).
pub fn gallery_variables(reel: &str, reel_ids: &[String]) -> String {
    format!(
        concat!(
            r#"{{"initial_reel_id":{},"reel_ids":{},"first":3,"last":2,"#,
            r#""__relay_internal__pv__PolarisCommunityNoteStoriesLabelEnabledrelayprovider":true,"#,
            r#""__relay_internal__pv__PolarisLegalReportEnabledrelayprovider":false}}"#
        ),
        serde_json::Value::from(reel),
        serde_json::Value::from(reel_ids.to_vec()),
    )
}

/// The variables of the app's story viewer opened on `reel` alone, from its
/// profile's ring (the one call of the capture of 2026-11-21).
pub fn standalone_variables(reel: &str) -> String {
    format!(
        concat!(
            r#"{{"reel_ids_arr":[{}],"#,
            r#""__relay_internal__pv__PolarisCommunityNoteStoriesLabelEnabledrelayprovider":true}}"#
        ),
        serde_json::Value::from(reel),
    )
}

/// The `data` of both of the grid's queries (captures of 2026-10-01).
const POSTS_DATA: &str = concat!(
    r#"{"count":12,"include_reel_media_seen_timestamp":true,"#,
    r#""include_relationship_info":true,"latest_besties_reel_media":true,"#,
    r#""latest_reel_media":true}"#
);

/// The six flags that close both of the grid's queries, as every grid call
/// of the capture of 2026-11-21 sent them (14 of 14; five on 2026-11-13 and
/// 2026-11-14, three on 2026-10-01).
const POSTS_FLAGS: &str = concat!(
    r#""__relay_internal__pv__PolarisMultiCaptionCarouselEnabledrelayprovider":true,"#,
    r#""__relay_internal__pv__PolarisShortDramaEnabledrelayprovider":true,"#,
    r#""__relay_internal__pv__PolarisSEOIsCrawlerrelayprovider":false,"#,
    r#""__relay_internal__pv__PolarisProductTagIndicatorEnabledrelayprovider":false,"#,
    r#""__relay_internal__pv__PolarisThreadsStyleCommentsEnabledrelayprovider":false,"#,
    r#""__relay_internal__pv__PolarisReelsRecoDebugOverlayEnabledrelayprovider":false"#
);

pub fn posts_variables(username: &str) -> String {
    format!(
        r#"{{"data":{POSTS_DATA},"username":{},{POSTS_FLAGS}}}"#,
        serde_json::Value::from(username)
    )
}

/// The grid's next page: twelve again, with the caption flag the first page
/// does not carry.
pub fn posts_page_variables(username: &str, after: &str) -> String {
    format!(
        concat!(
            r#"{{"after":{},"before":null,"data":{},"first":12,"#,
            r#""include_multi_captions":true,"last":null,"username":{},{}}}"#
        ),
        serde_json::Value::from(after),
        POSTS_DATA,
        serde_json::Value::from(username),
        POSTS_FLAGS
    )
}

/// The flags that close the tabs' queries (captures of 2026-11-13,
/// 2026-11-14 and 2026-11-21, every call): the grid's sixth is not among
/// them.
const SHORT_DRAMA: &str = r#""__relay_internal__pv__PolarisShortDramaEnabledrelayprovider":true"#;
const SEO_CRAWLER: &str = r#""__relay_internal__pv__PolarisSEOIsCrawlerrelayprovider":false"#;

/// **Five**, as all eleven next pages of the evening capture of 2026-11-21
/// asked (build 1055747125, each answered with five), and the six of
/// 2026-11-13 and the eight of the morning of 2026-11-21: three is a shape
/// only the build of 2026-11-14 sent (seven of seven), and would cost some
/// 1.7 times the pages for the same reels. The first page asks for twelve
/// either way.
const REELS_PER_NEXT_PAGE: u32 = 5;

fn reels_data(pk: Pk) -> String {
    format!(r#"{{"include_feed_video":true,"page_size":12,"target_user_id":"{pk}"}}"#)
}

/// The reels tab's first page (L1753 and L4180 of the capture of 2026-11-14).
pub fn reels_variables(pk: Pk) -> String {
    format!(
        r#"{{"data":{},"user_id":"{pk}",{SHORT_DRAMA}}}"#,
        reels_data(pk)
    )
}

pub fn reels_page_variables(pk: Pk, after: &str) -> String {
    format!(
        r#"{{"after":{},"data":{},"first":{REELS_PER_NEXT_PAGE},"id":"{pk}",{SHORT_DRAMA}}}"#,
        serde_json::Value::from(after),
        reels_data(pk)
    )
}

pub fn tagged_variables(pk: Pk) -> String {
    format!(r#"{{"count":12,"user_id":"{pk}",{SHORT_DRAMA},{SEO_CRAWLER}}}"#)
}

pub fn tagged_page_variables(pk: Pk, after: &str) -> String {
    format!(
        concat!(
            r#"{{"after":{},"before":null,"count":12,"first":12,"last":null,"#,
            r#""user_id":"{}",{},{}}}"#
        ),
        serde_json::Value::from(after),
        pk,
        SHORT_DRAMA,
        SEO_CRAWLER
    )
}

pub fn reposts_variables(pk: Pk) -> String {
    format!(r#"{{"user_id":"{pk}",{SHORT_DRAMA},{SEO_CRAWLER}}}"#)
}

pub fn reposts_page_variables(pk: Pk, max_id: &str) -> String {
    format!(
        r#"{{"max_id":{},"id":"{pk}",{SHORT_DRAMA},{SEO_CRAWLER}}}"#,
        serde_json::Value::from(max_id)
    )
}

/// A post's likers, as the dialog asked them on the evening of 2026-11-21:
/// the post's pk as text, and the rings flag.
pub fn likers_variables(media: MediaPk) -> String {
    format!(r#"{{"media_id":"{media}","show_story_rings":true}}"#)
}

/// The flags that close the home feed's queries, in their order: every next
/// page of the capture of 2026-12-17 (17 of 17) and the first page both
/// home documents preloaded, on build 1059551679. The first page's flag of
/// 2026-12-07 (`PolarisDSA16EntrypointEnabled`) is gone from both.
pub const HOME_PAGE_FLAGS: [(&str, bool); 10] = [
    (
        "__relay_internal__pv__PolarisShortDramaEnabledrelayprovider",
        true,
    ),
    (
        "__relay_internal__pv__PolarisProductTagIndicatorEnabledrelayprovider",
        false,
    ),
    (
        "__relay_internal__pv__PolarisLinksInMediaEnabledrelayprovider",
        true,
    ),
    (
        "__relay_internal__pv__PolarisMultiCaptionCarouselEnabledrelayprovider",
        true,
    ),
    (
        "__relay_internal__pv__PolarisFeaturesViewCountEnabledrelayprovider",
        true,
    ),
    (
        "__relay_internal__pv__PolarisThreadsStyleCommentsEnabledrelayprovider",
        false,
    ),
    (
        "__relay_internal__pv__PolarisReelsRecoDebugOverlayEnabledrelayprovider",
        false,
    ),
    (
        "__relay_internal__pv__PolarisLegalReportEnabledrelayprovider",
        false,
    ),
    (
        "__relay_internal__pv__PolarisAdDebugToolEnabledrelayprovider",
        false,
    ),
    (
        "__relay_internal__pv__PolarisSuggestedUserFeedUnitCardsEnabledrelayprovider",
        true,
    ),
];

/// How many posts a next page asks for: twelve on all 17 of 2026-12-17,
/// answered with five to ten entries.
const HOME_PAGE_FIRST: u32 = 12;

/// The home feed's next page after `after`, as the app asked it from `/`
/// (2026-12-17, 12 of 12 on the home feed): `data` the document's device id
/// (`PolarisSiteData`'s, the `ig_did` cookie's value) and four switches of
/// the ads' delivery, all `"0"`, then twelve, `variant` `home`, and the
/// flags. **Without the report of what was on screen and for how long**,
/// which the app left out of 1 page of 12 (the first after a reload) and
/// snob always leaves out. `device` `None` is the asked
/// half, which the tab completes with the page's ([`super::Context`]).
pub fn home_page_variables(after: &str, device: Option<&str>) -> String {
    let device = device
        .map(|device| format!(r#""device_id":{},"#, serde_json::Value::from(device)))
        .unwrap_or_default();
    format!(
        concat!(
            r#"{{"after":{},"before":null,"data":{{{}"is_async_ads_double_request":"0","#,
            r#""is_async_ads_in_headload_enabled":"0","is_async_ads_rti":"0","#,
            r#""rti_delivery_backend":"0"}},"first":{},"last":null,"variant":"home",{}}}"#
        ),
        serde_json::Value::from(after),
        device,
        HOME_PAGE_FIRST,
        flags_of(&HOME_PAGE_FLAGS)
    )
}

/// The cursor of variables [`home_page_variables`] wrote, asked half or
/// whole: `None` when they are not exactly its shape, so nothing else ever
/// passes as the feed's next page.
pub fn home_page_after(variables: &str, whole: bool) -> Option<String> {
    use serde_json::Value;

    let Ok(Value::Object(fields)) = serde_json::from_str::<Value>(variables) else {
        return None;
    };
    let after = fields
        .get("after")
        .and_then(Value::as_str)
        .filter(|after| crate::model::home::cursor_has_its_shape(after))?;
    let device = if whole {
        let device = fields
            .get("data")
            .and_then(|data| data.get("device_id"))
            .and_then(Value::as_str)
            .filter(|device| crate::page_values::device_id(device).is_some())?;
        Some(device)
    } else {
        None
    };
    (home_page_variables(after, device) == variables).then(|| after.to_string())
}

/// `template`, a JSON object the app sent, with the values of `keys` replaced
/// by those of `variables`, in the app's order. `None` when either is not an
/// object, when none of `keys` is asked, or when the app's object lacks one.
pub(super) fn with_the_keys_of(template: &str, variables: &str, keys: &[&str]) -> Option<String> {
    let Ordered::Object(mut fields) = serde_json::from_str(template).ok()? else {
        return None;
    };
    let Ordered::Object(asked) = serde_json::from_str(variables).ok()? else {
        return None;
    };
    let mut replaced = false;
    for (name, value) in asked {
        if !keys.contains(&name.as_str()) {
            continue;
        }
        fields.iter_mut().find(|(have, _)| *have == name)?.1 = value;
        replaced = true;
    }
    replaced.then(|| serde_json::to_string(&Ordered::Object(fields)).ok())?
}

/// The top-level keys each of two JSON objects lacks that the other has:
/// names only, for a log line, since a value can name an account.
pub fn keys_each_lacks(ours: &str, apps: &str) -> Option<(Vec<String>, Vec<String>)> {
    let keys = |json: &str| -> Option<Vec<String>> {
        let Ordered::Object(fields) = serde_json::from_str(json).ok()? else {
            return None;
        };
        Some(fields.into_iter().map(|(name, _)| name).collect())
    };
    let (ours, apps) = (keys(ours)?, keys(apps)?);
    let lacking = |these: &[String], those: &[String]| -> Vec<String> {
        those
            .iter()
            .filter(|name| !these.contains(name))
            .cloned()
            .collect()
    };
    Some((lacking(&ours, &apps), lacking(&apps, &ours)))
}

/// A JSON value that keeps its objects' keys in the order they came in.
enum Ordered {
    Object(Vec<(String, Ordered)>),
    Array(Vec<Ordered>),
    Scalar(serde_json::Value),
}

impl<'de> Deserialize<'de> for Ordered {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor;

        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = Ordered;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a JSON value")
            }

            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<Ordered, A::Error> {
                let mut fields = Vec::new();
                while let Some(field) = map.next_entry()? {
                    fields.push(field);
                }
                Ok(Ordered::Object(fields))
            }

            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                mut seq: A,
            ) -> Result<Ordered, A::Error> {
                let mut items = Vec::new();
                while let Some(item) = seq.next_element()? {
                    items.push(item);
                }
                Ok(Ordered::Array(items))
            }

            fn visit_bool<E>(self, v: bool) -> Result<Ordered, E> {
                Ok(Ordered::Scalar(v.into()))
            }

            fn visit_i64<E>(self, v: i64) -> Result<Ordered, E> {
                Ok(Ordered::Scalar(v.into()))
            }

            fn visit_u64<E>(self, v: u64) -> Result<Ordered, E> {
                Ok(Ordered::Scalar(v.into()))
            }

            fn visit_f64<E>(self, v: f64) -> Result<Ordered, E> {
                Ok(Ordered::Scalar(v.into()))
            }

            fn visit_str<E>(self, v: &str) -> Result<Ordered, E> {
                Ok(Ordered::Scalar(v.into()))
            }

            fn visit_string<E>(self, v: String) -> Result<Ordered, E> {
                Ok(Ordered::Scalar(v.into()))
            }

            fn visit_unit<E>(self) -> Result<Ordered, E> {
                Ok(Ordered::Scalar(serde_json::Value::Null))
            }
        }

        deserializer.deserialize_any(Visitor)
    }
}

impl Serialize for Ordered {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::{SerializeMap, SerializeSeq};
        match self {
            Self::Object(fields) => {
                let mut map = serializer.serialize_map(Some(fields.len()))?;
                for (name, value) in fields {
                    map.serialize_entry(name, value)?;
                }
                map.end()
            }
            Self::Array(items) => {
                let mut seq = serializer.serialize_seq(Some(items.len()))?;
                for item in items {
                    seq.serialize_element(item)?;
                }
                seq.end()
            }
            Self::Scalar(value) => value.serialize(serializer),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::fixtures::{app, page};
    use super::super::test_support::{BY_PK, PROFILE, VIEWER, call, query, variables_of};
    use super::super::{Seen, build_call};
    use super::*;
    use crate::allowlist::Operation;
    use crate::client::page::PageRequest;

    /// The profile query takes the app's own variables, flags and all,
    /// with only the id snob's; with none seen, the ask's.
    #[test]
    fn the_profile_query_copies_the_apps_variables_but_the_id() {
        let seen = r#"{"id":"1000000001","render_surface":"PROFILE","a_flag":true,"count":3,"nested":{"z":1,"a":[null,"x"]}}"#;
        let (page, mut app) = (page(), app());
        let request = build_call(
            &call(query(PROFILE, BY_PK)),
            &page,
            &mut app,
            VIEWER,
            &Seen {
                variables: Some(seen),
                doc_id: None,
                rest_token: None,
                served_token: None,
            },
        )
        .unwrap();
        let variables = |request: &PageRequest| {
            url::form_urlencoded::parse(request.body.as_deref().unwrap().as_bytes())
                .into_owned()
                .find(|(n, _)| n == "variables")
                .unwrap()
                .1
        };
        assert_eq!(
            variables(&request),
            r#"{"id":"2345678901","render_surface":"PROFILE","a_flag":true,"count":3,"nested":{"z":1,"a":[null,"x"]}}"#
        );

        let request = build_call(
            &call(query(PROFILE, BY_PK)),
            &page,
            &mut app,
            VIEWER,
            &Seen::default(),
        )
        .unwrap();
        assert_eq!(variables(&request), BY_PK);
        // A template that is not an object, or names no id, is not one.
        for seen in ["[1]", r#"{"userID":"1"}"#, "not json"] {
            let request = build_call(
                &call(query(PROFILE, BY_PK)),
                &page,
                &mut app,
                VIEWER,
                &Seen {
                    variables: Some(seen),
                    doc_id: None,
                    rest_token: None,
                    served_token: None,
                },
            )
            .unwrap();
            assert_eq!(variables(&request), BY_PK, "{seen}");
        }
        // Another query keeps its own variables whatever was seen.
        let hover = r#"{"userID":"2345678901"}"#;
        let request = build_call(
            &call(query(Operation::HoverCard, hover)),
            &page,
            &mut app,
            VIEWER,
            &Seen {
                variables: Some(seen),
                doc_id: None,
                rest_token: None,
                served_token: None,
            },
        )
        .unwrap();
        assert_eq!(variables(&request), hover);
    }

    /// Before the app has sent a query to copy, the profile query goes with
    /// the capture's nine variables (2026-11-13), in the app's order; once it
    /// has, its flags are the app's and only the id is snob's.
    #[test]
    fn the_profile_query_goes_with_the_apps_nine_variables() {
        let pk = Pk::new(2_345_678_901);
        let ours = profile_variables(pk);
        let keys: Vec<String> =
            serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(&ours)
                .unwrap()
                .keys()
                .cloned()
                .collect();
        assert_eq!(keys.len(), 9);
        assert_eq!(
            ours,
            concat!(
                r#"{"enable_integrity_filters":true,"id":"2345678901","#,
                r#""__relay_internal__pv__PolarisCannesGuardianExperienceEnabledrelayprovider":true,"#,
                r#""__relay_internal__pv__PolarisCASB976ProfileEnabledrelayprovider":false,"#,
                r#""__relay_internal__pv__PolarisProfileInformTreatmentBannerEnabledrelayprovider":false,"#,
                r#""__relay_internal__pv__PolarisWebSchoolsEnabledrelayprovider":false,"#,
                r#""__relay_internal__pv__PolarisProfileRingsGradientEnabledrelayprovider":true,"#,
                r#""__relay_internal__pv__PolarisRepostsConsumptionEnabledrelayprovider":true,"#,
                r#""__relay_internal__pv__PolarisShortDramaEnabledrelayprovider":true}"#
            )
        );

        let (page, mut app) = (page(), app());
        let request = build_call(
            &call(query(PROFILE, &ours)),
            &page,
            &mut app,
            VIEWER,
            &Seen::default(),
        )
        .unwrap();
        assert_eq!(variables_of(&request), ours);

        // The app's flags win, with its order, and the id stays the asked one.
        let theirs = r#"{"enable_integrity_filters":true,"id":"1","__relay_internal__pv__PolarisNewFlagrelayprovider":true}"#;
        let request = build_call(
            &call(query(PROFILE, &ours)),
            &page,
            &mut app,
            VIEWER,
            &Seen {
                variables: Some(theirs),
                doc_id: None,
                rest_token: None,
                served_token: None,
            },
        )
        .unwrap();
        assert_eq!(
            variables_of(&request),
            r#"{"enable_integrity_filters":true,"id":"2345678901","__relay_internal__pv__PolarisNewFlagrelayprovider":true}"#
        );
    }

    /// The gallery and the highlights page go with the viewer's flag, and
    /// copy the app's own flags as the profile query does: only the keys
    /// that say what is opened are snob's.
    #[test]
    fn the_viewers_queries_carry_their_flag_and_copy_the_apps() {
        let tray = vec!["2345678901".to_string(), "7".to_string()];
        assert_eq!(
            gallery_variables("2345678901", &tray),
            concat!(
                r#"{"initial_reel_id":"2345678901","reel_ids":["2345678901","7"],"first":3,"last":2,"#,
                r#""__relay_internal__pv__PolarisCommunityNoteStoriesLabelEnabledrelayprovider":true,"#,
                r#""__relay_internal__pv__PolarisLegalReportEnabledrelayprovider":false}"#
            )
        );
        let ours = highlight_variables("2345678901", &tray);
        assert_eq!(
            ours,
            concat!(
                r#"{"initial_reel_id":"2345678901","reel_ids":["2345678901","7"],"first":3,"last":2,"#,
                r#""__relay_internal__pv__PolarisCommunityNoteStoriesLabelEnabledrelayprovider":true}"#
            )
        );
        let theirs = concat!(
            r#"{"initial_reel_id":"1","reel_ids":["1"],"first":4,"last":1,"#,
            r#""__relay_internal__pv__PolarisCommunityNoteStoriesLabelEnabledrelayprovider":false}"#
        );
        let (page, mut app) = (page(), app());
        for operation in [Operation::ReelGallery, Operation::HighlightsPage] {
            let request = build_call(
                &call(query(operation, &ours)),
                &page,
                &mut app,
                VIEWER,
                &Seen {
                    variables: Some(theirs),
                    doc_id: None,
                    rest_token: None,
                    served_token: None,
                },
            )
            .unwrap();
            // The reel and the tray are asked ones, the window and the flag
            // the app's.
            assert_eq!(
                variables_of(&request),
                concat!(
                    r#"{"initial_reel_id":"2345678901","reel_ids":["2345678901","7"],"first":3,"last":2,"#,
                    r#""__relay_internal__pv__PolarisCommunityNoteStoriesLabelEnabledrelayprovider":false}"#
                ),
                "{operation:?}"
            );
        }
        // Another operation's template is not this one's: the hover card
        // names a user, not a reel.
        let request = build_call(
            &call(query(Operation::HoverCard, r#"{"userID":"2345678901"}"#)),
            &page,
            &mut app,
            VIEWER,
            &Seen {
                variables: Some(theirs),
                doc_id: None,
                rest_token: None,
                served_token: None,
            },
        )
        .unwrap();
        assert_eq!(variables_of(&request), r#"{"userID":"2345678901"}"#);

        // The standalone reel, byte for byte the capture of 2026-11-21's,
        // takes the app's flag the same way.
        let ours = standalone_variables("2345678901");
        assert_eq!(
            ours,
            concat!(
                r#"{"reel_ids_arr":["2345678901"],"#,
                r#""__relay_internal__pv__PolarisCommunityNoteStoriesLabelEnabledrelayprovider":true}"#
            )
        );
        let theirs = concat!(
            r#"{"reel_ids_arr":["1"],"#,
            r#""__relay_internal__pv__PolarisCommunityNoteStoriesLabelEnabledrelayprovider":false}"#
        );
        let request = build_call(
            &call(query(Operation::ReelStandalone, &ours)),
            &page,
            &mut app,
            VIEWER,
            &Seen {
                variables: Some(theirs),
                doc_id: None,
                rest_token: None,
                served_token: None,
            },
        )
        .unwrap();
        assert_eq!(
            variables_of(&request),
            concat!(
                r#"{"reel_ids_arr":["2345678901"],"#,
                r#""__relay_internal__pv__PolarisCommunityNoteStoriesLabelEnabledrelayprovider":false}"#
            )
        );
    }

    /// The keys each side's variables lack are named, in each side's order,
    /// and no value is.
    #[test]
    fn the_keys_each_side_lacks_are_names_only() {
        let (ours, apps) = keys_each_lacks(
            r#"{"id":"2345678901","render_surface":"PROFILE"}"#,
            r#"{"enable_integrity_filters":true,"id":"3456789012","app_flag":false}"#,
        )
        .unwrap();
        assert_eq!(ours, ["enable_integrity_filters", "app_flag"]);
        assert_eq!(apps, ["render_surface"]);
        let printed = format!("{ours:?}{apps:?}");
        for value in ["2345678901", "3456789012", "PROFILE", "true", "false"] {
            assert!(!printed.contains(value), "{printed}");
        }

        let (ours, apps) = keys_each_lacks(BY_PK, BY_PK).unwrap();
        assert!(ours.is_empty() && apps.is_empty());
        assert_eq!(keys_each_lacks(BY_PK, "[]"), None);
        assert_eq!(keys_each_lacks("not json", BY_PK), None);
    }

    /// The tabs' variables are the capture's (2026-11-14, the same keys on
    /// 2026-11-13), key for key and in their order, with only the pk and
    /// the cursor made snob's.
    #[test]
    fn the_tabs_variables_are_the_apps() {
        let pk = Pk::new(2_345_678_901);
        let drama = r#""__relay_internal__pv__PolarisShortDramaEnabledrelayprovider":true"#;
        let seo = r#""__relay_internal__pv__PolarisSEOIsCrawlerrelayprovider":false"#;
        let data = r#"{"include_feed_video":true,"page_size":12,"target_user_id":"2345678901"}"#;
        assert_eq!(
            reels_variables(pk),
            format!(r#"{{"data":{data},"user_id":"2345678901",{drama}}}"#)
        );
        assert_eq!(
            reels_page_variables(pk, "AQHT\"x"),
            format!(r#"{{"after":"AQHT\"x","data":{data},"first":5,"id":"2345678901",{drama}}}"#)
        );
        assert_eq!(
            tagged_variables(pk),
            format!(r#"{{"count":12,"user_id":"2345678901",{drama},{seo}}}"#)
        );
        assert_eq!(
            tagged_page_variables(pk, "3807824420233075826"),
            format!(
                r#"{{"after":"3807824420233075826","before":null,"count":12,"first":12,"last":null,"user_id":"2345678901",{drama},{seo}}}"#
            )
        );
        assert_eq!(
            reposts_variables(pk),
            format!(r#"{{"user_id":"2345678901",{drama},{seo}}}"#)
        );
        assert_eq!(
            reposts_page_variables(pk, "AQHT-x"),
            format!(r#"{{"max_id":"AQHT-x","id":"2345678901",{drama},{seo}}}"#)
        );
        // Every one names what it asks by the first of its asked keys, as
        // a call that vouches for a moved number must.
        for (operation, variables) in [
            (Operation::ProfileReels, reels_variables(pk)),
            (Operation::ProfileReelsPage, reels_page_variables(pk, "a")),
            (Operation::ProfileTagged, tagged_variables(pk)),
            (Operation::ProfileTaggedPage, tagged_page_variables(pk, "1")),
            (Operation::ProfileReposts, reposts_variables(pk)),
            (
                Operation::ProfileRepostsPage,
                reposts_page_variables(pk, "a"),
            ),
        ] {
            let parsed: serde_json::Value = serde_json::from_str(&variables).unwrap();
            for key in operation.asked_keys() {
                assert!(parsed.get(key).is_some(), "{operation:?} {key}");
            }
        }
    }

    /// The grid's variables are the capture's (2026-11-21), key for key and
    /// in their order, with only the name and the cursor made snob's.
    #[test]
    fn the_grids_variables_are_the_apps() {
        assert_eq!(
            posts_variables("some.one"),
            concat!(
                r#"{"data":{"count":12,"include_reel_media_seen_timestamp":true,"#,
                r#""include_relationship_info":true,"latest_besties_reel_media":true,"#,
                r#""latest_reel_media":true},"username":"some.one","#,
                r#""__relay_internal__pv__PolarisMultiCaptionCarouselEnabledrelayprovider":true,"#,
                r#""__relay_internal__pv__PolarisShortDramaEnabledrelayprovider":true,"#,
                r#""__relay_internal__pv__PolarisSEOIsCrawlerrelayprovider":false,"#,
                r#""__relay_internal__pv__PolarisProductTagIndicatorEnabledrelayprovider":false,"#,
                r#""__relay_internal__pv__PolarisThreadsStyleCommentsEnabledrelayprovider":false,"#,
                r#""__relay_internal__pv__PolarisReelsRecoDebugOverlayEnabledrelayprovider":false}"#
            )
        );
        let page: serde_json::Value =
            serde_json::from_str(&posts_page_variables("some.one", "AQH\"x")).unwrap();
        assert_eq!(page["after"], "AQH\"x");
        assert_eq!(page["first"], 12);
        assert_eq!(page["username"], "some.one");
        assert_eq!(page["data"]["count"], 12);
        let keys: Vec<String> = keys_each_lacks("{}", &posts_page_variables("a", "b"))
            .unwrap()
            .0;
        assert_eq!(
            keys,
            [
                "after",
                "before",
                "data",
                "first",
                "include_multi_captions",
                "last",
                "username",
                "__relay_internal__pv__PolarisMultiCaptionCarouselEnabledrelayprovider",
                "__relay_internal__pv__PolarisShortDramaEnabledrelayprovider",
                "__relay_internal__pv__PolarisSEOIsCrawlerrelayprovider",
                "__relay_internal__pv__PolarisProductTagIndicatorEnabledrelayprovider",
                "__relay_internal__pv__PolarisThreadsStyleCommentsEnabledrelayprovider",
                "__relay_internal__pv__PolarisReelsRecoDebugOverlayEnabledrelayprovider"
            ]
        );
    }
}

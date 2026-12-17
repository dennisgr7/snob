//! Play reports for reels shown in the desktop app's Reels viewer.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::model::clips::ServedReel;
use crate::shortcode::MediaPk;

use super::Ask;

/// The path of the web's play report, its word that a video started
/// playing: **its one spelling**, which every other file names through this
/// constant (`crates/snob-core/tests/no_seen.rs`, `OPENINGS`). snob sends it
/// for a reel the desktop app's Reels viewer showed, and for nothing else
/// ([`played`]).
pub const UNIFIED_CVC: &str = "/video/unified_cvc/";

/// How a play started, as the player tells it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayStart {
    /// The player's sound choice as the play starts. A mute or an unmute
    /// later sends nothing: the next play start carries the choice.
    pub muted: bool,
    /// Where the play started, in milliseconds into the reel: 0 to 3 for a
    /// play from the top (2026-11-22).
    pub start_ms: u64,
    /// How far it has played since `start_ms` as the report leaves: 0 on 49
    /// of 56 reports recorded, which left 6 to 34 ms after the first frame.
    pub played_ms: u64,
}

/// A play start's own id: `f` and sixteen lowercase hex characters, new for
/// each play start and in no other request (56 of 56, 2026-11-22). Its
/// `Debug` names none: it ties the report to nothing but itself, and is
/// never logged.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayId(String);

impl PlayId {
    /// The id of `bytes`, drawn by the caller from the system's random
    /// source for each play start.
    pub fn of(bytes: [u8; 8]) -> Self {
        let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        Self(format!("f{hex}"))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Whether `id` is shaped as the web's: `f` and sixteen lowercase hex
    /// characters.
    pub fn holds(id: &str) -> bool {
        id.len() == 17
            && id.starts_with('f')
            && id[1..]
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    }
}

impl fmt::Debug for PlayId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PlayId(<hidden>)")
    }
}

/// A play report. Made only by [`played`], from a reel a clips answer
/// served.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Played {
    pk: MediaPk,
    start: PlayStart,
    play: PlayId,
}

impl Played {
    /// A report of the media `pk`, for this crate's builders alone
    /// ([`played`], `super::story_played`).
    pub(super) fn of(pk: MediaPk, start: PlayStart, play: PlayId) -> Self {
        Self { pk, start, play }
    }

    pub fn pk(&self) -> MediaPk {
        self.pk
    }

    pub fn start(&self) -> PlayStart {
        self.start
    }

    pub fn play(&self) -> &PlayId {
        &self.play
    }

    /// The report itself, the form's `d`, as the web writes it (56 of 56,
    /// 2026-11-22): compact JSON, its keys in alphabetical order, the reel
    /// by its media pk as text, `so` the one value ever recorded.
    pub fn d(&self) -> String {
        format!(
            r#"{{"pps":null,"ps":{{"m":{},"pf":{},"s":"playing","sa":{}}},"si":{},"so":"inline::inline","vi":"{}"}}"#,
            self.start.muted,
            self.start.played_ms,
            self.start.start_ms,
            serde_json::Value::from(self.play.as_str()),
            self.pk,
        )
    }
}

/// The play report of `reel`, the one the viewer started playing as `start`
/// says, under `play`, an id new for this play start. **The one builder of a
/// report**: `reel` can only be a reel a clips answer served
/// ([`ServedReel`]).
///
/// Nothing else is reported: a media pk, a post, a story or a highlight
/// does not make one.
///
/// ```compile_fail
/// use snob_ig::shortcode::MediaPk;
/// use snob_ig::web::{PlayId, PlayStart, played};
/// let start = PlayStart { muted: true, start_ms: 0, played_ms: 0 };
/// let _ = played(&MediaPk::new(3_100_000_000_000_000_001), start, PlayId::of([7; 8]));
/// ```
///
/// ```compile_fail
/// use snob_ig::model::post::Media;
/// use snob_ig::web::{Ask, PlayId, PlayStart, played};
/// fn reported(post: &Media, start: PlayStart) -> Ask { played(post, start, PlayId::of([7; 8])) }
/// ```
///
/// ```compile_fail
/// use snob_ig::model::ReelItem;
/// use snob_ig::web::{Ask, PlayId, PlayStart, played};
/// fn reported(story: &ReelItem, start: PlayStart) -> Ask { played(story, start, PlayId::of([7; 8])) }
/// ```
///
/// ```compile_fail
/// use snob_ig::shortcode::MediaPk;
/// use snob_ig::web::{Ask, PlayId, PlayStart, Played};
/// let start = PlayStart { muted: true, start_ms: 0, played_ms: 0 };
/// let _ = Ask::Played(Played { pk: MediaPk::new(3_100_000_000_000_000_001), start, play: PlayId::of([7; 8]) });
/// ```
///
/// The one way is a reel a clips answer served:
///
/// ```
/// use snob_ig::model::clips::Connection;
/// use snob_ig::web::{Ask, PlayId, PlayStart, played};
/// let answer = r#"{"data":{"xdt_api__v1__clips__home__connection_v2":{
///     "edges":[{"node":{"media":{"pk":"3100000000000000001","product_type":"clips"}}}],
///     "page_info":{"end_cursor":"c1","has_next_page":true}}}}"#;
/// let page = Connection::read(answer).unwrap();
/// let start = PlayStart { muted: true, start_ms: 0, played_ms: 0 };
/// let Ask::Played(report) = played(page.items[0].served(), start, PlayId::of([7; 8])) else {
///     unreachable!()
/// };
/// assert_eq!(report.pk().get(), 3_100_000_000_000_000_001);
/// ```
pub fn played(reel: &ServedReel, start: PlayStart, play: PlayId) -> Ask {
    Ask::Played(Played {
        pk: reel.pk(),
        start,
        play,
    })
}

#[cfg(test)]
mod tests {
    use super::super::fixtures::{APP_RELAY, page};
    use super::super::test_support::{VIEWER, field_of, reels_call, served};
    use super::super::{AppCalls, Missing, Seen, Unbuilt, build_call};
    use super::*;
    use crate::client::page::{Method, Tab};
    use crate::graphql::CLIPS_ROUTE;

    /// The play report of a served reel goes as every recorded one went
    /// (56 of 56, 2026-11-22): `d`, then the page's 23 fields in their order,
    /// `__crn` the feed's route; the headers of a route call, the entry nonce
    /// the app's last; no CSRF token, app id or operation's name; from the
    /// reel's address, the reels tab's alone.
    #[test]
    fn a_play_report_is_built_as_the_web_sends_it() {
        use crate::allowlist::{Rediscovered, refused, refused_from};

        let page = page();
        let mut app = AppCalls::default();
        app.saw_with(
            "/api/graphql",
            APP_RELAY,
            &[("X-FB-Entry-Nonce".into(), "AbCd1234".into())],
        );
        let feed = served();
        let start = PlayStart {
            muted: true,
            start_ms: 2,
            played_ms: 0,
        };
        let ask = played(feed.items[1].served(), start, PlayId::of([0xab; 8]));
        assert_eq!(ask.tab(), Tab::Reels);
        assert_eq!(ask.endpoint(), UNIFIED_CVC);
        let report = build_call(
            &reels_call(ask, "/reels/DAbCdEfGhIk/"),
            &page,
            &mut app,
            VIEWER,
            &Seen::default(),
        )
        .unwrap();
        assert_eq!(report.method, Method::Post);
        assert_eq!(
            report.url,
            format!("https://www.instagram.com{UNIFIED_CVC}")
        );
        assert_eq!(
            report.referrer,
            "https://www.instagram.com/reels/DAbCdEfGhIk/"
        );
        let form: Vec<(String, String)> =
            url::form_urlencoded::parse(report.body.as_deref().unwrap().as_bytes())
                .into_owned()
                .collect();
        let names: Vec<&str> = form.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(
            names,
            [
                "d",
                "__d",
                "__user",
                "__a",
                "__req",
                "__hs",
                "dpr",
                "__ccg",
                "__rev",
                "__s",
                "__hsi",
                "__dyn",
                "__csr",
                "__hsdp",
                "__hblp",
                "__sjsp",
                "__comet_req",
                "fb_dtsg",
                "jazoest",
                "lsd",
                "__spin_r",
                "__spin_b",
                "__spin_t",
                "__crn",
            ]
        );
        assert_eq!(
            field_of(&report, "d").as_deref(),
            Some(concat!(
                r#"{"pps":null,"ps":{"m":true,"pf":0,"s":"playing","sa":2},"#,
                r#""si":"fabababababababab","so":"inline::inline","vi":"3100000000000000012"}"#
            ))
        );
        for (name, value) in [
            ("__d", "www"),
            ("__user", "0"),
            ("__a", "1"),
            ("__req", "d"),
            ("__comet_req", "7"),
            ("fb_dtsg", "relay:token"),
            ("lsd", "lsdTokenAAAAAAAAAAAAAA"),
            ("__crn", CLIPS_ROUTE),
        ] {
            assert_eq!(field_of(&report, name).as_deref(), Some(value), "{name}");
        }
        let headers: Vec<&str> = report.headers.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(
            headers,
            [
                "X-FB-LSD",
                "X-IG-D",
                "X-ASBD-ID",
                "X-IG-Max-Touch-Points",
                "Content-Type",
                "X-FB-Entry-Nonce"
            ]
        );
        assert!(
            report
                .headers
                .iter()
                .any(|(n, v)| n == "X-FB-Entry-Nonce" && v == "AbCd1234")
        );
        assert_eq!(
            refused_from(Tab::Reels, &report, &Rediscovered::default()),
            None
        );
        assert_eq!(
            refused(&report).as_deref(),
            Some(format!("POST {UNIFIED_CVC}").as_str()),
            "the account's tab sends none"
        );
    }

    /// Until the app has sent a Relay call on the document, whose state a
    /// report copies, none is built; nothing is made up.
    #[test]
    fn a_play_report_waits_for_the_apps_own_relay_call() {
        let page = page();
        let mut app = AppCalls::default();
        let feed = served();
        let start = PlayStart {
            muted: true,
            start_ms: 0,
            played_ms: 0,
        };
        let built = build_call(
            &reels_call(
                played(feed.items[0].served(), start, PlayId::of([1; 8])),
                "/reels/DAbCdEfGhIj/",
            ),
            &page,
            &mut app,
            VIEWER,
            &Seen::default(),
        );
        assert!(
            matches!(&built, Err(Unbuilt::Missing(missing)) if *missing == Missing::RELAY_CALL),
            "{built:?}"
        );
    }

    /// A play id is `f` and sixteen lowercase hex characters, whatever bytes
    /// it is drawn from, and names nothing in its `Debug`.
    #[test]
    fn a_play_id_is_f_and_sixteen_lowercase_hex_characters() {
        for bytes in [[0; 8], [0xff; 8], [0x0f, 0xa0, 1, 2, 3, 4, 5, 6]] {
            let id = PlayId::of(bytes);
            assert!(PlayId::holds(id.as_str()), "{}", id.as_str());
            assert_eq!(format!("{id:?}"), "PlayId(<hidden>)");
        }
        assert_eq!(PlayId::of([0x0f; 8]).as_str(), "f0f0f0f0f0f0f0f0f");
        for wrong in [
            "",
            "f",
            "f0123456789abcde",
            "f0123456789abcdef0",
            "F0123456789abcdef",
            "f0123456789ABCDEF",
            "g0123456789abcdef",
            "f0123456789abcdeg",
            "fø23456789abcdef",
        ] {
            assert!(!PlayId::holds(wrong), "{wrong}");
        }
    }
}

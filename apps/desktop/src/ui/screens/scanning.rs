//! A scan in words, as the profile, its question and the band say it: how
//! long, what it reads, where it is, why it is not offered, and how it
//! ended. **Every moment is said against the app's one clock** (`ui::now`),
//! and every count of one is said by a message of its own.

use snob_core::Epoch;

use super::handle;
use super::profile::grouped;
use super::words::{self, Day};
use crate::backend::{Scan, ScanProgress, most_in_one_walk};
use crate::state::flow::Named;
use crate::state::profile::Side;
use crate::state::scan::{self, Button, Line, Phase, Said, Told};
use crate::ui::look::Look;
use crate::ui::shell::ScanRow;

/// A length of time said roughly, in whole minutes up: minutes, or hours
/// and minutes.
pub fn span_words(seconds: u64, look: &Look) -> String {
    let minutes = seconds.div_ceil(60).max(1);
    if minutes < 60 {
        return look.tr_with("span-minutes", &[("minutes", &minutes.to_string())]);
    }
    let (hours, minutes) = (minutes / 60, minutes % 60);
    if minutes == 0 {
        look.tr_with("span-hours", &[("hours", &hours.to_string())])
    } else {
        look.tr_with(
            "span-hours-minutes",
            &[
                ("hours", &hours.to_string()),
                ("minutes", &minutes.to_string()),
            ],
        )
    }
}

/// What the question says on one line, its moments said against `now`.
pub fn said_words(said: &Said, now: Epoch, look: &Look) -> String {
    let language = look.texts.language();
    match said {
        Said::Consent => look.tr("scan-question-consent"),
        Said::TooLong(side) => {
            let most = grouped(most_in_one_walk(), language);
            match side {
                Side::Followers => {
                    look.tr_with("scan-question-too-long-followers", &[("most", &most)])
                }
                Side::Following => {
                    look.tr_with("scan-question-too-long-following", &[("most", &most)])
                }
            }
        }
        Said::Accounts(count) => look.tr_count(
            "scan-question-accounts",
            *count,
            &[("count", &grouped(*count, language))],
        ),
        Said::Time(least, most) => {
            let (least, most) = (span_words(*least, look), span_words(*most, look));
            if least == most {
                look.tr_with("scan-question-time-same", &[("time", &least)])
            } else {
                look.tr_with("scan-question-time", &[("least", &least), ("most", &most)])
            }
        }
        Said::TimeIfMoved(least, most) => {
            let (least, most) = (span_words(*least, look), span_words(*most, look));
            if least == most {
                look.tr_with("scan-question-time-if-moved-same", &[("time", &least)])
            } else {
                look.tr_with(
                    "scan-question-time-if-moved",
                    &[("least", &least), ("most", &most)],
                )
            }
        }
        Said::SizeUnknown => look.tr("scan-question-size-unknown"),
        Said::Days(count) => look.tr_count(
            "scan-question-days",
            *count,
            &[("count", &grouped(*count, language))],
        ),
        Said::Left(count) => look.tr_count(
            "scan-question-left",
            *count,
            &[("count", &grouped(*count, language))],
        ),
        Said::ReadIfMoved(Side::Followers) => look.tr("scan-question-moved-followers"),
        Said::ReadIfMoved(Side::Following) => look.tr("scan-question-moved-following"),
        Said::Elsewhere(_) => look.tr("scan-question-elsewhere"),
        Said::ReadingHere(Side::Followers) => look.tr("scan-question-reading-here-followers"),
        Said::ReadingHere(Side::Following) => look.tr("scan-question-reading-here-following"),
        Said::Held(Some(until)) => look.tr_with(
            "scan-question-held",
            &[("until", &words::until_words(*until, now, look))],
        ),
        Said::Held(None) => look.tr("scan-question-held-unknown"),
        Said::CostUnknown => look.tr("scan-question-cost-unknown"),
        Said::GoesOn => look.tr("scan-question-goes-on"),
    }
}

/// The question's title.
pub fn question_title(owner: &Named, own: bool, look: &Look) -> String {
    if own {
        look.tr("scan-question-title-own")
    } else {
        look.tr_with("scan-question-title", &[("account", &handle(owner))])
    }
}

/// Where a scan going is, in words.
pub fn phase_words(phase: &Phase, now: Epoch, look: &Look) -> String {
    let language = look.texts.language();
    match phase {
        Phase::Starting => look.tr("scan-starting"),
        Phase::Reading { side, read, of } => {
            let read = grouped(*read, language);
            match (side, of) {
                (Side::Followers, Some(of)) => look.tr_with(
                    "scan-reading-followers",
                    &[("read", &read), ("total", &grouped(*of, language))],
                ),
                (Side::Following, Some(of)) => look.tr_with(
                    "scan-reading-following",
                    &[("read", &read), ("total", &grouped(*of, language))],
                ),
                (Side::Followers, None) => {
                    look.tr_with("scan-reading-followers-unknown", &[("read", &read)])
                }
                (Side::Following, None) => {
                    look.tr_with("scan-reading-following-unknown", &[("read", &read)])
                }
            }
        }
        Phase::Resting { until } => look.tr_with(
            "scan-resting",
            &[("until", &words::until_words(*until, now, look))],
        ),
        Phase::WaitingForTheDay { until } => look.tr_with(
            "scan-waiting-day",
            &[("until", &words::until_words(*until, now, look))],
        ),
    }
}

/// What a scan going says under the profile's counters: where it is, about
/// how long it has left, and whether it stops with the app.
pub fn going_words(
    progress: Option<&ScanProgress>,
    ends_with_the_app: bool,
    now: Epoch,
    look: &Look,
) -> String {
    let phase = progress.map_or(Phase::Starting, scan::phase);
    let mut said = vec![phase_words(&phase, now, look)];
    if let Some((_, most)) = progress.and_then(|progress| progress.left)
        && most > 0
    {
        said.push(look.tr_with("scan-left", &[("time", &span_words(most, look))]));
    }
    if ends_with_the_app {
        said.push(look.tr("scan-ends-with-the-app"));
    }
    said.join(" \u{b7} ")
}

/// Why the scan button does nothing, in words: none for one that starts a
/// scan, says where it is, or is reading its cost.
pub fn button_reason(button: &Button, now: Epoch, look: &Look) -> Option<String> {
    Some(match button {
        Button::Scan | Button::ScanAgain { .. } | Button::Going(_) => return None,
        Button::Counting => look.tr("profile-scan-counting"),
        Button::Busy(Some(other)) => {
            look.tr_with("profile-scan-busy-of", &[("account", &handle(other))])
        }
        Button::Busy(None) => look.tr("profile-scan-busy"),
        Button::Held { until: Some(until) } => look.tr_with(
            "profile-scan-held",
            &[("until", &words::until_words(*until, now, look))],
        ),
        Button::Held { until: None } => look.tr("profile-scan-held-unknown"),
        Button::Offline => look.tr("profile-scan-offline"),
        Button::NoSnob => look.tr("profile-scan-no-snob"),
        Button::Private => look.tr("profile-scan-private"),
        Button::Unnamed => look.tr("profile-scan-unnamed"),
    })
}

/// What the line under the counters says of the scan stored, `told` how
/// the last one followed here ended: **an earlier whole scan is said
/// dated beside why the latest did not finish**, and none of the short
/// scan's crossings is shown.
pub fn stored_words(kept: Option<&Scan>, told: Option<&Told>, now: Epoch, look: &Look) -> String {
    let line = scan::line(kept);
    let mut said = Vec::new();
    match told {
        Some(Told::Unchanged) => said.push(look.tr("scan-unchanged")),
        Some(Told::Stopped) => said.push(look.tr("scan-stopped")),
        Some(Told::Failed(code)) => {
            said.push(look.tr_with("scan-short-failed", &[("code", &code.to_string())]));
        }
        Some(Told::Short(side, why)) if !matches!(line, Line::WholeBefore { .. }) => {
            said.push(words::short_words(*side, *why, now, look));
        }
        Some(Told::Apart) if line != Line::Apart => said.push(look.tr("scan-short-apart")),
        _ => {}
    }
    match line {
        Line::Whole { at, read } => {
            said.push(scanned_words(at, now, look));
            said.push(read_words(read, look));
        }
        Line::WholeBefore { at, latest } => {
            said.push(look.tr_with(
                "profile-scan-whole-before",
                &[("when", &words::when_words(at, now, look))],
            ));
            let (side, _, why) = latest;
            said.push(look.tr("scan-latest-unfinished"));
            said.push(words::short_words(side, why, now, look));
        }
        Line::Apart => said.push(look.tr("scan-short-apart")),
        Line::Nothing | Line::Missing(_) => {}
    }
    said.join(" ")
}

/// What a profile's scan says of itself, and whether it warns.
pub(crate) struct ScanSaid {
    pub words: String,
    pub warned: bool,
}

/// What `row`'s scan says: where the one going is, or why none starts,
/// then what is stored of the last one (`kept`), how it ended first.
pub(crate) fn scan_said(row: &ScanRow, kept: Option<&Scan>, now: Epoch, look: &Look) -> ScanSaid {
    if matches!(row.button, Button::Going(_)) {
        return ScanSaid {
            words: going_words(row.progress.as_ref(), row.ends_with_the_app, now, look),
            warned: false,
        };
    }
    let mut said = Vec::new();
    let mut warned = false;
    if let Some(why) = &row.refused {
        said.push(crate::ui::shell::not_started_words(why, now, look));
        warned = true;
    }
    if matches!(
        row.button,
        Button::Busy(_) | Button::NoSnob | Button::Unnamed
    ) {
        said.extend(button_reason(&row.button, now, look));
    }
    warned = warned
        || matches!(scan::line(kept), Line::WholeBefore { .. } | Line::Apart)
        || matches!(
            row.told,
            Some(Told::Short(..) | Told::Failed(_) | Told::Apart)
        );
    let stored = stored_words(kept, row.told.as_ref(), now, look);
    if !stored.is_empty() {
        said.push(stored);
    }
    ScanSaid {
        words: said.join(" "),
        warned,
    }
}

/// How many of each list a scan read, each count of one said by its own
/// message.
pub(crate) fn read_words(read: (u64, u64), look: &Look) -> String {
    let language = look.texts.language();
    let part = |id: &'static str, count: u64| {
        look.tr_count(id, count, &[("count", &grouped(count, language))])
    };
    look.tr_with(
        "profile-scan-read",
        &[
            ("followers", &part("profile-scan-read-followers", read.0)),
            ("following", &part("profile-scan-read-following", read.1)),
        ],
    )
}

/// When the scan stored was made: its time alone today, yesterday's said
/// so, and its day before that.
pub(crate) fn scanned_words(at: Epoch, now: Epoch, look: &Look) -> String {
    let time = words::clock_words(at, look);
    let hour = hour_written(&time);
    match words::day_of(at, now) {
        Day::Today => look.tr_count("people-scanned-today", hour, &[("time", &time)]),
        Day::Yesterday => look.tr_count("people-scanned-yesterday", hour, &[("time", &time)]),
        day => look.tr_count(
            "people-scanned-on",
            hour,
            &[("time", &time), ("date", &words::day_words(&day, look))],
        ),
    }
}

/// The hour a time of day is written with, which some languages say in the
/// singular at one.
fn hour_written(time: &str) -> u64 {
    let digits: String = time.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::system::Settings;

    fn speaking(locale: &str) -> Look {
        Look::of(
            Settings {
                locale: locale.to_string(),
                ..Settings::default()
            },
            false,
        )
    }

    /// A moment as a test build's clock says it, in UTC.
    #[cfg(feature = "testing")]
    fn at(moment: &str) -> Epoch {
        let at = jiff::civil::DateTime::strptime("%Y-%m-%d %H:%M", moment).unwrap();
        Epoch::new(
            jiff::tz::TimeZone::UTC
                .to_timestamp(at)
                .unwrap()
                .as_second(),
        )
    }

    #[test]
    fn a_length_of_time_is_said_in_minutes_or_hours_and_minutes() {
        let en = speaking("en");
        assert_eq!(span_words(20, &en), "1 min");
        assert_eq!(span_words(900, &en), "15 min");
        assert_eq!(span_words(3_600, &en), "1 h");
        assert_eq!(span_words(4_500, &en), "1 h 15 min");
    }

    #[test]
    fn the_question_says_its_counts_of_one_by_a_message_of_their_own_in_both_languages() {
        let now = Epoch::new(1_790_000_000);
        for (locale, accounts, days, left) in [
            (
                "en",
                "Up to 1 account",
                "About a day: it waits for the day's accounts once",
                "1 account left to read today",
            ),
            (
                "es",
                "Hasta 1 cuenta", // i18n-allow
                "Un día, más o menos: espera una vez a las cuentas del día", // i18n-allow
                "Queda 1 cuenta por leer hoy", // i18n-allow
            ),
        ] {
            let look = speaking(locale);
            assert_eq!(said_words(&Said::Accounts(1), now, &look), accounts);
            assert_eq!(said_words(&Said::Days(1), now, &look), days);
            assert_eq!(said_words(&Said::Left(1), now, &look), left);
        }
        let en = speaking("en");
        assert_eq!(
            said_words(&Said::Accounts(10_180), now, &en),
            "Up to 10,180 accounts"
        );
        assert_eq!(
            said_words(&Said::Time(900, 1_800), now, &en),
            "About 15 min to 30 min of reading"
        );
        assert_eq!(
            said_words(&Said::Days(5), now, &en),
            "About 5 days: it waits for the day's accounts 5 times"
        );
    }

    #[cfg(feature = "testing")]
    #[test]
    fn a_wait_that_ends_tomorrow_says_tomorrow_in_both_languages() {
        let now = at("2026-09-21 12:00");
        let waiting = Phase::WaitingForTheDay {
            until: at("2026-09-22 09:30"),
        };
        assert_eq!(
            phase_words(&waiting, now, &speaking("en")),
            "Waiting for the day's accounts, until tomorrow at 09:30"
        );
        assert_eq!(
            phase_words(&waiting, now, &speaking("es")),
            "Esperando a las cuentas del día, hasta mañana a las 09:30" // i18n-allow
        );
        let resting = Phase::Resting {
            until: at("2026-09-22 01:05"),
        };
        assert_eq!(
            phase_words(&resting, now, &speaking("es")),
            "Descansando como lo haría una persona, hasta mañana a la 01:05" // i18n-allow
        );
        assert_eq!(
            phase_words(&resting, now, &speaking("en")),
            "Resting as a person would, until tomorrow at 01:05"
        );
    }

    #[test]
    fn a_scan_that_read_one_of_each_list_says_each_in_the_singular_in_both_languages() {
        assert_eq!(
            read_words((1, 1), &speaking("en")),
            "1 follower and 1 following read."
        );
        assert_eq!(
            read_words((1, 1), &speaking("es")),
            "Se leyeron 1 seguidor y 1 seguido." // i18n-allow
        );
        assert_eq!(
            read_words((1_204, 380), &speaking("en")),
            "1,204 followers and 380 following read."
        );
    }

    #[test]
    fn a_scan_going_says_its_list_how_far_and_how_long_it_has_left() {
        let en = speaking("en");
        let now = Epoch::new(1_790_000_000);
        let progress = ScanProgress {
            reading: Some(Side::Following),
            read: 140,
            of: Some(380),
            left: Some((120, 180)),
            ..ScanProgress::default()
        };
        assert_eq!(
            going_words(Some(&progress), false, now, &en),
            "Reading the following: 140 of 380 \u{b7} About 3 min left"
        );
        assert_eq!(
            going_words(None, true, now, &en),
            "Starting the scan\u{2026} \u{b7} This scan stops if the app is closed."
        );
    }
    #[cfg(feature = "testing")]
    #[test]
    fn a_scan_of_today_says_its_time_alone_and_one_of_another_day_its_day_too_in_both_languages() {
        // A Thursday.
        let now = at("2026-09-17 10:00");
        let (en, es) = (speaking("en"), speaking("es"));
        for (scanned, english, spanish) in [
            (
                "2026-09-17 15:05",
                "Last scan at 15:05.",
                "Último escaneo a las 15:05.", // i18n-allow
            ),
            (
                "2026-09-17 01:05",
                "Last scan at 01:05.",
                "Último escaneo a la 01:05.", // i18n-allow
            ),
            (
                "2026-09-16 01:05",
                "Last scan yesterday at 01:05.",
                "Último escaneo ayer a la 01:05.", // i18n-allow
            ),
            (
                "2026-09-14 09:30",
                "Last scan on Monday at 09:30.",
                "Último escaneo el lunes a las 09:30.", // i18n-allow
            ),
            (
                "2026-09-10 12:00",
                "Last scan on September 10 at 12:00.",
                "Último escaneo el 10 de septiembre a las 12:00.", // i18n-allow
            ),
            (
                "2025-12-31 23:59",
                "Last scan on December 31, 2025 at 23:59.",
                "Último escaneo el 31 de diciembre de 2025 a las 23:59.", // i18n-allow
            ),
        ] {
            assert_eq!(scanned_words(at(scanned), now, &en), english);
            assert_eq!(scanned_words(at(scanned), now, &es), spanish);
        }
    }

    #[test]
    fn the_hour_is_the_digits_a_time_begins_with() {
        assert_eq!(hour_written("01:05"), 1);
        assert_eq!(hour_written("1:05 AM"), 1);
        assert_eq!(hour_written("14:13"), 14);
        assert_eq!(hour_written(""), 0);
    }
}

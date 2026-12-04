//! The title Home greets the person with: a pure choice among the messages of
//! `greeting-*` from the hour, the day, the person's first name and a seed.
//! **The same four give the same greeting**, so a screen drawn again never
//! changes it; it changes with the time of day and from one day to the next.
//! No window and no clock here: the view reads the moment (`ui::now`).

/// Where in the day an hour falls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Slot {
    Morning,
    Afternoon,
    Evening,
    Night,
}

impl Slot {
    pub fn of(hour: u8) -> Self {
        match hour {
            6..=11 => Self::Morning,
            12..=19 => Self::Afternoon,
            20..=23 => Self::Evening,
            _ => Self::Night,
        }
    }
}

/// What a greeting does with the name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Name {
    /// It names `$name`; with none the message `{id}-plain` is said.
    Optional,
    /// It names `$name` and is left out when there is none.
    Needs,
    /// It has no name in it.
    No,
}

struct Entry {
    id: &'static str,
    /// The slot it belongs to, or any.
    slot: Option<Slot>,
    name: Name,
}

const fn entry(id: &'static str, slot: Option<Slot>, name: Name) -> Entry {
    Entry { id, slot, name }
}

const ENTRIES: [Entry; 19] = [
    entry("greeting-morning", Some(Slot::Morning), Name::Optional),
    entry(
        "greeting-morning-fresh",
        Some(Slot::Morning),
        Name::Optional,
    ),
    entry("greeting-afternoon", Some(Slot::Afternoon), Name::Optional),
    entry(
        "greeting-afternoon-day",
        Some(Slot::Afternoon),
        Name::Optional,
    ),
    entry("greeting-evening", Some(Slot::Evening), Name::Optional),
    entry("greeting-evening-end", Some(Slot::Evening), Name::Optional),
    entry("greeting-night", Some(Slot::Night), Name::Optional),
    entry("greeting-night-up", Some(Slot::Night), Name::Optional),
    entry("greeting-night-late", Some(Slot::Night), Name::No),
    entry("greeting-hello", None, Name::Optional),
    entry("greeting-back", None, Name::Optional),
    entry("greeting-nice", None, Name::Needs),
    entry("greeting-scan", None, Name::Optional),
    entry("greeting-followers", None, Name::Optional),
    entry("greeting-unfollowers", None, Name::No),
    entry("greeting-stories", None, Name::Optional),
    entry("greeting-reels", None, Name::Optional),
    entry("greeting-circle", None, Name::Optional),
    entry("greeting-fans", None, Name::No),
];

/// A greeting chosen: the message to say and the name to put in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Greeting {
    pub id: String,
    pub name: Option<String>,
}

/// The longest first name that is greeted by.
const LONGEST_NAME: usize = 24;

/// The first name of a full name: its first word, or none when there is no
/// word or it is too long to read as a name.
pub fn first_name(full_name: Option<&str>) -> Option<String> {
    let word = full_name?.split_whitespace().next()?;
    (word.chars().count() <= LONGEST_NAME).then(|| word.to_string())
}

/// SplitMix64: bits that look random from a counter.
fn mix(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

/// The greeting for `hour` (0 to 23) of the day numbered `day`, for a person
/// called `name` (their first name, when there is one), `seed` telling people
/// apart. **Half the days it is one of the hour's own** (morning, night...),
/// otherwise one of the rest.
pub fn pick(hour: u8, day: i64, name: Option<&str>, seed: u64) -> Greeting {
    let slot = Slot::of(hour);
    let said = |entry: &&Entry| name.is_some() || entry.name != Name::Needs;
    let own: Vec<&Entry> = ENTRIES
        .iter()
        .filter(|entry| entry.slot == Some(slot))
        .filter(said)
        .collect();
    let rest: Vec<&Entry> = ENTRIES
        .iter()
        .filter(|entry| entry.slot.is_none())
        .filter(said)
        .collect();
    let drawn = mix(mix(seed) ^ (day as u64));
    let pool = if drawn & 1 == 0 && !own.is_empty() {
        &own
    } else {
        &rest
    };
    let chosen = pool[(drawn >> 1) as usize % pool.len()];
    match (chosen.name, name) {
        (Name::No, _) => Greeting {
            id: chosen.id.to_string(),
            name: None,
        },
        (_, Some(name)) => Greeting {
            id: chosen.id.to_string(),
            name: Some(name.to_string()),
        },
        (_, None) => Greeting {
            id: format!("{}-plain", chosen.id),
            name: None,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Texts;
    use std::collections::HashSet;

    #[test]
    fn the_hours_fall_in_their_slots() {
        let slots: Vec<_> = [0, 5, 6, 11, 12, 19, 20, 23]
            .into_iter()
            .map(Slot::of)
            .collect();
        assert_eq!(
            slots,
            [
                Slot::Night,
                Slot::Night,
                Slot::Morning,
                Slot::Morning,
                Slot::Afternoon,
                Slot::Afternoon,
                Slot::Evening,
                Slot::Evening
            ]
        );
    }

    #[test]
    fn the_same_hour_day_name_and_seed_give_the_same_greeting() {
        for hour in 0..24 {
            assert_eq!(
                pick(hour, 20_000, Some("Ana"), 7),
                pick(hour, 20_000, Some("Ana"), 7)
            );
        }
    }

    #[test]
    fn the_greeting_changes_over_the_days_and_between_people() {
        let days: HashSet<_> = (0..60)
            .map(|day| pick(9, 20_000 + day, Some("Ana"), 7).id)
            .collect();
        assert!(days.len() >= 6, "{days:?}");
        let people: HashSet<_> = (0..60)
            .map(|seed| pick(9, 20_000, Some("Ana"), seed).id)
            .collect();
        assert!(people.len() >= 6, "{people:?}");
    }

    #[test]
    fn the_hour_s_own_greetings_come_up_and_only_at_their_hour() {
        let ids = |hour| -> Vec<String> {
            (0..200)
                .map(|day| pick(hour, day, Some("Ana"), 1).id)
                .collect()
        };
        assert!(ids(3).iter().any(|id| id.starts_with("greeting-night")));
        assert!(ids(10).iter().all(|id| !id.starts_with("greeting-night")));
        assert!(ids(10).iter().any(|id| id.starts_with("greeting-morning")));
        assert!(ids(14).iter().all(|id| !id.starts_with("greeting-morning")));
        assert!(ids(21).iter().any(|id| id.starts_with("greeting-evening")));
        assert!(
            ids(15)
                .iter()
                .any(|id| id.starts_with("greeting-afternoon"))
        );
    }

    #[test]
    fn with_no_name_a_greeting_never_needs_one() {
        for day in 0..200 {
            for hour in [2, 9, 15, 22] {
                let greeting = pick(hour, day, None, 3);
                assert_eq!(greeting.name, None);
                assert!(!greeting.id.starts_with("greeting-nice"));
            }
        }
    }

    #[test]
    fn a_name_is_the_first_word_of_the_full_name() {
        assert_eq!(first_name(Some("Dennis Garcia")).as_deref(), Some("Dennis"));
        assert_eq!(first_name(Some("  Ana ")).as_deref(), Some("Ana"));
        assert_eq!(first_name(Some("Lena")).as_deref(), Some("Lena"));
        assert_eq!(first_name(Some("   ")), None);
        assert_eq!(first_name(Some("")), None);
        assert_eq!(first_name(None), None);
        assert_eq!(first_name(Some(&"x".repeat(LONGEST_NAME + 1))), None);
    }

    #[test]
    fn every_greeting_is_written_in_every_language_with_and_without_a_name() {
        for locale in ["en", "es"] {
            let texts = Texts::of(locale);
            for entry in &ENTRIES {
                let named = texts.tr_with(entry.id, &[("name", "Ana")]);
                assert_ne!(named, entry.id, "{locale} lacks {}", entry.id);
                assert_eq!(
                    named.contains("Ana"),
                    entry.name != Name::No,
                    "{locale}: {named}"
                );
                if entry.name == Name::Optional {
                    let plain = format!("{}-plain", entry.id);
                    assert_ne!(texts.tr(&plain), plain, "{locale} lacks {plain}");
                }
            }
        }
    }
}

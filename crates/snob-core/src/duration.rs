use std::time::Duration;

pub fn parse(text: &str) -> Result<Duration, String> {
    let text = text.trim();
    let (number, factor) = match text.chars().last() {
        Some('s') => (&text[..text.len() - 1], 1),
        Some('m') => (&text[..text.len() - 1], 60),
        Some('h') => (&text[..text.len() - 1], 3600),
        Some('d') => (&text[..text.len() - 1], 86_400),
        Some('w') => (&text[..text.len() - 1], 604_800),
        Some(c) if c.is_ascii_digit() => (text, 1),
        _ => return Err(unreadable(text)),
    };

    let value: u64 = number.trim().parse().map_err(|_| unreadable(text))?;

    let seconds = value
        .checked_mul(factor)
        .filter(|s| i64::try_from(*s).is_ok())
        .ok_or_else(|| format!("\"{text}\" is too long to be a duration"))?;

    Ok(Duration::from_secs(seconds))
}

fn unreadable(text: &str) -> String {
    format!("\"{text}\" is not a valid duration (try 30m, 6h, 2d or 2w)")
}

pub fn format(duration: Duration) -> String {
    let seconds = duration.as_secs();
    if seconds == 0 {
        return "0".to_string();
    }
    for (unit, size) in [('w', 604_800), ('d', 86_400), ('h', 3_600), ('m', 60)] {
        if seconds.is_multiple_of(size) {
            return format!("{}{unit}", seconds / size);
        }
    }
    format!("{seconds}s")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_parses_the_usual_durations() {
        assert_eq!(parse("30m").unwrap(), Duration::from_secs(1_800));
        assert_eq!(parse("6h").unwrap(), Duration::from_secs(21_600));
        assert_eq!(parse("2d").unwrap(), Duration::from_secs(172_800));
        assert_eq!(parse("45s").unwrap(), Duration::from_secs(45));
        assert_eq!(parse("90").unwrap(), Duration::from_secs(90));
        assert_eq!(parse(" 6h ").unwrap(), Duration::from_secs(21_600));
    }

    #[test]
    fn it_parses_weeks() {
        assert_eq!(parse("1w").unwrap(), Duration::from_secs(604_800));
        assert_eq!(parse("2w").unwrap(), Duration::from_secs(1_209_600));
    }

    #[test]
    fn it_rejects_what_is_not_a_duration() {
        for bad in ["", "h", "six hours", "6x", "-3h", "6.5h", "w"] {
            assert!(parse(bad).is_err(), "\"{bad}\" should be rejected");
        }
    }

    #[test]
    fn a_duration_too_long_to_hold_is_refused_rather_than_wrapped() {
        assert!(parse(&format!("{}w", u64::MAX)).is_err());
    }

    #[test]
    fn a_duration_no_timestamp_could_be_compared_against_is_refused_too() {
        let past_i64 = (i64::MAX as u64) / 604_800 + 1;
        let text = format!("{past_i64}w");

        assert!(
            past_i64.checked_mul(604_800).is_some(),
            "the point of this case is that it fits in a u64"
        );
        assert!(parse(&text).is_err(), "{text} parsed");

        let largest = (i64::MAX as u64) / 604_800;
        assert_eq!(
            parse(&format!("{largest}w")).unwrap().as_secs(),
            largest * 604_800
        );
    }

    #[test]
    fn writing_and_reading_back_gives_the_same_duration() {
        for text in ["0", "45s", "30m", "6h", "2d", "2w"] {
            let parsed = parse(text).unwrap();
            assert_eq!(parse(&format(parsed)).unwrap(), parsed, "{text}");
        }
    }

    #[test]
    fn it_writes_the_unit_somebody_would_have_typed() {
        assert_eq!(format(Duration::from_secs(21_600)), "6h");
        assert_eq!(format(Duration::from_secs(1_209_600)), "2w");
        assert_eq!(format(Duration::from_secs(90)), "90s");
        assert_eq!(format(Duration::from_secs(0)), "0");
    }

    use proptest::prelude::*;

    proptest! {
        #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::with_cases(256) })]

        #[test]
        fn parsing_a_duration_never_panics_on_any_text(
            text in prop_oneof![
                any::<String>(),
                "[0-9smhdwSMHDW +-]{0,32}",
            ],
        ) {
            let _ = parse(&text);
        }

        #[test]
        fn formatting_and_parsing_a_duration_round_trips(secs in 0u64..=(i64::MAX as u64)) {
            let duration = Duration::from_secs(secs);
            prop_assert_eq!(parse(&format(duration)), Ok(duration));
        }

        #[test]
        fn parsing_formatting_and_reparsing_a_duration_gives_the_same_value(
            text in "[ 0-9smhdw]{0,24}",
        ) {
            if let Ok(duration) = parse(&text) {
                prop_assert_eq!(parse(&format(duration)), Ok(duration));
            }
        }
    }
}

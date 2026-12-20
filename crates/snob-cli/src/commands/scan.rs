use anyhow::Result;
use snob_core::Epoch;
use snob_core::filters::Filter;
use snob_core::model::{ListKind, User};
use snob_core::outcome::Outcome;
use snob_engine::actions::lists::cross::Counts;
use snob_engine::actions::lists::scan::{self as scanning, Scan};
use snob_engine::actions::lists::{self as engine, ListOutcome, people};
use snob_engine::api;
use snob_engine::foundations::sentences;
use snob_engine::local::paths::AccountPaths;
use snob_engine::local::secrets::SecretStore;
use snob_engine::session::app::{Acting, Viewer};

use crate::cli::{Format, ScanArgs};
use crate::commands::common::{self, Destination};
use crate::output::Rendered;
#[cfg(feature = "xlsx")]
use crate::output::xlsx::Cell;
use crate::report;
use crate::{output, ui};

const NAMES_SHOWN: usize = 3;

fn values(counts: Counts) -> [usize; 5] {
    [
        counts.followers,
        counts.following,
        counts.friends,
        counts.fans,
        counts.unfollowers,
    ]
}

struct Summary<'a> {
    counts: Counts,
    target: &'a str,
    explicit_target: bool,
    filtered: bool,
    followed_by: Option<&'a [User]>,
    followed_by_at: Option<Epoch>,
    followers: &'a ListOutcome,
    following: &'a ListOutcome,
}

pub async fn run(args: ScanArgs, store: SecretStore, paths: &AccountPaths) -> Result<Outcome> {
    if args.walk.dry_run {
        return crate::commands::dry_run::run(
            &args.walk,
            &args.target,
            &args.output,
            snob_engine::api::lists::dry_run::Walks::Scan,
        )
        .await;
    }
    let (filter, destination, browses) = common::prepare(&args.filter, &args.output, &args.browse)?;

    if browses && args.agent.confirmed_via.is_none() {
        let mut app = common::open(&args.walk, &store.session_of(paths), paths)?;
        let scanned = scan(&mut app, engine::ListQuery::from(&args), &filter).await?;
        not_shown(&scanned, &destination);
        return browse(app, scanned, &args, &filter, &store, paths).await;
    }

    let who = crate::front::who();
    let progress = common::shows_progress(&args.walk);
    let yes = common::yes(&args.walk, &args.agent, paths.pk());
    let scanned = if args.walk.offline {
        let request = api::lists::stored_scan::Request {
            target: args.target.clone(),
            filter,
            max_age: args.walk.max_age,
            is: None,
        };
        crate::case::try_run_with::<api::lists::StoredScan>(who, progress, yes, request).await
    } else {
        let request = api::lists::scan::Request {
            walk: common::walk_of(&args.target, &args.walk),
            filter,
        };
        crate::case::try_run_with::<api::lists::Scan>(who, progress, yes, request).await
    }
    .map_err(|failure| common::in_a_walks_words(failure, args.target.as_deref()))?;

    not_shown(&scanned, &destination);
    render_to(&summary(&scanned, args.target.is_some()), &destination)?;
    closing_line(&scanned, None);
    Ok(Outcome::Ok)
}

fn not_shown(scanned: &Scan, destination: &Destination) {
    let note = match &scanned.in_common {
        people::FollowedBy::Stale { .. } => {
            "Who you both follow is not shown: the stored list of your own following is older \
             than --max-age. Run \"snob following\" to bring it up to date."
        }
        people::FollowedBy::NothingStored => {
            "Who you both follow is not shown: nothing of your own following is stored yet. \
             Run \"snob following\" once and it will appear from then on."
        }
        people::FollowedBy::Own | people::FollowedBy::Current(_) => return,
    };
    if destination.is_interactive() {
        ui::info(note);
    }
}

fn summary(scanned: &Scan, explicit_target: bool) -> Summary<'_> {
    Summary {
        counts: scanned.counts,
        target: &scanned.target,
        explicit_target,
        filtered: scanned.filtered,
        followed_by: scanned.followed_by.as_deref(),
        followed_by_at: scanned.followed_by_at(),
        followers: &scanned.scanned.followers_outcome,
        following: &scanned.scanned.following_outcome,
    }
}

async fn scan(app: &mut Acting, query: engine::ListQuery, filter: &Filter) -> Result<Scan> {
    scanning::read(app, &query, filter)
        .await
        .map_err(common::incomplete_in_words)
}

async fn browse(
    app: Box<Acting>,
    scanned: Scan,
    args: &ScanArgs,
    filter: &Filter,
    store: &SecretStore,
    paths: &AccountPaths,
) -> Result<Outcome> {
    common::switching(
        (app, scanned),
        async |(app, scanned): &mut (Box<Acting>, Scan), note: String| {
            let engine::cross::Scanned {
                followers,
                following,
                ..
            } = &*scanned.scanned;
            let sets = ui::people::scan_sets(followers, following, filter);
            let shelf = ui::people::Shelf::tray(
                format!("scan of @{}", scanned.target),
                &sets,
                app.viewer().clone(),
            );
            let rewalk = ui::people::Rewalk {
                secrets: store,
                paths,
                what: format!("followers and following of @{}", scanned.target),
                requests: common::rewalk_cost(
                    app,
                    scanned.scanned.followers_outcome.account_pk,
                    &[
                        (ListKind::Followers, followers.len()),
                        (ListKind::Following, following.len()),
                    ],
                )?,
            };
            ui::people::browse(app, &shelf, &rewalk, note).await
        },
        async |(app, scanned): &(Box<Acting>, Scan), to: Viewer| {
            common::rewalk(
                store,
                paths,
                app.viewer(),
                scanned.name.as_deref(),
                &to,
                common::shows_progress(&args.walk),
                async |app: &mut Acting, name: String| {
                    let query = engine::ListQuery {
                        target: Some(name),
                        ..engine::ListQuery::from(args)
                    };
                    scan(app, query, filter).await
                },
            )
            .await
        },
        |(app, scanned): &(Box<Acting>, Scan), several: bool| {
            closing_line(scanned, several.then(|| app.viewer()));
        },
    )
    .await
}

fn closing_line(scanned: &Scan, whom: Option<&Viewer>) {
    let mut line = format!("account summary of @{}", scanned.target);
    if let Some(whom) = whom {
        line.push_str(&format!(" as {}", whom.label()));
    }
    line.push_str(&format!(
        " - {}",
        report::count(scanned.requests(), "request")
    ));
    if scanned.filtered {
        line.push_str(" - filters active: the counts reflect them");
    }
    ui::info(&line);
}

pub(crate) const NOT_THERE: &str = "they were not there at all";

#[cfg(test)]
fn summarize(followers: &[User], following: &[User], filter: &Filter) -> Counts {
    engine::cross::counts(followers, following, |u| filter.allows(u))
}

fn render_to(summary: &Summary<'_>, destination: &Destination) -> Result<()> {
    let hints = destination.format() == Format::Table && destination.is_interactive();
    destination.write_rendered(&render(summary, destination.format(), hints)?)
}

fn render(summary: &Summary<'_>, format: Format, hints: bool) -> Result<Rendered> {
    #[cfg(not(feature = "xlsx"))]
    if format == Format::Xlsx {
        anyhow::bail!(output::NO_XLSX);
    }
    #[cfg(feature = "xlsx")]
    if format == Format::Xlsx {
        return Ok(Rendered::Bytes(output::xlsx::single_row_workbook(
            &ROW_HEADER,
            row_cells(summary),
        )?));
    }
    Ok(Rendered::Text(match format {
        Format::Table => text_table(summary, hints),
        Format::Json | Format::Ndjson => {
            let object = snob_core::doc::json(&document(summary));
            let mut s = if format == Format::Json {
                serde_json::to_string_pretty(&object)?
            } else {
                serde_json::to_string(&object)?
            };
            s.push('\n');
            s
        }
        Format::Md => output::md::summary(
            summary.target,
            summary.filtered,
            followed_by_line(summary).as_deref(),
            &labeled(summary),
        ),
        Format::Csv => output::csv::single_row(&ROW_HEADER, &row_fields(summary))?,
        Format::Xlsx => unreachable!(),
    }))
}

fn followed_by_line(summary: &Summary<'_>) -> Option<String> {
    let people = summary.followed_by?;
    let names = report::name_a_few(people, NAMES_SHOWN)?;
    Some(match summary.followed_by_at {
        Some(taken_at) => format!(
            "Followed by {names}, as of {}",
            sentences::stored_on(taken_at)
        ),
        None => format!("Followed by {names}"),
    })
}

fn text_table(summary: &Summary<'_>, hints: bool) -> String {
    let c = summary.counts;
    let width = values(c)
        .into_iter()
        .map(|n| n.to_string().len())
        .max()
        .unwrap_or(1);
    let suffix = if summary.explicit_target {
        format!(" {}", summary.target)
    } else {
        String::new()
    };

    let mut rows = Vec::new();
    if let Some(line) = followed_by_line(summary) {
        rows.push(line);
        rows.push(String::new());
    }
    rows.push(format!("{:<14}@{}", "Account:", summary.target));
    rows.push(format!("{:<14}{:<width$}", "Followers:", c.followers));
    rows.push(format!("{:<14}{:<width$}", "Following:", c.following));

    for (label, count, command) in [
        ("Friends:", c.friends, "friends"),
        ("Fans:", c.fans, "fans"),
        ("Unfollowers:", c.unfollowers, "unfollowers"),
    ] {
        let mut row = format!("{label:<14}{count:<width$}");
        if hints {
            row.push_str(&format!("  for details, run \"snob {command}{suffix}\""));
        }
        rows.push(row);
    }

    if summary.followers.is_stored() || summary.following.is_stored() {
        rows.push(String::new());
        rows.push(format!(
            "{:<14}{}",
            "Stored on:",
            report::stored_on_the_older_of(summary.followers.taken_at, summary.following.taken_at)
        ));
    }

    let mut s = String::new();
    for row in rows {
        s.push_str(row.trim_end());
        s.push('\n');
    }
    s
}

const ROW_HEADER: [&str; 12] = [
    "target",
    "filtered",
    "followers",
    "following",
    "friends",
    "fans",
    "unfollowers",
    "followed_by",
    "followers_source",
    "followers_taken_at",
    "following_source",
    "following_taken_at",
];

fn followed_by_count(summary: &Summary<'_>) -> Option<usize> {
    summary.followed_by.map(<[User]>::len)
}

fn row_fields(summary: &Summary<'_>) -> Vec<String> {
    let mut fields = vec![summary.target.to_string(), summary.filtered.to_string()];
    fields.extend(values(summary.counts).map(|n| n.to_string()));
    fields.push(
        followed_by_count(summary)
            .map(|n| n.to_string())
            .unwrap_or_default(),
    );
    for outcome in [summary.followers, summary.following] {
        fields.push(source_token(outcome).to_string());
        fields.push(outcome.taken_at.to_string());
    }
    fields
}

#[cfg(feature = "xlsx")]
fn row_cells(summary: &Summary<'_>) -> Vec<Cell> {
    let mut cells = vec![
        Cell::Text(summary.target.to_string()),
        Cell::Bool(summary.filtered),
    ];
    cells.extend(values(summary.counts).map(|count| Cell::Number(count as f64)));
    cells.push(match followed_by_count(summary) {
        Some(n) => Cell::Number(n as f64),
        None => Cell::Empty,
    });
    for outcome in [summary.followers, summary.following] {
        cells.push(Cell::Text(source_token(outcome).to_string()));
        cells.push(Cell::DateTime(outcome.taken_at));
    }
    cells
}

fn labeled(summary: &Summary<'_>) -> Vec<(&'static str, usize)> {
    let c = summary.counts;
    vec![
        ("Followers", c.followers),
        ("Following", c.following),
        ("Friends", c.friends),
        ("Fans", c.fans),
        ("Unfollowers", c.unfollowers),
    ]
}

fn document(summary: &Summary<'_>) -> snob_core::doc::scan::Scan {
    scanning::document(
        summary.target,
        summary.filtered,
        summary.counts,
        summary
            .followed_by
            .map(|people| (people, summary.followed_by_at)),
        summary.followers,
        summary.following,
    )
}

fn source_token(outcome: &ListOutcome) -> &'static str {
    if outcome.is_stored() {
        "cached"
    } else {
        "fetched"
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use snob_core::Pk;
    use snob_core::filters::Attribute;
    use snob_core::model::StopReason;
    use snob_core::sets;

    #[test]
    fn the_heading_is_filtered_whoever_the_name_came_from() {
        let viewer = Viewer {
            pk: Pk::new(7),
            username: Some("me\u{1b}[2K".into()),
        };

        assert_eq!(scanning::named(Some("@gh\u{1b}[2K"), &viewer), "gh[2K");
        assert_eq!(scanning::named(None, &viewer), "me[2K");

        let nameless = Viewer {
            pk: Pk::new(7),
            username: None,
        };
        assert_eq!(scanning::named(None, &nameless), "7");
    }

    fn user(pk: u64, name: &str) -> User {
        User {
            pk: Pk::new(pk),
            username: name.into(),
            full_name: None,
            is_private: None,
            is_verified: None,
            pfp_url: None,
            pfp_anonymous: None,
            you_follow: None,
            you_requested: None,
        }
    }

    fn verified(pk: u64, name: &str) -> User {
        User {
            is_verified: Some(true),
            ..user(pk, name)
        }
    }

    fn csv_field_at(csv: &str) -> Vec<String> {
        csv::ReaderBuilder::new()
            .has_headers(true)
            .from_reader(csv.as_bytes())
            .records()
            .next()
            .expect("a data row")
            .expect("a readable row")
            .iter()
            .map(str::to_string)
            .collect()
    }

    fn outcome() -> ListOutcome {
        ListOutcome {
            requests: 3,
            started_at: Epoch::new(1_722_699_000),
            taken_at: Epoch::new(1_722_700_000),
            ..ListOutcome::for_test(engine::Provenance::Walked, StopReason::Completed)
        }
    }

    fn summary<'a>(
        counts: Counts,
        explicit_target: bool,
        outcomes: &'a (ListOutcome, ListOutcome),
    ) -> Summary<'a> {
        Summary {
            counts,
            target: "someone",
            explicit_target,
            filtered: false,
            followed_by: None,
            followed_by_at: None,
            followers: &outcomes.0,
            following: &outcomes.1,
        }
    }

    fn counts() -> Counts {
        Counts {
            followers: 301,
            following: 136,
            friends: 104,
            fans: 197,
            unfollowers: 32,
        }
    }

    #[test]
    fn the_counts_partition_both_lists() {
        let following = vec![user(1, "a"), user(2, "b"), user(3, "c")];
        let followers = vec![user(2, "b"), user(3, "c"), user(4, "d")];

        let c = summarize(&followers, &following, &Filter::default());
        assert_eq!(c.unfollowers, 1);
        assert_eq!(c.fans, 1);
        assert_eq!(c.friends, 2);
        assert_eq!(c.unfollowers + c.friends, c.following);
        assert_eq!(c.fans + c.friends, c.followers);
    }

    #[test]
    fn the_identity_survives_filtering() {
        let following = vec![
            user(1, "friend"),
            verified(2, "famous_friend"),
            user(3, "snob"),
            verified(4, "famous_snob"),
        ];
        let followers = vec![
            user(1, "friend"),
            verified(2, "famous_friend"),
            user(5, "fan"),
            verified(6, "famous_fan"),
        ];

        let filter = Filter {
            hide: vec![Attribute::Verified],
            ..Default::default()
        };
        let c = summarize(&followers, &following, &filter);

        assert_eq!(c.unfollowers + c.friends, c.following);
        assert_eq!(c.fans + c.friends, c.followers);
        assert_eq!(c.friends, 1);
        assert_eq!(c.unfollowers, 1);
        assert_eq!(c.fans, 1);
    }

    #[test]
    fn scan_agrees_with_the_set_commands_under_filters() {
        let following = vec![
            user(1, "friend"),
            verified(2, "famous_snob"),
            user(3, "snob"),
        ];
        let followers = vec![user(1, "friend"), user(4, "fan")];
        let filter = Filter {
            hide: vec![Attribute::Verified],
            ..Default::default()
        };

        let set_command = filter.apply(sets::difference(&following, &followers)).len();
        let scanned = summarize(&followers, &following, &filter).unfollowers;

        assert_eq!(scanned, set_command);
    }

    fn rendered_text(summary: &Summary<'_>, format: Format, hints: bool) -> String {
        match render(summary, format, hints).unwrap() {
            Rendered::Text(text) => text,
            Rendered::Bytes(_) => panic!("expected text, got bytes"),
        }
    }

    #[test]
    fn the_json_object_carries_the_counts_and_no_hints() {
        let outcomes = (outcome(), outcome());
        let text = rendered_text(&summary(counts(), false, &outcomes), Format::Json, false);

        let parsed: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(parsed["target"], "someone");
        assert_eq!(parsed["counts"]["unfollowers"], 32);
        assert_eq!(parsed["counts"]["followers"], 301);
        assert_eq!(parsed["counts"]["friends"], 104);
        assert_eq!(parsed["lists"]["followers"]["source"], "fetched");
        assert!(!text.contains("for details"));

        let line = rendered_text(&summary(counts(), false, &outcomes), Format::Ndjson, false);
        assert_eq!(line.lines().count(), 1, "ndjson is one object on one line");
    }

    #[test]
    fn hints_appear_only_on_the_table_for_a_terminal() {
        let outcomes = (outcome(), outcome());

        let with = rendered_text(&summary(counts(), false, &outcomes), Format::Table, true);
        assert!(with.contains("for details, run \"snob unfollowers\""));
        assert!(with.contains("for details, run \"snob friends\""));

        let without = rendered_text(&summary(counts(), false, &outcomes), Format::Table, false);
        assert!(!without.contains("for details"));
    }

    #[test]
    fn the_hints_repeat_an_explicit_target() {
        let outcomes = (outcome(), outcome());
        let text = rendered_text(&summary(counts(), true, &outcomes), Format::Table, true);
        assert!(text.contains("for details, run \"snob fans someone\""));
    }

    #[test]
    fn the_hints_never_hand_over_an_unquoted_at_name() {
        let outcomes = (outcome(), outcome());
        let text = rendered_text(&summary(counts(), true, &outcomes), Format::Table, true);

        for line in text.lines().filter(|l| l.contains("run \"snob ")) {
            let command = line.split("run \"snob ").nth(1).unwrap();
            assert!(
                !command.contains('@'),
                "a command written to be typed back carries an at sign: {line}"
            );
        }
        assert!(text.contains("Account:      @someone"), "{text}");
    }

    #[test]
    fn the_row_formats_emit_the_five_counts() {
        let outcomes = (outcome(), outcome());

        let csv = rendered_text(&summary(counts(), false, &outcomes), Format::Csv, false);
        let lines: Vec<_> = csv.lines().collect();
        assert_eq!(lines.len(), 2, "{csv}");
        assert_eq!(lines[0], ROW_HEADER.join(","));
        assert_eq!(
            ROW_HEADER[..8].join(","),
            "target,filtered,followers,following,friends,fans,unfollowers,followed_by"
        );
        let row = csv_field_at(&csv);
        assert_eq!(row[0], "someone");
        assert_eq!(row[1], "false");
        assert_eq!(&row[2..7], ["301", "136", "104", "197", "32"]);
        assert_eq!(row[7], "", "nobody looked, so the cell is empty");

        let md = rendered_text(&summary(counts(), false, &outcomes), Format::Md, false);
        assert!(md.contains("@someone"), "{md}");
        assert!(md.contains("| Unfollowers | 32 |"), "{md}");
        assert!(md.contains("| Friends | 104 |"), "{md}");

        #[cfg(feature = "xlsx")]
        match render(&summary(counts(), false, &outcomes), Format::Xlsx, false).unwrap() {
            Rendered::Bytes(bytes) => assert_eq!(&bytes[..4], b"PK\x03\x04"),
            Rendered::Text(_) => panic!("a workbook is not text"),
        }
        #[cfg(not(feature = "xlsx"))]
        assert!(
            render(&summary(counts(), false, &outcomes), Format::Xlsx, false).is_err(),
            "a build without the format has to say so rather than hand back text"
        );
    }

    #[test]
    fn the_row_repeats_what_the_json_says() {
        let outcomes = (outcome(), outcome());
        let json = rendered_text(&summary(counts(), false, &outcomes), Format::Json, false);
        let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();

        let csv = rendered_text(&summary(counts(), false, &outcomes), Format::Csv, false);
        let fields: Vec<&str> = csv.lines().nth(1).unwrap().split(',').collect();

        for (column, name) in ROW_HEADER.iter().enumerate().take(7).skip(2) {
            assert_eq!(fields[column], parsed["counts"][name].to_string(), "{name}");
        }
    }

    fn with_people<'a>(
        outcomes: &'a (ListOutcome, ListOutcome),
        people: &'a [User],
    ) -> Summary<'a> {
        Summary {
            followed_by: Some(people),
            explicit_target: true,
            ..summary(counts(), true, outcomes)
        }
    }

    #[test]
    fn the_people_you_both_know_open_the_table() {
        let outcomes = (outcome(), outcome());
        let known = vec![user(1, "ana"), user(2, "luis")];
        let text = rendered_text(&with_people(&outcomes, &known), Format::Table, false);

        assert!(text.starts_with("Followed by @ana and @luis\n"), "{text}");
        assert!(text.contains("Account:      @someone"), "{text}");
    }

    #[test]
    fn the_opening_line_says_which_capture_it_came_from() {
        let outcomes = (outcome(), outcome());
        let known = vec![user(1, "ana"), user(2, "luis")];
        let dated = Summary {
            followed_by_at: Some(Epoch::new(1_720_360_320)),
            ..with_people(&outcomes, &known)
        };

        let text = rendered_text(&dated, Format::Table, false);
        assert!(
            text.starts_with(&format!(
                "Followed by @ana and @luis, as of {}\n",
                sentences::stored_on(Epoch::new(1_720_360_320))
            )),
            "{text}"
        );

        let json: serde_json::Value =
            serde_json::from_str(&rendered_text(&dated, Format::Json, false)).unwrap();
        assert_eq!(
            json["followed_by"]["taken_at"].as_i64(),
            Some(1_720_360_320),
            "epoch seconds, the same unit the two lists answer in"
        );
    }

    #[test]
    fn the_row_formats_carry_the_same_provenance_as_the_json() {
        let outcomes = (outcome(), outcome());
        let summary = summary(counts(), false, &outcomes);

        let row = csv_field_at(&rendered_text(&summary, Format::Csv, false));
        let json: serde_json::Value =
            serde_json::from_str(&rendered_text(&summary, Format::Json, false)).unwrap();

        for (i, side) in [(8, "followers"), (10, "following")] {
            assert_eq!(row[i], json["lists"][side]["source"].as_str().unwrap());
            assert_eq!(
                row[i + 1].parse::<i64>().unwrap(),
                json["lists"][side]["taken_at"].as_i64().unwrap()
            );
        }
    }

    #[test]
    fn only_a_stored_pair_says_when_it_was_stored() {
        let walked = (outcome(), outcome());
        let text = rendered_text(&summary(counts(), false, &walked), Format::Table, false);
        assert!(!text.contains("Stored on:"), "{text}");

        let stored = (
            ListOutcome {
                provenance: engine::Provenance::CounterVerified,
                ..outcome()
            },
            outcome(),
        );
        let text = rendered_text(&summary(counts(), false, &stored), Format::Table, false);
        let when = sentences::stored_on(Epoch::new(1_722_700_000));
        assert!(text.contains(&format!("Stored on:    {when}")), "{text}");

        let json: serde_json::Value = serde_json::from_str(&rendered_text(
            &summary(counts(), false, &stored),
            Format::Json,
            false,
        ))
        .unwrap();
        assert_eq!(json["lists"]["followers"]["source"], "cached");
        assert_eq!(json["lists"]["following"]["source"], "fetched");
    }

    #[test]
    fn nobody_in_common_prints_no_line_but_still_counts() {
        let outcomes = (outcome(), outcome());
        let nobody: Vec<User> = Vec::new();
        let summary = with_people(&outcomes, &nobody);

        let text = rendered_text(&summary, Format::Table, false);
        assert!(!text.contains("Followed by"), "{text}");
        assert!(text.starts_with("Account:"), "{text}");

        let csv = rendered_text(&summary, Format::Csv, false);
        assert_eq!(
            csv_field_at(&csv)[7],
            "0",
            "looked and found nobody, which is not the same as not having looked"
        );
    }

    #[test]
    fn not_having_looked_is_an_empty_cell_and_a_null() {
        let outcomes = (outcome(), outcome());
        let unknown = summary(counts(), true, &outcomes);

        let csv = rendered_text(&unknown, Format::Csv, false);
        assert_eq!(
            csv_field_at(&csv)[7],
            "",
            "not having looked is an empty cell, never a zero"
        );

        let json = rendered_text(&unknown, Format::Json, false);
        let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert!(parsed["followed_by"].is_null(), "{json}");
    }

    #[test]
    fn the_json_names_everyone_in_common_not_just_the_first_few() {
        let outcomes = (outcome(), outcome());
        let many: Vec<User> = (1..=6).map(|i| user(i, &format!("u{i}"))).collect();
        let json = rendered_text(&with_people(&outcomes, &many), Format::Json, false);
        let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();

        assert_eq!(parsed["followed_by"]["count"], 6);
        assert_eq!(
            parsed["followed_by"]["accounts"].as_array().unwrap().len(),
            6,
            "the table names a few; the machine format names them all"
        );
    }

    #[test]
    fn the_markdown_summary_opens_with_the_same_line() {
        let outcomes = (outcome(), outcome());
        let known = vec![
            user(1, "ana"),
            user(2, "luis"),
            user(3, "eva"),
            user(4, "j"),
        ];
        let md = rendered_text(&with_people(&outcomes, &known), Format::Md, false);
        assert!(
            md.contains("Followed by @ana, @luis, @eva and 1 other"),
            "{md}"
        );
    }

    #[test]
    fn an_incomplete_list_is_refused_as_not_there() {
        let short = ListOutcome::for_test(engine::Provenance::Walked, StopReason::Truncated);
        for (kind, named) in [
            (ListKind::Followers, "the followers list"),
            (ListKind::Following, "the following list"),
        ] {
            let error = common::require_complete(kind, &short, NOT_THERE)
                .unwrap_err()
                .to_string();
            assert!(error.contains(named), "{error}");
            assert!(error.contains("they were not there at all"), "{error}");
        }
    }
}

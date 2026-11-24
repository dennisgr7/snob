//! `snob scan`: the whole-account summary.

use anyhow::Result;
use snob_core::Epoch;
use snob_core::filters::Filter;
use snob_core::model::{ListKind, User, printable};
use snob_core::sets::ScanSet;
use snob_engine::app::{App, Viewer};
use snob_engine::engine::{self, ListOutcome, people};
use snob_engine::exit::ExitCode;
use snob_store::paths::AccountPaths;
use snob_store::secrets::SecretStore;

use crate::cli::{Format, ScanArgs};
use crate::commands::common::{self, Destination};
use crate::output::Rendered;
#[cfg(feature = "xlsx")]
use crate::output::xlsx::Cell;
use crate::report;
use crate::{output, ui};

/// How many names the opening line puts before it starts counting.
const NAMES_SHOWN: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ScanCounts {
    followers: usize,
    following: usize,
    friends: usize,
    fans: usize,
    unfollowers: usize,
}

impl ScanCounts {
    /// The five counts in the order every format prints them.
    fn values(self) -> [usize; 5] {
        [
            self.followers,
            self.following,
            self.friends,
            self.fans,
            self.unfollowers,
        ]
    }
}

/// Everything the renderer needs, gathered so it can be tested as a pure
/// function.
struct Summary<'a> {
    counts: ScanCounts,
    target: &'a str,
    /// Whether the target was named on the command line.
    explicit_target: bool,
    filtered: bool,
    /// The accounts you follow who also follow this one.
    followed_by: Option<&'a [User]>,
    /// When the capture behind `followed_by` was taken.
    followed_by_at: Option<Epoch>,
    followers: &'a ListOutcome,
    following: &'a ListOutcome,
}

pub async fn run(args: ScanArgs, store: SecretStore, paths: &AccountPaths) -> Result<ExitCode> {
    if args.walk.dry_run {
        let secrets = store.session_of(paths);
        return crate::commands::dry_run::run(
            &args.walk,
            &args.target,
            &args.output,
            &secrets,
            paths,
            &[ListKind::Followers, ListKind::Following],
        );
    }
    let (filter, destination, browses) = common::prepare(&args.filter, &args.output, &args.browse)?;

    let mut app = common::open(&args.walk, &store.session_of(paths), paths)?;
    common::record_agent_act(&mut app, &args.agent, "scan", args.target.as_deref(), None)?;

    let explicit_target = args.target.is_some();
    let viewer = app.viewer().clone();
    let scanned = scan(&mut app, engine::ListQuery::from(&args)).await?;
    let Scanned {
        target,
        followers,
        following,
        followers_outcome,
        following_outcome,
        ..
    } = &scanned;

    // Your own account is excluded rather than unsupported: "who you both know"
    // about yourself is the whole of `snob friends`.
    // Held to the same age bound as every other stored answer in this object.
    let found = people::followed_by(
        app.db(),
        viewer.pk,
        followers,
        followers_outcome.is_own(&viewer),
        args.walk.max_age,
        snob_core::clock::now(),
    )?;
    let note = match &found {
        people::FollowedBy::Stale { .. } => Some(
            "Who you both follow is not shown: the stored list of your own following is older \
             than --max-age. Run \"snob following\" to bring it up to date.",
        ),
        people::FollowedBy::NothingStored => Some(
            "Who you both follow is not shown: nothing of your own following is stored yet. \
             Run \"snob following\" once and it will appear from then on.",
        ),
        people::FollowedBy::Own | people::FollowedBy::Current(_) => None,
    };
    if let Some(note) = note
        && destination.is_interactive()
    {
        ui::info(note);
    }
    let followed_by = match found {
        people::FollowedBy::Current(found) => Some(found),
        _ => None,
    };

    let filtered = !filter.is_empty();
    // Cut by the same filter as the five counts, which the footer promises
    // ("filters active: the counts reflect them"): `--hide verified` still
    // named verified accounts on this one line, in the text and in the JSON.
    let followed_by_people = followed_by
        .as_ref()
        .map(|f| engine::cross::set(&[], &[], ScanSet::FollowedBy, Some(&f.people), &filter));
    let summary = Summary {
        counts: summarize(followers, following, &filter),
        target,
        explicit_target,
        filtered,
        followed_by: followed_by_people.as_deref(),
        followed_by_at: followed_by.as_ref().map(|f| f.taken_at),
        followers: followers_outcome,
        following: following_outcome,
    };

    // The browser instead of the document — the default at a terminal, the
    // decision made above.
    if browses {
        return browse(app, scanned, &args, &filter, &store, paths).await;
    }
    render_to(&summary, &destination)?;
    closing_line(&scanned, filtered, None);
    Ok(ExitCode::Ok)
}

/// Both lists of one account, walked as one account.
struct Scanned {
    /// How the summary names the account.
    target: String,
    /// Its name, for another account to scan it with.
    name: Option<String>,
    followers: Vec<User>,
    following: Vec<User>,
    followers_outcome: ListOutcome,
    following_outcome: ListOutcome,
}

/// Walks both lists `query` asks for as `app`, and refuses what cannot be
/// crossed.
async fn scan(app: &mut App, query: engine::ListQuery) -> Result<Scanned> {
    // The label of the account being summarized, worked out up front so the
    // hints can name it.
    let typed = query.target.clone();
    let target = summary_target(typed.as_deref(), app.viewer());

    if query.cache {
        return kept(app, typed, target);
    }
    // Followers first, mirroring the order `unfollowers` consumes the cache
    // in, and so an incomplete list is found out before the second walk is
    // spent.
    let subject = engine::target::label(app, typed.as_deref());
    let scanned = engine::cross::scan(app, &query, async |app, query, kind| {
        common::walk_named(app, query, kind, &subject, |_| Ok(())).await
    })
    .await;
    app.progress().finish();
    let engine::cross::Scanned {
        followers,
        following,
        followers_outcome,
        following_outcome,
        ..
    } = scanned.map_err(|e| match e.downcast::<engine::cross::Incomplete>() {
        Ok(short) => common::require_complete(short.kind, &short.outcome, NOT_THERE).unwrap_err(),
        Err(other) => other,
    })?;
    let name = common::walked_name(app, typed.as_deref(), followers_outcome.account_pk)?;
    Ok(Scanned {
        target,
        name,
        followers,
        following,
        followers_outcome,
        following_outcome,
    })
}

/// `--offline`: **the stored scan, the newest pair of whole captures of one
/// moment** (`engine::cross::kept_in`), as the app and `snob_scan` with mode
/// `stored` show it; a list read alone since leaves it as it was. Two lists
/// of different moments, or one never stored whole, are refused as a walk
/// served from storage refuses them.
fn kept(app: &mut App, typed: Option<String>, target: String) -> Result<Scanned> {
    let found = engine::target::from_store(app, typed.as_deref(), ListKind::Followers)?;
    let held = app.held()?;
    let viewer = app.viewer().pk;
    // In a cooldown both lists are served for it, as `engine::list` serves
    // them, so a refusal says when it lifts rather than to drop the flag.
    let served_for = if held.is_some() {
        engine::Provenance::Cooldown
    } else {
        engine::Provenance::CacheFlag
    };
    let scanned = match engine::cross::kept_in(app.db(), viewer, found.pk)? {
        engine::cross::Kept::Pair(scanned) => scanned,
        engine::cross::Kept::Apart {
            followers,
            following,
        } => {
            let refused = snob_engine::sentences::refuse_different_moments(
                served_for,
                served_for,
                followers.taken_at.unwrap_or_default(),
                following.taken_at.unwrap_or_default(),
            );
            return Err(match &held {
                Some(held) => dated(refused, held),
                None => refused,
            });
        }
        engine::cross::Kept::Missing(kind) => {
            return Err(match &held {
                Some(held) => snob_engine::sentences::refuse_in_cooldown(
                    held,
                    snob_engine::sentences::Blocked::NothingStored(kind),
                ),
                None => snob_engine::sentences::refuse_nothing_stored(kind, typed.as_deref()),
            });
        }
    };
    let engine::cross::Scanned {
        followers,
        following,
        mut followers_outcome,
        mut following_outcome,
        own_writes,
        ..
    } = scanned;
    if !own_writes.is_empty() {
        app.warn(&snob_engine::sentences::own_writes_applied(
            following_outcome.taken_at,
            &own_writes,
        ));
    }
    for (kind, outcome) in [
        (ListKind::Followers, &mut followers_outcome),
        (ListKind::Following, &mut following_outcome),
    ] {
        if let Some(held) = &held {
            outcome.provenance = engine::Provenance::Cooldown;
            app.warn(&snob_engine::sentences::serving_stored_in_cooldown(
                held,
                kind,
                outcome.taken_at,
            ));
        }
        common::tell_served(app, kind, outcome);
    }
    let name = common::walked_name(app, typed.as_deref(), followers_outcome.account_pk)?;
    Ok(Scanned {
        target,
        name,
        followers,
        following,
        followers_outcome,
        following_outcome,
    })
}

/// A refusal a cooldown is behind, dated by when it lifts, as every such
/// refusal is (`ExitError::with_cooldown_until`).
fn dated(refused: anyhow::Error, held: &snob_engine::facts::Held) -> anyhow::Error {
    match refused.downcast::<snob_engine::exit::ExitError>() {
        Ok(refused) => refused.with_cooldown_until(held.until_ms).into(),
        Err(refused) => refused,
    }
}

/// The scan in the browser, as the account the command runs as and then as each
/// account it is scanned again as.
async fn browse(
    app: Box<App>,
    scanned: Scanned,
    args: &ScanArgs,
    filter: &Filter,
    store: &SecretStore,
    paths: &AccountPaths,
) -> Result<ExitCode> {
    common::switching(
        (app, scanned),
        async |(app, scanned): &mut (Box<App>, Scanned), note: String| {
            let Scanned {
                followers,
                following,
                ..
            } = &*scanned;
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
                    scanned.followers_outcome.account_pk,
                    &[
                        (ListKind::Followers, followers.len()),
                        (ListKind::Following, following.len()),
                    ],
                )?,
            };
            ui::people::browse(app, &shelf, &rewalk, note).await
        },
        async |(app, scanned): &(Box<App>, Scanned), to: Viewer| {
            common::rewalk(
                store,
                paths,
                app.viewer(),
                scanned.name.as_deref(),
                &to,
                common::shows_progress(&args.walk),
                async |app: &mut App, name: String| {
                    let query = engine::ListQuery {
                        target: Some(name),
                        ..engine::ListQuery::from(args)
                    };
                    scan(app, query).await
                },
            )
            .await
        },
        |(app, scanned): &(Box<App>, Scanned), several: bool| {
            closing_line(scanned, !filter.is_empty(), several.then(|| app.viewer()));
        },
    )
    .await
}

/// The line said once the summary or the browser is done with, naming the
/// account it was walked as when the browser showed it as more than one.
fn closing_line(scanned: &Scanned, filtered: bool, whom: Option<&Viewer>) {
    let mut line = format!("account summary of @{}", scanned.target);
    if let Some(whom) = whom {
        line.push_str(&format!(" as {}", whom.label()));
    }
    line.push_str(&format!(
        " - {}",
        report::requests(scanned.followers_outcome.requests + scanned.following_outcome.requests)
    ));
    if filtered {
        line.push_str(" - filters active: the counts reflect them");
    }
    ui::info(&line);
}

/// How this summary names the account it is about.
fn summary_target(typed: Option<&str>, viewer: &snob_engine::app::Viewer) -> String {
    match typed {
        Some(raw) => printable(engine::target::clean(raw)),
        None => viewer
            .safe_username()
            .unwrap_or_else(|| viewer.pk.to_string()),
    }
}

/// What an account missing from either list would be made to look like.
pub(crate) const NOT_THERE: &str = "they were not there at all";

/// The counts go through the same pipeline as the set commands — cross by pk
/// first, then filter — so each derived count is exactly what the matching
/// command prints with the same flags.
fn summarize(followers: &[User], following: &[User], filter: &Filter) -> ScanCounts {
    let engine::cross::Counts {
        followers,
        following,
        friends,
        fans,
        unfollowers,
    } = engine::cross::counts(followers, following, |u| filter.allows(u));
    ScanCounts {
        followers,
        following,
        friends,
        fans,
        unfollowers,
    }
}

fn render_to(summary: &Summary<'_>, destination: &Destination) -> Result<()> {
    // The hints are advice for a person reading along, so they belong to the
    // terminal and not to a file or a pipe.
    let hints = destination.format() == Format::Table && destination.is_interactive();
    destination.write_rendered(&render(summary, destination.format(), hints)?)
}

fn render(summary: &Summary<'_>, format: Format, hints: bool) -> Result<Rendered> {
    #[cfg(not(feature = "xlsx"))]
    if format == Format::Xlsx {
        anyhow::bail!("this build of snob was made without the \"xlsx\" format");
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
            // Every value here is a stable token, never a human-facing
            // string: rewording a message must not be able to break this
            // contract.
            let object = serde_json::json!({
                "target": summary.target,
                "filtered": summary.filtered,
                "counts": {
                    "followers": summary.counts.followers,
                    "following": summary.counts.following,
                    "friends": summary.counts.friends,
                    "fans": summary.counts.fans,
                    "unfollowers": summary.counts.unfollowers,
                },
                "followed_by": summary.followed_by.map(|people| serde_json::json!({
                    "count": people.len(),
                    "accounts": people,
                    // Dated like every other figure here: nothing refreshes
                    // the capture it comes from.
                    "taken_at": summary.followed_by_at,
                })),
                "lists": {
                    "followers": list_object(summary.followers),
                    "following": list_object(summary.following),
                },
            });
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
        // Handled above: it is the one format that is not text.
        Format::Xlsx => unreachable!(),
    }))
}

/// "Followed by @ana, @luis, @eva and 2 others, as of Aug 3 at 14:12".
fn followed_by_line(summary: &Summary<'_>) -> Option<String> {
    let people = summary.followed_by?;
    let names = report::name_a_few(people, NAMES_SHOWN)?;
    // Dated, like the two walked lists below it.
    Some(match summary.followed_by_at {
        Some(taken_at) => format!(
            "Followed by {names}, as of {}",
            snob_engine::sentences::stored_on(taken_at)
        ),
        None => format!("Followed by {names}"),
    })
}

fn text_table(summary: &Summary<'_>, hints: bool) -> String {
    let c = summary.counts;
    let width = c
        .values()
        .into_iter()
        .map(|n| n.to_string().len())
        .max()
        .unwrap_or(1);
    // No at sign, and this is the only string in the tree that hands one over
    // to be typed back. AGENTS.md settles what happens next: `@` is
    // PowerShell's splatting operator, so an unquoted `@someone` is gone before
    // `main` runs and the tool cheerfully answers about the user's own account,
    // with exit 0 and nothing to suggest a different question was asked.
    let suffix = if summary.explicit_target {
        format!(" {}", summary.target)
    } else {
        String::new()
    };

    let mut rows = Vec::new();
    // First, because it is the line a person actually reads first.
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

    // When the two lists came out of storage, say so and say from when, as csv,
    // xlsx and json do: the format somebody actually reads must tell a scan of
    // five minutes ago from one of last month.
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

/// The column names for the row formats.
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

/// The count of people in common, or an empty cell when the question could not
/// be answered.
fn followed_by_count(summary: &Summary<'_>) -> Option<usize> {
    summary.followed_by.map(<[User]>::len)
}

fn row_fields(summary: &Summary<'_>) -> Vec<String> {
    let mut fields = vec![summary.target.to_string(), summary.filtered.to_string()];
    fields.extend(summary.counts.values().map(|n| n.to_string()));
    fields.push(
        followed_by_count(summary)
            .map(|n| n.to_string())
            .unwrap_or_default(),
    );
    for outcome in [summary.followers, summary.following] {
        fields.push(source_token(outcome).to_string());
        // Epoch seconds, matching the JSON — not `snob_engine::sentences::stored_on`, which is
        // "Aug 3 at 14:12": a human string, and one with no year in it.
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
    cells.extend(
        summary
            .counts
            .values()
            .map(|count| Cell::Number(count as f64)),
    );
    cells.push(match followed_by_count(summary) {
        Some(n) => Cell::Number(n as f64),
        None => Cell::Empty,
    });
    for outcome in [summary.followers, summary.following] {
        cells.push(Cell::Text(source_token(outcome).to_string()));
        // A spreadsheet can hold a real date, and a column of epoch integers in
        // one is unreadable.
        cells.push(Cell::DateTime(outcome.taken_at));
    }
    cells
}

/// The counts under headings a person reads, rather than the tokens a script
/// matches on.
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

fn list_object(outcome: &ListOutcome) -> serde_json::Value {
    serde_json::json!({
        "source": source_token(outcome),
        "taken_at": outcome.taken_at,
        "requests": outcome.requests,
    })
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
    // `summarize` counts instead of collecting; a test checks it against the
    // set helpers.
    use snob_core::sets;

    /// Both halves of the heading are filtered.
    ///
    /// The typed name is not trusted input just because somebody typed it:
    /// `snob scan $'gh\e[2K\e[A'` reaches the terminal summary, the markdown
    /// heading and — the reason this is not merely cosmetic — an xlsx cell,
    /// where a character below 0x20 is illegal XML rather than invisible.
    #[test]
    fn the_heading_is_filtered_whoever_the_name_came_from() {
        let viewer = snob_engine::app::Viewer {
            pk: Pk::new(7),
            username: Some("me\u{1b}[2K".into()),
        };

        assert_eq!(summary_target(Some("@gh\u{1b}[2K"), &viewer), "gh[2K");
        assert_eq!(summary_target(None, &viewer), "me[2K");

        // No name learned yet, so the id stands in for one.
        let nameless = snob_engine::app::Viewer {
            pk: Pk::new(7),
            username: None,
        };
        assert_eq!(summary_target(None, &nameless), "7");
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

    /// The one data row of a single-row csv, parsed into fields.
    ///
    /// Parsed rather than matched against a literal: the row gains columns, and
    /// a test that pins the whole line has to be rewritten every time it does —
    /// which is how it stops testing anything and starts being edited to pass.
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
        counts: ScanCounts,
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

    fn counts() -> ScanCounts {
        ScanCounts {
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

    /// The identity holds after filtering because the filter is a per-account
    /// predicate: it removes each account from every region at once.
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

    /// What `scan` counts has to be what `unfollowers` would print with the
    /// same flags: they share the cross-by-pk-then-filter pipeline.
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

    /// The summary renders as text in every format that has one.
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

    /// The hint is a drill-down of the number on its line: for someone else's
    /// account, a bare `snob fans` would answer about the wrong account.
    #[test]
    fn the_hints_repeat_an_explicit_target() {
        let outcomes = (outcome(), outcome());
        let text = rendered_text(&summary(counts(), true, &outcomes), Format::Table, true);
        assert!(text.contains("for details, run \"snob fans someone\""));
    }

    /// A hint is written to be typed back, and this is the only one in the tree
    /// that carries a username.
    ///
    /// On PowerShell `@` is the splatting operator: an unquoted `@someone` is
    /// gone before `main` runs, so the command answers about the reader's own
    /// account with exit 0 and no sign that a different question was asked. The
    /// row above it still shows the at sign, because that one is a label rather
    /// than something to copy.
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

    /// The summary is counts, not accounts, so its row formats are one row
    /// wide. The five numbers still have to be all of them.
    #[test]
    fn the_row_formats_emit_the_five_counts() {
        let outcomes = (outcome(), outcome());

        let csv = rendered_text(&summary(counts(), false, &outcomes), Format::Csv, false);
        let lines: Vec<_> = csv.lines().collect();
        assert_eq!(lines.len(), 2, "{csv}");
        // The header is the contract, so it is checked whole — and the first
        // eight columns keep their positions, so the four provenance columns
        // after them break nothing already reading this.
        assert_eq!(lines[0], ROW_HEADER.join(","));
        assert_eq!(
            ROW_HEADER[..8].join(","),
            "target,filtered,followers,following,friends,fans,unfollowers,followed_by"
        );
        // Indexed rather than compared whole, so a column added later does not
        // mean rewriting a literal.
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

    /// The counts a person reads are the ones a script reads. If the summary
    /// and the row ever disagreed, one of them would be wrong.
    #[test]
    fn the_row_repeats_what_the_json_says() {
        let outcomes = (outcome(), outcome());
        let json = rendered_text(&summary(counts(), false, &outcomes), Format::Json, false);
        let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();

        let csv = rendered_text(&summary(counts(), false, &outcomes), Format::Csv, false);
        let fields: Vec<&str> = csv.lines().nth(1).unwrap().split(',').collect();

        // The five counts, which is what both formats agree on. `followed_by`
        // is deliberately shaped differently in each and is checked apart.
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

    /// The line a person reads first, so it goes first.
    #[test]
    fn the_people_you_both_know_open_the_table() {
        let outcomes = (outcome(), outcome());
        let known = vec![user(1, "ana"), user(2, "luis")];
        let text = rendered_text(&with_people(&outcomes, &known), Format::Table, false);

        assert!(text.starts_with("Followed by @ana and @luis\n"), "{text}");
        assert!(text.contains("Account:      @someone"), "{text}");
    }

    /// The opening line dates itself, like everything else in this summary.
    ///
    /// It is worked out entirely from storage, and no flag walks it again —
    /// `--refresh` walks the two lists of the account being scanned, not your
    /// own following. Undated it would read exactly like a line worked out
    /// this minute while naming accounts unfollowed months ago.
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
                snob_engine::sentences::stored_on(Epoch::new(1_720_360_320))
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

    /// The row formats say the same thing about provenance that the JSON does.
    /// `scan` is the one command whose whole output is derived numbers, so a
    /// row appended to a tracking spreadsheet with no date beside it cannot be
    /// told from one taken a month earlier.
    #[test]
    fn the_row_formats_carry_the_same_provenance_as_the_json() {
        let outcomes = (outcome(), outcome());
        let summary = summary(counts(), false, &outcomes);

        let row = csv_field_at(&rendered_text(&summary, Format::Csv, false));
        let json: serde_json::Value =
            serde_json::from_str(&rendered_text(&summary, Format::Json, false)).unwrap();

        for (i, side) in [(8, "followers"), (10, "following")] {
            assert_eq!(row[i], json["lists"][side]["source"].as_str().unwrap());
            // Epoch seconds in both, so the two answer in one unit.
            assert_eq!(
                row[i + 1].parse::<i64>().unwrap(),
                json["lists"][side]["taken_at"].as_i64().unwrap()
            );
        }
    }

    /// Only a pair with a stored side says when it was stored, in the table
    /// and in the source token; a walked pair says neither.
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
        let when = snob_engine::sentences::stored_on(Epoch::new(1_722_700_000));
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

    /// Nobody in common is an answer, and it is not the same answer as having
    /// nothing to check against. The count says so; the line says nothing.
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

    /// Not having looked is an empty cell, never a zero: a script must be able
    /// to tell "nobody" from "we could not say".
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

    /// Either list read short is refused with the one misreading a scan
    /// has, whichever list it was.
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

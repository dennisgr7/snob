//! `snob unfollowers`, `snob fans` and `snob friends`: a crossing of an
//! account's two lists, read as every list command reads (`lists::listed`),
//! and what it says of itself.

use anyhow::Result;
use snob_core::doc::lists::ListAsk;
use snob_core::sets::Crossing;
use snob_engine::actions::lists::ListOutcome;
use snob_engine::foundations::exit::ExitCode;
use snob_engine::local::paths::AccountPaths;
use snob_engine::local::secrets::SecretStore;
use snob_engine::session::app::Viewer;

use crate::cli::ListArgs;
use crate::commands::lists::{self, Shown};
use crate::report;
use crate::ui;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetOp {
    /// Those you follow who do not follow you back.
    Unfollowers,
    /// Those who follow you and you do not follow.
    Fans,
    /// Those you follow each other.
    Friends,
}

impl SetOp {
    fn of(crossing: Crossing) -> Self {
        match crossing {
            Crossing::Unfollowers => Self::Unfollowers,
            Crossing::Fans => Self::Fans,
            Crossing::Friends => Self::Friends,
        }
    }

    /// What the result is, singular first.
    fn description(self) -> (&'static str, &'static str) {
        match self {
            Self::Unfollowers => (
                "account you follow that does not follow you back",
                "accounts you follow that do not follow you back",
            ),
            Self::Fans => (
                "account that follows you and you do not follow",
                "accounts that follow you and you do not follow",
            ),
            Self::Friends => (
                "friend, you follow each other",
                "friends, following each other",
            ),
        }
    }

    /// The crossing it reads (`snob_engine::engine::cross`).
    fn crossing(self) -> Crossing {
        match self {
            Self::Unfollowers => Crossing::Unfollowers,
            Self::Fans => Crossing::Fans,
            Self::Friends => Crossing::Friends,
        }
    }

    /// What an account missing from the crossed-against list would be made to
    /// look like.
    fn misreads_as(self) -> &'static str {
        match self {
            Self::Unfollowers => "they did not follow you",
            Self::Fans => "you did not follow them",
            Self::Friends => "you were not friends",
        }
    }
}

/// What an account missing from a list read for `crossing` would be taken
/// for; for a scan, which crosses both ways, that it was not there at all.
pub(crate) fn misreading(crossing: Option<Crossing>) -> &'static str {
    match crossing {
        Some(crossing) => SetOp::of(crossing).misreads_as(),
        None => crate::commands::scan::NOT_THERE,
    }
}

pub async fn run(
    args: ListArgs,
    store: SecretStore,
    paths: &AccountPaths,
    op: SetOp,
) -> Result<ExitCode> {
    lists::listed(
        args,
        store,
        paths,
        ListAsk::from(op.crossing()),
        print_summary,
    )
    .await
}

/// The closing lines, naming the account the lists were walked as when the
/// view showed them as more than one.
fn print_summary(shown: &Shown, whom: Option<&Viewer>) {
    let read = &shown.read;
    let (Some(crossing), Some(against)) = (read.ask.crossing(), &read.against) else {
        return;
    };
    let line = summary_line(
        SetOp::of(crossing),
        read.accounts.len(),
        shown.kept,
        read.total,
        read.base.len,
        &read.base.outcome,
        &against.outcome,
        whom,
    );
    ui::info(&line);

    if read.base.outcome.limited.is_some() {
        ui::warn(
            "Instagram shows only part of the starting list, so results are missing. \
             The ones shown are correct.",
        );
    } else if !read.base.outcome.is_complete() {
        ui::warn(
            "the starting list is incomplete, so results are missing. \
             The ones shown are correct.",
        );
    }
}

/// The one line a crossing prints about itself.
#[expect(
    clippy::too_many_arguments,
    reason = "the parts of one line, apart so a test can give them"
)]
fn summary_line(
    op: SetOp,
    found: usize,
    kept: usize,
    total: usize,
    base_len: usize,
    base_outcome: &ListOutcome,
    against_outcome: &ListOutcome,
    whom: Option<&Viewer>,
) -> String {
    let total_requests = base_outcome.requests + against_outcome.requests;

    let (one, many) = op.description();
    let mut line = report::counted(found, kept, total, one, many);
    if let Some(whom) = whom {
        line.push_str(&format!(" as {}", whom.label()));
    }
    line.push_str(&format!(
        " - {}",
        // The proportion describes the crossing, so it is the count before any
        // filter or cap: "3 of 412 accounts you follow".
        proportion(total, base_len)
    ));

    // When it is stored, say so and say from when, as `snob followers
    // --offline` does with "list stored on Aug 3 at 14:12": a month-old
    // crossing must not read like one walked five minutes ago.
    if base_outcome.is_stored() || against_outcome.is_stored() {
        line.push_str(&format!(
            " - lists stored on {}",
            report::stored_on_the_older_of(base_outcome.taken_at, against_outcome.taken_at)
        ));
    }

    line.push_str(&report::spent(total_requests));
    line
}

fn proportion(part: usize, total: usize) -> String {
    if total == 0 {
        return "no data".into();
    }
    format!("{part} of {total}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use snob_core::Epoch;
    use snob_core::model::StopReason;
    use snob_engine::actions::lists::Provenance;
    use snob_engine::foundations::sentences;

    fn outcome(reason: StopReason) -> ListOutcome {
        ListOutcome::for_test(Provenance::Walked, reason)
    }

    fn stored(taken_at: Epoch) -> ListOutcome {
        ListOutcome {
            provenance: Provenance::CacheFlag,
            requests: 0,
            taken_at,
            ..outcome(StopReason::Completed)
        }
    }

    /// A crossing served from storage says so, and says from when.
    ///
    /// `snob unfollowers --offline` a month later must not read like a
    /// crossing walked five minutes ago, while `snob followers --offline` says
    /// "list stored on Aug 3 at 14:12" for the very same capture.
    #[test]
    fn a_crossing_served_from_storage_says_when_it_is_from() {
        // Two captures a day apart. The line has to name the older.
        let older = Epoch::new(1_700_000_000);
        let line = summary_line(
            SetOp::Unfollowers,
            3,
            3,
            3,
            412,
            &stored(older),
            &stored(older + std::time::Duration::from_secs(24 * 3_600)),
            None,
        );

        assert!(
            line.contains(&sentences::stored_on(older)),
            "a crossing is only as recent as its staler half: {line}"
        );
        assert!(
            line.contains("without touching the network"),
            "nothing was spent, and that is worth saying: {line}"
        );
    }

    /// And a freshly walked one does not claim to be stored.
    #[test]
    fn a_crossing_that_was_walked_says_what_it_spent() {
        let line = summary_line(
            SetOp::Unfollowers,
            3,
            3,
            3,
            412,
            &outcome(StopReason::Completed),
            &outcome(StopReason::Completed),
            None,
        );

        assert!(!line.contains("stored on"), "{line}");
        assert!(!line.contains("without touching the network"), "{line}");
        assert!(line.contains(&report::requests(2)), "{line}");
    }

    /// The refusal of a crossing whose first list was not read whole has to
    /// name the list and the mistake the user would otherwise have made, and
    /// each crossing produces a different one; a scan's, that the account
    /// was not there at all.
    #[test]
    fn each_operation_explains_its_own_misreading() {
        use snob_engine::actions::lists::cross::Incomplete;
        let text = |crossing: Crossing| {
            crate::commands::common::incomplete_in_words(
                Incomplete {
                    crossing: Some(crossing),
                    kind: crossing.against(),
                    outcome: outcome(StopReason::Truncated),
                }
                .into(),
            )
            .to_string()
        };
        assert!(text(Crossing::Unfollowers).contains("the followers list"));
        assert!(text(Crossing::Unfollowers).contains("they did not follow you"));
        assert!(text(Crossing::Fans).contains("the following list"));
        assert!(text(Crossing::Fans).contains("you did not follow them"));
        assert!(text(Crossing::Friends).contains("you were not friends"));
        assert_eq!(misreading(None), "they were not there at all");
    }

    #[test]
    fn the_proportion_does_not_divide_by_zero() {
        assert_eq!(proportion(0, 0), "no data");
        assert_eq!(proportion(3, 10), "3 of 10");
    }
}

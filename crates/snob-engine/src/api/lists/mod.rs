//! Followers, following and their crossings: walked, served from storage,
//! priced, or read from an archive Instagram handed over.

pub mod dry_run;
pub mod import_dyi;
pub mod list;
pub mod scan;
pub mod stored_list;
pub mod stored_scan;

use std::time::Duration;

use serde::Serialize;

pub use dry_run::DryRun;
pub use import_dyi::ImportDyi;
pub use list::List;
pub use scan::Scan;
pub use stored_list::StoredList;
pub use stored_scan::StoredScan;

use crate::actions::lists::{DEFAULT_MAX_AGE, ListQuery};

/// How lists are walked: whose, what a stored list may spare, and what the
/// walk may spend. What a list, a scan and their dry run are asked with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Walk {
    /// The account, as typed; `None` is the viewer's own.
    pub target: Option<String>,
    /// Walk even when storage could answer.
    pub refresh: bool,
    /// How old a stored list may be and still be served.
    pub max_age: Duration,
    /// Start over rather than continue an interrupted walk.
    pub no_resume: bool,
    /// Stop after this many pages of each list.
    pub max_pages: Option<u32>,
    /// Read past the day's accounts rather than pause for them.
    pub same_day: bool,
}

impl Walk {
    /// The lists of `target`, or the viewer's own, walked when the stored
    /// ones no longer answer: a day's [`DEFAULT_MAX_AGE`], an interrupted
    /// walk continued, no page cap, a pause for the day's accounts.
    pub fn of(target: Option<String>) -> Self {
        Self {
            target,
            refresh: false,
            max_age: DEFAULT_MAX_AGE,
            no_resume: false,
            max_pages: None,
            same_day: false,
        }
    }

    /// What the engine's lists are asked with, no yes given.
    pub(crate) fn query(&self) -> ListQuery {
        ListQuery {
            no_resume: self.no_resume,
            ..ListQuery::walk(self.target.clone())
                .refresh(self.refresh)
                .max_age(self.max_age)
                .max_pages(self.max_pages)
                .same_day(self.same_day)
        }
    }
}

/// What a walk decides ahead as its use case says it: the session stored
/// and not signed out of, then the walk's own rule
/// (`actions::lists::consent::ahead`). `asked` is the one list or crossing
/// its question names; `None` is a scan's two lists.
pub(in crate::api) fn ahead<D>(
    before: &crate::api::Before<'_>,
    kinds: &[snob_core::model::ListKind],
    walk: &Walk,
    asked: Option<snob_core::doc::lists::ListAsk>,
) -> Result<crate::api::Ahead<D>, crate::api::Failure> {
    use crate::actions::lists::consent;
    use crate::api::{About, Ahead, AskAt, By, Question};

    let viewer = before
        .viewer()
        .ok_or_else(crate::foundations::sentences::no_session)?;
    let engine = before.engine();
    let account = engine.paths().account(viewer.pk);
    crate::agents::mcp_acts::session_ahead(&engine.secrets().session_of(&account), &account)?;
    let agent = before.by() == By::Agent;
    Ok(
        match consent::ahead(&account, viewer, kinds, &walk.query(), asked, agent)? {
            consent::Ahead::Go => Ahead::Go,
            consent::Ahead::Ask {
                question,
                now,
                another,
            } => Ahead::Ask {
                question: Question {
                    text: question,
                    warning: another.then(|| {
                        crate::foundations::sentences::READING_SOMEBODY_ELSES_LIST.to_string()
                    }),
                    about: About::Walk,
                },
                at: if now { AskAt::Now } else { AskAt::Inside },
            },
        },
    )
}

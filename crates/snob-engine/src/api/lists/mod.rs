pub mod dry_run;
pub mod list;
pub mod scan;
pub mod stored_list;
pub mod stored_scan;

use std::time::Duration;

use serde::Serialize;

pub use dry_run::DryRun;
pub use list::List;
pub use scan::Scan;
pub use stored_list::StoredList;
pub use stored_scan::StoredScan;

use crate::actions::lists::{DEFAULT_MAX_AGE, ListQuery};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Walk {
    pub target: Option<String>,
    pub refresh: bool,
    pub max_age: Duration,
    pub no_resume: bool,
    pub max_pages: Option<u32>,
    pub same_day: bool,
}

impl Walk {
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

//! `snapshots`: the captures of an account's lists stored here, newest
//! first, the partial ones too.

use serde::Serialize;
use snob_core::model::ListKind;

use crate::actions::history::{self, Captures};
use crate::api::{Cx, Entry, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld};

pub struct Snapshots;

#[derive(Debug, Clone, Default, Serialize)]
pub struct Request {
    /// The account, as typed; `None` is the viewer's own.
    pub target: Option<String>,
    /// One list's captures alone.
    #[serde(serialize_with = "super::list_token")]
    pub list: Option<ListKind>,
}

impl UseCase for Snapshots {
    const SPEC: Spec = Spec {
        name: "snapshots",
        sends: Sends::Nothing,
        held: WhenHeld::Answer,
        fronts: Fronts {
            cli: Offer::Yes,
            mcp: Offer::Yes,
            app: Offer::No("the app has no page of an account's captures"),
        },
    };
    type Request = Request;
    type Out = Captures;

    fn run(cx: Cx, request: Request) -> Run<Captures> {
        let account = super::account(&cx);
        let viewer = cx.viewer().cloned();
        Box::pin(async move {
            let stored = history::open_or_refuse(&account?, request.target.as_deref())?;
            Ok(Captures {
                account: history::whose(&stored, viewer.as_ref()),
                listed: stored.captures(request.list)?,
            })
        })
    }
}

pub(crate) fn entry() -> Option<Entry> {
    Some(Entry::of::<Snapshots>())
}

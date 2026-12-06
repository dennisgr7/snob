//! `flags`: every development flag, whether it is on and where that came
//! from, read again from the file and the environment, and whether this
//! build's flags are fixed. Sends nothing and acts as nobody.

use snob_core::doc::flags::{Done, Flags as Listed};

use crate::api::{Cx, Entry, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld, Who};

pub struct Flags;

impl UseCase for Flags {
    const SPEC: Spec = Spec {
        name: "flags",
        sends: Sends::Nothing,
        held: WhenHeld::Answer,
        fronts: Fronts {
            cli: Offer::Yes,
            mcp: Offer::No(super::NOT_AN_AGENTS),
            app: Offer::No(super::THE_APP_FOLLOWS_THEM),
        },
    };
    type Request = ();
    type Out = Listed;

    /// It reads no account's files.
    fn who(_: &(), _: Who) -> Who {
        Who::Nobody
    }

    fn run(cx: Cx, (): ()) -> Run<Listed> {
        let engine = cx.engine().clone();
        Box::pin(async move { Ok(Listed::of(&engine.read_flags_again(), Done::Shown)) })
    }
}

pub(crate) fn entry() -> Option<Entry> {
    Some(Entry::of::<Flags>())
}

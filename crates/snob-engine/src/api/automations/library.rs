use serde::Serialize;
use snob_core::doc::automations::{Kept, KeptKind, Library};

use crate::api::{Cx, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld, Who};
use crate::automation::automations::{results, run};

pub struct AutomationLibrary;

#[derive(Debug, Clone, Default, Serialize)]
pub struct Request {
    pub id: String,
}

impl UseCase for AutomationLibrary {
    const SPEC: Spec = Spec {
        name: "automation_library",
        sends: Sends::Nothing,
        held: WhenHeld::Answer,
        fronts: Fronts {
            cli: Offer::Yes,
            mcp: Offer::No(
                "every result is a file on this computer, and no path on it reaches an agent",
            ),
            app: Offer::Yes,
        },
    };
    type Request = Request;
    type Out = Library;

    fn who(_: &Request, given: Who) -> Who {
        match given {
            Who::Active => Who::ActiveIfChosen,
            named => named,
        }
    }

    fn run(cx: Cx, request: Request) -> Run<Library> {
        let paths = cx.engine().paths().clone();
        Box::pin(async move {
            run::named(&paths, &request.id)?;
            let kept = results::list(&paths, &request.id)?;
            let bytes = kept
                .iter()
                .filter(|kept| kept.owned && kept.available)
                .map(|kept| kept.bytes)
                .sum();
            Ok(Library {
                automation: request.id,
                results: kept.into_iter().map(document).collect(),
                bytes,
                most_bytes: results::MOST_BYTES,
            })
        })
    }
}

fn document(kept: results::Kept) -> Kept {
    Kept {
        id: kept.id,
        node: kept.node,
        kind: match kept.kind {
            results::Kind::Picture => KeptKind::Picture,
            results::Kind::Media => KeptKind::Media,
            results::Kind::Accounts => KeptKind::Accounts,
        },
        account: kept.account.as_deref().map(snob_core::model::printable),
        at: kept.at,
        path: kept.path.to_string_lossy().into_owned(),
        owned: kept.owned,
        bytes: kept.bytes,
        count: kept.count,
        available: kept.available,
    }
}

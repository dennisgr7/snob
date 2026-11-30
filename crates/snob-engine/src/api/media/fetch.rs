//! `fetch`: one file from Instagram's CDN, by an address already known
//! (`actions::fetch`), which holds it to the CDN and names the file. No
//! credential goes with it and no account is opened.
//!
//! **One rule for the User-Agent it sends**: the one given, else the one
//! the session of the account the call acts as was made with, else the
//! installed browser's. A call given one reads no account at all, and one
//! made where several accounts are signed in and none is chosen goes on as
//! the browser, since a public file is nobody's.

use serde::Serialize;

use crate::actions::fetch::{self, To};
use crate::api::{By, Cx, Entry, Failure, Fronts, Offer, Run, Sends, Spec, UseCase, WhenHeld, Who};

pub struct Fetch;

/// Which file, where it goes, and as what browser it is asked for.
#[derive(Debug, Clone, Serialize)]
pub struct Request {
    /// The file's address on the CDN.
    pub url: String,
    pub to: To,
    /// The User-Agent to send instead of the account's or the browser's.
    pub user_agent: Option<String>,
}

impl UseCase for Fetch {
    // It reaches Instagram's CDN, so a host counts it among the calls that
    // go out; the request budget does not, and a cooldown does not hold it.
    const SPEC: Spec = Spec {
        name: "fetch",
        sends: Sends::Reads,
        held: WhenHeld::Serve,
        fronts: Fronts {
            cli: Offer::Yes,
            mcp: Offer::Yes,
            app: Offer::No("the app draws a file through its own cache and saves none by address"),
        },
    };
    type Request = Request;
    type Out = snob_core::doc::media::Fetched;

    fn who(request: &Request, given: Who) -> Who {
        match given {
            _ if given_one(request) => Who::Nobody,
            Who::Active => Who::ActiveIfChosen,
            named => named,
        }
    }

    fn run(cx: Cx, request: Request) -> Run<Self::Out> {
        Box::pin(async move {
            let url = fetch::checked(&request.url)?;
            // An agent is told of no path on this computer, a refusal's
            // included.
            if let (To::Dir(dir), By::Agent) = (&request.to, cx.by())
                && !dir.is_dir()
            {
                return Err(anyhow::anyhow!(
                    "the directory this server saves into is not there; nothing was sent"
                )
                .into());
            }
            let user_agent = fetch::user_agent(request.user_agent.clone(), || {
                // A session that will not read is no reason not to fetch a
                // public file.
                Ok(cx.account_paths().and_then(|account| {
                    let session = cx.engine().secrets().session_of(&account).load();
                    session.ok().flatten().map(|session| session.user_agent)
                }))
            })?;
            let fetched = fetch::fetch(&user_agent, &url, &request.to).await;
            let fetched = match (&request.to, cx.by()) {
                (To::Dir(dir), By::Agent) => {
                    fetched.map_err(|error| crate::actions::media::without_dir_error(error, dir))
                }
                _ => fetched,
            };
            fetched.map_err(Failure::from)
        })
    }
}

/// Whether the request names the User-Agent to send.
fn given_one(request: &Request) -> bool {
    request
        .user_agent
        .as_deref()
        .is_some_and(|given| !given.trim().is_empty())
}

pub(crate) fn entry() -> Option<Entry> {
    Some(Entry::of::<Fetch>())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fetch told what to send reads no account, one with an account
    /// named acts as it, and one left to the active account goes on with
    /// none when none is chosen.
    #[test]
    fn the_account_is_read_only_for_its_user_agent() {
        let request = |user_agent: Option<&str>| Request {
            url: "https://scontent.cdninstagram.com/v/1.jpg".into(),
            to: To::Stdout,
            user_agent: user_agent.map(str::to_string),
        };
        let named = Who::Named("someone".into());
        assert_eq!(
            Fetch::who(&request(Some("Mozilla/5.0")), named.clone()),
            Who::Nobody
        );
        assert_eq!(Fetch::who(&request(Some(" ")), named.clone()), named);
        assert_eq!(Fetch::who(&request(None), named.clone()), named);
        assert_eq!(Fetch::who(&request(None), Who::Active), Who::ActiveIfChosen);
    }
}

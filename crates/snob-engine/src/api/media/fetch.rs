use serde::Serialize;

use crate::actions::fetch::{self, To};
use crate::api::{By, Cx, Failure, Fronts, Run, Sends, Spec, UseCase, WhenHeld, Who};

pub struct Fetch;

#[derive(Debug, Clone, Serialize)]
pub struct Request {
    pub url: String,
    pub to: To,
    pub user_agent: Option<String>,
}

impl UseCase for Fetch {
    const SPEC: Spec = Spec {
        name: "fetch",
        sends: Sends::Reads,
        held: WhenHeld::Serve,
        fronts: Fronts::ALL,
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
            if let (To::Dir(dir), By::Agent) = (&request.to, cx.by())
                && !dir.is_dir()
            {
                return Err(anyhow::anyhow!(
                    "the directory this server saves into is not there; nothing was sent"
                )
                .into());
            }
            let user_agent = fetch::user_agent(request.user_agent.clone(), || {
                Ok(cx.account_paths().and_then(|account| {
                    let session = cx.engine().secrets().session_of(&account).load();
                    session.ok().flatten().map(|session| session.user_agent)
                }))
            })?;
            let stop = cx.front().cancel.clone();
            let fetched = fetch::fetch(&user_agent, &url, &request.to, stop).await;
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

fn given_one(request: &Request) -> bool {
    request
        .user_agent
        .as_deref()
        .is_some_and(|given| !given.trim().is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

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

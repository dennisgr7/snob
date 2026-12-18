//! "A name, or the viewer's own": the account an action reads, as typed, or
//! the session's own username when none was, written once for every action.
//! **Nothing is sent when the name is known**: only a session that does not
//! know its own username asks the page whose it is.

use anyhow::Result;
use snob_core::Pk;

use crate::actions::lists::target;
use crate::session::app::Acting;

/// The account a read is of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Whose {
    /// As typed, or the viewer's own username.
    pub typed: String,
    /// Its pk, when this computer already knows it: the viewer's own, or one
    /// a stored list or a read named (`target::known_pk_of`).
    pub known: Option<Pk>,
}

impl Whose {
    /// `target` as typed, else the session's own username: one `whoami`
    /// through the page when the session does not know it, refused without
    /// a page.
    pub async fn of(app: &Acting, target: Option<&str>) -> Result<Whose> {
        let typed = match target {
            Some(target) => target.to_string(),
            None => own(app).await?,
        };
        let known = target::known_pk_of(app, target, &typed)?;
        Ok(Whose { typed, known })
    }
}

/// The viewer's own username, as the session knows it or the page says.
async fn own(app: &Acting) -> Result<String> {
    if let Some(name) = &app.viewer().username {
        return Ok(name.clone());
    }
    let refused =
        || anyhow::anyhow!("this session does not know its own username; name an account");
    if !app.client().has_page() {
        return Err(refused());
    }
    app.client().whoami().await?.username.ok_or_else(refused)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::app::Viewer;

    /// An app signed in as pk 42, named `me` when `named`, whose client
    /// sends to `server` without a page.
    fn opened(server: &wiremock::MockServer, named: bool) -> Acting {
        let session = snob_core::session::Session::from_sessionid(
            "42%3Aabc%3A1",
            "Mozilla/5.0",
            snob_core::session::SessionOrigin::Paste,
        )
        .unwrap();
        let client = snob_ig::client::IgClient::new(session, snob_ig::pace::Pacer::unlimited())
            .unwrap()
            .with_base_url(url::Url::parse(&server.uri()).unwrap());
        Acting::for_test(
            client,
            crate::store::db::Store::in_memory().unwrap(),
            Viewer {
                pk: Pk::new(42),
                username: named.then(|| "me".to_string()),
            },
        )
    }

    /// The viewer's own account, asked for by no name, is its username and
    /// its pk as the session knows them, with nothing sent.
    #[tokio::test]
    async fn a_missing_name_with_a_known_username_sends_nothing() {
        let server = wiremock::MockServer::start().await;
        let app = opened(&server, true);

        let whose = Whose::of(&app, None).await.unwrap();
        assert_eq!(
            whose,
            Whose {
                typed: "me".into(),
                known: Some(Pk::new(42)),
            }
        );
        let named = Whose::of(&app, Some("me")).await.unwrap();
        assert_eq!(named.known, Some(Pk::new(42)), "the viewer's own name");
        let other = Whose::of(&app, Some("someone")).await.unwrap();
        assert_eq!(other.typed, "someone");
        assert_eq!(other.known, None, "a name never read here");
        assert!(server.received_requests().await.unwrap().is_empty());
    }

    /// A session that does not know its own username asks nobody without a
    /// page: the read is refused, with nothing sent.
    #[tokio::test]
    async fn a_missing_name_the_session_does_not_know_is_refused_without_a_page() {
        let server = wiremock::MockServer::start().await;
        let app = opened(&server, false);

        let refused = Whose::of(&app, None).await.unwrap_err();
        assert!(refused.to_string().contains("name an account"), "{refused}");
        assert!(server.received_requests().await.unwrap().is_empty());
    }
}

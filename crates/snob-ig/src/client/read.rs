//! The endpoints this tool reads, one method per URL: the address, the query,
//! the page a browser would have called from, and how the answer is read.
//! The budget is spent and the headers built in [`IgClient::get`].

use snob_core::Pk;

use crate::allowlist::Rest;
use crate::error::IgError;
use crate::model::web::RouteAnswer;
use crate::model::{
    Counters, FriendshipsPage, Highlight, HighlightsTray, Identity, Reel, ReelsMedia, SearchUser,
    TopSearch, UserInfo, UserInfoEnvelope, WebProfileInfo, WebProfileInfoEnvelope,
};
use crate::page_values::{Face, Viewer};
use crate::web::{Ask, Told};

use super::IgClient;
use super::ask::{Sent, answered, profile_path, relative, told_otherwise};
use super::headers::Surface;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Followers,
    Following,
}

impl Direction {
    fn segment(self) -> &'static str {
        match self {
            Self::Followers => "followers",
            Self::Following => "following",
        }
    }
}

fn pks_of(page: &FriendshipsPage) -> Vec<Pk> {
    page.users.iter().map(|user| user.pk).collect()
}

impl IgClient {
    /// Checks the session works, with the cheapest request on the endpoint the
    /// walk depends on. **From the browser it costs nothing**: the tab's
    /// document says who it was served to ([`Self::viewer`]).
    pub async fn validate(&self) -> Result<(), IgError> {
        if self.has_page() {
            self.viewer().await?;
            return Ok(());
        }
        let _: FriendshipsPage = self
            .get(
                &format!(
                    "/api/v1/friendships/{}/{}/",
                    self.session.ds_user_id,
                    Direction::Following.segment()
                ),
                &[("count", "1")],
                // The account's own page: the only one nameable before the
                // username is resolved.
                "",
            )
            .await?;
        Ok(())
    }

    /// Identity of the authenticated account. From the browser the name is
    /// the one the tab's document was served under, so a rename shows.
    pub async fn whoami(&self) -> Result<Identity, IgError> {
        if self.has_page() {
            let viewer = self.viewer().await?;
            return Ok(Identity {
                pk: viewer.pk,
                username: Some(viewer.username),
            });
        }
        let pk = self.session.ds_user_id;
        if let Some(username) = &self.session.username {
            self.validate().await?;
            return Ok(Identity {
                pk,
                username: Some(username.clone()),
            });
        }
        let username = self.resolve_username(pk).await?;
        Ok(Identity { pk, username })
    }

    /// `None` if Instagram answers without the field: the name is cosmetic
    /// and must never make a login fail.
    pub async fn resolve_username(&self, pk: Pk) -> Result<Option<String>, IgError> {
        if self.has_page() {
            if pk == self.session.ds_user_id {
                return Ok(Some(self.viewer().await?.username));
            }
            return Ok(Some(self.profile_by_pk(pk, "").await?.username));
        }
        Ok(self.user_info(pk).await?.map(|u| u.username))
    }

    /// The account's own name and face. **From the browser nothing is
    /// sent**: the tab's document says both; without one it is the request
    /// [`Self::resolve_username`] makes.
    pub async fn own_face(&self) -> Result<Option<(String, Face)>, IgError> {
        if self.has_page() {
            let viewer = self.viewer().await?;
            return Ok(Some((viewer.username, viewer.face)));
        }
        Ok(self
            .user_info(self.session.ds_user_id)
            .await?
            .map(|user| (user.username.clone(), user.face())))
    }

    /// The profile of the account called `name`, `known` its pk when an
    /// earlier answer said so. Without a browser, [`Self::web_profile_info`].
    /// From the browser: the pk (`known`, or one read), the profile query,
    /// and once accepted the app's three reads beside it
    /// ([`Self::profile_burst`]).
    ///
    /// **The answer must name `name`**, in any case: a known pk that now
    /// belongs to another name is looked up once more, and anything else is
    /// not found. A route that answers with an error is not "not found".
    pub async fn profile_named(
        &self,
        name: &str,
        known: Option<Pk>,
    ) -> Result<WebProfileInfo, IgError> {
        if !self.has_page() {
            return self.web_profile_info(name).await;
        }
        let missing = || IgError::NotFound {
            what: Some(name.to_string()),
        };
        if !crate::allowlist::profile_name(name) {
            return Err(missing());
        }
        let found = match known {
            Some(pk) => match self.profile_by_pk(pk, name).await {
                Ok(profile) if profile.username.eq_ignore_ascii_case(name) => {
                    self.profile_burst(pk, name).await?;
                    return Ok(profile);
                }
                Ok(_) | Err(IgError::NotFound { .. }) => {
                    tracing::debug!("the stored pk belongs to another name now; looking it up");
                    self.pk_named(name).await?
                }
                Err(e) => return Err(e),
            },
            None => self.pk_named(name).await?,
        };
        let profile = self.profile_by_pk(found, name).await?;
        if profile.username.eq_ignore_ascii_case(name) {
            self.profile_burst(found, name).await?;
            Ok(profile)
        } else {
            Err(missing())
        }
    }

    /// The two counters of account `pk`: the one request that tells whether a
    /// stored list still answers. The hover card from the browser; without
    /// one, [`Self::web_profile_info`], which needs a name, and `None` with
    /// none rather than a request for a certain 404.
    pub async fn counters(
        &self,
        pk: Pk,
        username: Option<&str>,
    ) -> Result<Option<Counters>, IgError> {
        if self.has_page() {
            return match self.hover_card(pk).await? {
                Some(counters) => Ok(Some(counters)),
                None => Err(IgError::NotFound {
                    what: username.map(str::to_string),
                }),
            };
        }
        let Some(username) = username else {
            return Ok(None);
        };
        Ok(Some(self.web_profile_info(username).await?.counters()))
    }

    /// The pk the tab finds behind `name`.
    async fn pk_named(&self, name: &str) -> Result<Pk, IgError> {
        let missing = || IgError::NotFound {
            what: Some(name.to_string()),
        };
        match self.pk_of(name).await {
            Ok(RouteAnswer::Pk(pk)) => Ok(pk),
            Ok(RouteAnswer::NoProfile) | Err(IgError::NotFound { .. }) => Err(missing()),
            Ok(RouteAnswer::Error) => Err(IgError::Decode(format!(
                "the answer to looking up {name} said nothing about the name"
            ))),
            Err(e) => Err(e),
        }
    }

    /// Who the tab's document was served to: nothing sent, nothing paid. A
    /// document served to nobody, or to another account, is an expired session.
    async fn viewer(&self) -> Result<Viewer, IgError> {
        match self.ask_page(Ask::Viewer, "/").await? {
            Told::Viewer(viewer) => Ok(viewer),
            _ => Err(IgError::Unexpected {
                status: 0,
                body: "the page answered who it was served to with something else".into(),
            }),
        }
    }

    /// `/api/v1/users/{pk}/info/`: the only source of the full-size picture.
    pub async fn user_info(&self, pk: Pk) -> Result<Option<UserInfo>, IgError> {
        let envelope: UserInfoEnvelope = self
            .get(&format!("/api/v1/users/{pk}/info/"), &[], "")
            .await?;
        Ok(envelope.user)
    }

    /// Public profile data, with the counters and the high-resolution picture.
    ///
    /// **One request, and a second only when the first fails in one way**:
    /// the endpoint answers 400 for certain business accounts (`Asset
    /// asset://laser.provider/ig_business_category_subvertical has been
    /// deleted`; verified live in August 2026), and search is tried then.
    /// [`IgError::worth_a_second_route`] keeps this from being a retry: a
    /// push-back, a dead session, a cancel and a 404 all answer `false`.
    ///
    /// Search gives an identity and no counters
    /// ([`WebProfileInfo::counters_are_knowable`]); see "Known walls".
    pub async fn web_profile_info(&self, username: &str) -> Result<WebProfileInfo, IgError> {
        let failure = match self.profile_by_name(username).await {
            Ok(profile) => return Ok(profile),
            Err(e) => e,
        };
        if !failure.worth_a_second_route() {
            return Err(failure);
        }

        tracing::debug!(
            error = %failure,
            "the profile endpoint would not answer; trying search"
        );

        match self.search_user_id(username).await {
            Ok(Some(user)) => {
                tracing::debug!(
                    pk = user.pk.get(),
                    "search resolved the account the profile lost"
                );
                Ok(WebProfileInfo::from_search(user))
            }
            // The original failure is still the truthful one: search not
            // finding the name does not turn a 400 into "no such account".
            Ok(None) => {
                tracing::debug!("search knows no such account either");
                Err(failure)
            }
            // The fallback's failure replaces the real one only when the user
            // has to act on it. `is_push_back`, not `cooldown_for`, which says
            // `None` for an `InCooldown` another process just wrote.
            Err(second) => {
                if second.is_push_back() || second.invalidates_session() {
                    Err(second)
                } else {
                    Err(failure)
                }
            }
        }
    }

    async fn profile_by_name(&self, username: &str) -> Result<WebProfileInfo, IgError> {
        let missing = || IgError::NotFound {
            what: Some(username.to_string()),
        };
        // A 404, or a 200 whose envelope carries no user: one answer.
        let envelope: WebProfileInfoEnvelope = self
            .get(
                "/api/v1/users/web_profile_info/",
                &[("username", username)],
                &format!("{}/", snob_core::model::in_a_path(username)),
            )
            .await
            .map_err(|e| match e {
                IgError::NotFound { .. } => missing(),
                other => other,
            })?;
        envelope.data.user.ok_or_else(missing)
    }

    /// Resolves a username through the web client's search box. **A fallback,
    /// never a first choice** (see [`Self::web_profile_info`]).
    ///
    /// Search matches loosely, so the answer is held to an exact,
    /// case-insensitive match: otherwise a name that does not exist would walk
    /// a stranger's followers. `None` means search knows no such account.
    pub async fn search_user_id(&self, username: &str) -> Result<Option<SearchUser>, IgError> {
        let found: TopSearch = self
            .get(
                "/web/search/topsearch/",
                &[("context", "blended"), ("query", username), ("count", "1")],
                "",
            )
            .await?;

        Ok(found
            .users
            .into_iter()
            .map(|hit| hit.user)
            .find(|user| user.username.eq_ignore_ascii_case(username)))
    }

    /// One page of followers or following, asked as the web app asks it:
    /// `count` ([`crate::pace::ACCOUNTS_PER_PAGE`]), then the cursor, then
    /// `search_surface` on followers alone (the order of the capture's 36
    /// later pages). From the browser it is followed by the app's `show_many`
    /// ([`Self::statuses`]), whose answer says how each row stands with the
    /// viewer (`UserSummary::standing`). `username` only names the referring
    /// page.
    ///
    /// **Not the rest of what the app sends while a list is open**: the route
    /// definitions of the rows' profiles and stories (2 or 3 a page) and the
    /// hover cards of rows pointed at (capture of 2026-11-21) read nothing
    /// the walk needs, and each is a request.
    pub async fn friendships_page(
        &self,
        pk: Pk,
        username: &str,
        direction: Direction,
        count: u32,
        cursor: Option<&str>,
    ) -> Result<FriendshipsPage, IgError> {
        let count = count.to_string();
        let mut query: Vec<(&str, &str)> = vec![("count", &count)];
        if let Some(c) = cursor {
            query.push(("max_id", c));
        }
        if direction == Direction::Followers {
            query.push(("search_surface", "follow_list_page"));
        }
        let referer = profile_path(username);
        let read = match direction {
            Direction::Followers => Rest::Followers(pk),
            Direction::Following => Rest::Following(pk),
        };
        let mut page: FriendshipsPage = self.rest_read(read, &query, &referer).await?;
        self.stand_rows(&mut page, &referer).await?;
        self.charge_accounts(page.users.len()).await;
        Ok(page)
    }

    /// From the browser, the app's `show_many` about the rows of `page`, and
    /// how each row stands as it answered. A row it said nothing of, and
    /// every row without a browser, stands unknown.
    async fn stand_rows(&self, page: &mut FriendshipsPage, referer: &str) -> Result<(), IgError> {
        if !self.has_page() {
            return Ok(());
        }
        let standings = self.statuses(&pks_of(page), referer).await?;
        for user in &mut page.users {
            user.standing = standings.get(&user.pk).copied();
        }
        Ok(())
    }

    /// The app's navigation as one of `username`'s lists opens, before its
    /// first page: to `/<name>/`, or for the mutual followers to
    /// `/<name>/followers/mutualOnly` (every list read of the capture of
    /// 2026-10-01 was preceded by one). From the browser only, and only for a
    /// name that can be a profile's.
    ///
    /// The tab stays where it is: a history push the app's router did not make
    /// would leave the address disagreeing with the route every read is built
    /// after (`web::made_from`).
    pub async fn open_list(&self, username: &str, mutual: bool) -> Result<(), IgError> {
        if !self.has_page() || !crate::allowlist::profile_name(username) {
            return Ok(());
        }
        let route = if mutual {
            format!("/{username}/followers/mutualOnly")
        } else {
            format!("/{username}/")
        };
        self.navigation(&route).await
    }

    /// Loads the profile whose list is being read again, as the app does when
    /// the machine wakes: one paid read (`web::Ask::Document`), from the
    /// browser only. A name that cannot be a profile's loads the home page.
    pub async fn reload(&self, username: &str) -> Result<(), IgError> {
        if !self.has_page() {
            return Ok(());
        }
        let path = if crate::allowlist::profile_name(username) {
            profile_path(username)
        } else {
            "/".to_string()
        };
        let ask = Ask::Document { path };
        let endpoint = Sent::of(&ask);
        let Told::Document { answer, .. } = self.ask_page(ask, "").await? else {
            return Err(told_otherwise("a document"));
        };
        let answer = answered(&endpoint, answer);
        if !answer.is_success() {
            return Err(self.refuse(&answer));
        }
        Ok(())
    }

    /// A page as HTML, as a browser navigating to it would get it: where
    /// `fb_dtsg` and `lsd` are handed out ([`crate::graphql`]). A large
    /// request (about 600 KB for a profile), so callers cache what they find.
    ///
    /// **Only without a browser**: the tab hands no document's HTML out.
    pub async fn page(&self, path: &str) -> Result<String, IgError> {
        let answer = self.get_body(path, &[], "", Surface::Document).await?;
        // No `declares_failure`: this is HTML, not JSON.
        if !answer.is_success() {
            return Err(self.refuse(&answer));
        }
        Ok(answer.body)
    }

    /// The accounts the viewer follows that follow this one, a page at a time.
    ///
    /// **Twelve per page because that is what the web client asks for**
    /// (capture of August 2026); no other size has been sent. The cursor is
    /// the offset as a string; the reply has a followers page's shape.
    pub async fn mutual_followers_page(
        &self,
        pk: Pk,
        username: &str,
        cursor: Option<&str>,
    ) -> Result<FriendshipsPage, IgError> {
        const PAGE_SIZE: &str = "12";
        let mut query: Vec<(&str, &str)> = vec![("page_size", PAGE_SIZE)];
        if let Some(c) = cursor {
            query.push(("max_id", c));
        }
        // The "mutual" tab of the followers dialog has an address of its own.
        let referer = if username.is_empty() {
            profile_path(username)
        } else {
            format!("{}followers/mutualOnly", profile_path(username))
        };
        let mut page: FriendshipsPage = self
            .rest_read(Rest::MutualFollowers(pk), &query, &referer)
            .await?;
        self.stand_rows(&mut page, &referer).await?;
        self.charge_accounts(page.users.len()).await;
        Ok(page)
    }

    /// The highlights under an account's bio, without their items. One request
    /// (verified live in August 2026). From the browser it is the web client's
    /// tray query, which carries **no size and no dates**.
    pub async fn highlights_tray(&self, pk: Pk, username: &str) -> Result<Vec<Highlight>, IgError> {
        if self.has_page() {
            if let Some(tray) = self.take_held_tray(pk) {
                return Ok(tray);
            }
            return self.highlights_tray_by_pk(pk, username).await;
        }
        let tray: HighlightsTray = self
            .get(
                &format!("/api/v1/highlights/{pk}/highlights_tray/"),
                &[],
                relative(&profile_path(username)),
            )
            .await?;
        Ok(tray.tray)
    }

    /// The items of one highlight: [`Self::stories`]'s endpoint asked with
    /// `highlight:<id>` (the tray's spelling, prefix included). From the
    /// browser, [`Self::highlight_window`], which needs `tray`. `None` for an
    /// id that no longer exists.
    ///
    /// **Reading it does not tell anybody you looked**: a view is registered
    /// by a separate mutation this project has no code to send (`no_seen.rs`).
    pub async fn highlight(
        &self,
        id: &str,
        tray: &[String],
        username: &str,
    ) -> Result<Option<Reel>, IgError> {
        if self.has_page() {
            return self.highlight_window(id, tray, username).await;
        }
        let envelope: ReelsMedia = self
            .get(
                "/api/v1/feed/reels_media/",
                &[("reel_ids", id)],
                // A highlight opens at an address of its own, with the bare id.
                &format!(
                    "stories/highlights/{}/",
                    id.strip_prefix("highlight:").unwrap_or(id)
                ),
            )
            .await?;
        Ok(envelope.reel())
    }

    /// The highlights a viewer opened at `id` shows without asking again:
    /// from the browser, `id`'s and those of `tray` around it, each with its
    /// items, the whole window [`Self::highlight`] reads and keeps one of.
    /// Without a browser, `id`'s alone. **One request either way**; none
    /// when `id` no longer exists.
    ///
    /// **Reading it does not tell anybody you looked**, as for
    /// [`Self::highlight`].
    pub async fn highlights_around(
        &self,
        id: &str,
        tray: &[String],
        username: &str,
    ) -> Result<Vec<Reel>, IgError> {
        if self.has_page() {
            return self.highlights_window(id, tray, username).await;
        }
        Ok(self
            .highlight(id, tray, username)
            .await?
            .into_iter()
            .collect())
    }

    /// The stories an account has up right now. One request. `None` means
    /// nothing is up: the endpoint answers 200 with an empty envelope.
    ///
    /// **This does not tell anybody you looked**, as for [`Self::highlight`].
    ///
    /// From the browser it is the story gallery ([`Self::reel_gallery`])
    /// over the home tray's leading run of reels not seen when `pk` is
    /// anywhere in that run, opened at `pk`, as the app opens a ring of the
    /// home tray (the capture of 2026-11-21 opened the 4th of a run of 18
    /// so; the gallery calls of 2026-11-13 and 2026-11-14 opened the first).
    /// Outside the run, a reel seen or not in the tray, it is the standalone
    /// viewer of `pk` ([`Self::reel_standalone`]), as the app opens a ring
    /// on a profile.
    pub async fn stories(&self, pk: Pk, username: &str) -> Result<Option<Reel>, IgError> {
        if self.has_page() {
            let id = pk.to_string();
            return match self.tray().await? {
                Some(run) if run.contains(&id) => self.reel_gallery(pk, &run).await,
                _ => self.reel_standalone(pk, username).await,
            };
        }
        let ids = pk.to_string();
        let envelope: ReelsMedia = self
            .get(
                "/api/v1/feed/reels_media/",
                &[("reel_ids", ids.as_str())],
                &if username.is_empty() {
                    String::new()
                } else {
                    format!("{}/", snob_core::model::in_a_path(username))
                },
            )
            .await?;
        Ok(envelope.reel())
    }
}

#[cfg(test)]
mod tests;

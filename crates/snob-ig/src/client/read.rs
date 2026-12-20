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
                "",
            )
            .await?;
        Ok(())
    }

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

    pub async fn resolve_username(&self, pk: Pk) -> Result<Option<String>, IgError> {
        if self.has_page() {
            if pk == self.session.ds_user_id {
                return Ok(Some(self.viewer().await?.username));
            }
            return Ok(Some(self.profile_by_pk(pk, "").await?.username));
        }
        Ok(self.user_info(pk).await?.map(|u| u.username))
    }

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

    async fn viewer(&self) -> Result<Viewer, IgError> {
        match self.ask_page(Ask::Viewer, "/").await? {
            Told::Viewer(viewer) => Ok(viewer),
            _ => Err(IgError::Unexpected {
                status: 0,
                body: "the page answered who it was served to with something else".into(),
            }),
        }
    }

    pub async fn user_info(&self, pk: Pk) -> Result<Option<UserInfo>, IgError> {
        let envelope: UserInfoEnvelope = self
            .get(&format!("/api/v1/users/{pk}/info/"), &[], "")
            .await?;
        Ok(envelope.user)
    }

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
            Ok(None) => {
                tracing::debug!("search knows no such account either");
                Err(failure)
            }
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

    pub async fn page(&self, path: &str) -> Result<String, IgError> {
        let answer = self.get_body(path, &[], "", Surface::Document).await?;
        if !answer.is_success() {
            return Err(self.refuse(&answer));
        }
        Ok(answer.body)
    }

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
                &format!(
                    "stories/highlights/{}/",
                    id.strip_prefix("highlight:").unwrap_or(id)
                ),
            )
            .await?;
        Ok(envelope.reel())
    }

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

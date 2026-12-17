//! The follow, the unfollow, a reel's like and its undo, a post's like,
//! its save and their undoing, a story's like and its undo, everything only
//! a write needs, and the one report.
//!
//! **The only file that writes** (docs/instagram.md, "The write regime"): a
//! follow or an unfollow leaves through [`IgClient::post`] without a
//! browser, or as a [`web::Ask::Write`] asked of the page; a reel's like as
//! one asked of the reels tab alone ([`IgClient::like_from_the_page`]); a
//! post's six as one asked of the home tab alone
//! ([`IgClient::post_from_the_page`]), a story's like and its undo too, from
//! the story's own address ([`IgClient::story_from_the_page`]). Each takes a [`graphql::Mutation`],
//! never a path, so another write is a compile error. **And the only one that reports**: a reel's play start
//! leaves through [`IgClient::report`] alone, as a [`web::Ask::Played`]
//! asked of the reels tab, and takes a [`graphql::Report`] and a reel a
//! clips answer served, never a path or a pk.

use serde::de::DeserializeOwned;
use snob_core::Pk;
use snob_core::budget::Via;

use crate::allowlist::Operation;
use crate::error::IgError;
use crate::graphql;
use crate::model::clips::{self, LikedReel, Seed, ServedReel};
use crate::model::comet;
use crate::model::{FriendshipResult, FriendshipStatus};
use crate::observe::Asked;
use crate::page_values::PageValues;
use crate::shortcode::MediaPk;
use crate::web;

use super::IgClient;
use super::ask::{Sent, answered, told_otherwise};
use super::headers::Surface;
use super::transport::{Answer, MAX_BODY_BYTES, load_of, read_capped, retry_after, served_of};

/// Whether a refused mutation is worth a discovery walk and a second attempt.
///
/// **Narrow twice over.** Everything that means "stop asking" is out: a
/// push-back, a challenge, a dead session, a cancellation. And the second
/// attempt is only safe when the first is known not to have happened: a 4xx,
/// a 404 (here a way of refusing a stale identifier; the walk reads the CDN,
/// not the API) or a 200 carrying `errors` that do not say otherwise
/// ([`IgError::QueryRefused`]) say so. A 5xx, a redirect, and a 200 that
/// would not decode do not: the write may have happened.
fn worth_rediscovering(error: &IgError) -> bool {
    match error {
        IgError::NotFound { .. } => true,
        IgError::Unexpected { status, .. } => {
            (200..300).contains(status) || (400..500).contains(status)
        }
        _ => false,
    }
}

/// Whether `answer` is a repost of `post` under `root`: the note made, by
/// the post's bare pk (`media_id`), as both reposts of the recording of
/// 2026-12-17 were answered.
fn reposted(answer: &serde_json::Value, root: &str, post: MediaPk) -> bool {
    answer
        .get("data")
        .and_then(|data| data.get(root))
        .and_then(|note| note.get("media_id"))
        .and_then(serde_json::Value::as_str)
        .and_then(|id| id.parse::<u64>().ok())
        == Some(post.get())
}

/// Whether `answer` is about `post` under `root`: its `media.id`, which may
/// carry the owner (`<pk>_<owner pk>`), as a save's did (the recording of
/// 2026-12-17).
fn echoes(answer: &serde_json::Value, root: &str, post: MediaPk) -> bool {
    answer
        .get("data")
        .and_then(|data| data.get(root))
        .and_then(|root| root.get("media"))
        .and_then(|media| media.get("id"))
        .and_then(|id| match id {
            serde_json::Value::String(id) => id
                .split_once('_')
                .map_or(id.as_str(), |(pk, _)| pk)
                .parse::<u64>()
                .ok(),
            serde_json::Value::Number(id) => id.as_u64(),
            _ => None,
        })
        == Some(post.get())
}

impl IgClient {
    /// **The only function in this workspace that sends anything other than a
    /// GET to Instagram without a browser**, a follow or an unfollow. From
    /// the page, [`IgClient::ask_page`] keeps the same promises for a
    /// [`web::Ask::Write`], and this refuses to send.
    ///
    /// - **It pays the write budget**, before it sends.
    /// - **It refuses without a CSRF token**: Instagram's 403 would cost a
    ///   request and a write slot and read as a dead session.
    /// - **It sends `Origin`**, which the Fetch standard requires on a POST.
    /// - **It follows no redirect** ([`super::transport::api_policy`]).
    /// - **It is not abandoned once in flight**: giving up on a write costs
    ///   knowing whether it happened. It is cancelable up to the moment it is
    ///   sent (`clear_to_send_write` reads the token) and not after.
    /// - **It cannot be pointed anywhere**: it takes a [`graphql::Mutation`].
    ///
    /// `referer` is the profile page the button would have been clicked on, a
    /// path with no leading slash.
    async fn post<T: DeserializeOwned>(
        &self,
        write: graphql::Mutation,
        form: &[(&str, &str)],
        referer: &str,
        style: Surface<'_>,
    ) -> Result<T, IgError> {
        // Before the budget is charged: a session that cannot write must not
        // spend a slot discovering it.
        if !self.can_write() {
            return Err(IgError::NoCsrfToken);
        }
        // From the page a write is asked of the tab
        // ([`IgClient::write_from_the_page`]), never built here.
        if self.page.is_some() {
            return Err(IgError::NotAllowed(format!(
                "POST {} built outside the tab",
                write.path()
            )));
        }

        let url = self.base.join(write.path())?;
        tracing::debug!(%url, operation = write.friendly_name(), "POST");
        let endpoint = url.path().to_string();
        let op = crate::observe::op_of_operation(Operation::of_write(write));

        self.pacer.clear_to_send_write().await?;

        let request = self
            .dressed(self.api.post(url), referer, style)
            .header("Origin", self.base.as_str().trim_end_matches('/'))
            .form(form);

        self.plain_http_allowed()?;
        let sent = std::time::Instant::now();
        let response = request
            .send()
            .await
            .map_err(IgError::from)
            .inspect_err(|error| self.tell_unanswered(op, Via::Direct, error))?;
        self.remember_claim(&response);

        let status = response.status();
        let heard = Asked {
            waited: Some(sent.elapsed()),
            ..Asked::of(op, Via::Direct, status.as_u16())
        };
        // Read before the body: one that will not read must not take them away.
        let retry_after = retry_after(&response);
        let load = load_of(&response);
        let served = served_of(&response);

        // With the policy `none()` a redirect arrives as a status. It is
        // neither success nor something to replay.
        if status.is_redirection() {
            let error = IgError::Unexpected {
                status: status.as_u16(),
                body: "Instagram redirected a write, which is never followed".into(),
            };
            self.tell(Asked {
                error: Some(&error),
                ..heard
            });
            return Err(error);
        }

        let body = match read_capped(response, MAX_BODY_BYTES).await {
            Ok(body) => body,
            Err(_) if !status.is_success() => String::new(),
            Err(e) => {
                self.tell(Asked {
                    error: Some(&e),
                    ..heard
                });
                return Err(e);
            }
        };
        self.tell(Asked {
            bytes: body.len() as u64,
            body: Some(&body),
            ..heard
        });

        self.decode(&Answer {
            endpoint,
            op,
            status: status.as_u16(),
            body,
            retry_after,
            load,
            served,
        })
    }

    /// Follows an account. **A write.** See [`IgClient::post`].
    pub async fn follow(
        &self,
        pk: Pk,
        username: &str,
        ids: &dyn graphql::DocIds,
    ) -> Result<FriendshipStatus, IgError> {
        self.friendship(graphql::Mutation::Follow, pk, username, ids)
            .await
    }

    /// Unfollows an account. **A write.** See [`IgClient::post`].
    pub async fn unfollow(
        &self,
        pk: Pk,
        username: &str,
        ids: &dyn graphql::DocIds,
    ) -> Result<FriendshipStatus, IgError> {
        self.friendship(graphql::Mutation::Unfollow, pk, username, ids)
            .await
    }

    /// The `doc_id` of a mutation, out of the page's own JavaScript, fetched
    /// with no cookie and no app id and not charged to the request budget.
    ///
    /// `bundles` are the ones the page the write is made from names, in its
    /// order. **Only those [`graphql::is_bundle`] takes are opened**, so a
    /// list that crossed the owner's socket cannot point the walk elsewhere.
    async fn doc_id_for<D: graphql::DocIds + ?Sized>(
        &self,
        mutation: graphql::Mutation,
        bundles: &[String],
        ids: &D,
    ) -> Result<String, IgError> {
        /// Instagram's largest bundle is around five megabytes.
        const MAX_BUNDLE_BYTES: usize = 12 * 1024 * 1024;
        /// A page names about 440 bundles; sixty is roughly seven megabytes,
        /// measured. Past that the shape has more likely changed.
        const MOST_BUNDLES: usize = 60;

        let name = mutation.friendly_name();

        let walked = bundles.iter().filter(|url| graphql::is_bundle(url));
        for url in walked.take(MOST_BUNDLES) {
            let bytes = match self.download_capped(url, MAX_BUNDLE_BYTES).await {
                Ok(bytes) => bytes,
                // A Ctrl+C is not a bundle that would not come down.
                Err(IgError::Canceled) => return Err(IgError::Canceled),
                Err(_) => continue,
            };
            if let Some(id) = graphql::doc_id_in(&String::from_utf8_lossy(&bytes), name) {
                tracing::debug!(name, %url, "found the mutation id");
                ids.put(name, &id);
                return Ok(id);
            }
        }

        Err(IgError::MutationNotFound { name })
    }

    /// The body of both writes, which differ by one word: `POST /api/graphql`
    /// naming the mutation (see [`crate::graphql`]).
    ///
    /// Two paid requests: the target's profile page, which is where the button
    /// would have been pressed, and the mutation. The `doc_id` is the one found
    /// last, else the captured seed ([`graphql::Mutation::seed_doc_id`]).
    /// **Nothing is read after the write**: the answer carries the
    /// relationship it left.
    async fn friendship(
        &self,
        mutation: graphql::Mutation,
        pk: Pk,
        username: &str,
        ids: &dyn graphql::DocIds,
    ) -> Result<FriendshipStatus, IgError> {
        // Before the page: `post` refuses too, but only after a paid request
        // of about 600 KB.
        if !self.can_write() {
            return Err(IgError::NoCsrfToken);
        }
        // A reel's like is made from the reels tab alone.
        if mutation.of_a_reel() {
            return Err(IgError::NotAllowed(format!(
                "POST {} made to an account",
                mutation.path()
            )));
        }

        let referer = if username.is_empty() {
            String::new()
        } else {
            format!("{}/", snob_core::model::in_a_path(username))
        };

        if self.page.is_some() {
            return self
                .write_from_the_page(mutation, pk, &format!("/{referer}"), ids)
                .await;
        }

        let html = self.page(&format!("/{referer}")).await?;
        // **Whose page it is, before any token is read off it.** A logged-out
        // page carries both tokens; its `PolarisViewer` tells it apart. A page
        // served to nobody or to another account authorizes no write.
        let values = PageValues::parse(&html);
        if web::viewer_of(&values, self.session.ds_user_id).is_err() {
            return Err(IgError::SessionExpired);
        }
        let tokens = graphql::extract_tokens(&html).ok_or(IgError::SessionExpired)?;

        let doc_id = Self::known_doc_id(mutation, ids);
        let bundles = graphql::bundles_in(&html);
        let (tokens, referer) = (&tokens, referer.as_str());
        self.rediscovering(mutation, doc_id, &bundles, ids, |doc_id| async move {
            self.mutate(mutation, tokens, &doc_id, pk, referer).await
        })
        .await
    }

    /// A write from the browser: the tab loads the profile (one paid read),
    /// then builds the write beside that document's values, paid from the
    /// write budget. The command sees neither the HTML nor a token.
    ///
    /// **The write's wait comes first**
    /// ([`crate::pace::Pacer::rested_for_a_write`]): the write bucket can hold
    /// one back a quarter of an hour, and the write is built only while the
    /// tab is still on its document.
    async fn write_from_the_page(
        &self,
        mutation: graphql::Mutation,
        pk: Pk,
        path: &str,
        ids: &dyn graphql::DocIds,
    ) -> Result<FriendshipStatus, IgError> {
        self.pacer.rested_for_a_write().await?;
        let ask = web::Ask::Document { path: path.into() };
        let endpoint = Sent::of(&ask);
        let web::Told::Document { answer, bundles } = self.ask_page(ask, "").await? else {
            return Err(told_otherwise("a document"));
        };
        let answer = answered(&endpoint, answer);
        if !answer.is_success() {
            return Err(self.refuse(&answer));
        }

        let doc_id = Self::known_doc_id(mutation, ids);
        self.rediscovering(mutation, doc_id, &bundles, ids, |doc_id| async move {
            self.write_asked(mutation, pk, &doc_id, path).await
        })
        .await
    }

    /// One attempt at the mutation from the page.
    async fn write_asked(
        &self,
        mutation: graphql::Mutation,
        pk: Pk,
        doc_id: &str,
        referrer: &str,
    ) -> Result<FriendshipStatus, IgError> {
        let variables = graphql::variables(mutation, graphql::Target::Account(pk))
            .ok_or_else(|| IgError::NotAllowed(format!("POST {}", mutation.path())))?;
        let ask = web::Ask::Write {
            mutation,
            variables,
            doc_id: doc_id.into(),
            route: mutation.route().into(),
        };
        let endpoint = Sent::of(&ask);
        let web::Told::Answer(answer) = self.ask_page(ask, referrer).await? else {
            return Err(told_otherwise("a write"));
        };
        let answer: FriendshipResult = self.decode(&answered(&endpoint, answer))?;
        Ok(answer.status())
    }

    /// The first half of a like by link: the reels tab loads the reel's own
    /// document, `/reels/<code>/` (one paid read, as any document is), and
    /// hands back the reel it preloads and the bundles it names; its HTML
    /// stays in the tab. **A `code` no reel's address spells is refused with
    /// nothing sent.**
    pub async fn reel_by_link(&self, code: &str) -> Result<ReelDocument, IgError> {
        let path = format!("{}{code}/", crate::allowlist::REELS);
        if !web::reels_address(&path) {
            return Err(IgError::NotAllowed(format!(
                "a navigation to {}",
                path.escape_debug()
            )));
        }
        let ask = web::Ask::Document { path };
        let endpoint = Sent::of(&ask);
        let web::Told::Reel {
            answer,
            bundles,
            seed,
        } = self.ask_page(ask, "").await?
        else {
            return Err(told_otherwise("a reel's document"));
        };
        let answer = answered(&endpoint, answer);
        if !answer.is_success() {
            return Err(self.refuse(&answer));
        }
        Ok(ReelDocument {
            seed: seed.as_deref().and_then(Seed::read),
            bundles,
        })
    }

    /// A reel's like (`wanted`) or its undo, asked of the reels tab at
    /// `referrer`, the reel's `/reels/<code>/`, on the document that served
    /// `reel`; whether the reel is liked, as the answer says. **A write**:
    /// refused without a CSRF token, not abandoned once in flight, sent with
    /// `Origin` and following no redirect. **Paid as the person's pace**
    /// ([`IgClient::ask_page`]): no write bucket and no profile document.
    /// Sent once more under a number rediscovered in `bundles`, the
    /// document's, only when the first answer says it did not happen.
    pub async fn like_from_the_page<D: graphql::DocIds + ?Sized>(
        &self,
        reel: &LikedReel,
        wanted: bool,
        referrer: &str,
        bundles: &[String],
        ids: &D,
    ) -> Result<bool, IgError> {
        let mutation = if wanted {
            graphql::Mutation::LikeReel
        } else {
            graphql::Mutation::UnlikeReel
        };
        let doc_id = Self::known_doc_id(mutation, ids);
        self.rediscovering(mutation, doc_id, bundles, ids, |doc_id| async move {
            self.like_asked(mutation, reel, &doc_id, referrer).await
        })
        .await
    }

    /// One attempt at a like or its undo from the reels tab.
    async fn like_asked(
        &self,
        mutation: graphql::Mutation,
        reel: &LikedReel,
        doc_id: &str,
        referrer: &str,
    ) -> Result<bool, IgError> {
        let variables = graphql::variables(mutation, graphql::Target::Reel(reel))
            .ok_or_else(|| IgError::NotAllowed(format!("POST {}", mutation.path())))?;
        let ask = web::Ask::Write {
            mutation,
            variables,
            doc_id: doc_id.into(),
            route: mutation.route().into(),
        };
        let endpoint = Sent::of(&ask);
        let web::Told::Answer(answer) = self.ask_page(ask, referrer).await? else {
            return Err(told_otherwise("a like"));
        };
        let answer: serde_json::Value = self.decode(&answered(&endpoint, answer))?;
        let root = Operation::of_write(mutation).root_field();
        clips::liked_in(&answer, root, reel.pk())
            .ok_or_else(|| IgError::Decode("a like's answer that says nothing of its reel".into()))
    }

    /// A post's like, its save, its repost or their undoing (`mutation`),
    /// asked of the home tab on `/`, naming `post`, which the home feed must
    /// have served there: **the tab adds the tracking token it served with
    /// it**, and refuses a post it did not serve with nothing sent. Whether
    /// the post is liked (a like and its undo), saved (a save and its undo)
    /// or reposted (a repost and its undo) now, as the answer says. **A
    /// write**: refused without a CSRF token, not abandoned once in flight.
    /// **Paid as the person's pace**, but for a repost, which pays the write
    /// bucket and is refused when it would wait for it longer than a press
    /// may (`IgError::WaitTooLong`); and sent **once, under its recorded
    /// number alone**: one that is refused says so, and a person presses
    /// again.
    pub async fn post_from_the_page(
        &self,
        mutation: graphql::Mutation,
        post: MediaPk,
    ) -> Result<bool, IgError> {
        let refused = || IgError::NotAllowed(format!("POST {}", mutation.path()));
        if !mutation.of_a_post() {
            return Err(refused());
        }
        let variables =
            graphql::variables(mutation, graphql::Target::Post(post)).ok_or_else(refused)?;
        let ask = web::Ask::Write {
            mutation,
            variables,
            doc_id: mutation.seed_doc_id().into(),
            route: mutation.route().into(),
        };
        let endpoint = Sent::of(&ask);
        let web::Told::Answer(answer) = self.ask_page(ask, "/").await? else {
            return Err(told_otherwise("a post's write"));
        };
        let answer: serde_json::Value = self.decode(&answered(&endpoint, answer))?;
        let root = Operation::of_write(mutation).root_field();
        let said = match mutation {
            graphql::Mutation::LikePost | graphql::Mutation::UnlikePost => {
                clips::liked_in(&answer, root, post)
            }
            graphql::Mutation::SavePost => echoes(&answer, root, post).then_some(true),
            graphql::Mutation::UnsavePost => echoes(&answer, root, post).then_some(false),
            graphql::Mutation::Repost => reposted(&answer, root, post).then_some(true),
            graphql::Mutation::UndoRepost => echoes(&answer, root, post).then_some(false),
            graphql::Mutation::Follow
            | graphql::Mutation::Unfollow
            | graphql::Mutation::LikeReel
            | graphql::Mutation::UnlikeReel
            | graphql::Mutation::LikeStory
            | graphql::Mutation::UnlikeStory => None,
        };
        said.ok_or_else(|| {
            IgError::Decode("a post's write's answer that says nothing of its post".into())
        })
    }

    /// A story's like or its undo (`mutation`), asked of the home tab from
    /// the story's own address, `/stories/<owner>/<story pk>/`, naming
    /// `story`, which the home tray's gallery must have served there: the
    /// tab refuses a story it did not serve with nothing sent. Whether the
    /// story is liked now: the answer names nothing but its root, as both
    /// of the recording of 2026-12-17 did. **A write**: refused without a
    /// CSRF token, not abandoned once in flight. **Paid as the person's
    /// pace**, and sent **once, under its recorded number alone**.
    pub async fn story_from_the_page(
        &self,
        mutation: graphql::Mutation,
        owner: &str,
        story: MediaPk,
    ) -> Result<bool, IgError> {
        let refused = || IgError::NotAllowed(format!("POST {}", mutation.path()));
        if !mutation.of_a_story() || !crate::allowlist::profile_name(owner) {
            return Err(refused());
        }
        let variables =
            graphql::variables(mutation, graphql::Target::Story(story)).ok_or_else(refused)?;
        let ask = web::Ask::Write {
            mutation,
            variables,
            doc_id: mutation.seed_doc_id().into(),
            route: mutation.route().into(),
        };
        let endpoint = Sent::of(&ask);
        let referrer = format!("/stories/{owner}/{story}/");
        let web::Told::Answer(answer) = self.ask_page(ask, &referrer).await? else {
            return Err(told_otherwise("a story's like"));
        };
        let answer: serde_json::Value = self.decode(&answered(&endpoint, answer))?;
        let root = Operation::of_write(mutation).root_field();
        let answered = answer
            .get("data")
            .and_then(|data| data.get(root))
            .is_some_and(serde_json::Value::is_object);
        answered
            .then_some(mutation == graphql::Mutation::LikeStory)
            .ok_or_else(|| IgError::Decode("a story's like's answer that says nothing".into()))
    }

    /// Tells Instagram the desktop app's Reels viewer started playing
    /// `reel`, as `start` says, under `play`, an id new for this play start:
    /// `report`, from `referrer`, the reel's `/reels/<code>/`. **Paid as the
    /// person's pace** (`IgClient::ask_page`): a cooldown or a cancel stops
    /// it, nothing is charged or waited for. An answer that is not the echo
    /// of the reel and the play is no success; one that pushes back starts
    /// the cooldown, as any answer of Instagram's does.
    pub async fn report(
        &self,
        report: graphql::Report,
        reel: &ServedReel,
        start: web::PlayStart,
        play: web::PlayId,
        referrer: &str,
    ) -> Result<(), IgError> {
        let (vi, si) = (reel.pk().to_string(), play.as_str().to_string());
        let ask = match report {
            graphql::Report::Play => web::played(reel, start, play),
        };
        let endpoint = Sent::of(&ask);
        let web::Told::Answer(answer) = self.ask_page(ask, referrer).await? else {
            return Err(told_otherwise("a play report"));
        };
        let answer = answered(&endpoint, answer);
        if !answer.is_success() {
            return Err(self.refuse(&answer));
        }
        match comet::read(&answer.body) {
            Some(comet::Answer::Payload(payload)) if comet::echoes(&payload, &vi, &si) => Ok(()),
            Some(comet::Answer::Error(error)) => Err(self.refuse(&Answer {
                body: error.as_api_body(),
                ..answer
            })),
            _ => Err(IgError::Decode(
                "a play report's answer that does not echo it".into(),
            )),
        }
    }

    /// The `doc_id` a mutation is sent under first: the one found last, or the seed.
    fn known_doc_id<D: graphql::DocIds + ?Sized>(mutation: graphql::Mutation, ids: &D) -> String {
        ids.get(mutation.friendly_name())
            .unwrap_or_else(|| mutation.seed_doc_id().to_string())
    }

    /// `send` under `doc_id`, and once more under a rediscovered one only when
    /// the first answer says the write did not happen
    /// ([`worth_rediscovering`]) and the walk found a different id. The
    /// original error is what the user hears otherwise.
    async fn rediscovering<T, D, Sent>(
        &self,
        mutation: graphql::Mutation,
        doc_id: String,
        bundles: &[String],
        ids: &D,
        send: impl Fn(String) -> Sent,
    ) -> Result<T, IgError>
    where
        D: graphql::DocIds + ?Sized,
        Sent: Future<Output = Result<T, IgError>>,
    {
        match send(doc_id.clone()).await {
            Ok(status) => Ok(status),
            Err(first) if worth_rediscovering(&first) => {
                let Ok(found) = self.doc_id_for(mutation, bundles, ids).await else {
                    return Err(first);
                };
                if found == doc_id {
                    return Err(first);
                }
                tracing::debug!(
                    name = mutation.friendly_name(),
                    "the stored identifier was stale; trying the new one"
                );
                send(found).await
            }
            Err(other) => Err(other),
        }
    }

    /// One attempt at the mutation without a browser.
    async fn mutate(
        &self,
        mutation: graphql::Mutation,
        tokens: &graphql::PageTokens,
        doc_id: &str,
        pk: Pk,
        referer: &str,
    ) -> Result<FriendshipStatus, IgError> {
        let body = graphql::mutation_body(tokens, mutation, doc_id, pk)
            .ok_or_else(|| IgError::NotAllowed(format!("POST {}", mutation.path())))?;
        let form: Vec<(&str, &str)> = body.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();

        let answer: FriendshipResult = self
            .post(
                mutation,
                &form,
                referer,
                Surface::Relay {
                    friendly_name: mutation.friendly_name(),
                    lsd: tokens.lsd.expose(),
                },
            )
            .await?;
        Ok(answer.status())
    }
}

/// A reel's own document, as the reels tab loaded it for a like by link.
#[derive(Debug, Clone)]
pub struct ReelDocument {
    /// The reel it preloads; `None` when it preloads none that reads.
    pub seed: Option<Seed>,
    /// The bundles it names, where a like's number is looked for again.
    pub bundles: Vec<String>,
}

#[cfg(test)]
mod tests {
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;
    use crate::client::harness::{
        FOLLOWED, Known, LOGGED_IN_PAGE, Scripted, client, instagram_that_takes_a_write, page_said,
        spending_client, watching_as, writer,
    };
    use crate::client::page::{Method, Page, PageError, PageResponse, PushedBack};
    use crate::error::declares_failure;

    /// A second mutation is sent only after an answer that says the first
    /// did not happen.
    ///
    /// The ambiguous ones are the point: a 502 from an edge that may already
    /// have forwarded the write, the redirect neither arm follows, and a 200
    /// this program could not read. None of them may earn a discovery walk
    /// and then a second attempt on the identifier it found.
    #[test]
    fn a_write_is_rediscovered_only_after_a_refusal_that_says_it_did_not_happen() {
        let unexpected = |status: u16| IgError::Unexpected {
            status,
            body: String::new(),
        };
        for refused in [
            unexpected(400),
            unexpected(200),
            IgError::NotFound { what: None },
        ] {
            assert!(worth_rediscovering(&refused), "{refused:?}");
        }
        for ambiguous in [
            unexpected(502),
            unexpected(302),
            unexpected(0),
            IgError::Decode("an answer that would not parse".into()),
            // Instagram said not to repeat it; another identifier would be
            // refused the same way.
            IgError::QueryRefused {
                body: String::new(),
            },
            IgError::RateLimited,
            IgError::FeedbackRequired,
            IgError::SessionExpired,
            IgError::Canceled,
            IgError::NoCsrfToken,
        ] {
            assert!(
                !worth_rediscovering(&ambiguous),
                "{ambiguous:?} would have the write sent twice"
            );
        }
    }

    /// **What the mutation really answers**, captured live. Misread, the
    /// follow happens and the command says it has not.
    const FOLLOWED_GRAPHQL: &str = r#"{"data":{"xdt_create_friendship":{"friendship_status":{"following":true,"outgoing_request":false}}}}"#;

    /// The mobile shape, which this endpoint does not send and the client reads
    /// anyway. Instagram has been moving the web client onto the `/api/v1/`
    /// routes everywhere else, and the day it moves this one the answer changes
    /// shape without changing meaning.
    const FOLLOWED_OBJECT: &str =
        r#"{"status":"ok","friendship_status":{"following":true,"outgoing_request":false}}"#;

    /// **The request goes to `/api/graphql` and names the mutation**, which is
    /// what the real client does and what three live attempts established — see
    /// [`crate::graphql`] for the two that were sent first and changed nothing.
    #[tokio::test]
    async fn a_follow_names_the_mutation_with_the_id_it_was_given() {
        let server = instagram_that_takes_a_write(FOLLOWED).await;

        let status = writer(&server)
            .await
            .follow(Pk::new(7), "someone", &Known)
            .await
            .unwrap();
        assert!(status.following);

        let requests = server.received_requests().await.unwrap();
        let write = requests
            .iter()
            .find(|r| r.method == wiremock::http::Method::POST)
            .expect("the mutation");
        assert_eq!(write.url.path(), "/api/graphql");

        let body = String::from_utf8_lossy(&write.body);
        assert!(
            body.contains("fb_api_req_friendly_name=usePolarisFollowMutation"),
            "{body}"
        );
        assert!(body.contains("doc_id=26508036048874888"), "{body}");
        assert!(body.contains("fb_dtsg=DTSG-TOKEN"), "{body}");
        assert!(body.contains("lsd=LSD-TOKEN"), "{body}");
        // The account, percent-encoded inside the variables object.
        assert!(body.contains("target_user_id"), "{body}");
    }

    /// **A page and a mutation, and both are paid for.** The page is the
    /// expensive half and it is why there is no bulk mode to be tempted by.
    #[tokio::test]
    async fn a_write_costs_a_page_and_a_mutation() {
        let server = instagram_that_takes_a_write(FOLLOWED).await;
        writer(&server)
            .await
            .follow(Pk::new(7), "someone", &Known)
            .await
            .unwrap();

        let requests = server.received_requests().await.unwrap();
        assert_eq!(requests.len(), 2, "{requests:?}");
        // And the page asked for is the target's, which is where a browser
        // would have been standing.
        let page = requests
            .iter()
            .find(|r| r.method == wiremock::http::Method::GET)
            .expect("the page");
        assert_eq!(page.url.path(), "/someone/");
    }

    /// A page that names no viewer is nobody's, and reporting a dead session
    /// beats sending a mutation and reading whatever comes back.
    #[tokio::test]
    async fn a_page_that_names_no_viewer_is_reported_as_a_dead_session() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200).set_body_string("<html>log in</html>"))
            .mount(&server)
            .await;

        let error = writer(&server)
            .await
            .follow(Pk::new(7), "someone", &Known)
            .await
            .unwrap_err();
        assert!(matches!(error, IgError::SessionExpired), "{error:?}");
        assert!(
            server
                .received_requests()
                .await
                .unwrap()
                .iter()
                .all(|r| r.method == wiremock::http::Method::GET),
            "nothing may be sent without the tokens to authorize it"
        );
    }

    /// A page served to the session's account that carries neither token
    /// cannot authorize a mutation either: the page, one GET, and nothing
    /// posted.
    #[tokio::test]
    async fn a_page_of_the_session_without_the_tokens_is_reported_as_a_dead_session() {
        let server = MockServer::start().await;
        let untokened = r#"<html><script>
    {"define":[["PolarisViewer",[],{"data":{"id":"42","username":"me","fbid":"17841400000000042"},"id":"42"},1508]]}
    </script></html>"#;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200).set_body_string(untokened))
            .mount(&server)
            .await;

        let error = writer(&server)
            .await
            .follow(Pk::new(7), "someone", &Known)
            .await
            .unwrap_err();
        assert!(matches!(error, IgError::SessionExpired), "{error:?}");
        let received = server.received_requests().await.unwrap();
        assert_eq!(received.len(), 1, "the page alone");
        assert_eq!(received[0].method, wiremock::http::Method::GET);
    }

    /// **A logged-out page hands out both tokens**, and its `PolarisViewer`
    /// is what says so. Sending the mutation with them would be a write
    /// Instagram answers as nobody's; it is an expired session instead, and
    /// nothing is posted.
    #[tokio::test]
    async fn a_logged_out_page_with_tokens_writes_nothing() {
        const LOGGED_OUT: &str = r#"<html><script>
            {"define":[["DTSGInitData",[],{"token":"DTSG-TOKEN"},258],
                       ["LSD",[],{"token":"LSD-TOKEN"},323],
                       ["PolarisViewer",[],{"data":null,"id":null},1508]]}
            </script></html>"#;
        assert!(graphql::extract_tokens(LOGGED_OUT).is_some());

        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200).set_body_string(LOGGED_OUT))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_string(FOLLOWED))
            .expect(0)
            .mount(&server)
            .await;

        let error = writer(&server)
            .await
            .follow(Pk::new(7), "someone", &Known)
            .await
            .unwrap_err();
        assert!(matches!(error, IgError::SessionExpired), "{error:?}");
        assert_eq!(server.received_requests().await.unwrap().len(), 1);
    }

    /// A page served to another account is not this session's to write
    /// from, whatever tokens it carries; and a page whose viewer was not
    /// read says nothing about whose it is.
    #[tokio::test]
    async fn a_page_of_another_account_writes_nothing() {
        const ANOTHER: &str = r#"<html><script>
            {"define":[["DTSGInitData",[],{"token":"DTSG-TOKEN"},258],
                       ["LSD",[],{"token":"LSD-TOKEN"},323],
                       ["PolarisViewer",[],{"data":{"id":"43","username":"other","fbid":"17841400000000043"},"id":"43"},1508]]}
            </script></html>"#;
        const NOBODY_SAID: &str = r#"<html><script>
            {"define":[["DTSGInitData",[],{"token":"DTSG-TOKEN"},258],
                       ["LSD",[],{"token":"LSD-TOKEN"},323]]}
            </script></html>"#;
        for page in [ANOTHER, NOBODY_SAID] {
            let server = MockServer::start().await;
            Mock::given(method("GET"))
                .respond_with(ResponseTemplate::new(200).set_body_string(page))
                .mount(&server)
                .await;
            Mock::given(method("POST"))
                .respond_with(ResponseTemplate::new(200).set_body_string(FOLLOWED))
                .expect(0)
                .mount(&server)
                .await;

            let error = writer(&server)
                .await
                .unfollow(Pk::new(7), "someone", &Known)
                .await
                .unwrap_err();
            assert!(matches!(error, IgError::SessionExpired), "{error:?}");
        }
    }

    /// The same from the page: a logged-out document the tab loaded is
    /// refused before the write is asked, or paid for.
    #[tokio::test]
    async fn a_logged_out_page_from_the_browser_writes_nothing() {
        let (client, _) = watching_as("http://127.0.0.1:9", false);
        let page = Scripted::building(|request| {
            if request.method == Method::Post {
                Ok(page_said(200, FOLLOWED))
            } else {
                Ok(page_said(
                    200,
                    &LOGGED_IN_PAGE.replace(
                        r#"{"data":{"id":"42","username":"me","fbid":"17841400000000042"},"id":"42"}"#,
                        r#"{"data":null,"id":null}"#,
                    ),
                ))
            }
        });
        let client = client.through(page.clone());

        let error = client
            .follow(Pk::new(7), "someone", &Known)
            .await
            .unwrap_err();
        assert!(matches!(error, IgError::SessionExpired), "{error:?}");
        assert_eq!(page.asked().len(), 1, "the page, and no write");
        assert!(page.asks().iter().all(|c| !is_a_write(c)));
        assert_eq!(client.pacer().spent(), 1, "only the page was paid for");
    }

    /// Either answer shape means the same thing to the caller.
    #[tokio::test]
    async fn both_answer_shapes_read_the_same() {
        for body in [FOLLOWED, FOLLOWED_OBJECT, FOLLOWED_GRAPHQL] {
            let server = instagram_that_takes_a_write(body).await;
            let status = writer(&server)
                .await
                .follow(Pk::new(7), "someone", &Known)
                .await
                .unwrap();
            assert!(status.following, "{body}");
            assert!(!status.outgoing_request, "{body}");
        }
    }

    /// A private account answers `requested`, and that is not a follow.
    #[tokio::test]
    async fn a_private_account_answers_that_it_was_asked() {
        let server = instagram_that_takes_a_write(r#"{"result":"requested","status":"ok"}"#).await;

        let status = writer(&server)
            .await
            .follow(Pk::new(7), "someone", &Known)
            .await
            .unwrap();
        assert!(status.outgoing_request);
        assert!(!status.following, "a request is not a follow");
    }

    /// The three headers a POST carries that a GET does not, plus the CSRF
    /// token, which a GET carries too but a write cannot go without.
    #[tokio::test]
    async fn a_write_carries_origin_a_content_type_and_the_csrf_token() {
        let server = instagram_that_takes_a_write(FOLLOWED).await;
        writer(&server)
            .await
            .follow(Pk::new(7), "someone", &Known)
            .await
            .unwrap();

        let requests = server.received_requests().await.unwrap();
        let headers = &requests
            .iter()
            .find(|r| r.method == wiremock::http::Method::POST)
            .expect("the mutation")
            .headers;
        assert_eq!(
            headers.get("origin").unwrap(),
            server.uri().trim_end_matches('/'),
            "a same-origin POST carries Origin, unlike a same-origin GET"
        );
        assert_eq!(
            headers.get("content-type").unwrap(),
            "application/x-www-form-urlencoded"
        );
        assert_eq!(headers.get("x-csrftoken").unwrap(), "TOKEN");
        assert!(headers.contains_key("cookie"));
        // And it does announce itself as the app, because `/api/graphql` is
        // the app's route. The surface that does not is the page fetch, and
        // `a_navigation_does_not_claim_to_be_the_app` next door asserts the
        // two against each other.
        assert!(headers.contains_key("x-ig-app-id"));
        assert!(headers.contains_key("user-agent"));
        assert!(headers.contains_key("accept-language"));
    }

    /// **Nothing is sent at all** when the session cannot sign the request.
    /// Discovering it from Instagram's 403 would cost a request, a slot of the
    /// write budget, and a message telling the user their session had expired
    /// when it had not.
    #[tokio::test]
    async fn a_session_without_a_csrf_token_sends_nothing() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_body_string(FOLLOWED))
            .mount(&server)
            .await;

        // `client` builds a pasted session, which has no token.
        let error = client(&server)
            .await
            .follow(Pk::new(7), "someone", &Known)
            .await
            .unwrap_err();
        assert!(matches!(error, IgError::NoCsrfToken), "{error:?}");
        assert!(
            server.received_requests().await.unwrap().is_empty(),
            "the refusal must happen before anything goes out"
        );
    }

    /// A redirect on a write is refused rather than followed. Following one
    /// would mean asking Instagram to do the thing a second time, and reqwest
    /// repeats the method and the body on a 307 or a 308.
    #[tokio::test]
    async fn a_redirected_write_is_not_replayed() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200).set_body_string(LOGGED_IN_PAGE))
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/api/graphql"))
            .respond_with(ResponseTemplate::new(307).insert_header("location", "/api/graphql"))
            .mount(&server)
            .await;

        let error = writer(&server)
            .await
            .unfollow(Pk::new(7), "someone", &Known)
            .await
            .unwrap_err();
        assert!(
            matches!(error, IgError::Unexpected { status: 307, .. }),
            "{error:?}"
        );
        assert_eq!(
            server
                .received_requests()
                .await
                .unwrap()
                .iter()
                .filter(|r| r.method == wiremock::http::Method::POST)
                .count(),
            1,
            "the write must have been sent exactly once"
        );
    }

    /// An action block on a write earns a cooldown, and the budget is asked to
    /// remember it. Driven through `Recording`, which does remember, rather
    /// than through `Pacer::unlimited`, which answers `Ok(0)` and forgets.
    #[tokio::test]
    async fn an_action_block_on_a_write_is_recorded() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            // No `spam` field: that one short-circuits to `RateLimited` before
            // the message is read, and what is under test here is the action
            // block, which carries the longer cooldown.
            .and(path("/api/graphql"))
            .respond_with(
                ResponseTemplate::new(400)
                    .set_body_string(r#"{"message":"feedback_required","status":"fail"}"#),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200).set_body_string(LOGGED_IN_PAGE))
            .mount(&server)
            .await;

        let (client, budget) = watching_as(&server.uri(), true);

        let error = client
            .follow(Pk::new(7), "someone", &Known)
            .await
            .unwrap_err();
        assert!(matches!(error, IgError::FeedbackRequired), "{error:?}");
        assert_eq!(budget.calls().len(), 1, "the cooldown was not written down");
    }

    /// **The refusal that was being read as success.**
    ///
    /// This is the shape a real block arrives in: HTTP 200, no `status`, no
    /// `message`, the reason inside an `errors` array. Every field of
    /// `FriendshipResult` is optional, so without `declares_failure` reading
    /// this envelope the body deserializes cleanly with all of them absent and
    /// the command reports "Instagram accepted it, but nothing changed", with
    /// the write budget spent and no cooldown written down.
    #[tokio::test]
    async fn a_graphql_refusal_under_a_200_is_an_action_block_and_not_a_success() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/graphql"))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                r#"{"data":null,"errors":[{"message":"feedback_required",
                    "summary":"Try Again Later",
                    "description":"We restrict certain activity to protect our community."}]}"#,
            ))
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200).set_body_string(LOGGED_IN_PAGE))
            .mount(&server)
            .await;

        let (client, budget) = watching_as(&server.uri(), true);

        let error = client
            .follow(Pk::new(7), "someone", &Known)
            .await
            .unwrap_err();
        assert!(matches!(error, IgError::FeedbackRequired), "{error:?}");
        assert_eq!(budget.calls().len(), 1, "the cooldown was not written down");
    }

    /// The reason may be in any of the three fields, and which one is not ours
    /// to choose. `summary` alone is enough.
    #[tokio::test]
    async fn a_graphql_reason_is_found_wherever_instagram_put_it() {
        for body in [
            r#"{"errors":[{"message":"checkpoint_required"}]}"#,
            r#"{"errors":[{"summary":"checkpoint_required"}]}"#,
            r#"{"errors":[{"description":"checkpoint_required"}]}"#,
        ] {
            assert!(declares_failure(body), "not seen as a failure: {body}");
            assert!(
                matches!(
                    crate::error::classify(200, body),
                    IgError::Checkpoint { .. }
                ),
                "not classified from: {body}"
            );
        }
    }

    /// An empty `errors` array is what a *successful* GraphQL answer may carry.
    /// Reading it as a refusal would fail every write that worked.
    #[tokio::test]
    async fn an_empty_errors_array_is_not_a_refusal() {
        assert!(!declares_failure(r#"{"data":{"x":1},"errors":[]}"#));
    }

    /// **The write path measures its own push-backs now.**
    ///
    /// It was the one class of request that never did: `note_push_back` was
    /// called from `get` and from `get_body`, never from `post`, and `post` did
    /// not so much as read the header. So the endpoint most likely to say
    /// something worth hearing was the one nobody was listening to.
    #[tokio::test]
    async fn a_write_keeps_the_retry_after_it_was_given() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/graphql"))
            .respond_with(
                ResponseTemplate::new(429)
                    .insert_header("Retry-After", "30")
                    .set_body_string(r#"{"message":"please wait a few minutes"}"#),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200).set_body_string(LOGGED_IN_PAGE))
            .mount(&server)
            .await;

        let (client, _) = watching_as(&server.uri(), true);
        let error = client
            .follow(Pk::new(7), "someone", &Known)
            .await
            .unwrap_err();
        assert!(matches!(error, IgError::RateLimited), "{error:?}");
    }

    /// A 5xx the edge proxy answered in text (made-up values in the
    /// capture's shape) is the server's problem: no cooldown, and the write
    /// is not sent again, rediscovered or not.
    #[tokio::test]
    async fn a_text_server_error_on_a_write_is_neither_recorded_nor_repeated() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/api/graphql"))
            .respond_with(
                ResponseTemplate::new(500)
                    .insert_header("proxy-status", "http_request_error")
                    .set_body_raw("<html>server error</html>", "text/html"),
            )
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .respond_with(ResponseTemplate::new(200).set_body_string(LOGGED_IN_PAGE))
            .mount(&server)
            .await;

        let (client, budget) = watching_as(&server.uri(), true);
        let error = client
            .follow(Pk::new(7), "someone", &Known)
            .await
            .unwrap_err();
        assert!(
            matches!(error, IgError::Unexpected { status: 500, .. }),
            "{error:?}"
        );
        assert!(budget.calls().is_empty(), "{:?}", budget.calls());
        let posts = server
            .received_requests()
            .await
            .unwrap()
            .into_iter()
            .filter(|r| r.method == wiremock::http::Method::POST)
            .count();
        assert_eq!(posts, 1);

        // The same from the page.
        let (client, budget) = watching_as("http://127.0.0.1:9", false);
        let page = page_for_a_write(|| {
            let mut answer = page_said(500, "<html>server error</html>");
            answer.headers = vec![
                ("proxy-status".into(), "http_request_error".into()),
                ("content-type".into(), "text/html".into()),
            ];
            Ok(answer)
        });
        let client = client.through(page.clone());
        let error = client
            .follow(Pk::new(7), "someone", &Known)
            .await
            .unwrap_err();
        assert!(
            matches!(error, IgError::Unexpected { status: 500, .. }),
            "{error:?}"
        );
        assert!(budget.calls().is_empty(), "{:?}", budget.calls());
        assert_eq!(page.asked().len(), 2, "one page, one write, nothing more");
    }

    /// A GraphQL answer that says the call is not worth repeating stops the
    /// write where it is: no cooldown, and no second mutation.
    #[tokio::test]
    async fn a_write_refused_as_not_worth_repeating_is_sent_once() {
        let server = instagram_that_takes_a_write(
            r#"{"errors":[{"message":"invalid_variable_type","severity":"CRITICAL",
            "code":1000001,"allow_user_retry":false}],"extensions":{"is_final":true}}"#,
        )
        .await;
        let error = writer(&server)
            .await
            .follow(Pk::new(7), "someone", &Known)
            .await
            .unwrap_err();
        assert!(matches!(error, IgError::QueryRefused { .. }), "{error:?}");
        assert!(!error.is_push_back());
        let posts = server
            .received_requests()
            .await
            .unwrap()
            .into_iter()
            .filter(|r| r.method == wiremock::http::Method::POST)
            .count();
        assert_eq!(posts, 1);
    }

    /// A tab that builds each intent on the invented page, answers the
    /// profile's document with a page served to the session's account, and
    /// the mutation with `post`. The document names no bundle, so nothing is
    /// ever downloaded.
    fn page_for_a_write(
        post: impl Fn() -> Result<PageResponse, PageError> + Send + Sync + 'static,
    ) -> std::sync::Arc<Scripted> {
        Scripted::building(move |request| {
            if request.method == Method::Post {
                post()
            } else {
                Ok(page_said(200, LOGGED_IN_PAGE))
            }
        })
    }

    /// Whether `call` asks for a write.
    fn is_a_write(call: &web::Call) -> bool {
        matches!(call.ask, web::Ask::Write { .. })
    }

    /// The fields of the app's Relay form, in its order.
    const RELAY_FIELDS: [&str; 29] = [
        "av",
        "__d",
        "__user",
        "__a",
        "__req",
        "__hs",
        "dpr",
        "__ccg",
        "__rev",
        "__s",
        "__hsi",
        "__dyn",
        "__csr",
        "__hsdp",
        "__hblp",
        "__sjsp",
        "__comet_req",
        "fb_dtsg",
        "jazoest",
        "lsd",
        "__spin_r",
        "__spin_b",
        "__spin_t",
        "__crn",
        "fb_api_caller_class",
        "fb_api_req_friendly_name",
        "server_timestamps",
        "variables",
        "doc_id",
    ];

    /// The `doc_id`s a run found since the seeds were captured: none of
    /// them the seed, so a write sent under the seed is told apart.
    struct Found;

    impl graphql::DocIds for Found {
        fn get(&self, name: &str) -> Option<String> {
            Some(match name {
                "usePolarisFollowMutation" => "11111111111111111".into(),
                _ => "22222222222222222".into(),
            })
        }
        fn put(&self, _: &str, _: &str) {}
    }

    /// From the page, a write is the profile's document, one read, and the
    /// write the tab builds beside it, one write: the app's 29 fields in its
    /// order, as the viewer's fbid, on the profile's route, under the
    /// `doc_id` the run knows for it rather than the seed, made from the
    /// profile. The session needs no token of its own: the page has one.
    #[tokio::test]
    async fn a_write_from_the_page_is_built_in_the_tab_with_the_apps_form() {
        let page = page_for_a_write(|| Ok(page_said(200, FOLLOWED)));
        let (client, budget) = spending_client(page.clone());

        let status = client
            .follow(Pk::new(7), "someone", &Found)
            .await
            .expect("the page took the write");
        assert!(status.following);
        assert_eq!(budget.reserved(), (1, 1), "one read and one write");
        assert_eq!(
            budget.order(),
            ["write wait", "read", "write"],
            "the write's wait before the profile, and none between the two"
        );

        let asks = page.asks();
        assert_eq!(asks.len(), 2, "the document and the write");
        assert_eq!(
            asks[0].ask,
            web::Ask::Document {
                path: "/someone/".into()
            }
        );
        assert_eq!(
            asks[1].ask,
            web::Ask::Write {
                mutation: graphql::Mutation::Follow,
                variables: graphql::variables(
                    graphql::Mutation::Follow,
                    graphql::Target::Account(Pk::new(7))
                )
                .expect("a follow's variables"),
                doc_id: "11111111111111111".into(),
                route: graphql::PROFILE_ROUTE.into(),
            }
        );
        assert_eq!(asks[1].referrer, "/someone/");

        let asked = page.asked();
        assert_eq!(asked.len(), 2, "the page and the mutation");
        assert!(asked[0].navigate, "the profile is loaded");
        let write = &asked[1];
        assert_eq!(write.method, Method::Post);
        assert_eq!(write.url, "http://127.0.0.1:9/api/graphql");
        assert_eq!(write.referrer, "http://127.0.0.1:9/someone/");
        let form: Vec<(String, String)> =
            url::form_urlencoded::parse(write.body.as_deref().unwrap_or_default().as_bytes())
                .into_owned()
                .collect();
        let names: Vec<&str> = form.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, RELAY_FIELDS);
        let field = |name: &str| {
            form.iter()
                .find(|(n, _)| n == name)
                .map(|(_, v)| v.as_str())
        };
        assert_eq!(field("av"), Some("17841400000000001"), "the viewer's fbid");
        assert_eq!(field("__crn"), Some(graphql::PROFILE_ROUTE));
        assert_eq!(field("doc_id"), Some("11111111111111111"), "the one found");
        assert_eq!(
            field("fb_api_req_friendly_name"),
            Some("usePolarisFollowMutation")
        );
        assert_eq!(field("fb_dtsg"), Some("relay:token"));
        assert_eq!(field("__req"), Some("e"), "after the app's own");
    }

    /// With a page, a write is asked of the tab and never sent as a request
    /// built here: `post` refuses before it pays, and nothing reaches the
    /// server or the page.
    #[tokio::test]
    async fn post_refuses_a_write_built_outside_the_tab() {
        let server = instagram_that_takes_a_write(FOLLOWED).await;
        let page = page_for_a_write(|| Ok(page_said(200, FOLLOWED)));
        let client = writer(&server).await.through(page.clone());
        let mutation = graphql::Mutation::Follow;

        let error = client
            .post::<FriendshipResult>(
                mutation,
                &[("doc_id", mutation.seed_doc_id())],
                "someone/",
                Surface::Relay {
                    friendly_name: mutation.friendly_name(),
                    lsd: "LSD-TOKEN",
                },
            )
            .await
            .unwrap_err();
        assert!(
            matches!(&error, IgError::NotAllowed(what) if what.ends_with("built outside the tab")),
            "{error:?}"
        );
        assert!(server.received_requests().await.unwrap().is_empty());
        assert!(page.asked().is_empty() && page.asks().is_empty());
        assert_eq!(client.pacer().spent(), 0, "nothing paid");
    }

    /// A stale `doc_id` refused with no bundle to look in ends with the
    /// first refusal, after exactly one write, and nothing downloaded.
    #[tokio::test]
    async fn a_stale_id_with_no_bundle_to_look_in_is_sent_once() {
        let page = page_for_a_write(|| {
            Ok(page_said(
                400,
                r#"{"message":"a made-up refusal","status":"fail"}"#,
            ))
        });
        let (client, budget) = spending_client(page.clone());

        let error = client
            .unfollow(Pk::new(7), "someone", &Known)
            .await
            .unwrap_err();
        assert!(
            matches!(error, IgError::Unexpected { status: 400, .. }),
            "{error:?}"
        );
        assert_eq!(page.asks().iter().filter(|c| is_a_write(c)).count(), 1);
        assert_eq!(page.asked().len(), 2, "one page, one write, nothing more");
        assert_eq!(budget.reserved(), (1, 1));
    }

    /// The walk opens only what the fixed bundle rule takes, whatever list
    /// it is handed: an address on a test server is dropped without being
    /// asked, and the mutation is not found.
    #[tokio::test]
    async fn a_bundle_off_the_cdn_is_never_downloaded() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_string(r#"{name:"usePolarisFollowMutation",id:"12345678901234567"}"#),
            )
            .expect(0)
            .mount(&server)
            .await;
        let bundles = [
            format!("{}/rsrc.php/v4/a.js", server.uri()),
            format!("{}/static.cdninstagram.com/b.js", server.uri()),
        ];

        let error = writer(&server)
            .await
            .doc_id_for(graphql::Mutation::Follow, &bundles, &Known)
            .await
            .unwrap_err();
        assert!(
            matches!(error, IgError::MutationNotFound { .. }),
            "{error:?}"
        );
        assert!(server.received_requests().await.unwrap().is_empty());
    }

    /// A write the page met a redirect on arrives as status 0, and is refused
    /// with nothing sent after it: not followed, not rediscovered, not sent
    /// again.
    #[tokio::test]
    async fn a_redirected_write_from_the_page_is_not_replayed() {
        let (client, _) = watching_as("http://127.0.0.1:9", false);
        let page = page_for_a_write(|| Ok(page_said(0, "")));
        let client = client.through(page.clone());

        let error = client
            .unfollow(Pk::new(7), "someone", &Known)
            .await
            .unwrap_err();
        assert!(
            matches!(error, IgError::Unexpected { status: 0, .. }),
            "{error:?}"
        );
        assert_eq!(page.asked().len(), 2, "one page, one write, nothing more");
    }

    /// A tab that loads the profile's document, and has heard a push-back
    /// on the app's own calls by then.
    struct HeardAfterThePage {
        page: std::sync::Arc<Scripted>,
    }

    impl Page for HeardAfterThePage {
        fn ask(&self, call: web::Call) -> crate::client::page::AskFuture<'_> {
            self.page.ask(call)
        }
        fn heard(&self) -> Option<PushedBack> {
            (!self.page.asked().is_empty()).then_some(PushedBack::FeedbackRequired)
        }
    }

    /// A push-back the browser heard while the profile was loading stops
    /// the write before it is paid for, and above all before it is sent; it
    /// was recorded where it was heard, and is not recorded again here.
    #[tokio::test]
    async fn a_push_back_heard_before_the_write_stops_it_unpaid() {
        let (client, budget) = watching_as("http://127.0.0.1:9", false);
        let page = page_for_a_write(|| Ok(page_said(200, FOLLOWED)));
        let client = client.through(std::sync::Arc::new(HeardAfterThePage {
            page: page.clone(),
        }));

        let error = client
            .follow(Pk::new(7), "someone", &Known)
            .await
            .unwrap_err();
        assert!(matches!(error, IgError::FeedbackRequired), "{error:?}");
        assert_eq!(page.asked().len(), 1, "the page, and no write");
        assert_eq!(client.pacer().spent(), 1, "only the page was paid for");
        assert!(
            budget.calls().is_empty(),
            "recorded again: {:?}",
            budget.calls()
        );
    }

    /// A push-back the page answers a write with is its cause, and it was
    /// recorded where it was heard: never here as well, which would double
    /// the twelve hours an action block earns.
    #[tokio::test]
    async fn a_push_back_the_page_answers_a_write_with_is_never_recorded_again() {
        let (client, budget) = watching_as("http://127.0.0.1:9", false);
        let page = page_for_a_write(|| Err(PageError::PushedBack(PushedBack::FeedbackRequired)));
        let client = client.through(page.clone());

        let error = client
            .follow(Pk::new(7), "someone", &Known)
            .await
            .unwrap_err();
        assert!(matches!(error, IgError::FeedbackRequired), "{error:?}");
        assert_eq!(page.asked().len(), 2, "one page, one write, nothing more");
        assert!(
            budget.calls().is_empty(),
            "recorded again: {:?}",
            budget.calls()
        );
    }

    /// A browser with no CSRF token to write with says so, as the session
    /// without one does.
    #[tokio::test]
    async fn a_page_with_no_csrf_token_is_told_apart() {
        let (client, _) = watching_as("http://127.0.0.1:9", false);
        let page = page_for_a_write(|| Err(PageError::NoCsrfToken));
        let client = client.through(page);

        let error = client
            .follow(Pk::new(7), "someone", &Known)
            .await
            .unwrap_err();
        assert!(matches!(error, IgError::NoCsrfToken), "{error:?}");
    }

    /// A reel a clips answer served, with an invented pk.
    fn a_served_reel() -> crate::model::clips::Connection {
        crate::model::clips::Connection::read(concat!(
            r#"{"data":{"xdt_api__v1__clips__home__connection_v2":{"edges":["#,
            r#"{"node":{"media":{"pk":"3100000000000000031","code":"DAbCdEfGh31","product_type":"clips"}}}"#,
            r#"],"page_info":{"end_cursor":"c1","has_next_page":true}}}}"#
        ))
        .unwrap()
    }

    /// The tab's answer to a report: the echo of its reel and play, as the
    /// recorded ones were, unless `echo` is false.
    fn answering_reports(echo: bool) -> std::sync::Arc<Scripted> {
        Scripted::building(move |request| {
            let form: Vec<(String, String)> =
                url::form_urlencoded::parse(request.body.as_deref().unwrap_or("").as_bytes())
                    .into_owned()
                    .collect();
            let d = form
                .iter()
                .find(|(name, _)| name == "d")
                .map(|(_, d)| serde_json::from_str::<serde_json::Value>(d).unwrap())
                .unwrap();
            let si = if echo {
                d["si"].clone()
            } else {
                "f0000000000000000".into()
            };
            let body = serde_json::json!({
                "__ar": 1,
                "payload": { "vi": d["vi"], "si": si, "d": { "c": 0 }, "a": { "t": "s" } },
            });
            Ok(page_said(200, &format!("for (;;);{body}")))
        })
    }

    fn start() -> web::PlayStart {
        web::PlayStart {
            muted: true,
            start_ms: 0,
            played_ms: 0,
        }
    }

    /// A report goes as the web's does, from the reel's address, paid as
    /// the person's pace: nothing charged, nothing waited for, nothing
    /// counted in the sitting.
    #[tokio::test]
    async fn a_play_report_charges_no_bucket_and_is_read_by_its_echo() {
        let page = answering_reports(true);
        let (client, budget) =
            spending_client(std::sync::Arc::clone(&page) as std::sync::Arc<dyn Page>);
        let feed = a_served_reel();
        client
            .report(
                graphql::Report::Play,
                feed.items[0].served(),
                start(),
                web::PlayId::of([0x12; 8]),
                "/reels/DAbCdEfGh31/",
            )
            .await
            .unwrap();
        assert_eq!(budget.reserved(), (0, 0), "no bucket charged");
        assert!(budget.order().is_empty(), "nothing asked of the budget");
        assert_eq!(client.pacer().spent(), 0);
        let sent = page.asked();
        assert_eq!(sent.len(), 1);
        assert!(
            sent[0].url.ends_with(graphql::Report::Play.path()),
            "{}",
            sent[0].url
        );
        assert!(
            sent[0].referrer.ends_with("/reels/DAbCdEfGh31/"),
            "{}",
            sent[0].referrer
        );
    }

    /// An answer that does not echo the reel and the play is no success.
    #[tokio::test]
    async fn a_play_report_answered_without_its_echo_is_no_success() {
        let page = answering_reports(false);
        let (client, _) = spending_client(page as std::sync::Arc<dyn Page>);
        let feed = a_served_reel();
        let error = client
            .report(
                graphql::Report::Play,
                feed.items[0].served(),
                start(),
                web::PlayId::of([0x12; 8]),
                "/reels/DAbCdEfGh31/",
            )
            .await
            .unwrap_err();
        assert!(matches!(error, IgError::Decode(_)), "{error:?}");
    }

    /// In a cooldown nothing goes, not even a play report.
    #[tokio::test]
    async fn a_play_report_is_not_sent_in_a_cooldown() {
        let page = answering_reports(true);
        let (client, budget) =
            spending_client(std::sync::Arc::clone(&page) as std::sync::Arc<dyn Page>);
        budget.cool_down();
        let feed = a_served_reel();
        let error = client
            .report(
                graphql::Report::Play,
                feed.items[0].served(),
                start(),
                web::PlayId::of([0x12; 8]),
                "/reels/DAbCdEfGh31/",
            )
            .await
            .unwrap_err();
        assert!(matches!(error, IgError::InCooldown { .. }), "{error:?}");
        assert!(page.asks().is_empty(), "the tab was asked nothing");
        assert!(page.asked().is_empty(), "and sent nothing");
    }

    /// A push-back on a report starts the cooldown, whether its status says
    /// it or the Comet envelope's error does.
    #[tokio::test]
    async fn a_push_back_on_a_play_report_starts_the_cooldown() {
        for (status, body) in [
            (
                429,
                r#"{"message":"Please wait a few minutes before you try again.","status":"fail"}"#,
            ),
            (
                200,
                r#"for (;;);{"__ar":1,"error":1390008,"errorSummary":"Blocked","errorDescription":"Please wait a few minutes before you try again.","payload":null}"#,
            ),
        ] {
            let page = Scripted::building(move |_| Ok(page_said(status, body)));
            let (client, budget) = spending_client(page as std::sync::Arc<dyn Page>);
            let feed = a_served_reel();
            let error = client
                .report(
                    graphql::Report::Play,
                    feed.items[0].served(),
                    start(),
                    web::PlayId::of([0x12; 8]),
                    "/reels/DAbCdEfGh31/",
                )
                .await
                .unwrap_err();
            assert!(error.is_push_back(), "{status}: {error:?}");
            assert!(
                client.pacer().cooldown().unwrap().is_some(),
                "{status}: the cooldown is written down"
            );
            assert_eq!(budget.reserved(), (0, 0));
        }
    }
}

//! The Reels section's reads, each asked of the reels tab
//! (`page::Tab::Reels`) as an [`Ask::Reels`] and **paid as the person's
//! pace** in `IgClient::ask_page` (`Pacer::clear_for_the_person`): a
//! cooldown or a cancel stops them, and nothing is charged, waited for or
//! counted in the sitting. Reads only.
//!
//! A reel's comments are read the same way, from the reel's own address:
//! what the popover opens with, a page at a time after the cursor the page
//! before handed out, and a thread's first page of replies.

use crate::allowlist::Operation;
use crate::error::IgError;
use crate::model::clips::{Connection, Cursor, ServedReel};
use crate::model::comments::{CommentsCursor, CommentsHeader, CommentsPage};
use crate::model::post::{Media, MediaInfo};
use crate::shortcode::CommentPk;
use crate::web::{self, Ask, Told};

use super::IgClient;
use super::ask::{Sent, answered, told_otherwise};

impl IgClient {
    /// The feed's first page, from `referrer`, the page being left (`/` as
    /// the section is entered from home, as 4 of 4 entries were).
    pub async fn clips_home(&self, referrer: &str) -> Result<Connection, IgError> {
        self.clips(web::clips_home(), referrer).await
    }

    /// The page after `after`, naming `shown`, the reels made current since
    /// the last page, from `referrer`, the current reel's `/reels/<code>/`.
    pub async fn clips_page(
        &self,
        after: &Cursor,
        shown: &[&ServedReel],
        referrer: &str,
    ) -> Result<Connection, IgError> {
        self.clips(web::clips_page(after, shown), referrer).await
    }

    async fn clips(&self, ask: Ask, referrer: &str) -> Result<Connection, IgError> {
        let endpoint = Sent::of(&ask);
        let Told::Answer(answer) = self.ask_page(ask, referrer).await? else {
            return Err(told_otherwise("a page of reels"));
        };
        let value: serde_json::Value = self.decode_query(
            &answered(&endpoint, answer),
            Operation::ClipsHome.root_field(),
        )?;
        Connection::of(&value)
            .ok_or_else(|| IgError::Decode("a page of reels that does not read as one".into()))
    }

    /// The app's router moving to `/reels/`, read for a push-back alone (its
    /// body is the app's `for (;;);` envelope). **A failure is not passed
    /// over**, as a list's navigation is: the section's entry stops on it.
    pub async fn reels_navigation(&self) -> Result<(), IgError> {
        let ask = web::reels_navigation();
        let endpoint = Sent::of(&ask);
        let Told::Answer(answer) = self.ask_page(ask, crate::allowlist::REELS).await? else {
            return Err(told_otherwise("a navigation"));
        };
        let answer = answered(&endpoint, answer);
        if answer.is_success() {
            Ok(())
        } else {
            Err(self.refuse(&answer))
        }
    }

    /// `reel`'s info again, from `referrer`, for addresses about to lapse.
    /// `None` when the answer holds no post.
    pub async fn reel_info(
        &self,
        reel: &ServedReel,
        referrer: &str,
    ) -> Result<Option<Media>, IgError> {
        let ask = web::reel_info(reel);
        let endpoint = Sent::of(&ask);
        let Told::Answer(answer) = self.ask_page(ask, referrer).await? else {
            return Err(told_otherwise("a reel"));
        };
        let info: MediaInfo = self.decode(&answered(&endpoint, answer))?;
        Ok(info.items.into_iter().next())
    }

    /// What `reel`'s comments popover opens with, from `referrer`, the
    /// reel's own `/reels/<code>/`: its count of comments.
    pub async fn reel_comments_header(
        &self,
        reel: &ServedReel,
        referrer: &str,
    ) -> Result<CommentsHeader, IgError> {
        let ask = web::reel_comments_header(reel);
        let value = self
            .comments_call(ask, Operation::ReelCommentsHeader, referrer)
            .await?;
        CommentsHeader::of(&value)
            .ok_or_else(|| IgError::Decode("a reel's comments that do not read as such".into()))
    }

    /// A page of `reel`'s comments, from `referrer`, the reel's own
    /// address: the first, or the one after `after`.
    pub async fn reel_comments(
        &self,
        reel: &ServedReel,
        after: Option<&CommentsCursor>,
        referrer: &str,
    ) -> Result<CommentsPage, IgError> {
        let (ask, operation) = match after {
            Some(after) => (
                web::reel_comments_after(reel, after),
                Operation::ReelCommentsPage,
            ),
            None => (web::reel_comments(reel), Operation::ReelComments),
        };
        let value = self.comments_call(ask, operation, referrer).await?;
        CommentsPage::comments_of(&value)
            .ok_or_else(|| IgError::Decode("a page of comments that does not read as one".into()))
    }

    /// The first page of the replies under `comment`, one of `reel`'s, from
    /// `referrer`, the reel's own address.
    pub async fn reel_replies(
        &self,
        reel: &ServedReel,
        comment: CommentPk,
        referrer: &str,
    ) -> Result<CommentsPage, IgError> {
        let ask = web::reel_replies(reel, comment);
        let value = self
            .comments_call(ask, Operation::ReelReplies, referrer)
            .await?;
        CommentsPage::replies_of(&value)
            .ok_or_else(|| IgError::Decode("a thread of replies that does not read as one".into()))
    }

    async fn comments_call(
        &self,
        ask: Ask,
        operation: Operation,
        referrer: &str,
    ) -> Result<serde_json::Value, IgError> {
        let endpoint = Sent::of(&ask);
        let Told::Answer(answer) = self.ask_page(ask, referrer).await? else {
            return Err(told_otherwise("a reel's comments"));
        };
        self.decode_query(&answered(&endpoint, answer), operation.root_field())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::super::harness::{Scripted, page_said, spending_client};
    use crate::client::page::Page;
    use crate::web::{Ask, ReelsAsk};

    use super::*;

    const ROOT: &str = "xdt_api__v1__clips__home__connection_v2";

    fn page_of(pks: &[u64], cursor: &str) -> String {
        let edges: Vec<String> = pks
            .iter()
            .map(|pk| {
                format!(
                    r#"{{"node":{{"media":{{"pk":"{pk}","code":"DAbCdEfGh{pk}","product_type":"clips"}}}}}}"#
                )
            })
            .collect();
        format!(
            r#"{{"data":{{"{ROOT}":{{"edges":[{}],"page_info":{{"end_cursor":"{cursor}","has_next_page":true}}}}}}}}"#,
            edges.join(",")
        )
    }

    /// The page the fixture answers every intent with: a feed's page of
    /// reels to a query, an envelope to a navigation.
    fn answering() -> Arc<Scripted> {
        Scripted::building(|request| {
            Ok(if request.url.ends_with("/ajax/navigation/") {
                page_said(200, r#"for (;;);{"__ar":1,"payload":{}}"#)
            } else {
                page_said(200, &page_of(&[31, 32, 33], "after-31"))
            })
        })
    }

    #[tokio::test]
    async fn a_reels_page_waits_for_no_sitting_and_charges_no_bucket() {
        let page = answering();
        let (client, budget) = spending_client(Arc::clone(&page) as Arc<dyn Page>);
        let first = client.clips_home("/").await.unwrap();
        client.reels_navigation().await.unwrap();
        let shown = [first.items[0].served(), first.items[1].served()];
        let cursor = first.end_cursor.clone().unwrap();
        let next = client
            .clips_page(&cursor, &shown, "/reels/DAbCdEfGh32/")
            .await
            .unwrap();
        assert_eq!(next.items.len(), 3);
        assert_eq!(budget.reserved(), (0, 0), "no bucket charged");
        assert!(budget.order().is_empty(), "nothing asked of the budget");
        assert_eq!(client.pacer().spent(), 0);
        assert_eq!(page.asks().len(), 3);
        let page_asked = page
            .asks()
            .into_iter()
            .find_map(|call| match call.ask {
                Ask::Reels(ReelsAsk::Page(next)) => Some(next),
                _ => None,
            })
            .unwrap();
        assert_eq!(page_asked.after(), "after-31", "handed back as it came");
        assert_eq!(
            page_asked
                .shown()
                .iter()
                .map(|pk| pk.get())
                .collect::<Vec<_>>(),
            [31, 32]
        );
    }

    /// The slow-answer rule paces the lists, so the section's answers are
    /// never timed: they neither lengthen nor shorten a list's waits.
    #[tokio::test]
    async fn the_sections_answers_are_kept_out_of_the_slow_answer_rule() {
        let timed = |body: &str| crate::client::page::PageResponse {
            waited_ms: Some(40),
            ..page_said(200, body)
        };
        let page = Scripted::building(move |_| Ok(timed(&page_of(&[31, 32, 33], "after-31"))));
        let (client, _budget) = spending_client(Arc::clone(&page) as Arc<dyn Page>);
        let first = client.clips_home("/").await.unwrap();
        let cursor = first.end_cursor.clone().unwrap();
        client
            .clips_page(&cursor, &[first.items[0].served()], "/reels/DAbCdEfGh31/")
            .await
            .unwrap();
        assert_eq!(page.asks().len(), 2);
        assert!(
            client.pacer().latest_answers().is_empty(),
            "{:?}",
            client.pacer().latest_answers()
        );
    }

    #[tokio::test]
    async fn nothing_of_the_section_is_sent_in_a_cooldown() {
        let page = answering();
        let (client, budget) = spending_client(Arc::clone(&page) as Arc<dyn Page>);
        budget.cool_down();
        let error = client.clips_home("/").await.unwrap_err();
        assert!(matches!(error, IgError::InCooldown { .. }), "{error:?}");
        let error = client.reels_navigation().await.unwrap_err();
        assert!(matches!(error, IgError::InCooldown { .. }), "{error:?}");
        assert!(page.asks().is_empty(), "the tab was asked nothing");
        assert!(page.asked().is_empty(), "and sent nothing");
    }

    /// A page of a reel's comments, of `pks`, handed out with `cursor`.
    fn comments_of(pks: &[u64], cursor: Option<&str>) -> String {
        let edges: Vec<String> = pks
            .iter()
            .map(|pk| {
                format!(
                    r#"{{"node":{{"pk":"{pk}","text":"words {pk}","user":{{"pk":"7","username":"someone"}},"child_comment_count":2}},"cursor":null}}"#
                )
            })
            .collect();
        let cursor = cursor.map_or("null".to_string(), |c| {
            serde_json::Value::from(c).to_string()
        });
        format!(
            r#"{{"data":{{"comments_media":{{"comments_connection":{{"edges":[{}],"page_info":{{"end_cursor":{cursor},"has_next_page":{}}}}}}}}}}}"#,
            edges.join(","),
            cursor != "null",
        )
    }

    /// The page the fixture answers every intent with, by the operation its
    /// form names: a reel's comments, its header and a thread, and a feed's
    /// page of reels to anything else.
    fn answering_comments() -> Arc<Scripted> {
        Scripted::building(|request| {
            let body = request.body.as_deref().unwrap_or_default();
            let named = |operation: Operation| body.contains(operation.friendly_name());
            Ok(if named(Operation::ReelCommentsHeader) {
                page_said(
                    200,
                    r#"{"data":{"fetch__XDTMediaDict":{"pk":"31","comment_count":3}}}"#,
                )
            } else if named(Operation::ReelComments) {
                page_said(200, &comments_of(&[101, 102], Some(r#"{"c":"after-102"}"#)))
            } else if named(Operation::ReelCommentsPage) {
                page_said(200, &comments_of(&[103], None))
            } else if named(Operation::ReelReplies) {
                page_said(
                    200,
                    r#"{"data":{"fetch__XIGComment":{"child_comments_connection":{"edges":[{"node":{"pk":"201","text":"a reply","parent_comment_id":"101"}}],"page_info":{"end_cursor":null,"has_next_page":false}}}}}"#,
                )
            } else {
                page_said(200, &page_of(&[31, 32, 33], "after-31"))
            })
        })
    }

    /// A reel's comments are read as the reels surface reads them, from the
    /// reel's own address, on the person's pace: the header, the first
    /// page, the next after the cursor handed out as it came, a thread's
    /// first page; nothing charged, and each built in the recorded form,
    /// which only the reels tab may send and the app never.
    #[tokio::test]
    async fn a_reels_comments_are_read_from_its_address_and_charge_nothing() {
        use crate::allowlist::{Rediscovered, refused_app_from, refused_from};
        use crate::client::page::Tab;
        use crate::web::{CommentsRead, comments_variables};

        let page = answering_comments();
        let (client, budget) = spending_client(Arc::clone(&page) as Arc<dyn Page>);
        let first = client.clips_home("/").await.unwrap();
        let reel = first.items[0].served();
        let from = "/reels/DAbCdEfGh31/";
        let header = client.reel_comments_header(reel, from).await.unwrap();
        assert_eq!(header.comment_count, Some(3));
        let comments = client.reel_comments(reel, None, from).await.unwrap();
        assert_eq!(comments.comments.len(), 2);
        let after = comments.end_cursor.clone().unwrap();
        let next = client
            .reel_comments(reel, Some(&after), from)
            .await
            .unwrap();
        assert_eq!(next.comments.len(), 1);
        assert!(!next.has_next_page);
        let thread = client
            .reel_replies(reel, comments.comments[0].pk, from)
            .await
            .unwrap();
        assert_eq!(thread.comments.len(), 1);

        assert_eq!(budget.reserved(), (0, 0), "no bucket charged");
        assert!(budget.order().is_empty(), "nothing asked of the budget");
        let reads: Vec<(u64, CommentsRead)> = page
            .asks()
            .into_iter()
            .filter_map(|call| match call.ask {
                Ask::Reels(ReelsAsk::Comments(read)) => {
                    assert_eq!(call.referrer, from);
                    Some((read.reel().get(), read.read().clone()))
                }
                _ => None,
            })
            .collect();
        assert_eq!(
            reads,
            [
                (31, CommentsRead::Header),
                (31, CommentsRead::First),
                (31, CommentsRead::After(r#"{"c":"after-102"}"#.into())),
                (
                    31,
                    CommentsRead::Replies(crate::shortcode::CommentPk::new(101))
                ),
            ]
        );
        let sent: Vec<_> = page
            .asked()
            .into_iter()
            .filter(|request| {
                request.body.as_deref().is_some_and(|body| {
                    Operation::ALL
                        .iter()
                        .filter(|op| op.of_reel_comments())
                        .any(|op| body.contains(op.friendly_name()))
                })
            })
            .collect();
        assert_eq!(sent.len(), 4);
        for (request, (_, read)) in sent.iter().zip(&reads) {
            let form: Vec<(String, String)> =
                url::form_urlencoded::parse(request.body.as_deref().unwrap().as_bytes())
                    .into_owned()
                    .collect();
            let field = |name: &str| form.iter().find(|(n, _)| n == name).map(|(_, v)| v.clone());
            let reel = crate::shortcode::MediaPk::new(31);
            assert_eq!(field("variables"), comments_variables(Some(reel), read));
            assert_eq!(field("__crn").as_deref(), Some(crate::graphql::CLIPS_ROUTE));
            let found = Rediscovered::default();
            assert_eq!(refused_from(Tab::Reels, request, &found), None, "{read:?}");
            assert!(refused_from(Tab::Account, request, &found).is_some());
            for tab in [Tab::Reels, Tab::Account] {
                assert!(
                    refused_app_from(tab, request, &found).is_some(),
                    "the app's own"
                );
            }
        }
    }

    #[tokio::test]
    async fn a_push_back_on_a_page_of_comments_starts_the_cooldown() {
        let page = Scripted::building(|request| {
            let body = request.body.as_deref().unwrap_or_default();
            Ok(if body.contains(Operation::ReelComments.friendly_name()) {
                page_said(
                    429,
                    r#"{"message":"Please wait a few minutes before you try again.","status":"fail"}"#,
                )
            } else {
                page_said(200, &page_of(&[31], "after-31"))
            })
        });
        let (client, budget) = spending_client(Arc::clone(&page) as Arc<dyn Page>);
        let first = client.clips_home("/").await.unwrap();
        let reel = first.items[0].served();
        let error = client
            .reel_comments(reel, None, "/reels/DAbCdEfGh31/")
            .await
            .unwrap_err();
        assert!(error.is_push_back(), "{error:?}");
        assert!(
            client.pacer().cooldown().unwrap().is_some(),
            "the cooldown is written down"
        );
        let sent = page.asked().len();
        let error = client
            .reel_comments_header(reel, "/reels/DAbCdEfGh31/")
            .await
            .unwrap_err();
        assert!(matches!(error, IgError::InCooldown { .. }), "{error:?}");
        assert_eq!(page.asked().len(), sent, "nothing more sent");
        assert_eq!(budget.reserved(), (0, 0));
    }

    #[tokio::test]
    async fn a_push_back_on_a_page_of_reels_stops_with_its_cause() {
        let page = Scripted::building(|_| {
            Ok(page_said(
                429,
                r#"{"message":"Please wait a few minutes before you try again.","status":"fail"}"#,
            ))
        });
        let (client, budget) = spending_client(Arc::clone(&page) as Arc<dyn Page>);
        let error = client.clips_home("/").await.unwrap_err();
        assert!(error.is_push_back(), "{error:?}");
        assert!(
            client.pacer().cooldown().unwrap().is_some(),
            "the cooldown is written down"
        );
        assert_eq!(budget.reserved(), (0, 0));
    }
}

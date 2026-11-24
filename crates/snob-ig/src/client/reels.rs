//! The Reels section's reads, each asked of the reels tab
//! (`page::Tab::Reels`) as an [`Ask::Reels`] and **paid as the person's
//! pace** in `IgClient::ask_page` (`Pacer::clear_for_the_person`): a
//! cooldown or a cancel stops them, and nothing is charged, waited for or
//! counted in the sitting. Reads only.

use crate::allowlist::Operation;
use crate::error::IgError;
use crate::model::clips::{Connection, Cursor, ServedReel};
use crate::model::post::{Media, MediaInfo};
use crate::web::{self, Ask, Told};

use super::IgClient;
use super::ask::{answered, told_otherwise};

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
        let endpoint = ask.endpoint();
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
        let endpoint = ask.endpoint();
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
        let endpoint = ask.endpoint();
        let Told::Answer(answer) = self.ask_page(ask, referrer).await? else {
            return Err(told_otherwise("a reel"));
        };
        let info: MediaInfo = self.decode(&answered(&endpoint, answer))?;
        Ok(info.items.into_iter().next())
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

//! What the desktop app tells Instagram a person looked at, with Incognito
//! off: a story of Home's tray seen, and its video's play report
//! (`crate::web::looked`). Sent from the home tab at the story's own
//! address, paid as the person's pace (`IgClient::ask_page`): a cooldown or
//! a cancel stops it, nothing is charged or waited for.

use crate::allowlist::Operation;
use crate::error::IgError;
use crate::model::comet;
use crate::web::{self, PlayId, PlayStart, ServedStory};

use super::IgClient;
use super::ask::{Sent, answered, told_otherwise};
use super::transport::Answer;

impl IgClient {
    /// Tells Instagram the desktop app showed `story`. An answer that does
    /// not name the seen is no success.
    pub async fn story_seen(&self, story: &ServedStory) -> Result<(), IgError> {
        let ask = web::story_seen(story);
        let endpoint = Sent::of(&ask);
        let web::Told::Answer(answer) = self.ask_page(ask, &story.address()).await? else {
            return Err(told_otherwise("a story's seen"));
        };
        let answer: serde_json::Value = self.decode(&answered(&endpoint, answer))?;
        answer
            .get("data")
            .and_then(|data| data.get(Operation::StorySeen.root_field()))
            .is_some_and(serde_json::Value::is_object)
            .then_some(())
            .ok_or_else(|| IgError::Decode("a story's seen's answer that says nothing".into()))
    }

    /// Tells Instagram the desktop app started playing `story`, a video, as
    /// `start` says, under `play`, an id new for this play start: a reel's
    /// report (`IgClient::report`), from the story's address.
    pub async fn story_report(
        &self,
        story: &ServedStory,
        start: PlayStart,
        play: PlayId,
    ) -> Result<(), IgError> {
        let (vi, si) = (story.pk().to_string(), play.as_str().to_string());
        let ask = web::story_played(story, start, play);
        let endpoint = Sent::of(&ask);
        let web::Told::Answer(answer) = self.ask_page(ask, &story.address()).await? else {
            return Err(told_otherwise("a story's play report"));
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
                "a story's play report's answer that does not echo it".into(),
            )),
        }
    }
}

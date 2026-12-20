use crate::allowlist::Operation;
use crate::error::IgError;
use crate::model::comet;
use crate::web::{self, PlayId, PlayStart, ServedStory};

use super::IgClient;
use super::ask::{Sent, answered, told_otherwise};
use super::transport::Answer;

impl IgClient {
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

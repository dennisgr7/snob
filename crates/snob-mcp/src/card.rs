//! The card a yes is asked with, for a client that draws MCP Apps
//! ([`EXTENSION`]): a static page (`card.html`) the client reads as a
//! resource (`ui://snob/card/<action>`), linked from each write's tool
//! (`_meta.ui.resourceUri`), and two tools only the page calls
//! ([`CARD_TOOL`], [`ANSWER_TOOL`]). docs/mcp.md, "The card", has the rules.
//!
//! **The yes stays the server's**: where the client can show a form, the
//! form is the yes and the card a preview with no button. Where it cannot,
//! the card's Yes is the yes: the write's first call answers with an id that
//! is no yes by itself ([`Pending`]), the page fetches the card and a
//! one-use ticket of its own kind (`seal::Kind::Card`) with it, and the write
//! called again with that id runs only once the ticket came back with a yes.
//! **What the model sees carries no picture and no ticket**: both reach the
//! page alone.
//!
//! **The page holds no data and reaches nothing**: no account, path, address
//! or ticket is in it, it declares no domain, sends no message to the
//! conversation and opens no link. A picture comes to it as `data:` bytes of
//! what is stored here (`api::writes::Card`): nothing is read from Instagram
//! for a card, and no reel is marked seen.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use base64::Engine as _;
use rmcp::ErrorData as McpError;
use rmcp::RoleServer;
use rmcp::model::{
    CallToolRequestParams, CallToolResult, ClientCapabilities, JsonObject, MetaObject,
    ReadResourceResult, Resource, Tool, ToolAnnotations,
};
use rmcp::service::RequestContext;
use serde_json::{Value, json};
use snob_core::Pk;
use snob_core::doc::Document as _;
use snob_core::doc::confirm::{CardAction, ConfirmCard};
use snob_engine::api::{Ahead, By, Call, Who};
use tokio::sync::Notify;

use crate::{ANSWER_WITHIN, Server, answer, refusal, result, seal, tools};

/// The extension a client declares to be drawn pages.
pub const EXTENSION: &str = "io.modelcontextprotocol/ui";

/// The page's media type, as the extension names it.
pub const MIME: &str = "text/html;profile=mcp-app";

/// The page, with `{{ACTION}}` where each card's action goes.
const PAGE: &str = include_str!("card.html");

/// What a pending card's id starts with, which tells it from a chat token.
pub const PENDING: &str = "card.";

/// How many cards wait for an answer at most; past them the one closest to
/// expiring goes.
const MOST_PENDING: usize = 64;

/// The writes a card is drawn for, by tool, with their action.
const WRITES: [(&str, CardAction); 4] = [
    ("snob_follow", CardAction::Follow),
    ("snob_unfollow", CardAction::Unfollow),
    ("snob_like", CardAction::Like),
    ("snob_unlike", CardAction::Unlike),
];

/// The tool a card's page calls for what it shows, and the one it answers
/// with.
pub const CARD_TOOL: &str = "snob_card";
pub const ANSWER_TOOL: &str = "snob_card_answer";

/// The action a write's tool asks a yes for, when a card is drawn for it.
pub fn action_of(tool: &str) -> Option<CardAction> {
    #[cfg(test)]
    if tool == "snob_probe" {
        return Some(CardAction::Follow);
    }
    WRITES
        .iter()
        .find(|(name, _)| *name == tool)
        .map(|(_, action)| *action)
}

/// An action as the page's address and the page say it.
fn word(action: CardAction) -> &'static str {
    match action {
        CardAction::Follow => "follow",
        CardAction::Unfollow => "unfollow",
        CardAction::Like => "like",
        CardAction::Unlike => "unlike",
        CardAction::Logout => "logout",
        CardAction::Purge => "purge",
    }
}

/// The address of the page drawn for `action`.
fn uri(action: CardAction) -> String {
    format!("ui://snob/card/{}", word(action))
}

/// The page at `uri`, when it is one of a card's.
fn page(uri: &str) -> Option<String> {
    let (_, action) = WRITES
        .iter()
        .find(|(_, action)| self::uri(*action) == uri)?;
    Some(PAGE.replace("{{ACTION}}", word(*action)))
}

/// Whether a client declared that it draws pages of this kind: the
/// extension, and among its media types this one, when it names any.
pub fn declared(capabilities: Option<&ClientCapabilities>) -> bool {
    let Some(settings) = capabilities
        .and_then(|capabilities| capabilities.extensions.as_ref())
        .and_then(|extensions| extensions.get(EXTENSION))
    else {
        return false;
    };
    match settings.get("mimeTypes").and_then(Value::as_array) {
        Some(types) => types.iter().any(|kind| kind.as_str() == Some(MIME)),
        None => true,
    }
}

/// A picture's bytes as the page takes them.
fn data_uri(mime: &str, bytes: &[u8]) -> String {
    format!(
        "data:{mime};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    )
}

/// `_meta` holding `ui` alone.
fn ui(value: Value) -> MetaObject {
    let mut meta = JsonObject::new();
    meta.insert("ui".into(), value);
    MetaObject(meta)
}

/// The pages, for `resources/list`.
pub fn resources() -> Vec<Resource> {
    WRITES
        .iter()
        .map(|(_, action)| {
            Resource::new(uri(*action), format!("card-{}", word(*action)))
                .with_title("snob's confirmation card")
                .with_description("What a yes would let snob do, drawn for the person.")
                .with_mime_type(MIME)
        })
        .collect()
}

/// The page at `uri`, for `resources/read`: **no domain declared**, so the
/// client lets it reach nothing.
pub fn read(uri: &str) -> Option<ReadResourceResult> {
    let page = page(uri)?;
    let contents = answer::document::resource_text(page, uri)
        .with_mime_type(MIME)
        .with_meta(ui(json!({
            "csp": { "connectDomains": [], "resourceDomains": [] },
            "prefersBorder": false
        })));
    Some(ReadResourceResult::new(vec![contents]))
}

/// A write's tool with its card's page linked, when one is drawn for it.
pub fn linked(mut tool: Tool) -> Tool {
    if let Some(action) = action_of(&tool.name) {
        let mut meta = tool.meta.take().map(|meta| meta.0).unwrap_or_default();
        meta.insert("ui".into(), json!({ "resourceUri": uri(action) }));
        tool.meta = Some(MetaObject(meta));
    }
    tool
}

/// The two tools only the page calls: never shown to the model.
pub fn tools() -> [Tool; 2] {
    let app_only = || ui(json!({ "visibility": ["app"] }));
    let card = Tool::new(
        CARD_TOOL,
        "Called by snob's card alone: what it shows for a write, from what is stored here.",
        Arc::new(object(json!({
            "pending": { "type": "string" },
            "action": { "type": "string", "enum": ["follow", "unfollow", "like", "unlike"] },
            "target": { "type": "string" },
            "as_account": { "type": "string" }
        }))),
    )
    .with_title("The card's facts")
    .with_annotations(
        ToolAnnotations::with_title("The card's facts")
            .read_only(true)
            .destructive(false)
            .idempotent(true)
            .open_world(false),
    )
    .with_meta(app_only());
    let answer = Tool::new(
        ANSWER_TOOL,
        "Called by snob's card alone: the person's answer to its question.",
        Arc::new(object(json!({
            "pending": { "type": "string" },
            "ticket": { "type": "string" },
            "yes": { "type": "boolean" }
        }))),
    )
    .with_title("The card's answer")
    .with_annotations(
        ToolAnnotations::with_title("The card's answer")
            .read_only(false)
            .destructive(false)
            .idempotent(false)
            .open_world(false),
    )
    .with_meta(app_only());
    [card, answer]
}

/// An input schema of these properties, none other.
fn object(properties: Value) -> JsonObject {
    match json!({
        "type": "object",
        "properties": properties,
        "additionalProperties": false
    }) {
        Value::Object(schema) => schema,
        _ => JsonObject::new(),
    }
}

/// What a write's call names: the account or the reel.
pub fn target_of(request: &CallToolRequestParams) -> Option<String> {
    let arguments = request.arguments.as_ref()?;
    ["account", "reel"]
        .iter()
        .find_map(|key| arguments.get(*key).and_then(Value::as_str))
        .map(str::to_string)
}

/// What the model is told of a write asked on a card: **our words, the
/// question and the card's id**, which is no yes by itself; never the
/// picture, never the page's ticket.
pub fn asked(tool: &str, question: &str, id: &str) -> CallToolResult {
    let until = crate::shown_time(SystemTime::now() + ANSWER_WITHIN);
    let say = snob_core::model::printable(&format!(
        "Nothing was done yet. The person is shown a card that asks: \"{question}\". Call \
         {tool} again now with the same arguments and \"{confirmation}\": \"{id}\": that call \
         waits for their answer on the card, until {until}, and runs only if they say yes \
         there.",
        confirmation = tools::CONFIRMATION,
    ));
    let body = answer::document::strip(answer::cleaned(json!({
        "status": "confirmation_required",
        "done": false,
        "question": question,
        "on_card": true,
        "confirmation": id,
        "expires_at": until,
    })));
    let mut result = CallToolResult::success(vec![
        answer::document::text_block(&say),
        answer::document::text_block(body.to_string()),
    ]);
    result.structured_content = Some(body);
    result
}

/// What a card's ticket is bound to: the card and the call it is for.
fn card_binding(id: &str, binding: &str) -> String {
    format!("{id}\0{binding}")
}

/// A write waiting for the person's answer on its card.
#[derive(Debug)]
struct Waiting {
    about: About,
    until: Instant,
    /// The person's answer, once given.
    answer: Option<bool>,
    answered: Arc<Notify>,
}

/// What a pending card is about.
#[derive(Debug, Clone)]
pub struct About {
    pub action: CardAction,
    pub target: Option<String>,
    /// The account the call acts as, resolved when it was asked.
    pub pk: Option<Pk>,
    /// snob's question, as the call put it.
    pub question: String,
    /// What the yes would be for: the command and the session
    /// (`chat_binding`).
    pub binding: String,
}

/// Why a pending card's answer is no yes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoYes {
    /// Not one this server holds for this call, or already spent.
    NotThisCall,
    /// Past its time, unanswered.
    Expired,
    /// The person said no.
    Declined,
    /// Answered once already.
    Answered,
}

/// The writes waiting on a card, by their ids.
#[derive(Debug, Default)]
pub struct Pending {
    waiting: Mutex<HashMap<String, Waiting>>,
}

impl Pending {
    fn lock(&self) -> MutexGuard<'_, HashMap<String, Waiting>> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A new card waiting for an answer, good for `life`, under a new id.
    pub fn open(&self, about: About, life: Duration) -> anyhow::Result<String> {
        let mut nonce = [0u8; 16];
        crate::random::fill_random(&mut nonce)?;
        let id = format!(
            "{PENDING}{}",
            base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(nonce)
        );
        let now = Instant::now();
        let mut waiting = self.lock();
        waiting.retain(|_, card| card.until > now);
        if waiting.len() >= MOST_PENDING
            && let Some(first) = waiting
                .iter()
                .min_by_key(|(_, card)| card.until)
                .map(|(id, _)| id.clone())
        {
            waiting.remove(&first);
        }
        waiting.insert(
            id.clone(),
            Waiting {
                about,
                until: now + life,
                answer: None,
                answered: Arc::new(Notify::new()),
            },
        );
        Ok(id)
    }

    /// What the card `id` is about, while it waits for an answer.
    pub fn about(&self, id: &str) -> Option<About> {
        let waiting = self.lock();
        let card = waiting.get(id)?;
        (card.until > Instant::now() && card.answer.is_none()).then(|| card.about.clone())
    }

    /// Records the person's answer to `id`, once.
    pub fn answer(&self, id: &str, yes: bool) -> Result<(), NoYes> {
        let mut waiting = self.lock();
        let card = waiting.get_mut(id).ok_or(NoYes::NotThisCall)?;
        if card.until <= Instant::now() {
            return Err(NoYes::Expired);
        }
        if card.answer.is_some() {
            return Err(NoYes::Answered);
        }
        card.answer = Some(yes);
        card.answered.notify_waiters();
        Ok(())
    }

    /// Waits for the person's answer to `id`, for the call bound to
    /// `binding`, and spends it: **a yes counts once**. The caller races it
    /// against the call's cancel.
    pub async fn wait(&self, id: &str, binding: &str) -> Result<(), NoYes> {
        loop {
            let (answered, until) = {
                let mut waiting = self.lock();
                let card = waiting.get(id).ok_or(NoYes::NotThisCall)?;
                if card.about.binding != binding {
                    return Err(NoYes::NotThisCall);
                }
                match card.answer {
                    Some(yes) => {
                        waiting.remove(id);
                        return if yes { Ok(()) } else { Err(NoYes::Declined) };
                    }
                    None if card.until <= Instant::now() => {
                        waiting.remove(id);
                        return Err(NoYes::Expired);
                    }
                    None => (Arc::clone(&card.answered), card.until),
                }
            };
            let notified = answered.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            // Read again once registered, so an answer given between the
            // two is not missed.
            if self
                .lock()
                .get(id)
                .is_some_and(|card| card.answer.is_some())
            {
                continue;
            }
            let left = until.saturating_duration_since(Instant::now());
            let _ = tokio::time::timeout(left, notified).await;
        }
    }
}

/// A card no longer waiting.
const GONE: &str = "this card is no longer waiting for an answer; nothing was done";

impl Server {
    /// Whether the client of `context` is drawn cards: the server offers
    /// writes and cards, and the client declared it draws them.
    pub(crate) fn draws_cards(&self, context: &RequestContext<RoleServer>) -> bool {
        self.card && self.writes.any() && declared(context.client_capabilities().as_ref())
    }

    /// A call of [`CARD_TOOL`] or [`ANSWER_TOOL`], from the page.
    pub(crate) async fn card_call(
        &self,
        request: &CallToolRequestParams,
    ) -> Result<CallToolResult, McpError> {
        let arguments = request.arguments.clone().unwrap_or_default();
        let text = |key: &str| arguments.get(key).and_then(Value::as_str);
        if request.name == ANSWER_TOOL {
            let (Some(id), Some(ticket), Some(yes)) = (
                text("pending"),
                text("ticket"),
                arguments.get("yes").and_then(Value::as_bool),
            ) else {
                return Ok(refusal(
                    "invalid_arguments",
                    "an answer is the card's pending id, its ticket and yes",
                ));
            };
            return Ok(self.answered(id, ticket, yes));
        }
        // The card a write is waiting on, with the ticket its answer comes
        // back with, or, where the client asks in a form, a preview.
        let (action, target, who, waiting) = if let Some(id) = text("pending") {
            let Some(about) = self.cards.about(id) else {
                return Ok(refusal("not_confirmed", GONE));
            };
            let ticket = self
                .sealer
                .issue(
                    seal::Kind::Card,
                    &card_binding(id, &about.binding),
                    ANSWER_WITHIN,
                )
                .map_err(|e| answer::document::internal_error(e.to_string(), None))?;
            let who = about.pk.map_or(Who::Active, Who::Pk);
            (
                about.action,
                about.target.clone(),
                who,
                Some((about.question, ticket)),
            )
        } else {
            let Some(action) = text("action")
                .and_then(|asked| WRITES.iter().find(|(_, action)| word(*action) == asked))
                .map(|(_, action)| *action)
            else {
                return Ok(refusal(
                    "invalid_arguments",
                    "a card is for a follow, an unfollow, a like or its undoing",
                ));
            };
            let acting = text("as_account")
                .filter(|_| self.any_account || self.naming)
                .or(self.pinned.as_deref());
            (
                action,
                text("target").map(str::to_string),
                Who::given(acting),
                None,
            )
        };
        let card = match self.facts(action, target, who).await {
            Ok(card) => Some(card),
            // A card a write waits on still asks its question.
            Err(_) if waiting.is_some() => None,
            Err(failed) => return Ok(failed),
        };
        let picture = card
            .as_ref()
            .and_then(|card| card.picture.as_ref())
            .map(|picture| data_uri(picture.mime, &picture.data));
        let (question, ticket) = match waiting {
            Some((question, ticket)) => (Some(question), Some(ticket)),
            None => (None, None),
        };
        let body = json!({
            "card": card.as_ref().map(ConfirmCard::to_json),
            "picture": picture,
            "question": question,
            "ticket": ticket.as_ref().map(|ticket| ticket.token.as_str()),
        });
        let mut told = CallToolResult::success(vec![answer::document::text_block(
            "What the card shows, for its page alone.",
        )]);
        told.structured_content = Some(body);
        Ok(told)
    }

    /// What is stored here about what a yes would act on, as the engine
    /// makes it (`api::writes::Card`), from files alone.
    async fn facts(
        &self,
        action: CardAction,
        target: Option<String>,
        who: Who,
    ) -> Result<ConfirmCard, CallToolResult> {
        let failed =
            |error: &anyhow::Error| result(answer::from_error(error, &[], None), CARD_TOOL);
        if self.launch.upgraded() && !self.env.opened() {
            return Err(refusal("upgraded", crate::UPGRADED));
        }
        let acting = match &who {
            Who::Named(name) => Some(name.clone()),
            Who::Pk(pk) => Some(pk.to_string()),
            _ => None,
        };
        if let Some(why) = self.unreachable(acting.as_deref()) {
            return Err(refusal("account_not_exposed", &why));
        }
        let engine = self.env.engine().await.map_err(|error| failed(&error))?;
        let call = Call {
            by: By::Agent,
            ..Call::quiet(who)
        };
        let request = snob_engine::api::writes::card::Request { action, target };
        match engine.ahead::<snob_engine::api::writes::Card>(&call, &request) {
            Ok(Ahead::Settled(card)) => Ok(card),
            Ok(_) => Err(refusal(
                "card_unavailable",
                "there is no card for this call",
            )),
            Err(failure) => Err(failed(failure.error())),
        }
    }

    /// The person's answer on the card `id`, with the ticket the page was
    /// handed: **spent once, for that card alone**.
    fn answered(&self, id: &str, ticket: &str, yes: bool) -> CallToolResult {
        let Some(about) = self.cards.about(id) else {
            return refusal("not_confirmed", GONE);
        };
        match self
            .sealer
            .redeem(seal::Kind::Card, ticket, &card_binding(id, &about.binding))
        {
            Ok(()) => {}
            Err(seal::Spoiled::Used) => return refusal("confirmation_used", crate::USED),
            Err(seal::Spoiled::Crowded) => return refusal("not_confirmed", crate::CROWDED),
            Err(seal::Spoiled::NotThisCall | seal::Spoiled::Expired) => {
                return refusal(
                    "not_confirmed",
                    "the answer does not belong to this card, or came too late",
                );
            }
        }
        match self.cards.answer(id, yes) {
            Ok(()) => {
                let said = if yes {
                    "Answered yes: snob does it when the agent calls again."
                } else {
                    "Answered no: nothing is done."
                };
                let mut told = CallToolResult::success(vec![answer::document::text_block(said)]);
                told.structured_content =
                    Some(json!({ "answered": true, "yes": yes, "said": said }));
                told
            }
            Err(_) => refusal("not_confirmed", GONE),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The page is the same static text for every card, and reaches nothing:
    /// no address of any kind, no message to the conversation, no link
    /// opened, no context handed to the model, no markup made of data.
    #[test]
    fn the_page_reaches_nothing_and_says_nothing_to_the_model() {
        for (_, action) in WRITES {
            let page = page(&uri(action)).expect("a card's page");
            assert!(page.contains(&format!("\"{}\"", word(action))));
            for never in [
                "http",
                "//",
                "ui/message",
                "ui/open-link",
                "ui/update-model-context",
                "innerHTML",
                "outerHTML",
                "insertAdjacentHTML",
                "document.write",
                "eval(",
                "{{",
            ] {
                assert!(!page.contains(never), "{never} in the {action:?} page");
            }
            assert!(page.contains("data:image/"), "a picture comes as bytes");
        }
        assert!(page("ui://snob/card/logout").is_none());
        assert!(page("ui://snob/other").is_none());
        assert!(page("file:///etc/passwd").is_none());
    }

    #[test]
    fn only_a_client_that_declared_the_extension_is_drawn_cards() {
        let with = |extensions: Value| -> ClientCapabilities {
            serde_json::from_value(json!({ "extensions": extensions })).unwrap()
        };
        assert!(!declared(None));
        assert!(!declared(Some(&ClientCapabilities::default())));
        assert!(declared(Some(&with(json!({ EXTENSION: {} })))));
        assert!(declared(Some(&with(
            json!({ EXTENSION: { "mimeTypes": [MIME] } })
        ))));
        assert!(!declared(Some(&with(
            json!({ EXTENSION: { "mimeTypes": ["text/html"] } })
        ))));
        assert!(!declared(Some(&with(json!({ "something/else": {} })))));
    }

    #[test]
    fn a_write_is_linked_to_its_page_and_the_page_s_tools_are_the_app_s_alone() {
        let follow = linked(Tool::new("snob_follow", "", Arc::new(JsonObject::new())));
        let meta = follow.meta.expect("linked").0;
        assert_eq!(meta["ui"]["resourceUri"], "ui://snob/card/follow");
        let status = linked(Tool::new("snob_status", "", Arc::new(JsonObject::new())));
        assert!(status.meta.is_none());
        for tool in tools() {
            assert_eq!(
                tool.meta.expect("app only").0["ui"]["visibility"],
                json!(["app"])
            );
        }
        let listed: Vec<String> = resources().into_iter().map(|r| r.uri).collect();
        assert_eq!(listed.len(), 4);
        for uri in listed {
            assert!(read(&uri).is_some(), "{uri}");
        }
    }

    /// The model's answer names the card's id and the question, and neither
    /// a picture nor a ticket.
    #[test]
    fn what_the_model_is_told_carries_no_picture_and_no_ticket() {
        let told = asked("snob_follow", "Follow @someone?", "card.abc");
        let body = told.structured_content.clone().unwrap();
        assert_eq!(body["on_card"], true);
        assert_eq!(body["confirmation"], "card.abc");
        assert!(body.get("ticket").is_none());
        assert!(body.get("picture").is_none());
        let said = serde_json::to_string(&told).unwrap();
        assert!(!said.contains("data:"), "{said}");
        assert!(!said.contains("\"image\""), "{said}");
    }

    fn about(binding: &str) -> About {
        About {
            action: CardAction::Follow,
            target: Some("someone".into()),
            pk: None,
            question: "Follow @someone?".into(),
            binding: binding.into(),
        }
    }

    #[tokio::test]
    async fn a_card_s_yes_counts_once_for_its_own_call() {
        let pending = Pending::default();
        let id = pending
            .open(about("follow a"), Duration::from_secs(60))
            .unwrap();
        assert!(id.starts_with(PENDING));
        assert_eq!(pending.wait(&id, "follow b").await, Err(NoYes::NotThisCall));
        assert_eq!(pending.answer(&id, true), Ok(()));
        assert_eq!(pending.answer(&id, false), Err(NoYes::Answered));
        assert!(pending.about(&id).is_none(), "answered, it waits no more");
        assert_eq!(pending.wait(&id, "follow a").await, Ok(()));
        assert_eq!(
            pending.wait(&id, "follow a").await,
            Err(NoYes::NotThisCall),
            "spent"
        );

        let no = pending
            .open(about("follow a"), Duration::from_secs(60))
            .unwrap();
        pending.answer(&no, false).unwrap();
        assert_eq!(pending.wait(&no, "follow a").await, Err(NoYes::Declined));

        let late = pending.open(about("follow a"), Duration::ZERO).unwrap();
        assert_eq!(pending.answer(&late, true), Err(NoYes::Expired));
        assert_eq!(pending.wait(&late, "follow a").await, Err(NoYes::Expired));
    }

    /// A call waiting on the card goes on when the answer comes.
    #[tokio::test]
    async fn a_waiting_call_hears_the_answer() {
        let pending = Arc::new(Pending::default());
        let id = pending
            .open(about("follow a"), Duration::from_secs(60))
            .unwrap();
        let waiting = {
            let (pending, id) = (Arc::clone(&pending), id.clone());
            tokio::spawn(async move { pending.wait(&id, "follow a").await })
        };
        tokio::time::sleep(Duration::from_millis(20)).await;
        pending.answer(&id, true).unwrap();
        assert_eq!(waiting.await.unwrap(), Ok(()));
    }

    #[test]
    fn the_cards_waiting_are_bounded() {
        let pending = Pending::default();
        for _ in 0..MOST_PENDING + 5 {
            pending.open(about("x"), Duration::from_secs(60)).unwrap();
        }
        assert_eq!(pending.lock().len(), MOST_PENDING);
    }
}

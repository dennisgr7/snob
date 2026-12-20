pub mod cancel;
pub mod list;
pub mod show;

use serde_json::{Map, Value};
use snob_core::doc::Document;
use snob_core::doc::jobs::Shown;
use snob_engine::api::{By, Call, CancelToken, Failure, UseCase, Who};

use crate::front::{self, McpFront, ServerEnv};
use crate::tools::cases::Found;
use crate::tools::{Offer, Unplannable};

pub fn parse(
    name: &str,
    args: &Map<String, Value>,
    offer: Offer<'_>,
) -> Option<Result<Found, Unplannable>> {
    list::parse(name, args, offer)
}

async fn read<U: UseCase<Out = Shown>>(
    env: &ServerEnv,
    acting: Option<&str>,
    request: U::Request,
) -> anyhow::Result<Value> {
    let engine = env.engine().await?.clone();
    let (front, _) = McpFront::new(CancelToken::default());
    let call = Call {
        who: Who::given(acting),
        front: front.to_host(),
        yes: None,
        by: By::Agent,
    };
    front::on_the_engine(&front, move || async move {
        engine
            .run::<U>(call, request)
            .await
            .map(|shown| shown.to_json())
            .map_err(Failure::into_error)
    })
    .await
}

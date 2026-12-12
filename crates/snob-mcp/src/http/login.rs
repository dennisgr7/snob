//! The relay page of the sign-in under way (`crate::login`), reached under
//! [`crate::login::PATH`] on this listener: what a person opens from the link
//! their client showed them, when they are not at the computer snob runs on.
//!
//! **No key is asked for here**: the person's browser has none. What lets
//! a request in is the relay's own, checked by the relay
//! (`snob_engine::accounts::relay`): a token in the link that opens once, and
//! the key that page is then handed, sent with every event stream and input.
//! The `Host` and `Origin` are checked as for `/mcp`, and nothing is
//! forwarded unless a sign-in is under way. **What the person types crosses
//! whatever carries this listener to them**, as the MCP key does: the tunnel
//! is the person's own (docs/mcp.md, "Over HTTP").

use std::convert::Infallible;
use std::pin::Pin;
use std::task::{self, Poll};

use bytes::Bytes;
use http::request::Parts;
use http::{Request, header};
use http_body_util::Full;
use http_body_util::combinators::BoxBody;
use hyper::body::{Body, Frame, Incoming};
use hyper_util::rt::TokioIo;
use snob_engine::accounts::relay::Door;
use tokio::io::{AsyncRead, AsyncWrite};

use super::Response;

/// The header the relay's page carries its key in.
const KEY: &str = "x-snob-key";

/// The relay's answer to the request `asked` made of this listener, with
/// `path` as the relay knows it; `None` when the relay could not be asked.
pub(super) async fn forward(
    door: &Door,
    path: &str,
    asked: &Parts,
    body: Bytes,
) -> Option<Response> {
    match door {
        Door::Tcp(address) => {
            let stream = tokio::net::TcpStream::connect(address).await.ok()?;
            over(stream, path, asked, body).await
        }
        #[cfg(unix)]
        Door::Socket(socket) => {
            let stream = tokio::net::UnixStream::connect(socket).await.ok()?;
            over(stream, path, asked, body).await
        }
    }
}

async fn over<S>(stream: S, path: &str, asked: &Parts, body: Bytes) -> Option<Response>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let (mut relay, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
        .await
        .ok()?;
    // Ends with the answer's body: an event stream lasts as long as the
    // page is open.
    tokio::spawn(async move {
        if let Err(e) = connection.await {
            tracing::debug!(error = %e, "the connection to a sign-in's relay ended badly");
        }
    });
    // The relay takes its own computer's name alone, and input from its own
    // page alone: this listener checked both for the name it is reached at.
    let mut request = Request::builder()
        .method(asked.method.clone())
        .uri(path)
        .header(header::HOST, "127.0.0.1");
    for name in [header::ACCEPT.as_str(), header::CONTENT_TYPE.as_str(), KEY] {
        if let Some(value) = asked.headers.get(name) {
            request = request.header(name, value);
        }
    }
    if asked.headers.contains_key(header::ORIGIN) {
        request = request.header(header::ORIGIN, "http://127.0.0.1");
    }
    let answered = relay
        .send_request(request.body(Full::new(body)).ok()?)
        .await
        .ok()?;
    let (mut head, body) = answered.into_parts();
    for hop in [header::CONNECTION, header::TRANSFER_ENCODING] {
        head.headers.remove(hop);
    }
    head.headers.remove("keep-alive");
    Some(Response::from_parts(head, BoxBody::new(Streamed(body))))
}

/// The relay's body as it comes; one that breaks ends there.
struct Streamed(Incoming);

impl Body for Streamed {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut task::Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        match Pin::new(&mut self.0).poll_frame(cx) {
            Poll::Ready(Some(Ok(frame))) => Poll::Ready(Some(Ok(frame))),
            Poll::Ready(Some(Err(_)) | None) => Poll::Ready(None),
            Poll::Pending => Poll::Pending,
        }
    }
}

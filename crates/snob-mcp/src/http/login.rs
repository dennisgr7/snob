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

const KEY: &str = "x-snob-key";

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
    tokio::spawn(async move {
        if let Err(e) = connection.await {
            tracing::debug!(error = %e, "the connection to a sign-in's relay ended badly");
        }
    });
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

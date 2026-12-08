//! What a profile's document served to nobody signed in says of the account
//! ([`super::Ask::SignedOut`]).

use crate::client::page::PageResponse;
use crate::model::web::{RouteAnswer, document_is_the_error_page, document_pk};

/// The account a document served for `path`, `/<name>/`, names: its pk when
/// its route props carry one, none when it is a 404 or Instagram's error
/// page, and nothing anybody can read from a redirect (a login wall, a
/// challenge), a refusal or any other page. Signed out, the web served a
/// public profile's document with its pk in its route props (capture of
/// 2026-12-07).
pub fn signed_out_verdict(answer: &PageResponse, path: &str) -> RouteAnswer {
    let landed = url::Url::parse(&answer.url)
        .map_or_else(|_| answer.url.clone(), |url| url.path().to_string());
    if answer.redirected && landed != path {
        return RouteAnswer::Error;
    }
    match answer.status {
        404 => RouteAnswer::NoProfile,
        200..=299 => match document_pk(&answer.body) {
            Some(pk) => RouteAnswer::Pk(pk),
            None if document_is_the_error_page(&answer.body) => RouteAnswer::NoProfile,
            None => RouteAnswer::Error,
        },
        _ => RouteAnswer::Error,
    }
}

#[cfg(test)]
mod tests {
    use snob_core::Pk;

    use super::*;

    fn served(status: u16, url: &str, redirected: bool, body: &str) -> PageResponse {
        PageResponse {
            status,
            body: body.into(),
            redirected,
            hops: u32::from(redirected),
            url: url.into(),
            ..Default::default()
        }
    }

    const PROFILE: &str =
        r#"<script type="application/json">{"props":{"id":"1000000001"}}</script>"#;
    const ERROR_PAGE: &str = r#"<script type="application/json">{"canonicalRouteName":"comet.igweb.PolarisErrorRoute"}</script>"#;

    /// A profile, a missing one, and the pages nobody can read anything from.
    #[test]
    fn a_signed_out_document_is_read_for_its_verdict() {
        let at = "https://www.instagram.com/someone/";
        let verdict = |status, url, redirected, body| {
            signed_out_verdict(&served(status, url, redirected, body), "/someone/")
        };
        assert_eq!(
            verdict(200, at, false, PROFILE),
            RouteAnswer::Pk(Pk::new(1_000_000_001))
        );
        assert_eq!(verdict(200, at, false, ERROR_PAGE), RouteAnswer::NoProfile);
        assert_eq!(verdict(404, at, false, ""), RouteAnswer::NoProfile);
        assert_eq!(verdict(200, at, false, "<html></html>"), RouteAnswer::Error);
        assert_eq!(verdict(429, at, false, PROFILE), RouteAnswer::Error);
        let wall = "https://www.instagram.com/accounts/login/?next=%2Fsomeone%2F";
        assert_eq!(verdict(200, wall, true, PROFILE), RouteAnswer::Error);
        assert_eq!(
            verdict(200, "/someone/", false, PROFILE),
            RouteAnswer::Pk(Pk::new(1_000_000_001))
        );
    }
}

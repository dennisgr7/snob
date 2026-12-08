//! What a profile's document served to nobody signed in says of the account
//! ([`super::Ask::SignedOut`]).

use crate::client::page::PageResponse;
use crate::model::web::{RouteAnswer, document_is_the_error_page, document_pk};

/// The route a profile's document is served on to nobody signed in
/// (capture of 2026-12-07).
pub const SIGNED_OUT_PROFILE_ROUTE: &str = "PolarisLoggedOutDesktopWWWProfileRoute";

/// The account a document served for `path`, `/<name>/`, names: none when
/// it is a 404 or Instagram's error page, its pk when it is the signed-out
/// profile route and its route props carry one, and nothing anybody can read
/// from a redirect (a login wall, a challenge), a refusal or any other page.
/// Signed out, the web served a public profile's document on
/// [`SIGNED_OUT_PROFILE_ROUTE`] with its pk in its route props (capture of
/// 2026-12-07). A pk on any other page is not read as a profile: telling the
/// user an account blocks them on a guess is worse than not telling.
pub fn signed_out_verdict(answer: &PageResponse, path: &str) -> RouteAnswer {
    let landed = url::Url::parse(&answer.url)
        .map_or_else(|_| answer.url.clone(), |url| url.path().to_string());
    if answer.redirected && landed != path {
        return RouteAnswer::Error;
    }
    match answer.status {
        404 => RouteAnswer::NoProfile,
        200..=299 if document_is_the_error_page(&answer.body) => RouteAnswer::NoProfile,
        200..=299 if answer.body.contains(SIGNED_OUT_PROFILE_ROUTE) => {
            document_pk(&answer.body).map_or(RouteAnswer::Error, RouteAnswer::Pk)
        }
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

    const PROFILE: &str = r#"<script type="application/json">{"canonicalRouteName":"comet.igweb.PolarisLoggedOutDesktopWWWProfileRoute"}</script><script type="application/json">{"props":{"id":"1000000001"}}</script>"#;
    const ELSEWHERE: &str =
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
        assert_eq!(verdict(200, at, false, ELSEWHERE), RouteAnswer::Error);
        let both = format!("{ERROR_PAGE}{ELSEWHERE}");
        assert_eq!(verdict(200, at, false, &both), RouteAnswer::NoProfile);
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

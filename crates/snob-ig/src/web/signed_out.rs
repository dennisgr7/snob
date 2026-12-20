use crate::client::page::PageResponse;
use crate::model::web::{RouteAnswer, document_is_the_error_page, document_pk};

pub const SIGNED_OUT_PROFILE_ROUTE: &str = "PolarisLoggedOutDesktopWWWProfileRoute";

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

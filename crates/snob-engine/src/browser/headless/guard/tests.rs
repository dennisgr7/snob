//! The tests of `guard`.

use super::*;

const SITE: &str = "https://www.instagram.com";

/// A call judged with no number rediscovered and no write expected.
fn judge(params: &Value) -> Paused {
    super::judge(params, &Rediscovered::default(), &Armed::default())
}

fn paused(method: &str, url: &str, request: Value) -> Value {
    let mut request = request;
    request["method"] = json!(method);
    request["url"] = json!(url);
    json!({ "requestId": "interception-1", "resourceType": "Fetch", "request": request })
}

fn relay_form(name: &str, doc_id: &str, variables: &str) -> String {
    url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs([
            ("fb_dtsg", "relay:token"),
            ("fb_api_req_friendly_name", name),
            ("variables", variables),
            ("doc_id", doc_id),
        ])
        .finish()
}

fn relay(name: &str, doc_id: &str) -> Value {
    relay_asking(name, doc_id, r#"{"id":"2345678901"}"#)
}

fn relay_asking(name: &str, doc_id: &str, variables: &str) -> Value {
    paused(
        "POST",
        &format!("{SITE}/api/graphql"),
        json!({
            "headers": { "X-FB-Friendly-Name": name, "Content-Type": "application/x-www-form-urlencoded" },
            "hasPostData": true,
            "postData": relay_form(name, doc_id, variables),
        }),
    )
}

fn fails(verdict: &Paused) -> bool {
    matches!(verdict, Paused::Fail(_))
}

#[test]
fn a_get_goes_on() {
    for url in [
        format!("{SITE}/api/v1/friendships/2345678901/followers/?count=12"),
        format!("{SITE}/api/graphql"),
        format!("{SITE}/ajax/bulk-route-definitions/"),
    ] {
        assert_eq!(judge(&paused("GET", &url, json!({}))), Paused::Continue);
    }
}

#[test]
fn a_query_of_the_registrys_goes_on() {
    let hover = Operation::HoverCard;
    assert_eq!(
        judge(&relay(hover.friendly_name(), hover.doc_id())),
        Paused::Continue
    );
}

/// Once the browser has heard a push-back nothing goes on: not a read of
/// snob's, not a GET, not the write armed; until then each goes on.
#[test]
fn nothing_goes_on_once_a_push_back_was_heard() {
    let hover = Operation::HoverCard;
    let follow = Operation::Follow;
    let url = format!("{SITE}{}", follow.path());
    let form = relay_form(
        follow.friendly_name(),
        follow.doc_id(),
        r#"{"id":"2345678901"}"#,
    );
    let write = paused(
        "POST",
        &url,
        json!({
            "headers": { "X-FB-Friendly-Name": follow.friendly_name() },
            "hasPostData": true,
            "postData": form,
        }),
    );
    let request = PageRequest {
        method: Method::Post,
        url,
        headers: Vec::new(),
        referrer: String::new(),
        body: Some(form),
        navigate: false,
        cap: 0,
        timeout_ms: 0,
    };
    let found = Rediscovered::default();
    let armed = Arc::new(Armed::default());
    let read = relay(hover.friendly_name(), hover.doc_id());
    let get = paused("GET", &format!("{SITE}/api/graphql"), json!({}));
    for (pushed_back, verdict) in [(false, true), (true, false)] {
        let _expecting = armed.expect(&request);
        for sent in [&read, &get, &write] {
            let judged = super::judge_heard(pushed_back, sent, &found, &armed);
            assert_eq!(
                judged == Paused::Continue,
                verdict,
                "pushed back: {pushed_back}, {judged:?}"
            );
        }
    }
}

#[test]
fn the_route_definitions_go_on() {
    let form = "route_urls[0]=%2Fsomeone%2F&routing_namespace=igx_www&__a=1";
    let routes = paused(
        "POST",
        &format!("{SITE}/ajax/bulk-route-definitions/"),
        json!({ "hasPostData": true, "postData": form }),
    );
    assert_eq!(judge(&routes), Paused::Continue);
}

/// The app's boot reads that write nothing go on, by name and number, or
/// by name and the key they ask by; the beacons, the inbox, a grid that
/// does not ask for one, and everything else it POSTs do not.
#[test]
fn the_apps_boot_reads_go_on_and_its_beacons_do_not() {
    let note = "PolarisProfileNoteBubbleQuery";
    assert_eq!(judge(&relay(note, "38260824646898178")), Paused::Continue);
    // Under another number it is anybody's guess.
    assert!(fails(&judge(&relay(note, "1000000000000001"))));
    // Held by the key they ask by, under any number, as they moved
    // between 2026-10-01 and 2026-11-13; not without it.
    for (name, asks) in [
        (
            "QuickPromotionSupportIGSchemaBatchFetchQuery",
            r#"{"scale":1,"surface_nux_ids":["1"],"trigger_context":null}"#,
        ),
        (
            "IGDBadgeCountOffMsysQuery",
            r#"{"device_id_for_iris_subscription":"1"}"#,
        ),
        (
            "PolarisProfilePostsQuery",
            r#"{"data":{"count":12},"username":"someone"}"#,
        ),
    ] {
        for doc_id in ["28774579702164828", "1000000000000001"] {
            let sent = relay_asking(name, doc_id, asks);
            assert_eq!(judge(&sent), Paused::Continue, "{name} {doc_id}");
        }
        assert!(fails(&judge(&relay(name, "28774579702164828"))), "{name}");
    }
    for name in [
        "IGDThreadDetailQuery",
        "PolarisProfilePostsQuery",
        "PolarisProfileSuggestedUsersWithPreloadableQuery",
        "PolarisAPIGetFrCookieQuery",
    ] {
        assert!(fails(&judge(&relay(name, "28570182382647478"))), "{name}");
    }
    for path in ["/ajax/bz", "/ajax/qm/", "/ajax/navigation/"] {
        let post = paused(
            "POST",
            &format!("{SITE}{path}"),
            json!({ "hasPostData": true, "postData": "a=b" }),
        );
        assert!(fails(&judge(&post)), "{path}");
    }
}

/// A read the app was seen to send under a number the registry does not
/// hold goes on under that number, the app's own call included. (What
/// refuses it without the number is `allowlist`'s test: a refusal of a
/// registry name under another number warns, and only the test of that
/// warning may do it here, since a callsite first reached without its
/// subscriber is not logged for the one that follows.)
#[test]
fn a_read_goes_on_under_the_number_the_app_was_seen_to_send() {
    let hover = Operation::HoverCard;
    let moved = "1000000000000777";
    let sent = relay(hover.friendly_name(), moved);
    let found = Rediscovered::of(hover, moved);
    assert_eq!(
        super::judge(&sent, &found, &Armed::default()),
        Paused::Continue
    );
}

/// The stories ads pool the app sends as the home page loads and as the
/// viewer opens (the capture of 2026-11-21) fails, on its own endpoint
/// and on `/api/graphql`.
#[test]
fn the_stories_ads_pool_fails() {
    // In pieces, since only `no_seen.rs` may spell the call.
    let name = ["PolarisStoriesV3Ads", "PoolQuery"].concat();
    let path = ["/ads/igwww", "_ads_graphql/"].concat();
    let doc_id = ["3978978384", "7335845"].concat();
    let variables = r#"{"data":{"is_prefetch":false,"entry_point_index":3}}"#;
    let pooled = paused(
        "POST",
        &format!("{SITE}{path}"),
        json!({
            "headers": { "X-FB-Friendly-Name": name, "Content-Type": "application/x-www-form-urlencoded" },
            "hasPostData": true,
            "postData": relay_form(&name, &doc_id, variables),
        }),
    );
    assert!(fails(&judge(&pooled)));
    assert!(fails(&judge(&relay_asking(&name, &doc_id, variables))));
}

/// A Relay call the registry does not name is refused, whatever it
/// calls itself.
#[test]
fn a_relay_call_not_in_the_registry_fails() {
    let verdict = judge(&relay("SomeBadgeQuery", "1000000000000001"));
    assert_eq!(
        verdict,
        Paused::Fail("POST /api/graphql (SomeBadgeQuery)".to_string())
    );
}

/// A follow or an unfollow the app sends on its own fails under any
/// number, the seed's included, and is named in the log.
#[test]
fn the_apps_own_follow_and_unfollow_fail() {
    for write in [Operation::Follow, Operation::Unfollow] {
        for doc_id in [write.doc_id(), "1000000000000003"] {
            let mut sent = relay(write.friendly_name(), doc_id);
            sent["request"]["url"] = json!(format!("{SITE}{}", write.path()));
            assert_eq!(
                judge(&sent),
                Paused::Fail(format!("POST {} ({})", write.path(), write.friendly_name())),
                "{write:?} under {doc_id}"
            );
        }
    }
}

/// snob's own write goes on as the request armed, matched whole, once,
/// and only while it is armed: another write while it is, the same one
/// a second time, and the same one once the fetch has answered all fail.
#[test]
fn snobs_own_write_goes_on_once_and_only_as_armed() {
    let follow = Operation::Follow;
    let url = format!("{SITE}{}", follow.path());
    let paused_write = |form: &str| {
        paused(
            "POST",
            &url,
            json!({
                "headers": { "X-FB-Friendly-Name": follow.friendly_name() },
                "hasPostData": true,
                "postData": form,
            }),
        )
    };
    let ours = relay_form(
        follow.friendly_name(),
        follow.doc_id(),
        r#"{"id":"2345678901"}"#,
    );
    let theirs = ours.replace("2345678901", "2345678902");
    let request = PageRequest {
        method: Method::Post,
        url: url.clone(),
        headers: Vec::new(),
        referrer: String::new(),
        body: Some(ours.clone()),
        navigate: false,
        cap: 0,
        timeout_ms: 0,
    };
    let found = Rediscovered::default();
    let armed = Arc::new(Armed::default());
    let judged = |form: &str| super::judge(&paused_write(form), &found, &armed);

    assert!(fails(&judged(&ours)), "not armed yet");
    let expecting = armed.expect(&request);
    assert!(fails(&judged(&theirs)), "another write while armed");
    assert_eq!(judged(&ours), Paused::Continue, "the write armed");
    assert!(fails(&judged(&ours)), "spent");
    drop(expecting);

    let expecting = armed.expect(&request);
    drop(expecting);
    assert!(fails(&judged(&ours)), "the fetch answered without it");

    // A guard dropped late does not take away a write armed since.
    let first = armed.expect(&request);
    let second = armed.expect(&request);
    drop(first);
    assert_eq!(judged(&ours), Paused::Continue, "the second armed");
    drop(second);
}

/// A write armed is still held to the allowlist: a form under a name
/// that is no write's does not go on by matching.
#[test]
fn a_write_armed_is_still_held_to_the_allowlist() {
    let url = format!("{SITE}/api/graphql");
    let form = relay_form(
        "SomeBadgeQuery",
        "1000000000000001",
        r#"{"id":"2345678901"}"#,
    );
    let request = PageRequest {
        method: Method::Post,
        url: url.clone(),
        headers: Vec::new(),
        referrer: String::new(),
        body: Some(form.clone()),
        navigate: false,
        cap: 0,
        timeout_ms: 0,
    };
    let armed = Arc::new(Armed::default());
    let _expecting = armed.expect(&request);
    let sent = paused(
        "POST",
        &url,
        json!({ "headers": { "X-FB-Friendly-Name": "SomeBadgeQuery" }, "hasPostData": true, "postData": form }),
    );
    assert!(fails(&super::judge(
        &sent,
        &Rediscovered::default(),
        &armed
    )));
}

/// A name that is not a plain identifier is not repeated into the log.
#[test]
fn a_refused_operation_is_named_only_when_its_name_is_plain() {
    assert_eq!(
        super::operation_named(Some("a=1&fb_api_req_friendly_name=FeedQuery_x1")),
        Some("FeedQuery_x1".to_string())
    );
    for form in [
        "fb_api_req_friendly_name=",
        "fb_api_req_friendly_name=a%0Ab",
        "fb_api_req_friendly_name=%3Cscript%3E",
        "doc_id=1",
    ] {
        assert_eq!(super::operation_named(Some(form)), None, "{form}");
    }
    assert_eq!(super::operation_named(None), None);
}

#[test]
fn a_post_to_the_rest_api_fails() {
    let post = paused(
        "POST",
        &format!("{SITE}/api/v1/web/some/thing/"),
        json!({ "hasPostData": true, "postData": "a=b" }),
    );
    assert_eq!(
        judge(&post),
        Paused::Fail("POST /api/v1/web/some/thing/".to_string())
    );
}

/// The app's POST that hands out the claim goes on with the app's form,
/// whole or in pieces; any other form, none, and the same form to another
/// path under the same API, with a query, or to another of Instagram's
/// hosts are any other POST.
#[test]
fn only_the_apps_form_to_the_call_that_hands_out_the_claim_goes_on() {
    let url = format!("{SITE}{CLAIM_HANDED_OUT}");
    let form = |pairs: &[(&str, &str)]| {
        url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(pairs)
            .finish()
    };
    let token = "NAf:relay:token";
    let made = snob_ig::graphql::jazoest(token);
    let apps = form(&[("fb_dtsg", token), ("jazoest", &made)]);
    let posted = |form: &str| json!({ "hasPostData": true, "postData": form });
    assert_eq!(
        judge(&paused("POST", &url, posted(&apps))),
        Paused::Continue
    );
    let (first, second) = apps.split_at(apps.len() / 2);
    let encode = |piece: &str| base64::engine::general_purpose::STANDARD.encode(piece);
    let pieces = json!({
        "hasPostData": true,
        "postDataEntries": [ { "bytes": encode(first) }, { "bytes": encode(second) } ],
    });
    assert_eq!(judge(&paused("POST", &url, pieces)), Paused::Continue);

    for other in [
        form(&[("jazoest", &made), ("fb_dtsg", token)]),
        form(&[("fb_dtsg", token), ("jazoest", "21234")]),
        form(&[("fb_dtsg", token), ("jazoest", "x")]),
        form(&[("fb_dtsg", ""), ("jazoest", &snob_ig::graphql::jazoest(""))]),
        form(&[("fb_dtsg", token)]),
        form(&[("fb_dtsg", token), ("jazoest", &made), ("a", "b")]),
        form(&[("fb_dtsg", token), ("jazoest", &made), ("jazoest", &made)]),
        "a=b".to_string(),
        String::new(),
    ] {
        assert!(
            fails(&judge(&paused("POST", &url, posted(&other)))),
            "{other}"
        );
    }
    for none in [
        json!({}),
        json!({ "hasPostData": false }),
        json!({ "hasPostData": true, "postDataEntries": [] }),
        json!({ "hasPostData": true }),
    ] {
        assert!(fails(&judge(&paused("POST", &url, none.clone()))), "{none}");
    }
    for beside in [
        format!("{SITE}/api/v1/web/fxcal/other/"),
        format!("{SITE}{CLAIM_HANDED_OUT}?anything=1"),
        format!("{SITE}{CLAIM_HANDED_OUT}?"),
        format!("https://i.instagram.com{CLAIM_HANDED_OUT}"),
        format!("http://www.instagram.com{CLAIM_HANDED_OUT}"),
    ] {
        assert!(
            fails(&judge(&paused("POST", &beside, posted(&apps)))),
            "{beside}"
        );
    }
    // A test's own server stands in for the site.
    let tests = format!("http://127.0.0.1:8080{CLAIM_HANDED_OUT}");
    assert_eq!(
        judge(&paused("POST", &tests, posted(&apps))),
        Paused::Continue
    );
}

proptest::proptest! {
    /// Any form at all is read without a panic, and is the app's only
    /// when it decodes to `fb_dtsg`, a token, then that token's
    /// `jazoest`, and nothing else.
    #[test]
    fn the_claim_form_never_panics_and_is_only_the_apps(form in ".*") {
        let fields: Vec<(String, String)> = url::form_urlencoded::parse(form.as_bytes())
            .into_owned()
            .collect();
        let apps = matches!(
            fields.as_slice(),
            [(dtsg_name, dtsg), (jazoest_name, sent)]
                if dtsg_name == "fb_dtsg"
                    && jazoest_name == "jazoest"
                    && !dtsg.is_empty()
                    && *sent == snob_ig::graphql::jazoest(dtsg)
        );
        proptest::prop_assert_eq!(claim_form(&form), apps);
    }

    /// The app's form is the app's whatever its token.
    #[test]
    fn the_apps_claim_form_is_the_apps_whatever_its_token(token in ".+") {
        let form = url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs([
                ("fb_dtsg", token.as_str()),
                ("jazoest", &snob_ig::graphql::jazoest(&token)),
            ])
            .finish();
        proptest::prop_assert!(claim_form(&form), "{}", form);
    }
}

/// The view count, the event log, the sync and the app's beacons fail as
/// a GET too, a pixel or a query string being as good a carrier as a
/// form.
#[test]
fn the_event_paths_fail_whatever_the_method() {
    for path in [
        "/video/x/",
        "/video/x/?media=1",
        "/sync/instagram/",
        "/logging_client_events",
        "/logging_client_events?e=1",
        "/ajax/bz",
        "/ajax/bz?__a=1&q=x",
        "/ajax/qm/",
        "/ajax/qm/?__a=1",
    ] {
        let url = format!("{SITE}{path}");
        let post = paused(
            "POST",
            &url,
            json!({ "hasPostData": true, "postData": "a=b" }),
        );
        assert!(fails(&judge(&post)), "POST {path}");
        for kind in ["Fetch", "XHR", "Image", "Ping", "Document"] {
            let mut get = paused("GET", &url, json!({}));
            get["resourceType"] = json!(kind);
            assert!(fails(&judge(&get)), "GET {path} as {kind}");
        }
    }
}

/// An account may be called `video`: the tab loading its profile is not
/// the view count, though a fetch of the same address would be.
#[test]
fn a_profile_named_like_an_event_path_still_loads() {
    for path in ["/video/", "/logging_client_events/"] {
        let mut load = paused("GET", &format!("{SITE}{path}"), json!({}));
        load["resourceType"] = json!("Document");
        assert_eq!(judge(&load), Paused::Continue, "{path}");
        load["resourceType"] = json!("Fetch");
        assert!(fails(&judge(&load)), "{path}");
    }
}

#[test]
fn facebook_fails_whatever_the_method() {
    for url in [
        "https://facebook.com/instagram/login_sync/",
        "https://www.facebook.com/instagram/login_sync/",
    ] {
        for method in ["GET", "POST"] {
            assert_eq!(
                judge(&paused(method, url, json!({}))),
                Paused::Fail(FACEBOOK.to_string()),
                "{method} {url}"
            );
        }
    }
    // A host that only ends in the name is somebody else's, and fails as
    // that.
    let lookalike = paused("GET", "https://notfacebook.com/x", json!({}));
    assert_eq!(
        judge(&lookalike),
        Paused::Fail("a call to notfacebook.com, off Instagram and its CDN".to_string())
    );
}

/// A request off Instagram and its CDN fails whatever its kind and
/// method: the login screens' pixels as recorded, and any other host.
/// Instagram's hosts, the CDN's and a test's own server go on as before.
#[test]
fn a_call_off_instagram_and_its_cdn_fails_whatever_its_kind_and_method() {
    for url in [
        "https://www.fbsbx.com/paid_ads_pixel/iframe/?tag_ids%5B0%5D=AW-1",
        "https://www.fbsbx.com/paid_ads_pixel/logging/?funnel_id=1",
        "https://www.google.com/rmkt/collect/1/",
        "https://www.google.com/ccm/collect",
        "https://www.googletagmanager.com/gtag/js?id=AW-1",
        "https://googleads.g.doubleclick.net/pagead/viewthroughconversion/1/",
        "https://cdn.fbsbx.com/v/t59.2708-21/x.jpg",
        "https://example.com/collect",
        "https://instagram.com.evil.test/api/v1/x/",
        "https://evilcdninstagram.com/x.js",
        "http://scontent.cdninstagram.com/v/x.jpg",
    ] {
        let host = Url::parse(url).unwrap().host_str().unwrap().to_string();
        for method in ["GET", "POST"] {
            for kind in [
                "Document", "Script", "Image", "Fetch", "XHR", "Ping", "Other",
            ] {
                let mut request = paused(
                    method,
                    url,
                    json!({ "hasPostData": true, "postData": "a=b" }),
                );
                request["resourceType"] = json!(kind);
                assert_eq!(
                    judge(&request),
                    Paused::Fail(format!("a call to {host}, off Instagram and its CDN")),
                    "{kind} {method} {url}"
                );
            }
        }
    }
    for (kind, url) in [
        ("Document", format!("{SITE}/someone/")),
        ("Fetch", "https://i.instagram.com/api/v1/x/".to_string()),
        ("XHR", "https://graph.instagram.com/x".to_string()),
        (
            "Fetch",
            "https://static.cdninstagram.com/rsrc.php/v4/a.js".to_string(),
        ),
        (
            "Other",
            "https://static.xx.fbcdn.net/rsrc.php/a.css".to_string(),
        ),
        (
            "Fetch",
            "https://instagram.flpa2-1.fna.fbcdn.net/v/t51/x.jpg".to_string(),
        ),
        ("Document", "http://127.0.0.1:8080/someone/".to_string()),
        ("Fetch", "data:text/plain,a".to_string()),
    ] {
        let mut get = paused("GET", &url, json!({}));
        get["resourceType"] = json!(kind);
        assert_eq!(judge(&get), Paused::Continue, "{kind} GET {url}");
    }
}

/// A form handed over in pieces is judged as the whole it makes.
#[test]
fn a_form_in_pieces_is_judged_whole() {
    let hover = Operation::HoverCard;
    let form = relay_form(
        hover.friendly_name(),
        hover.doc_id(),
        r#"{"id":"2345678901"}"#,
    );
    let (first, second) = form.split_at(form.len() / 2);
    let encode = |piece: &str| base64::engine::general_purpose::STANDARD.encode(piece);
    let registry = paused(
        "POST",
        &format!("{SITE}/api/graphql"),
        json!({
            "headers": { "X-FB-Friendly-Name": hover.friendly_name() },
            "hasPostData": true,
            "postDataEntries": [ { "bytes": encode(first) }, { "bytes": encode(second) } ],
        }),
    );
    assert_eq!(judge(&registry), Paused::Continue);

    let other = relay_form(
        "SomeBadgeQuery",
        "1000000000000001",
        r#"{"id":"2345678901"}"#,
    );
    let invented = paused(
        "POST",
        &format!("{SITE}/api/graphql"),
        json!({
            "headers": { "X-FB-Friendly-Name": "SomeBadgeQuery" },
            "hasPostData": true,
            "postDataEntries": [ { "bytes": encode(&other) } ],
        }),
    );
    assert!(fails(&judge(&invented)));
}

/// A form the browser says is there and does not hand over is refused,
/// even to an address a registry call is sent to.
#[test]
fn a_form_not_handed_over_fails() {
    let hidden = paused(
        "POST",
        &format!("{SITE}/api/graphql"),
        json!({ "hasPostData": true }),
    );
    assert_eq!(
        judge(&hidden),
        Paused::Fail("POST /api/graphql with a form the browser did not hand over".to_string())
    );
    let unreadable = paused(
        "POST",
        &format!("{SITE}/api/graphql"),
        json!({ "hasPostData": true, "postDataEntries": [ { "bytes": "not base64!" } ] }),
    );
    assert!(fails(&judge(&unreadable)));
}

#[test]
fn video_fails_by_address_and_by_kind() {
    let piece = paused(
        "GET",
        "https://scontent.cdninstagram.com/v/t50/x.m3u8?oh=1",
        json!({}),
    );
    assert_eq!(judge(&piece), Paused::Fail(Paused::VIDEO.to_string()));
    let mut media = paused("GET", "http://127.0.0.1:8080/a", json!({}));
    media["resourceType"] = json!("Media");
    assert_eq!(judge(&media), Paused::Fail(Paused::VIDEO.to_string()));
}

/// A page's report of its Content Security Policy fails, whatever its
/// address and method: snob sends none.
#[test]
fn a_content_security_policy_report_fails() {
    for (method, url) in [
        ("POST", format!("{SITE}/csp-report")),
        ("POST", "https://example.com/r".to_string()),
        ("GET", format!("{SITE}/api/v1/x/")),
    ] {
        let mut report = paused(
            method,
            &url,
            json!({ "hasPostData": true, "postData": "{}" }),
        );
        report["resourceType"] = json!("CSPViolationReport");
        assert_eq!(
            judge(&report),
            Paused::Fail(CSP_REPORT.to_string()),
            "{method} {url}"
        );
    }
}

/// A paused request whose address cannot be read is judged on nothing,
/// so it fails whatever its method: a GET of it went on before.
#[test]
fn an_address_that_does_not_parse_fails_whatever_the_method() {
    for url in ["", "/api/v1/x/", "https://", "https://[::1/api/v1/x/"] {
        for method in ["GET", "POST", "PUT"] {
            let mut request = paused(method, url, json!({}));
            for kind in ["Fetch", "Document", "XHR", "Other"] {
                request["resourceType"] = json!(kind);
                assert_eq!(
                    judge(&request),
                    Paused::Fail("a request to an address that does not parse".to_string()),
                    "{method} {url:?} as {kind}"
                );
            }
        }
    }
    let mut no_address = paused("GET", "", json!({}));
    no_address["request"].as_object_mut().unwrap().remove("url");
    assert!(fails(&judge(&no_address)));
}

#[test]
fn a_method_other_than_get_or_post_fails() {
    let put = paused("PUT", &format!("{SITE}/api/v1/x/"), json!({}));
    assert_eq!(judge(&put), Paused::Fail("PUT /api/v1/x/".to_string()));
}

/// A registry query under a `doc_id` not the registry's is refused, and
/// said: the app has most likely moved to another.
#[test]
fn a_registry_name_under_another_doc_id_fails_and_warns() {
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    struct Lines(Arc<Mutex<Vec<u8>>>);
    impl std::io::Write for Lines {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    let lines = Lines::default();
    let writer = lines.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(move || writer.clone())
        .with_max_level(tracing::Level::WARN)
        .with_ansi(false)
        .finish();
    let hover = Operation::HoverCard;
    let verdict = tracing::subscriber::with_default(subscriber, || {
        judge(&relay(hover.friendly_name(), "1000000000000002"))
    });
    assert!(fails(&verdict));
    let said = String::from_utf8(lines.0.lock().unwrap().clone()).unwrap();
    assert!(said.contains("under another doc_id"), "{said}");
    assert!(said.contains("1000000000000002"), "{said}");
}

/// Whatever a page's scripts send, and every document, is paused by its
/// kind, with no address to miss it by; the kinds that only fetch what a
/// page shows are not.
#[test]
fn what_a_page_sends_is_paused_whatever_its_address() {
    let all = patterns();
    let kinds: Vec<&str> = all["patterns"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| p.get("urlPattern").is_none())
        .filter_map(|p| p["resourceType"].as_str())
        .collect();
    for kind in [
        "Document",
        "XHR",
        "Fetch",
        "EventSource",
        "Ping",
        "CSPViolationReport",
        "Other",
    ] {
        assert!(kinds.contains(&kind), "{kind}: {kinds:?}");
    }
    for kind in ["Script", "Stylesheet", "Image", "Font", "Preflight"] {
        assert!(!kinds.contains(&kind), "{kind}");
    }
}

/// A POST off every path the API is known under fails as one on them
/// does, on any host and from any kind of request: a form posted, a
/// beacon, a fetch.
#[test]
fn a_post_off_the_apis_paths_fails() {
    for url in [
        format!("{SITE}/web/likes/1/like/"),
        format!("{SITE}/stories/reel/seen"),
        format!("{SITE}/qp/batch_fetch_web/"),
        format!("{SITE}/"),
        "https://graph.instagram.com/beacon".to_string(),
        "https://example.com/collect".to_string(),
    ] {
        for kind in ["Fetch", "XHR", "Ping", "Document", "Other"] {
            let mut post = paused(
                "POST",
                &url,
                json!({ "hasPostData": true, "postData": "a=b" }),
            );
            post["resourceType"] = json!(kind);
            assert!(fails(&judge(&post)), "{kind} POST {url}");
        }
    }
    // And a GET from any of them, a document, a fetch of the CDN, still
    // goes on.
    for (kind, url) in [
        ("Document", format!("{SITE}/someone/")),
        (
            "Fetch",
            "https://scontent.cdninstagram.com/v/t51/x.jpg".into(),
        ),
        ("Other", format!("{SITE}/favicon.ico")),
    ] {
        let mut get = paused("GET", &url, json!({}));
        get["resourceType"] = json!(kind);
        assert_eq!(judge(&get), Paused::Continue, "{kind} GET {url}");
    }
}

/// The main frames of the two tabs, as the browser names them.
const ACCOUNT_FRAME: &str = "A1B2C3D4E5F60718293A4B5C6D7E8F90";
const REELS_FRAME: &str = "0F9E8D7C6B5A49382716F5E4D3C2B1A0";

/// `params` as paused from `frame`.
fn from_frame(mut params: Value, frame: &str) -> Value {
    params["frameId"] = json!(frame);
    params
}

/// The feed's next page as snob builds it, naming one reel shown (the
/// list's key through its one opening, `web::SEEN_REELS`).
fn clips_page_form() -> String {
    let page = Operation::ClipsHomePage;
    let variables = format!(
        concat!(
            r#"{{"after":"QVFIinvented","before":null,"data":{{"container_module":"clips_tab_desktop_page",{}:{}}},"#,
            r#""first":10,"last":null,"#,
            r#""__relay_internal__pv__PolarisReelsRecoDebugOverlayEnabledrelayprovider":false,"#,
            r#""__relay_internal__pv__PolarisThreadsStyleCommentsEnabledrelayprovider":false,"#,
            r#""__relay_internal__pv__PolarisShortDramaEnabledrelayprovider":true}}"#
        ),
        Value::from(snob_ig::web::SEEN_REELS),
        Value::from(r#"[{"id":"3100000000000000011"}]"#),
    );
    url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs([
            ("fb_dtsg", "relay:token"),
            ("__crn", snob_ig::graphql::CLIPS_ROUTE),
            ("fb_api_req_friendly_name", page.friendly_name()),
            ("variables", variables.as_str()),
            ("doc_id", page.doc_id()),
        ])
        .finish()
}

/// `form` as a POST to `path` of the site, `name` in its header.
fn posted_as(path: &str, name: Option<&str>, form: &str) -> (PageRequest, Value) {
    let url = format!("{SITE}{path}");
    let mut headers = json!({ "Content-Type": "application/x-www-form-urlencoded" });
    if let Some(name) = name {
        headers["X-FB-Friendly-Name"] = json!(name);
    }
    let request = PageRequest {
        method: Method::Post,
        url: url.clone(),
        headers: Vec::new(),
        referrer: String::new(),
        body: Some(form.to_string()),
        navigate: false,
        cap: 0,
        timeout_ms: 0,
    };
    let params = paused(
        "POST",
        &url,
        json!({ "headers": headers, "hasPostData": true, "postData": form }),
    );
    (request, params)
}

/// The navigation to `/reels/`, in the app's form.
fn reels_navigation_form() -> String {
    url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs([
            ("client_previous_actor_id", "17841400000000001"),
            ("route_url", snob_ig::allowlist::REELS),
            ("routing_namespace", "igx_www"),
        ])
        .finish()
}

/// snob's next page of reels goes on once, armed for the reels tab and
/// paused from that tab's frame: the same page from the account's tab
/// or from no frame, a second time, or once the fetch has answered
/// fails, and so does the app's own from either tab, under its pinned
/// number, armed or not.
#[test]
fn snobs_armed_clips_page_goes_once_and_the_apps_never() {
    let page = Operation::ClipsHomePage;
    let (request, params) = posted_as(page.path(), Some(page.friendly_name()), &clips_page_form());
    let found = Rediscovered::default();
    let armed = Arc::new(Armed::default());
    let judged = |frame: Option<&str>| {
        let params = match frame {
            Some(frame) => from_frame(params.clone(), frame),
            None => params.clone(),
        };
        super::judge(&params, &found, &armed)
    };

    for frame in [Some(ACCOUNT_FRAME), Some(REELS_FRAME), None] {
        assert!(fails(&judged(frame)), "the app's own, from {frame:?}");
    }
    let expecting = armed.expect_from(&request, Tab::Reels, Some(REELS_FRAME));
    assert!(
        fails(&judged(Some(ACCOUNT_FRAME))),
        "from the account's tab"
    );
    assert!(fails(&judged(None)), "from no frame");
    assert_eq!(judged(Some(REELS_FRAME)), Paused::Continue, "snob's, armed");
    assert!(fails(&judged(Some(REELS_FRAME))), "spent");
    drop(expecting);

    let expecting = armed.expect_from(&request, Tab::Reels, Some(REELS_FRAME));
    drop(expecting);
    assert!(
        fails(&judged(Some(REELS_FRAME))),
        "the fetch answered without it"
    );

    // Armed for the account's tab, it is held to that tab's rules.
    let _expecting = armed.expect_from(&request, Tab::Account, Some(ACCOUNT_FRAME));
    assert!(fails(&judged(Some(ACCOUNT_FRAME))));
}

/// snob's next page of the home feed goes on once, armed for the account's
/// tab and paused from its frame; the app's own fails from any frame, and
/// so does snob's once spent.
#[test]
fn snobs_armed_home_feed_page_goes_once_and_the_apps_never() {
    let page = Operation::HomeFeedPage;
    let variables = snob_ig::web::home_page_variables(
        "KCEAinvented",
        Some("0A1B2C3D-0000-4000-8000-00000000000F"),
    );
    let form = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs([
            ("fb_dtsg", "relay:token"),
            ("__crn", snob_ig::web::FEED_ROUTE),
            ("fb_api_req_friendly_name", page.friendly_name()),
            ("variables", variables.as_str()),
            ("doc_id", page.doc_id()),
        ])
        .finish();
    let (request, params) = posted_as(page.path(), Some(page.friendly_name()), &form);
    let found = Rediscovered::default();
    let armed = Arc::new(Armed::default());
    let judged = |frame: Option<&str>| {
        let params = match frame {
            Some(frame) => from_frame(params.clone(), frame),
            None => params.clone(),
        };
        super::judge(&params, &found, &armed)
    };

    for frame in [Some(ACCOUNT_FRAME), Some(REELS_FRAME), None] {
        assert!(fails(&judged(frame)), "the app's own, from {frame:?}");
    }
    let expecting = armed.expect_from(&request, Tab::Account, Some(ACCOUNT_FRAME));
    assert!(fails(&judged(Some(REELS_FRAME))), "from the reels tab");
    assert_eq!(
        judged(Some(ACCOUNT_FRAME)),
        Paused::Continue,
        "snob's, armed"
    );
    assert!(fails(&judged(Some(ACCOUNT_FRAME))), "spent");
    drop(expecting);
}

/// A play report in the web's form, every value invented.
fn play_report_form() -> String {
    let d = concat!(
        r#"{"pps":null,"ps":{"m":true,"pf":0,"s":"playing","sa":0},"#,
        r#""si":"f0123456789abcdef","so":"inline::inline","vi":"3100000000000000011"}"#
    );
    url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs([
            ("d", d),
            ("__d", "www"),
            ("__user", "0"),
            ("__a", "1"),
            ("__req", "1a"),
            ("__hs", "20000.HYP:instagram_web_pkg.2.1...0"),
            ("dpr", "1"),
            ("__ccg", "EXCELLENT"),
            ("__rev", "1000000001"),
            ("__s", "abc123:def456:ghi789"),
            ("__hsi", "7000000000000000001"),
            ("__dyn", "7xeUmwlE"),
            ("__csr", "gP4ll"),
            ("__hsdp", ""),
            ("__hblp", ""),
            ("__sjsp", "g4o"),
            ("__comet_req", "7"),
            ("fb_dtsg", "relay:token"),
            ("jazoest", "21234"),
            ("lsd", "lsdTokenAAAAAAAAAAAAAA"),
            ("__spin_r", "1000000001"),
            ("__spin_b", "trunk"),
            ("__spin_t", "1790000001"),
            ("__crn", snob_ig::graphql::CLIPS_ROUTE),
        ])
        .finish()
}

/// snob's play report goes on once, armed for the reels tab and paused
/// from that tab's frame: the same report from the account's tab or
/// from no frame, a second time, or once the fetch has answered fails,
/// and so does the page's own from either tab, armed or not.
#[test]
fn snobs_armed_play_report_goes_once_and_the_apps_never() {
    let (request, params) = posted_as(snob_ig::web::UNIFIED_CVC, None, &play_report_form());
    let found = Rediscovered::default();
    let armed = Arc::new(Armed::default());
    let judged = |frame: Option<&str>| {
        let params = match frame {
            Some(frame) => from_frame(params.clone(), frame),
            None => params.clone(),
        };
        super::judge(&params, &found, &armed)
    };

    for frame in [Some(ACCOUNT_FRAME), Some(REELS_FRAME), None] {
        assert!(fails(&judged(frame)), "the page's own, from {frame:?}");
    }
    let expecting = armed.expect_from(&request, Tab::Reels, Some(REELS_FRAME));
    assert!(
        fails(&judged(Some(ACCOUNT_FRAME))),
        "from the account's tab"
    );
    assert!(fails(&judged(None)), "from no frame");
    assert_eq!(judged(Some(REELS_FRAME)), Paused::Continue, "snob's, armed");
    assert!(fails(&judged(Some(REELS_FRAME))), "spent");
    drop(expecting);

    let expecting = armed.expect_from(&request, Tab::Reels, Some(REELS_FRAME));
    drop(expecting);
    assert!(
        fails(&judged(Some(REELS_FRAME))),
        "the fetch answered without it"
    );

    // Armed for the account's tab, it is held to that tab's rules.
    let _expecting = armed.expect_from(&request, Tab::Account, Some(ACCOUNT_FRAME));
    assert!(fails(&judged(Some(ACCOUNT_FRAME))));
}

/// A like of the reel `media_id` as the reels tab sends it, every value
/// invented.
fn like_form(media_id: &str) -> String {
    let like = Operation::LikeReel;
    let half = format!(
        r#"{{"input":{{"container_module":"reels_tab","media_id":"{media_id}","tracking_token":"invented-token"}}}}"#
    );
    let variables = snob_ig::graphql::with_the_actor(
        snob_ig::graphql::Mutation::LikeReel,
        &half,
        "17841400000000001",
        1,
    )
    .expect("a like's half");
    url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs([
            ("av", "17841400000000001"),
            ("fb_dtsg", "relay:token"),
            ("__crn", snob_ig::graphql::CLIPS_ROUTE),
            ("fb_api_req_friendly_name", like.friendly_name()),
            ("variables", variables.as_str()),
            ("doc_id", like.doc_id()),
        ])
        .finish()
}

/// A like armed for one reel goes on once, for that reel, from the
/// reels tab: the like of another reel while it is armed, the same
/// like from the account's tab, a second time, or once the fetch has
/// answered fails, and so does the app's own like of either.
#[test]
fn a_like_armed_for_one_reel_does_not_carry_another() {
    let like = Operation::LikeReel;
    let (request, armed_for) = posted_as(
        like.path(),
        Some(like.friendly_name()),
        &like_form("3100000000000000011"),
    );
    let (_, another) = posted_as(
        like.path(),
        Some(like.friendly_name()),
        &like_form("3100000000000000012"),
    );
    let found = Rediscovered::default();
    let armed = Arc::new(Armed::default());
    let judged = |params: &Value, frame: &str| {
        super::judge(&from_frame(params.clone(), frame), &found, &armed)
    };

    for params in [&armed_for, &another] {
        for frame in [ACCOUNT_FRAME, REELS_FRAME] {
            assert!(fails(&judged(params, frame)), "the app's own, from {frame}");
        }
    }
    let expecting = armed.expect_from(&request, Tab::Reels, Some(REELS_FRAME));
    assert!(fails(&judged(&another, REELS_FRAME)), "another reel's like");
    assert!(
        fails(&judged(&armed_for, ACCOUNT_FRAME)),
        "from the account's tab"
    );
    assert_eq!(
        judged(&armed_for, REELS_FRAME),
        Paused::Continue,
        "the like armed"
    );
    assert!(fails(&judged(&armed_for, REELS_FRAME)), "spent");
    assert!(fails(&judged(&another, REELS_FRAME)), "another, once spent");
    drop(expecting);

    let expecting = armed.expect_from(&request, Tab::Reels, Some(REELS_FRAME));
    drop(expecting);
    assert!(
        fails(&judged(&armed_for, REELS_FRAME)),
        "the fetch answered without it"
    );

    // Armed for the account's tab, a like is held to that tab's rules,
    // which never let one out.
    let _expecting = armed.expect_from(&request, Tab::Account, Some(ACCOUNT_FRAME));
    assert!(fails(&judged(&armed_for, ACCOUNT_FRAME)));
}

/// Unarmed, a play report fails as every event does, whatever its
/// method and kind; armed for another form, or held to the allowlist
/// as some other report, it fails too.
#[test]
fn an_unarmed_play_report_fails_as_every_event_does() {
    let path = snob_ig::web::UNIFIED_CVC;
    let url = format!("{SITE}{path}");
    let (_, post) = posted_as(path, None, &play_report_form());
    assert_eq!(judge(&post), Paused::Fail(format!("POST {path}")));
    for kind in ["Fetch", "XHR", "Image", "Ping", "Document"] {
        let mut get = paused("GET", &format!("{url}?{}", play_report_form()), json!({}));
        get["resourceType"] = json!(kind);
        assert!(fails(&judge(&get)), "GET as {kind}");
    }
    let mut beacon = post.clone();
    beacon["resourceType"] = json!("Ping");
    assert!(fails(&judge(&beacon)), "as a beacon");

    // Armed for one report, another is not it.
    let armed = Arc::new(Armed::default());
    let (request, _) = posted_as(path, None, &play_report_form());
    let _expecting = armed.expect_from(&request, Tab::Reels, Some(REELS_FRAME));
    let other = play_report_form().replace("3100000000000000011", "3100000000000000012");
    let (_, params) = posted_as(path, None, &other);
    let params = from_frame(params, REELS_FRAME);
    assert_eq!(
        super::judge(&params, &Rediscovered::default(), &armed),
        Paused::Fail(format!("POST {path}"))
    );

    // Armed, but not a report the allowlist lets out: snob's own is
    // held to it all the same.
    let armed = Arc::new(Armed::default());
    let under_another_route = play_report_form().replace(
        "PolarisClipsTabDesktopProfiledContentRoute",
        "PolarisFeedRoute",
    );
    let (request, params) = posted_as(path, None, &under_another_route);
    let _expecting = armed.expect_from(&request, Tab::Reels, Some(REELS_FRAME));
    let params = from_frame(params, REELS_FRAME);
    assert!(fails(&super::judge(
        &params,
        &Rediscovered::default(),
        &armed
    )));

    // The rest of the view count still fails, a POST armed or not.
    let (request, params) = posted_as("/video/x/", None, &play_report_form());
    let armed = Arc::new(Armed::default());
    let _expecting = armed.expect_from(&request, Tab::Reels, Some(REELS_FRAME));
    let params = from_frame(params, REELS_FRAME);
    assert!(fails(&super::judge(
        &params,
        &Rediscovered::default(),
        &armed
    )));
}

/// The tab loads no video, a play report armed or not: every piece of
/// one fails by its address and by its kind, so the page's own player
/// never plays and never reports.
#[test]
fn the_tab_still_loads_no_video() {
    let armed = Arc::new(Armed::default());
    let (request, _) = posted_as(snob_ig::web::UNIFIED_CVC, None, &play_report_form());
    let _expecting = armed.expect_from(&request, Tab::Reels, Some(REELS_FRAME));
    for url in [
        "https://scontent.cdninstagram.com/o1/v/t2/f2/m86/x.mp4?efg=1",
        "https://scontent.cdninstagram.com/v/t50/x.webm?oh=1",
        "https://scontent.cdninstagram.com/v/t50/x.m3u8?oh=1",
    ] {
        let piece = from_frame(paused("GET", url, json!({})), REELS_FRAME);
        assert_eq!(
            super::judge(&piece, &Rediscovered::default(), &armed),
            Paused::Fail(Paused::VIDEO.to_string()),
            "{url}"
        );
    }
    let mut media = from_frame(
        paused("GET", "https://scontent.cdninstagram.com/v/a", json!({})),
        REELS_FRAME,
    );
    media["resourceType"] = json!("Media");
    assert_eq!(
        super::judge(&media, &Rediscovered::default(), &armed),
        Paused::Fail(Paused::VIDEO.to_string())
    );
    let patterns = patterns();
    for video in video_patterns() {
        assert!(
            patterns["patterns"].as_array().unwrap().contains(&video),
            "{video}"
        );
    }
}

/// The feed's calls go no more as a GET than as a POST: a GET naming one
/// by its number, its name or its header, naming reels shown, or moving
/// the app to the feed, fails from either tab; one that only looks like
/// one goes on.
#[test]
fn a_get_carrying_the_feeds_calls_fails_as_their_post_does() {
    let query = |pairs: &[(&str, &str)]| {
        url::form_urlencoded::Serializer::new(String::new())
            .extend_pairs(pairs)
            .finish()
    };
    let shown = format!(
        r#"{{"data":{{{}:"[]"}}}}"#,
        Value::from(snob_ig::web::SEEN_REELS)
    );
    let carrying = [
        (
            "/api/graphql",
            ("doc_id", Operation::ClipsHomePage.doc_id()),
        ),
        (
            "/graphql/query",
            (
                "fb_api_req_friendly_name",
                Operation::ClipsHome.friendly_name(),
            ),
        ),
        ("/api/graphql", ("variables", shown.as_str())),
        ("/api/v1/clips/home/", (snob_ig::web::SEEN_REELS, "[]")),
        (
            "/ajax/navigation/",
            ("route_url", snob_ig::allowlist::REELS),
        ),
    ];
    for (path, pair) in carrying {
        let url = format!("{SITE}{path}?{}", query(&[pair]));
        for frame in [ACCOUNT_FRAME, REELS_FRAME] {
            let get = from_frame(paused("GET", &url, json!({})), frame);
            assert!(fails(&judge(&get)), "{url} from {frame}");
        }
    }
    let headed = paused(
        "GET",
        &format!("{SITE}/api/graphql"),
        json!({ "headers": { "X-FB-Friendly-Name": Operation::ClipsHomePage.friendly_name() } }),
    );
    assert!(fails(&judge(&headed)), "named in its header");

    for url in [
        format!(
            "{SITE}/api/v1/users/web_profile_info/?username={}",
            snob_ig::web::SEEN_REELS
        ),
        format!("{SITE}/api/graphql?doc_id=1000000000000009"),
        format!("{SITE}/ajax/navigation/?route_url=/someone/"),
    ] {
        assert_eq!(
            judge(&paused("GET", &url, json!({}))),
            Paused::Continue,
            "{url}"
        );
    }
}

/// The navigation to `/reels/` goes on only as the reels tab's own:
/// armed for the account's tab, paused from it, or sent by the app of
/// either, it fails.
#[test]
fn the_account_tab_still_refuses_the_reels_navigation() {
    let (request, params) = posted_as("/ajax/navigation/", None, &reels_navigation_form());
    let found = Rediscovered::default();
    let armed = Arc::new(Armed::default());
    let judged = |frame: &str| super::judge(&from_frame(params.clone(), frame), &found, &armed);

    assert!(
        fails(&judged(ACCOUNT_FRAME)),
        "the app's, on the account's tab"
    );
    assert!(fails(&judged(REELS_FRAME)), "the app's, on the reels tab");
    let expecting = armed.expect_from(&request, Tab::Account, Some(ACCOUNT_FRAME));
    assert!(
        fails(&judged(ACCOUNT_FRAME)),
        "snob's, armed on the account's tab"
    );
    drop(expecting);
    let _expecting = armed.expect_from(&request, Tab::Reels, Some(REELS_FRAME));
    assert!(
        fails(&judged(ACCOUNT_FRAME)),
        "armed for the reels tab, paused from the other"
    );
    assert_eq!(judged(REELS_FRAME), Paused::Continue, "the reels tab's own");
}

/// Every pattern is at the request stage, and only Facebook's and the
/// pixels' name a host, so a script or a picture from one is paused too.
#[test]
fn only_facebook_and_the_pixels_are_named_by_host() {
    let all = patterns();
    let patterns = all["patterns"].as_array().unwrap();
    assert!(patterns.iter().all(|p| p["requestStage"] == "Request"));
    let hosts: Vec<&str> = patterns
        .iter()
        .filter_map(|p| p["urlPattern"].as_str())
        .filter(|p| p.contains("://"))
        .collect();
    assert_eq!(
        hosts,
        [
            "*://facebook.com/*",
            "*://*.facebook.com/*",
            "*://www.fbsbx.com/*",
            "*://doubleclick.net/*",
            "*://*.doubleclick.net/*",
            "*://google.com/*",
            "*://*.google.com/*",
            "*://googletagmanager.com/*",
            "*://*.googletagmanager.com/*",
        ]
    );
}

/// A story's like as the story viewer sends it, from the home tab.
fn story_like_form(media_id: &str) -> String {
    let like = Operation::LikeStory;
    let variables = snob_ig::graphql::story_with_the_actor(
        snob_ig::graphql::Mutation::LikeStory,
        &format!(r#"{{"input":{{"media_id":"{media_id}"}}}}"#),
        "17841400000000001",
        1,
    )
    .expect("a story's like");
    url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs([
            ("av", "17841400000000001"),
            ("fb_dtsg", "relay:token"),
            ("__crn", snob_ig::web::STORIES_ROUTE),
            ("fb_api_req_friendly_name", like.friendly_name()),
            ("variables", variables.as_str()),
            ("doc_id", like.doc_id()),
        ])
        .finish()
}

/// A story's like armed on the home tab goes on from the story's own
/// address, which the browser says in its `Referer` or, when it does not,
/// the request armed said; from any other page it fails.
#[test]
fn a_storys_like_armed_goes_on_only_from_the_storys_address() {
    let like = Operation::LikeStory;
    let story = "3200000000000000001";
    let address = format!("{SITE}/stories/someone/{story}/");
    let (mut request, bare) = posted_as(
        like.path(),
        Some(like.friendly_name()),
        &story_like_form(story),
    );
    let referred = |referer: &str| {
        let mut params = bare.clone();
        params["request"]["headers"]["Referer"] = json!(referer);
        params
    };
    let found = Rediscovered::default();
    let armed = Arc::new(Armed::default());
    let judged = |params: &Value| super::judge(params, &found, &armed);
    request.referrer = address.clone();

    let _expecting = armed.expect_from(&request, Tab::Home, None);
    assert_eq!(
        judged(&referred(&address)),
        Paused::Continue,
        "from its address"
    );
    let _expecting = armed.expect_from(&request, Tab::Home, None);
    assert_eq!(judged(&bare), Paused::Continue, "its address as armed");
    let _expecting = armed.expect_from(&request, Tab::Home, None);
    assert!(
        fails(&judged(&referred(&format!("{SITE}/")))),
        "from the home page"
    );
    let _expecting = armed.expect_from(&request, Tab::Home, None);
    let another = format!("{SITE}/stories/someone/3200000000000000002/");
    assert!(fails(&judged(&referred(&another))), "from another story");
    let _expecting = armed.expect_from(&request, Tab::Account, None);
    assert!(
        fails(&judged(&referred(&address))),
        "from the account's tab"
    );
}

/// A story's seen as the story viewer sends it, from the home tab.
fn story_seen_form(owner: &str, story: &str) -> String {
    let seen = Operation::StorySeen;
    let [reel, media, of, taken, at] = snob_ig::web::SEEN_KEYS;
    let variables = format!(
        r#"{{"{reel}":"{owner}","{media}":"{story}","{of}":"{owner}","{taken}":1700000000,"{at}":1700000100}}"#
    );
    url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs([
            ("av", "17841400000000001"),
            ("fb_dtsg", "relay:token"),
            ("__crn", snob_ig::web::STORIES_ROUTE),
            ("fb_api_req_friendly_name", seen.friendly_name()),
            ("variables", variables.as_str()),
            ("doc_id", seen.doc_id()),
        ])
        .finish()
}

/// **A story's seen goes on only as snob armed it**, once, from the story's
/// own address on the home tab: the page's own never does.
#[test]
fn a_storys_seen_goes_on_only_as_armed_and_once() {
    let seen = Operation::StorySeen;
    let story = "3200000000000000001";
    let address = format!("{SITE}/stories/someone/{story}/");
    let (mut request, mut params) = posted_as(
        seen.path(),
        Some(seen.friendly_name()),
        &story_seen_form("1000", story),
    );
    params["request"]["headers"]["Referer"] = json!(address);
    let found = Rediscovered::default();
    let armed = Arc::new(Armed::default());
    let judged = |params: &Value| super::judge(params, &found, &armed);

    assert!(fails(&judged(&params)), "the page's own");
    request.referrer = address;
    let _expecting = armed.expect_from(&request, Tab::Home, None);
    assert_eq!(judged(&params), Paused::Continue, "snob's own");
    assert!(fails(&judged(&params)), "a second one like it");
}

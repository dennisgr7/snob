//! The tests of `webhook`.

use super::*;

fn webhook(url: &str) -> Webhook {
    Webhook {
        url: Url::parse(url).unwrap(),
        headers: vec![],
        key: None,
        token: None,
    }
}

/// A homelab webhook is `http://` on the local network, and refusing that
/// would make the feature unusable where it is most wanted.
#[test]
fn plain_http_is_allowed_on_a_private_network() {
    for url in [
        "http://localhost:5678/webhook",
        "http://127.0.0.1:5678/hook",
        "http://192.168.1.5/hook",
        "http://10.0.0.9/hook",
        "http://172.16.4.1/hook",
        "http://n8n.local/webhook/snob",
        "http://box.home.arpa/hook",
        "http://[::1]:5678/hook",
        // The same three written the other ways people write them.
        "http://n8n.local./webhook/snob",
        "http://[::ffff:127.0.0.1]:5678/hook",
        "http://0.0.0.0:5678/hook",
    ] {
        assert!(check(&webhook(url)).is_ok(), "{url} should be allowed");
    }
}

/// Link-local, and allowed by that rule — but it is the cloud metadata
/// endpoint, which answers credentials to whatever asks. A typo that sends
/// the body and the stored token to the hypervisor is not a typo worth
/// being permissive about.
#[test]
fn the_cloud_metadata_endpoint_is_refused_though_it_is_link_local() {
    assert!(check(&webhook("http://169.254.169.254/hook")).is_err());
    // The rest of the range is still fine.
    assert!(check(&webhook("http://169.254.4.4/hook")).is_ok());
}

/// And over https as well, because it is the destination that is refused.
#[test]
fn the_metadata_endpoint_is_refused_whatever_the_scheme() {
    for url in [
        "https://169.254.169.254/hook",
        "https://metadata.google.internal/hook",
        "https://metadata/hook",
        "https://[fd00:ec2::254]/hook",
        "https://[::ffff:169.254.169.254]/hook",
        "http://169.254.169.254/hook",
    ] {
        assert!(
            check(&webhook(url)).is_err(),
            "{url} answers with the machine's own credentials"
        );
    }
}

/// A password in the address is refused, and the refusal does not repeat it:
/// it would be written into the log of an unattended service.
#[test]
fn a_refusal_does_not_print_the_credential_it_is_refusing() {
    let error = check(&webhook("https://alice:hunter2@example.test/hook"))
        .expect_err("userinfo is refused")
        .to_string();
    assert!(!error.contains("hunter2"), "{error}");

    // And the same for the address a scheme refusal names.
    let plain = check(&webhook("http://alice:hunter2@example.test/hook"))
        .expect_err("plain http to a public host is refused")
        .to_string();
    assert!(!plain.contains("hunter2"), "{plain}");
}

/// Cleared, not replaced: which address was meant is the content of every
/// message that names one.
#[test]
fn the_shown_address_keeps_everything_but_the_credential() {
    let shown = shown_url(&Url::parse("https://alice:hunter2@host.test/hook").unwrap());
    assert_eq!(shown, "https://host.test/hook");
}

/// A query can be the credential (Google Chat's `key` and `token`, a
/// Power Automate trigger's `sig`), so it is said to be there and no
/// more, and a fragment goes.
#[test]
fn the_shown_address_says_there_is_a_query_and_not_what_it_is() {
    let chat = Url::parse(
        "https://chat.googleapis.com/v1/spaces/AAAA/messages?key=K-secret&token=T-secret",
    )
    .unwrap();
    assert_eq!(
        shown_url(&chat),
        "https://chat.googleapis.com/v1/spaces/AAAA/messages?..."
    );
    let flow = Url::parse("https://host.test/hook?sp=x&sig=S-secret#part").unwrap();
    assert_eq!(shown_url(&flow), "https://host.test/hook?...");
    let empty = Url::parse("https://host.test/hook?#").unwrap();
    assert_eq!(shown_url(&empty), "https://host.test/hook");
}

/// An address held as a string loses the same parts, and one that does not
/// parse is never shown as it came, only as far as its host.
#[test]
fn an_address_held_as_a_string_is_shown_the_same_way() {
    assert_eq!(
        shown("https://alice:hunter2@host.test/hook"),
        "https://host.test/hook"
    );
    assert_eq!(
        shown("https://hooks.slack.com/services/T0000/B0000/XXXXYYYY"),
        "https://hooks.slack.com/services/..."
    );
    assert_eq!(shown("n8n.local/hook"), "n8n.local/...");
    assert_eq!(
        shown("hooks.slack.com/services/T0000/B0000/XXXXYYYY"),
        "hooks.slack.com/..."
    );
    assert_eq!(shown("n8n.local"), "n8n.local");
    // A host that is itself the secret is hidden however it came.
    assert_eq!(
        shown("eoAbC123.m.pipedream.net/hook"),
        "....m.pipedream.net/..."
    );
    assert_eq!(
        shown("eoAbC123.m.pipedream.net:443/x"),
        "....m.pipedream.net/..."
    );
    let pipedream = Url::parse("https://eoabc123.m.pipedream.net/hook").unwrap();
    assert_eq!(
        without_address(
            "certificate not valid for name \"eoabc123.m.pipedream.net\"",
            &pipedream
        ),
        "certificate not valid for name \"....m.pipedream.net\""
    );
    // Its usual address has no path, and the root is no secret to hide:
    // the rest of the text keeps its slashes.
    let root = Url::parse("https://eoabc123.m.pipedream.net").unwrap();
    assert_eq!(
        without_address(
            "502 Bad Gateway: HTTP/1.1 from https://eoabc123.m.pipedream.net/",
            &root
        ),
        "502 Bad Gateway: HTTP/1.1 from https://....m.pipedream.net/..."
    );
    // What came before an `@` is somebody's credential, a `://` in the
    // path is no scheme, and a host that does not parse is still a host.
    assert_eq!(
        shown("https://alice:hunter2@exa mple.test/hook?key=K"),
        "https://exa mple.test/..."
    );
    assert_eq!(
        shown("hooks.slack.com/services/T0/x://B0/XXXXYYYY"),
        "hooks.slack.com/..."
    );
    assert_eq!(
        shown("hooks.slack.com\\services\\XXXXYYYY"),
        "hooks.slack.com/..."
    );
    // A password holding a `/`, `?` or `#` unencoded is why the address
    // does not parse, and none of it is shown, nor the user.
    for address in [
        "https://alice:hunter/2xyz@n8n.local/hook",
        "https://alice:hun?ter2@n8n.local/hook",
        "https://alice:hun#ter2@n8n.local/hook",
    ] {
        let shown = shown(address);
        assert_eq!(shown, "https://.../...", "{address}");
    }
    // A port is left out, and so is whatever follows a colon in an
    // address with no scheme; an address literal is kept whole.
    assert_eq!(
        shown("https://n8n.local:99999/hook"),
        "https://n8n.local/..."
    );
    assert_eq!(
        shown("https://[fd00::1]:99999/hook"),
        "https://[fd00::1]/..."
    );
}

/// An address that lost its scheme but has a colon before its first `/`
/// parses, as an opaque URL with no host, and is shown as one that does
/// not: its "scheme" is a user or a host, and its "path" a password or a
/// secret path.
#[test]
fn an_address_with_no_host_is_shown_as_one_that_does_not_parse() {
    for (address, expected) in [
        ("alice:hunter2@n8n.local/hook", "n8n.local/..."),
        (
            "hooks.slack.com:443/services/T0/B0/XXXXsecret",
            "hooks.slack.com/...",
        ),
    ] {
        let url = Url::parse(address).expect("an opaque URL parses");
        assert!(url.cannot_be_a_base(), "{address}");
        assert_eq!(shown_url(&url), expected, "{address}");
        assert_eq!(shown(address), expected, "{address}");
        let said = without_address(&format!("no answer from {address}"), &url);
        assert_eq!(said, format!("no answer from {expected}"));
    }
}

/// Where the path is the credential, the path is what goes.
#[test]
fn a_webhook_whose_path_is_the_secret_is_shown_without_it() {
    let slack = Url::parse("https://hooks.slack.com/services/T0000/B0000/XXXXYYYY").unwrap();
    assert_eq!(shown_url(&slack), "https://hooks.slack.com/services/...");
    let discord =
        Url::parse("https://discord.com/api/webhooks/123456/abcdef-token?wait=true").unwrap();
    assert_eq!(
        shown_url(&discord),
        "https://discord.com/api/webhooks/...?..."
    );
    let zapier = Url::parse("https://hooks.zapier.com/hooks/catch/123/abc-key/").unwrap();
    assert_eq!(
        shown_url(&zapier),
        "https://hooks.zapier.com/hooks/catch/..."
    );
    let ifttt = Url::parse("https://maker.ifttt.com/trigger/run/with/key/abc-key").unwrap();
    assert_eq!(shown_url(&ifttt), "https://maker.ifttt.com/trigger/...");
    let teams =
        Url::parse("https://contoso.webhook.office.com/webhookb2/1@2/IncomingWebhook/abc-key/3")
            .unwrap();
    assert_eq!(
        shown_url(&teams),
        "https://contoso.webhook.office.com/webhookb2/..."
    );
    // Make's path is the token and nothing else, and a path on one of
    // those hosts without the segment that names the service goes whole.
    let make = Url::parse("https://hook.eu1.make.com/abc-token").unwrap();
    assert_eq!(shown_url(&make), "https://hook.eu1.make.com/...");
    let odd = Url::parse("https://hooks.slack.com/T0000/B0000/XXXXYYYY").unwrap();
    assert_eq!(shown_url(&odd), "https://hooks.slack.com/...");
    // Anybody else's path is the address, and stays.
    let own = Url::parse("https://n8n.local/webhook/snob").unwrap();
    assert_eq!(shown_url(&own), "https://n8n.local/webhook/snob");
}

/// Every spelling of the same receivers hides the same path: the host
/// with its final dot, the older Discord, Teams and Make names, and
/// GovSlack's.
#[test]
fn another_spelling_of_the_same_receiver_hides_the_same_path() {
    for (address, expected) in [
        (
            "https://hooks.slack.com./services/T0/B0/XXXXsecret",
            "https://hooks.slack.com./services/...",
        ),
        (
            "https://hooks.slack-gov.com/services/T0/B0/XXXXsecret",
            "https://hooks.slack-gov.com/services/...",
        ),
        (
            "https://canary.discordapp.com/api/webhooks/123/TOKEN",
            "https://canary.discordapp.com/api/webhooks/...",
        ),
        (
            "https://ptb.discordapp.com/api/webhooks/123/TOKEN",
            "https://ptb.discordapp.com/api/webhooks/...",
        ),
        (
            "https://discord.com./api/webhooks/123/TOKEN",
            "https://discord.com./api/webhooks/...",
        ),
        (
            "https://outlook.office.com/webhook/1@2/IncomingWebhook/KEY/3",
            "https://outlook.office.com/webhook/...",
        ),
        (
            "https://outlook.office365.com/webhook/1@2/IncomingWebhook/KEY/3",
            "https://outlook.office365.com/webhook/...",
        ),
        (
            "https://hook.integromat.com/TOKEN",
            "https://hook.integromat.com/...",
        ),
        (
            "https://hook.eu1.make.com./TOKEN",
            "https://hook.eu1.make.com./...",
        ),
        (
            "https://webexapis.com/v1/webhooks/incoming/TOKEN",
            "https://webexapis.com/v1/webhooks/incoming/...",
        ),
        (
            "https://media.guilded.gg/webhooks/123/TOKEN",
            "https://media.guilded.gg/webhooks/...",
        ),
        (
            "https://team.cloud.mattermost.com/hooks/KEY",
            "https://team.cloud.mattermost.com/hooks/...",
        ),
        (
            "https://eoSECRET.m.pipedream.net/anything",
            "https://....m.pipedream.net/...",
        ),
        // A mistyped scheme keeps the host's case as it was written.
        (
            "htps://Hooks.Slack.com/services/T0/B0/XXXXsecret",
            "htps://Hooks.Slack.com/services/...",
        ),
    ] {
        let url = Url::parse(address).unwrap();
        assert_eq!(shown_url(&url), expected, "{address}");
    }
    // A name that only ends the same way is somebody else's.
    let own = Url::parse("https://notdiscord.com/api/webhooks/snob").unwrap();
    assert_eq!(shown_url(&own), "https://notdiscord.com/api/webhooks/snob");
}

/// A report that found nobody listening says why, and not where: the
/// failure is stored and printed on every retry, and a webhook's path can
/// be its credential.
#[tokio::test]
async fn a_request_that_got_no_answer_does_not_name_the_address() {
    // Something that takes the connection and closes it unanswered, so
    // the failure is the client's and comes from no server's words.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            drop(stream);
        }
    });

    let client = WebhookClient::new(webhook(&format!(
        "http://127.0.0.1:{port}/api/webhooks/123456/a-secret-token"
    )))
    .unwrap();
    let attempt = client.post("{}", JSON, "watch.changes", "run-1", 1).await;

    let Attempt::Failed {
        status: None,
        error,
    } = &attempt
    else {
        panic!("no answer is a failure worth retrying: {attempt:?}");
    };
    assert!(!error.contains("a-secret-token"), "{error}");
    assert!(!error.contains("for url"), "{error}");
    assert!(
        error.starts_with("error sending request: "),
        "the cause is said after the top line: {error}"
    );
}

/// Whatever a failure's words carry, a Slack or Discord address comes out
/// as [`shown`] has it, the path on its own included.
#[test]
fn a_failure_never_names_a_secret_address() {
    let discord = Url::parse("https://discord.com/api/webhooks/123456/abcdef-token").unwrap();

    // reqwest's own words name the address it was given.
    let error = reqwest::Client::new()
        .get("not an address")
        .build()
        .expect_err("that is no address")
        .with_url(discord.clone());
    assert!(error.to_string().contains("abcdef-token"), "{error}");
    let said = unanswered(error, &discord);
    assert!(!said.contains("abcdef-token"), "{said}");

    // And text this process did not write, a receiver's answer echoing
    // the address or its path, loses it too.
    let echoed = without_address(
        "no webhook at https://discord.com/api/webhooks/123456/abcdef-token \
             (POST /api/webhooks/123456/abcdef-token)",
        &discord,
    );
    assert_eq!(
        echoed,
        "no webhook at https://discord.com/api/webhooks/... \
             (POST /api/webhooks/...)"
    );

    // A query is the credential on others, and goes the same way, the
    // address whole and the parameters echoed on their own.
    let chat =
        Url::parse("https://chat.googleapis.com/v1/spaces/A/messages?key=K1&token=T1").unwrap();
    assert_eq!(
        without_address(
            "403 for https://chat.googleapis.com/v1/spaces/A/messages?key=K1&token=T1 \
                 (key=K1&token=T1)",
            &chat,
        ),
        "403 for https://chat.googleapis.com/v1/spaces/A/messages?... (...)"
    );

    // An address that hides nothing is left as it was.
    let own = Url::parse("https://n8n.local/webhook/snob").unwrap();
    assert_eq!(
        without_address("https://n8n.local/webhook/snob is down", &own),
        "https://n8n.local/webhook/snob is down"
    );
}

/// `[::]` is what `0.0.0.0` is, and both are accepted.
#[test]
fn the_unspecified_address_is_this_host_in_both_families() {
    assert!(check(&webhook("http://0.0.0.0:8787/hook")).is_ok());
    assert!(check(&webhook("http://[::]:8787/hook")).is_ok());
}

/// `is_private` never answers yes for the metadata service, by any
/// spelling, while the private neighbors of those spellings stay private.
/// `check` refuses the service before asking, so only a direct call sees
/// this answer; the proxy choice in `WebhookClient::new` reads it too.
#[test]
fn the_metadata_service_is_never_private() {
    for url in [
        "http://169.254.169.254/",
        "http://[::ffff:169.254.169.254]/",
        "http://[fd00:ec2::254]/",
        "http://[fe80::a9fe:a9fe]/",
        "http://metadata/",
        "http://metadata.google.internal/",
        "http://metadata.google.internal./",
        "http://METADATA.GOOGLE.INTERNAL/",
        "http://metadata.goog/",
    ] {
        assert!(!is_private(&Url::parse(url).unwrap()), "{url}");
    }
    for url in [
        "http://169.254.4.4/",
        "http://[fd00::1]/",
        "http://[fe80::1]/",
        "http://n8n.internal/",
    ] {
        assert!(is_private(&Url::parse(url).unwrap()), "{url}");
    }
}

/// And by every spelling, not only the one nobody types: GCP publishes
/// `metadata.google.internal`, which carries the `.internal` suffix allowed
/// for homelabs, and AWS publishes `fd00:ec2::254`, which sits inside the
/// fc00::/7 range.
#[test]
fn the_metadata_endpoint_is_refused_by_name_and_over_ipv6() {
    for url in [
        "http://metadata.google.internal/computeMetadata/v1/",
        "http://metadata.google.internal./computeMetadata/v1/",
        "http://METADATA.GOOGLE.INTERNAL/computeMetadata/v1/",
        "http://metadata/computeMetadata/v1/",
        "http://metadata.goog/computeMetadata/v1/",
        "http://[fd00:ec2::254]/latest/meta-data/",
        "http://[fe80::a9fe:a9fe]/latest/meta-data/",
    ] {
        assert!(check(&webhook(url)).is_err(), "{url} was allowed");
    }

    // And the homelab addresses those branches exist for still work.
    for url in [
        "http://n8n.internal/hook",
        "http://[fd00::1]/hook",
        "http://[fe80::1]/hook",
    ] {
        assert!(check(&webhook(url)).is_ok(), "{url} was refused");
    }
}

/// A password in the address is a credential in a plain-text file, which is
/// what the configuration promises not to hold — and it would be echoed
/// into an unattended service's log by the refusal path.
#[test]
fn a_credential_in_the_address_is_refused() {
    for url in [
        "https://alice:s3cret@example.com/hook",
        "https://token@example.com/hook",
    ] {
        let error = check(&webhook(url)).unwrap_err();
        assert!(
            error.to_string().contains("username or password"),
            "{error}"
        );
    }
}

/// A header that reqwest cannot build is refused where the address is, not
/// discovered when every POST dies in the builder and the report is retried
/// against an error no waiting can fix.
#[test]
fn a_header_that_could_never_be_sent_is_refused_up_front() {
    for (name, value) in [
        ("X Token", "abc"),
        ("", "abc"),
        ("X-Token", "line\r\nInjected: yes"),
    ] {
        let mut hook = webhook("https://example.com/hook");
        hook.headers.push((name.into(), value.into()));
        assert!(
            check(&hook).is_err(),
            "\"{name}: {value}\" should be refused"
        );
    }
}

/// And refused anywhere else, because the token travels with it.
#[test]
fn plain_http_to_the_open_internet_is_refused_with_the_reason() {
    let error = check(&webhook("http://example.com/hook")).unwrap_err();
    assert!(error.to_string().contains("not encrypted"), "{error}");

    for url in ["http://8.8.8.8/hook", "http://n8n.example.com/hook"] {
        assert!(check(&webhook(url)).is_err(), "{url} should be refused");
    }
}

#[test]
fn https_is_allowed_anywhere() {
    assert!(check(&webhook("https://n8n.example.com/webhook/snob")).is_ok());
}

#[test]
fn a_scheme_that_is_not_http_is_refused() {
    for url in ["ftp://host/x", "file:///tmp/x"] {
        assert!(check(&webhook(url)).is_err(), "{url} should be refused");
    }
}

/// A configured header that replaced the signature would leave the receiver
/// verifying something this tool did not compute — which is worse than no
/// signature, because it looks like one.
#[test]
fn a_configured_header_cannot_replace_the_signature() {
    let mut hook = webhook("https://example.com/hook");
    hook.headers
        .push(("x-snob-signature".into(), "anything".into()));

    let error = check(&hook).unwrap_err();
    assert!(
        error.to_string().contains("part of what snob sends"),
        "{error}"
    );
}

/// Nor any other header the protocol owns.
///
/// `X-Snob-Event` is what a receiver routes on without parsing the body and
/// `X-Snob-Delivery` is what it deduplicates on; a configured one of either
/// would go out beside snob's, and most frameworks join duplicates with ", ".
#[test]
fn a_configured_header_cannot_replace_any_of_the_protocol_ones() {
    for name in ["X-Snob-Event", "x-snob-delivery", "X-Snob-Attempt"] {
        let mut hook = webhook("https://example.com/hook");
        hook.headers.push((name.into(), "mine".into()));
        assert!(check(&hook).is_err(), "{name} was accepted");
    }
}

/// A header that frames the message is not the user's to set.
///
/// `Content-Length = "0"` would send the POST with no body at all while the
/// signature still claimed the whole document.
#[test]
fn a_header_that_frames_the_message_is_refused() {
    for name in ["Content-Length", "transfer-encoding", "Host", "Connection"] {
        let mut hook = webhook("https://example.com/hook");
        hook.headers.push((name.into(), "0".into()));
        let error = check(&hook).unwrap_err();
        assert!(
            error.to_string().contains("set by the transport"),
            "{name}: {error}"
        );
    }
}

/// An empty value is a variable that was not set, and it would silently
/// replace the stored token with nothing: a header given by name is what
/// stops the keyring token being attached. `--sign-with ""` is refused for
/// the same reason.
#[test]
fn a_header_with_an_empty_value_is_refused() {
    for value in ["", "   "] {
        let mut hook = webhook("https://example.com/hook");
        hook.headers.push(("Authorization".into(), value.into()));
        let error = check(&hook).unwrap_err();
        assert!(error.to_string().contains("empty value"), "{error}");
    }
}

/// The stored token is held to what a configured header is: one that no
/// header can carry, or an empty one, is refused before any report is
/// queued for it, and never quoted.
#[test]
fn a_stored_token_no_header_can_carry_is_refused() {
    for (value, said) in [
        ("Bearer a\nX-Other: b", "not one a header can carry"),
        ("  ", "empty value"),
    ] {
        let mut hook = webhook("https://example.com/hook");
        hook.token = Some(Secret::from(value.to_string()));
        let error = check(&hook).unwrap_err().to_string();
        assert!(error.contains(said), "{error}");
        assert!(error.contains("Authorization"), "{error}");
        assert!(!error.contains("X-Other"), "{error}");
    }
    let mut hook = webhook("https://example.com/hook");
    hook.token = Some(Secret::from("Bearer x".to_string()));
    assert!(check(&hook).is_ok());
}

#[test]
fn an_ordinary_header_is_fine() {
    let mut hook = webhook("https://example.com/hook");
    hook.headers
        .push(("Authorization".into(), "Bearer x".into()));
    assert!(check(&hook).is_ok());

    // Including one snob also sends: `post` builds a single map, so the
    // user's value replaces snob's instead of traveling beside it.
    let mut hook = webhook("https://example.com/hook");
    hook.headers.push((
        "Content-Type".into(),
        "application/json; charset=utf-8".into(),
    ));
    assert!(check(&hook).is_ok());
}

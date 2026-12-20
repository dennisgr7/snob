use super::*;

fn webhook(url: &str) -> Webhook {
    Webhook {
        url: Url::parse(url).unwrap(),
        headers: vec![],
        key: None,
        token: None,
    }
}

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
        "http://n8n.local./webhook/snob",
        "http://[::ffff:127.0.0.1]:5678/hook",
        "http://0.0.0.0:5678/hook",
    ] {
        assert!(check(&webhook(url)).is_ok(), "{url} should be allowed");
    }
}

#[test]
fn the_cloud_metadata_endpoint_is_refused_though_it_is_link_local() {
    assert!(check(&webhook("http://169.254.169.254/hook")).is_err());
    assert!(check(&webhook("http://169.254.4.4/hook")).is_ok());
}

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

#[test]
fn a_refusal_does_not_print_the_credential_it_is_refusing() {
    let error = check(&webhook("https://alice:hunter2@example.test/hook"))
        .expect_err("userinfo is refused")
        .to_string();
    assert!(!error.contains("hunter2"), "{error}");

    let plain = check(&webhook("http://alice:hunter2@example.test/hook"))
        .expect_err("plain http to a public host is refused")
        .to_string();
    assert!(!plain.contains("hunter2"), "{plain}");
}

#[test]
fn the_shown_address_keeps_everything_but_the_credential() {
    let shown = shown_url(&Url::parse("https://alice:hunter2@host.test/hook").unwrap());
    assert_eq!(shown, "https://host.test/hook");
}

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
    let root = Url::parse("https://eoabc123.m.pipedream.net").unwrap();
    assert_eq!(
        without_address(
            "502 Bad Gateway: HTTP/1.1 from https://eoabc123.m.pipedream.net/",
            &root
        ),
        "502 Bad Gateway: HTTP/1.1 from https://....m.pipedream.net/..."
    );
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
    for address in [
        "https://alice:hunter/2xyz@n8n.local/hook",
        "https://alice:hun?ter2@n8n.local/hook",
        "https://alice:hun#ter2@n8n.local/hook",
    ] {
        let shown = shown(address);
        assert_eq!(shown, "https://.../...", "{address}");
    }
    assert_eq!(
        shown("https://n8n.local:99999/hook"),
        "https://n8n.local/..."
    );
    assert_eq!(
        shown("https://[fd00::1]:99999/hook"),
        "https://[fd00::1]/..."
    );
}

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
    let make = Url::parse("https://hook.eu1.make.com/abc-token").unwrap();
    assert_eq!(shown_url(&make), "https://hook.eu1.make.com/...");
    let odd = Url::parse("https://hooks.slack.com/T0000/B0000/XXXXYYYY").unwrap();
    assert_eq!(shown_url(&odd), "https://hooks.slack.com/...");
    let own = Url::parse("https://n8n.local/webhook/snob").unwrap();
    assert_eq!(shown_url(&own), "https://n8n.local/webhook/snob");
}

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
        (
            "htps://Hooks.Slack.com/services/T0/B0/XXXXsecret",
            "htps://Hooks.Slack.com/services/...",
        ),
    ] {
        let url = Url::parse(address).unwrap();
        assert_eq!(shown_url(&url), expected, "{address}");
    }
    let own = Url::parse("https://notdiscord.com/api/webhooks/snob").unwrap();
    assert_eq!(shown_url(&own), "https://notdiscord.com/api/webhooks/snob");
}

#[tokio::test]
async fn a_request_that_got_no_answer_does_not_name_the_address() {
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

#[test]
fn a_failure_never_names_a_secret_address() {
    let discord = Url::parse("https://discord.com/api/webhooks/123456/abcdef-token").unwrap();

    let error = reqwest::Client::new()
        .get("not an address")
        .build()
        .expect_err("that is no address")
        .with_url(discord.clone());
    assert!(error.to_string().contains("abcdef-token"), "{error}");
    let said = unanswered(error, &discord);
    assert!(!said.contains("abcdef-token"), "{said}");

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

    let own = Url::parse("https://n8n.local/webhook/snob").unwrap();
    assert_eq!(
        without_address("https://n8n.local/webhook/snob is down", &own),
        "https://n8n.local/webhook/snob is down"
    );
}

#[test]
fn the_unspecified_address_is_this_host_in_both_families() {
    assert!(check(&webhook("http://0.0.0.0:8787/hook")).is_ok());
    assert!(check(&webhook("http://[::]:8787/hook")).is_ok());
}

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

    for url in [
        "http://n8n.internal/hook",
        "http://[fd00::1]/hook",
        "http://[fe80::1]/hook",
    ] {
        assert!(check(&webhook(url)).is_ok(), "{url} was refused");
    }
}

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

#[test]
fn a_configured_header_cannot_replace_any_of_the_protocol_ones() {
    for name in ["X-Snob-Event", "x-snob-delivery", "X-Snob-Attempt"] {
        let mut hook = webhook("https://example.com/hook");
        hook.headers.push((name.into(), "mine".into()));
        assert!(check(&hook).is_err(), "{name} was accepted");
    }
}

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

#[test]
fn a_header_with_an_empty_value_is_refused() {
    for value in ["", "   "] {
        let mut hook = webhook("https://example.com/hook");
        hook.headers.push(("Authorization".into(), value.into()));
        let error = check(&hook).unwrap_err();
        assert!(error.to_string().contains("empty value"), "{error}");
    }
}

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

    let mut hook = webhook("https://example.com/hook");
    hook.headers.push((
        "Content-Type".into(),
        "application/json; charset=utf-8".into(),
    ));
    assert!(check(&hook).is_ok());
}

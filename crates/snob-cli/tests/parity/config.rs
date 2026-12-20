use serde_json::{Value, json};
use snob_core::doc::Document;
use snob_core::doc::mcp::McpSettings;

use crate::client::{McpClient, Row, agree, fake_instagram, json, log_in, snob, stderr, stdout};

pub const DIFFERS: &[Row] = &[];

pub const KNOWN_DIVERGENCE: &[Row] = &[];

fn read(root: &std::path::Path, args: &[&str]) -> Value {
    let mut line = args.to_vec();
    line.push("--json");
    let out = snob(root, None, &line);
    assert!(out.status.success(), "{}{}", stdout(&out), stderr(&out));
    json(&out)
}

async fn agrees(client: &mut McpClient, root: &std::path::Path) {
    let told = client.call("snob_config", json!({})).await;
    assert_eq!(told["isError"], false, "{told}");
    let body = &told["structuredContent"];
    agree(
        "snob_config",
        &read(root, &["mcp", "settings"]),
        "ok",
        McpSettings::AGENT_DROPS,
        &body["mcp"],
    );
    agree(
        "snob_config",
        &read(root, &["flags"]),
        "ok",
        &[],
        &body["flags"],
    );
    let recorded = read(root, &["telemetry"]);
    assert_eq!(
        body["recording"],
        json!({
            "enabled": recorded["enabled"],
            "off_by": recorded["off_by"],
            "off_source": recorded["off_source"],
        }),
        "{body}"
    );
}

async fn answered(client: &mut McpClient, arguments: Value, asked: bool) -> Value {
    let first = client.call("snob_config_change", arguments.clone()).await;
    let told = &first["structuredContent"];
    assert_eq!(
        told["status"] == "confirmation_required",
        asked,
        "{arguments}: {first}"
    );
    if !asked {
        return first;
    }
    let mut yes = arguments;
    yes["confirmation"] = told["confirmation"].clone();
    client.call("snob_config_change", yes).await
}

#[tokio::test]
async fn an_agent_reads_and_changes_what_the_commands_keep() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let instagram = fake_instagram(1, 1).await;
    log_in(root, &instagram);
    let downloads = root.join("kept-downloads");
    std::fs::create_dir(&downloads).unwrap();
    let kept = snob(
        root,
        None,
        &[
            "mcp",
            "settings",
            "--downloads-dir",
            downloads.to_str().unwrap(),
            "--max-writes-per-day",
            "5",
        ],
    );
    assert!(kept.status.success(), "{}", stderr(&kept));

    let mut client = McpClient::start(
        root,
        &instagram,
        &["--any-account", "--confirm-in-chat", "all"],
    )
    .await;
    agrees(&mut client, root).await;
    let shown = client.call("snob_config", json!({})).await.to_string();
    assert!(
        !shown.contains("kept-downloads") && !shown.contains("\"key\""),
        "{shown}"
    );

    let tighter = answered(
        &mut client,
        json!({"mcp": {"max_writes_per_day": 3}}),
        false,
    )
    .await;
    let tighter = &tighter["structuredContent"];
    assert_eq!(tighter["mcp"]["max_writes_per_day"], 3, "{tighter}");
    assert_eq!(tighter["applies"], "next_start");
    assert_eq!(read(root, &["mcp", "settings"])["max_writes_per_day"], 3);

    let looser = answered(&mut client, json!({"mcp": {"allow_likes": true}}), true).await;
    assert_eq!(
        looser["structuredContent"]["mcp"]["allow_likes"], true,
        "{looser}"
    );
    assert_eq!(read(root, &["mcp", "settings"])["allow_likes"], true);

    let on = answered(
        &mut client,
        json!({"flags": {"turn": "on", "ids": ["search"]}}),
        true,
    )
    .await;
    assert_eq!(on["structuredContent"]["applies"], "now", "{on}");
    let mut flags = read(root, &["flags"]);
    flags["done"] = json!("turned_on");
    agree(
        "snob_config_change",
        &flags,
        "ok",
        &[],
        &on["structuredContent"]["flags"],
    );

    let off = answered(&mut client, json!({"recording": "off"}), true).await;
    assert_eq!(
        off["structuredContent"]["recording"]["enabled"], false,
        "{off}"
    );
    assert_eq!(read(root, &["telemetry"])["enabled"], false);
    agrees(&mut client, root).await;

    let acts: Vec<Value> = read(root, &["status", "--agents"])["agents"]["acts"]
        .as_array()
        .expect("the acts are listed")
        .iter()
        .map(|act| act["action"].clone())
        .collect();
    assert_eq!(
        acts,
        ["mcp_settings", "flag_change", "recording_off"],
        "only what was asked is listed"
    );

    for wrong in [
        json!({"mcp": {"listen": "127.0.0.1:1"}}),
        json!({"mcp": {"downloads_dir": "/tmp"}}),
        json!({"mcp": {"card": true}, "recording": "on"}),
        json!({}),
        json!({"flags": {"turn": "on", "ids": ["no-such-flag"]}}),
    ] {
        let refused = client.call("snob_config_change", wrong.clone()).await;
        let refused = &refused["structuredContent"];
        assert_eq!(
            refused["error"]["code"], "invalid_arguments",
            "{wrong}: {refused}"
        );
    }
    assert!(
        read(root, &["mcp", "settings"])["listen"].is_null(),
        "nothing kept"
    );
}

#[tokio::test]
async fn an_agent_reads_and_changes_the_app_s_settings_only_where_it_is() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let instagram = fake_instagram(1, 1).await;
    log_in(root, &instagram);
    let mut client = McpClient::start(root, &instagram, &["--confirm-in-chat", "all"]).await;

    let shown = client.call("snob_config", json!({})).await;
    assert!(
        shown["structuredContent"].get("app").is_none(),
        "no app here: {shown}"
    );
    assert_eq!(read(root, &["app"])["installed"], false);
    let refused = client
        .call("snob_config_change", json!({"app": {"theme": "dark"}}))
        .await;
    assert_eq!(
        refused["structuredContent"]["error"]["reason"], "app_not_installed",
        "{refused}"
    );
    let typed = snob(root, None, &["app", "--theme", "dark", "--json"]);
    assert!(!typed.status.success(), "{}", stdout(&typed));
    assert!(
        stderr(&typed).contains("app_not_installed"),
        "{}",
        stderr(&typed)
    );

    let program = root.join("snob-desktop-installed");
    std::fs::write(&program, "app").unwrap();
    std::fs::create_dir_all(root.join("config")).unwrap();
    std::fs::write(
        root.join("config").join("app.json"),
        serde_json::to_vec(&json!({ "program": program })).unwrap(),
    )
    .unwrap();

    let shown = client.call("snob_config", json!({})).await;
    let mut app = read(root, &["app"]);
    assert_eq!(app["installed"], true, "{app}");
    assert_eq!(shown["structuredContent"]["app"], app, "{shown}");

    let look = answered(
        &mut client,
        json!({"app": {"theme": "dark", "language": "es", "keep_in_tray": false}}),
        false,
    )
    .await;
    assert_eq!(look["structuredContent"]["applies"], "next_start", "{look}");
    app = read(root, &["app"]);
    assert_eq!(
        (
            app["theme"].clone(),
            app["language"].clone(),
            app["keep_in_tray"].clone()
        ),
        (json!("dark"), json!("es"), json!(false)),
        "{app}"
    );
    let mut changed = app.clone();
    changed["done"] = json!("changed");
    assert_eq!(look["structuredContent"]["app"], changed);

    let system = answered(
        &mut client,
        json!({"app": {"start_with_system": true, "diagnostics": "full"}}),
        true,
    )
    .await;
    assert_eq!(
        system["structuredContent"]["app"]["start_with_system"], true,
        "{system}"
    );
    app = read(root, &["app"]);
    assert_eq!(app["start_with_system"], true);
    assert_eq!(app["diagnostics"], "full");

    let typed = snob(root, None, &["app", "--start-with-system", "off", "--json"]);
    assert!(typed.status.success(), "{}", stderr(&typed));
    assert_eq!(json(&typed)["start_with_system"], false);

    assert_eq!(app["incognito"], true, "{app}");
    let off = answered(&mut client, json!({"app": {"incognito": false}}), false).await;
    assert_eq!(off["structuredContent"]["app"]["incognito"], false, "{off}");
    assert_eq!(read(root, &["app"])["incognito"], false);
    let typed = snob(root, None, &["app", "--incognito", "on", "--json"]);
    assert!(typed.status.success(), "{}", stderr(&typed));
    assert_eq!(json(&typed)["incognito"], true);

    for wrong in [
        json!({"app": {"language": "fr"}}),
        json!({"app": {"theme": "blue"}}),
        json!({"app": {}}),
        json!({"app": {"theme": "dark"}, "recording": "on"}),
    ] {
        let refused = client.call("snob_config_change", wrong.clone()).await;
        assert_eq!(
            refused["structuredContent"]["error"]["code"], "invalid_arguments",
            "{wrong}: {refused}"
        );
    }
    let acts: Vec<Value> = read(root, &["status", "--agents"])["agents"]["acts"]
        .as_array()
        .expect("the acts are listed")
        .iter()
        .map(|act| act["action"].clone())
        .collect();
    assert_eq!(acts, ["app_settings"], "only what was asked is listed");
}

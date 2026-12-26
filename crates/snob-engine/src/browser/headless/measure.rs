use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use snob_ig::pace::CancelToken;
use snob_ig::web::Ask;
use wiremock::matchers::{method, path_regex};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;

const SETTLED: Duration = Duration::from_secs(3);

const RESTS: Duration = Duration::from_secs(200);

const CPU_WINDOW: Duration = Duration::from_secs(15);

const READS: usize = 30;

const PICTURES_FETCHED: usize = 12;

const PICTURES_ON_THE_PAGE: usize = 24;

const PICTURE_SIDE: usize = 640;

const HEAVY: &str = r"
addEventListener('DOMContentLoaded', () => {
  const root = document.body || document.documentElement;
  window.kept = [];
  for (let i = 0; i < 120000; i++) window.kept.push({ id: 'n' + i, at: i, next: [i, i + 1] });
  window.made = [];
  for (let i = 0; i < 4000; i++) {
    window.made.push(new Function('a', 'let t = a + ' + i + '; for (let j = 0; j < 3; j++) t += j; return t;'));
  }
  window.made.forEach((f, i) => f(i));
  const list = document.createElement('div');
  for (let i = 0; i < 3000; i++) {
    const row = document.createElement('div');
    row.textContent = 'row ' + i;
    list.appendChild(row);
  }
  root.prepend(list);
  for (let i = 0; i < PICTURES; i++) {
    const img = document.createElement('img');
    img.width = 320;
    img.src = '/measured/page-' + i + '.bmp';
    root.prepend(img);
  }
  const face = new FontFace('measured', 'url(/measured/face.ttf)');
  document.fonts.add(face);
  face.load().catch(() => {});
  setInterval(() => {
    let t = 0;
    for (let i = 0; i < 20000; i++) t += window.kept[i].at;
    list.firstChild.textContent = 'row ' + t;
  }, 1000);
});
";

fn picture() -> Vec<u8> {
    let pixels = PICTURE_SIDE * PICTURE_SIDE;
    let head = 14 + 40 + 256 * 4;
    let mut bmp = Vec::with_capacity(head + pixels);
    bmp.extend(b"BM");
    bmp.extend(u32::try_from(head + pixels).unwrap().to_le_bytes());
    bmp.extend([0; 4]);
    bmp.extend(u32::try_from(head).unwrap().to_le_bytes());
    bmp.extend(40u32.to_le_bytes());
    for _ in 0..2 {
        bmp.extend(u32::try_from(PICTURE_SIDE).unwrap().to_le_bytes());
    }
    bmp.extend(1u16.to_le_bytes());
    bmp.extend(8u16.to_le_bytes());
    bmp.extend([0; 24]);
    for shade in 0..=255u8 {
        bmp.extend([shade, shade, shade, 0]);
    }
    bmp.extend((0..pixels).map(|at| (at * 7 % 251) as u8));
    bmp
}

fn a_font() -> Vec<u8> {
    let mut dirs = vec![std::path::PathBuf::from("/usr/share/fonts")];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                dirs.push(path);
            } else if path.extension().is_some_and(|e| e == "ttf") {
                return std::fs::read(path).unwrap_or_default();
            }
        }
    }
    Vec::new()
}

struct Stat {
    parent: i32,
    group: i32,
    ticks: u64,
}

fn stat_of(pid: i32) -> Option<Stat> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let after: Vec<&str> = stat[stat.rfind(')')? + 1..].split_whitespace().collect();
    Some(Stat {
        parent: after.get(1)?.parse().ok()?,
        group: after.get(2)?.parse().ok()?,
        ticks: after.get(11)?.parse::<u64>().ok()? + after.get(12)?.parse::<u64>().ok()?,
    })
}

fn command_line(pid: i32) -> String {
    std::fs::read(format!("/proc/{pid}/cmdline"))
        .map(|bytes| String::from_utf8_lossy(&bytes).replace('\0', " "))
        .unwrap_or_default()
}

fn browser_processes(profile: &Path) -> Vec<i32> {
    let all: HashMap<i32, Stat> = std::fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| entry.file_name().to_str()?.parse::<i32>().ok())
        .filter_map(|pid| Some((pid, stat_of(pid)?)))
        .collect();
    let named = format!("--user-data-dir={}", profile.display());
    let mut mine: HashSet<i32> = all
        .keys()
        .copied()
        .filter(|pid| {
            let line = command_line(*pid);
            line.contains(&named) && !line.contains("--type=")
        })
        .collect();
    let groups: HashSet<i32> = mine
        .iter()
        .filter_map(|pid| all.get(pid).map(|stat| stat.group))
        .collect();
    loop {
        let more: Vec<i32> = all
            .iter()
            .filter(|(pid, stat)| {
                !mine.contains(pid) && (mine.contains(&stat.parent) || groups.contains(&stat.group))
            })
            .map(|(pid, _)| *pid)
            .collect();
        if more.is_empty() {
            break;
        }
        mine.extend(more);
    }
    let mut mine: Vec<i32> = mine.into_iter().collect();
    mine.sort_unstable();
    mine
}

fn kind_of(line: &str) -> String {
    let named = |flag: &str| {
        line.split_whitespace()
            .find_map(|word| word.strip_prefix(flag))
    };
    match (named("--type="), named("--utility-sub-type=")) {
        (Some("utility"), Some(sub)) => sub.split('.').next().unwrap_or(sub).to_string(),
        (Some(kind), _) => kind.to_string(),
        (None, _) if line.contains("crashpad") => "crashpad".to_string(),
        (None, _) => "browser".to_string(),
    }
}

fn kilobytes(text: &str, field: &str) -> u64 {
    text.lines()
        .find_map(|line| {
            line.strip_prefix(field)?
                .split_whitespace()
                .next()?
                .parse()
                .ok()
        })
        .unwrap_or(0)
}

fn memory(profile: &Path) -> Value {
    let (mut rss, mut anon, mut pss, mut unread) = (0, 0, 0, 0);
    let mut kinds: BTreeMap<String, (u64, u64)> = BTreeMap::new();
    let pids = browser_processes(profile);
    for pid in &pids {
        let status = std::fs::read_to_string(format!("/proc/{pid}/status")).unwrap_or_default();
        let own = kilobytes(&status, "VmRSS:");
        rss += own;
        anon += kilobytes(&status, "RssAnon:");
        match std::fs::read_to_string(format!("/proc/{pid}/smaps_rollup")) {
            Ok(rollup) => pss += kilobytes(&rollup, "Pss:"),
            Err(_) => unread += 1,
        }
        let of = kinds.entry(kind_of(&command_line(*pid))).or_default();
        of.0 += 1;
        of.1 += own;
    }
    json!({
        "processes": pids.len(),
        "rss_kb": rss,
        "anon_kb": anon,
        "pss_kb": pss,
        "pss_unread": unread,
        "kinds": kinds,
    })
}

fn ticks(profile: &Path) -> u64 {
    browser_processes(profile)
        .iter()
        .filter_map(|pid| Some(stat_of(*pid)?.ticks))
        .sum()
}

fn bytes_in(dir: &Path) -> u64 {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| match entry.metadata() {
            Ok(found) if found.is_dir() => bytes_in(&entry.path()),
            Ok(found) => found.len(),
            Err(_) => 0,
        })
        .sum()
}

fn disk(profile: &Path) -> Value {
    let part = |name: &str| bytes_in(&profile.join(name)) / 1024;
    json!({
        "total_kb": bytes_in(profile) / 1024,
        "cache_kb": part("Default/Cache"),
        "code_cache_kb": part("Default/Code Cache"),
        "models_kb": part("optimization_guide_model_store"),
        "safe_browsing_kb": part("Safe Browsing"),
    })
}

fn millis(from: Instant) -> f64 {
    (from.elapsed().as_secs_f64() * 1e4).round() / 10.0
}

fn median(mut took: Vec<f64>) -> f64 {
    took.sort_by(f64::total_cmp);
    took.get(took.len() / 2).copied().unwrap_or_default()
}

async fn received(server: &MockServer) -> usize {
    server.received_requests().await.unwrap_or_default().len()
}

async fn a_heavy_site() -> (snob_fake_ig::world::World, MockServer) {
    let world = snob_fake_ig::world::World::new();
    let server = world.serve_web().await;
    Mock::given(method("GET"))
        .and(path_regex(r"^/([A-Za-z0-9._]+/)?$"))
        .respond_with(world.page(&HEAVY.replace("PICTURES", &PICTURES_ON_THE_PAGE.to_string())))
        .with_priority(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path_regex(r"^/measured/.*\.bmp$"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(picture(), "image/bmp"))
        .with_priority(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path_regex(r"^/measured/.*\.ttf$"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(a_font(), "font/ttf"))
        .with_priority(1)
        .mount(&server)
        .await;
    (world, server)
}

fn without_the_visuals(live: &mut Live) {
    let listened = Arc::clone(&live.listened);
    let armed = Arc::clone(&live.armed);
    let judged = launch::pause_rule(listened, armed);
    live.cdp
        .connection()
        .set_pause_rule(Arc::new(move |params: &Value| {
            let kind = params["resourceType"].as_str().unwrap_or_default();
            if kind == "Image" || kind == "Font" {
                return crate::browser::cdp::Paused::Fail("a picture or a font".to_string());
            }
            judged(params)
        }));
    for (command, params) in &mut live.dress {
        if *command == "Fetch.enable"
            && let Some(patterns) = params["patterns"].as_array_mut()
        {
            for kind in ["Image", "Font"] {
                patterns.push(json!({ "resourceType": kind, "requestStage": "Request" }));
            }
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "a measurement of this machine, run by hand on Linux"]
async fn what_the_browser_costs() {
    if !cfg!(target_os = "linux") {
        eprintln!("the measurement reads /proc; skipping");
        return;
    }
    let rests = std::env::var("SNOB_MEASURE_REST_SECS")
        .ok()
        .and_then(|secs| secs.parse().ok())
        .map_or(RESTS, Duration::from_secs);
    let (_world, server) = a_heavy_site().await;
    let root = tempfile::tempdir().unwrap();
    let pk = Pk::new(snob_fake_ig::world::ME);
    let paths = AppPaths::rooted_at(root.path());
    crate::store::fs_security::create_private_dir(&paths.account(pk).dir()).unwrap();
    let headless = Headless::apart(&paths);
    let mut session = Session::from_sessionid(
        &format!("{pk}%3Ameasured%3A20"),
        "Mozilla/5.0 (X11; Linux x86_64) Chrome/141.0.0.0",
        snob_core::session::SessionOrigin::Paste,
    )
    .unwrap();
    session.created_at = snob_core::Epoch::new(1_000);
    let profile = paths.browser_profile_for(pk);
    let call = |ask: Ask, referrer: &str| Call {
        ask,
        origin: server.uri(),
        referrer: referrer.into(),
        claim: "0".into(),
        cap: 4 * 1024 * 1024,
        timeout_ms: 20_000,
    };
    let errors = std::sync::Mutex::new(Vec::<String>::new());
    let ask = async |what: &str, ask: Ask, referrer: &str| {
        let began = Instant::now();
        let told = headless.ask_as(&session, call(ask, referrer)).await;
        let took = millis(began);
        let wrong = match &told {
            Ok(Told::Answer(answer) | Told::Asset(answer) | Told::Document { answer, .. })
                if !(200..300).contains(&answer.status) || answer.body.is_empty() =>
            {
                (!matches!(told, Ok(Told::Document { .. }))).then(|| answer.status.to_string())
            }
            Ok(_) => None,
            Err(e) => Some(format!("{e:?}")),
        };
        if let Some(wrong) = wrong {
            lock(&errors).push(format!("{what}: {wrong}"));
        }
        took
    };
    let following = || Ask::Rest {
        read: snob_ig::allowlist::Rest::Following(pk),
        query: Vec::new(),
    };
    let home = || Ask::Home {
        tray: true,
        feed: true,
    };

    let account = headless.account(pk);
    headless.attend(pk, true);
    let start = async || {
        let began = Instant::now();
        let mut live = headless.start_when_free(&session, &account).await.unwrap();
        let took = millis(began);
        if std::env::var_os("SNOB_MEASURE_NO_VISUALS").is_some() {
            without_the_visuals(&mut live);
            for (command, params) in live.dress.clone() {
                live.cdp
                    .page_call(&live.account.tab, command, params, COMMAND_TIMEOUT)
                    .await
                    .unwrap();
            }
        }
        account.touch();
        headless.keep_mode(pk, &mut live);
        *account.live.lock().await = Some(live);
        took
    };
    let first_start_ms = start().await;
    headless.release(Some(pk)).await;
    let cold_start_ms = start().await;
    tokio::time::sleep(SETTLED).await;
    let launched = memory(&profile);

    let before = received(&server).await;
    let account_ms = ask("account", following(), "/").await;
    let home_ms = ask("home", home(), "/").await;
    let reels_ms = ask("reels", snob_ig::web::clips_home(), "/").await;
    ask(
        "navigation",
        snob_ig::web::reels_navigation(),
        snob_ig::allowlist::REELS,
    )
    .await;
    tokio::time::sleep(SETTLED * 2).await;
    let opened = memory(&profile);
    let opening_requests = received(&server).await - before;

    let before = received(&server).await;
    let (began, spent) = (Instant::now(), ticks(&profile));
    let mut reads = Vec::new();
    for _ in 0..READS {
        reads.push(ask("read", following(), "/").await);
    }
    let mut by_the_tab = Vec::new();
    for at in 0..PICTURES_FETCHED {
        let url = format!("{}/measured/tab-{at}.bmp", server.uri());
        by_the_tab.push(ask("asset", Ask::Asset { url }, "/").await);
    }
    let load_ms = millis(began);
    let load_ticks = ticks(&profile) - spent;
    let load_requests = received(&server).await - before;
    let loaded = memory(&profile);

    let cdn = snob_ig::client::CdnClient::new(
        "Mozilla/5.0 (X11; Linux x86_64) Chrome/141.0.0.0",
        url::Url::parse(&server.uri()).unwrap(),
        CancelToken::default(),
    )
    .unwrap();
    let mut by_rust = Vec::new();
    for at in 0..PICTURES_FETCHED {
        let began = Instant::now();
        let url = format!("{}/measured/rust-{at}.bmp", server.uri());
        if let Err(e) = cdn.download(&url).await {
            lock(&errors).push(format!("native: {e:?}"));
        }
        by_rust.push(millis(began));
    }

    headless.attend(pk, false);
    headless.keep_reaping();
    tokio::time::sleep(rests).await;
    let (began, spent) = (Instant::now(), ticks(&profile));
    tokio::time::sleep(CPU_WINDOW).await;
    let rest_ms = millis(began);
    let rest_ticks = ticks(&profile).saturating_sub(spent);
    let rested = memory(&profile);

    let before = received(&server).await;
    let read_after_ms = ask("read after the rest", following(), "/").await;
    let home_again_ms = ask("home after the rest", home(), "/").await;
    let reels_again_ms = ask("reels after the rest", snob_ig::web::clips_home(), "/").await;
    let again_requests = received(&server).await - before;
    let all: Vec<_> = server.received_requests().await.unwrap_or_default();
    let of = |ending: &str| {
        all.iter()
            .filter(|r| r.url.path().starts_with("/measured/page-") && ending == "bmp")
            .count()
            + all
                .iter()
                .filter(|r| r.url.path().ends_with(ending) && ending == "ttf")
                .count()
    };
    let (pictures_loaded, fonts_loaded) = (of("bmp"), of("ttf"));
    let page_errors = lock(&errors).clone();
    headless.release(None).await;

    println!(
        "MEASURED {}",
        json!({
            "variant": std::env::var("SNOB_MEASURE_VARIANT").unwrap_or_default(),
            "first_start_ms": first_start_ms,
            "cold_start_ms": cold_start_ms,
            "open_ms": { "account": account_ms, "home": home_ms, "reels": reels_ms },
            "launched": launched,
            "opened": opened,
            "loaded": loaded,
            "rested": rested,
            "load": {
                "ms": load_ms, "cpu_ticks": load_ticks,
                "read_ms": median(reads), "tab_asset_ms": median(by_the_tab),
                "native_asset_ms": median(by_rust),
            },
            "rest": { "ms": rest_ms, "cpu_ticks": rest_ticks },
            "again_ms": { "read": read_after_ms, "home": home_again_ms, "reels": reels_again_ms },
            "requests": {
                "opening": opening_requests, "load": load_requests, "again": again_requests,
                "pictures": pictures_loaded, "fonts": fonts_loaded,
            },
            "disk": disk(&profile),
            "errors": page_errors,
        })
    );
    assert_eq!(
        load_requests,
        READS + PICTURES_FETCHED,
        "the reads timed are the ones the server answered"
    );
}

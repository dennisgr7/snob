//! The tab requests are sent from: getting it somewhere, and sending from it.

use std::time::Duration;

use anyhow::{Result, bail};
use serde_json::{Value, json};
use snob_ig::client::page::{PageError, PageRequest, PageResponse};
use snob_ig::page_values::{self, PageValues};

use super::listen;
use super::live::TabState;
use super::site::{a_tests_own_server, origin_of};
use super::{COMMAND_TIMEOUT, LOAD_TIMEOUT, PAGE_WIRE_CAP, SETTLE, broken};
use crate::browser::cdp::Cdp;

/// Sends the tab somewhere, waits for it to finish loading, and gives the
/// app the moment it takes to start: on Instagram, as every wait of the pace
/// is, never on a test's own server (docs/testing.md, "Tests").
pub(super) async fn navigate(cdp: &Cdp, tab: &str, url: &str) -> Result<(), PageError> {
    navigate_tab(cdp, tab, url).await?;
    if !origin_of(url).is_ok_and(|origin| a_tests_own_server(&origin)) {
        tokio::time::sleep(SETTLE).await;
    }
    Ok(())
}

/// The navigation itself.
pub(super) async fn navigate_tab(cdp: &Cdp, tab: &str, url: &str) -> Result<(), PageError> {
    let went = cdp
        .page_call(tab, "Page.navigate", json!({ "url": url }), COMMAND_TIMEOUT)
        .await
        .map_err(broken)?;
    if let Some(error) = went.get("errorText").and_then(Value::as_str)
        && !error.is_empty()
    {
        return Err(PageError::Unreachable(format!(
            "the browser could not open {url}: {error}"
        )));
    }
    let deadline = tokio::time::Instant::now() + LOAD_TIMEOUT;
    loop {
        let ready = evaluate(cdp, tab, "document.readyState", COMMAND_TIMEOUT)
            .await
            .map_err(broken)?;
        if ready.as_str() == Some("complete") {
            return Ok(());
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(PageError::Unreachable(format!(
                "{url} did not finish loading"
            )));
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

/// A navigation whose answer is the document it lands on.
///
/// **The status and the address are the ones the browser saw**, not assumed: a
/// 429 on the page a write reads its tokens from, or a redirect to the login or
/// challenge page, has to reach the client as what it is, not as a page with no
/// tokens in it.
pub(super) async fn navigate_and_read(
    cdp: &Cdp,
    listened: &listen::Shared,
    state: &mut TabState,
    url: &str,
) -> Result<PageResponse, PageError> {
    navigate(cdp, &state.tab, url).await?;
    let world = isolated_world(cdp, listened, state).await?;
    let page = evaluate_in(
        cdp,
        &state.tab,
        Some(world),
        &format!(
            "(() => {{ const n = performance.getEntriesByType('navigation')[0] || {{}}; \
             const body = document.documentElement.outerHTML; {WIRE_LENGTH} \
             const tooLarge = wire(body) > {PAGE_WIRE_CAP}; \
             return {{ url: location.href, status: n.responseStatus || 0, \
             hops: n.redirectCount || 0, body: tooLarge ? '' : body, tooLarge }}; }})()"
        ),
        COMMAND_TIMEOUT,
    )
    .await
    .map_err(broken)?;
    let landed = page
        .get("url")
        .and_then(Value::as_str)
        .unwrap_or(url)
        .to_string();
    state.origin = origin_of(&landed).map_err(broken)?;
    let status = page
        .get("status")
        .and_then(Value::as_u64)
        .and_then(|s| u16::try_from(s).ok())
        .filter(|s| *s != 0)
        .unwrap_or(200);
    let hops = page
        .get("hops")
        .and_then(Value::as_u64)
        .and_then(|h| u32::try_from(h).ok())
        .unwrap_or(0);
    Ok(PageResponse {
        status,
        headers: Vec::new(),
        body: page
            .get("body")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        redirected: hops > 0 || !same_document(url, &landed),
        hops,
        url: landed,
        too_large: page
            .get("tooLarge")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        // A document is a page, not an answer of the API: not timed.
        waited_ms: None,
    })
}

/// How many bytes a string takes as a protocol message: six for every
/// character outside printable ASCII, which the browser writes as `\uXXXX`,
/// two for a quote or a backslash, one for the rest. Declared into the
/// scripts that hand a body back, so the cap is measured in what it protects.
const WIRE_LENGTH: &str = "const wire = (t) => { let n = t.length; \
    for (let i = 0; i < t.length; i++) { const c = t.charCodeAt(i); \
    if (c < 0x20 || c > 0x7e) n += 5; else if (c === 34 || c === 92) n += 1; } \
    return n; };";

/// Whether two addresses name the same document: the fragment aside, which a
/// page is free to change without anything having been requested.
fn same_document(asked: &str, landed: &str) -> bool {
    let strip = |u: &str| {
        url::Url::parse(u).ok().map(|mut u| {
            u.set_fragment(None);
            u
        })
    };
    strip(asked) == strip(landed)
}

/// The script that sends one request from the page.
///
/// **It fills in headers, and never adds one.** It hands back which of the two,
/// or `0`, went out, and whether the answer handed out a new one, never the
/// claim itself ([`note_the_claim`]).
///
/// **No redirect is followed, GET or POST.** With `manual` that arrives as an
/// opaque redirect, status 0, and is refused without a second request having
/// been made.
const FETCH: &str = r#"(async (q) => {
  const headers = new Headers(q.headers);
  if (headers.has('X-CSRFToken')) {
    const csrf = document.cookie.match(/(?:^|;\s*)csrftoken=([^;]*)/);
    if (csrf) headers.set('X-CSRFToken', decodeURIComponent(csrf[1]));
    else if (q.method !== 'GET') return { error: 'no CSRF token', kind: 'csrf' };
    else headers.delete('X-CSRFToken');
  }
  let claim = null;
  if (headers.has('X-IG-WWW-Claim')) {
    claim = headers.get('X-IG-WWW-Claim') === '0' ? '0' : 'snob';
    try {
      const kept = sessionStorage.getItem('www-claim-v2');
      if (kept) { headers.set('X-IG-WWW-Claim', kept); claim = 'page'; }
    } catch (e) {}
  }
  const abort = new AbortController();
  const timer = setTimeout(() => abort.abort(), q.timeout_ms);
  try {
    const sent = performance.now();
    const r = await fetch(q.url, {
      method: q.method,
      headers,
      body: q.body === null ? undefined : q.body,
      referrer: q.referrer,
      redirect: 'manual',
      signal: abort.signal,
    });
    const waitedMs = Math.round(performance.now() - sent);
    const fresh = r.headers.get('x-ig-set-www-claim');
    if (fresh) { try { sessionStorage.setItem('www-claim-v2', fresh); } catch (e) {} }
    const list = [];
    r.headers.forEach((value, name) => list.push([name, value]));
    const text = r.type === 'opaqueredirect' ? '' : await r.text();
    const tooLarge = wire(text) > q.cap;
    return {
      status: r.status, headers: list, body: tooLarge ? '' : text,
      url: r.url, redirected: r.redirected, tooLarge, claim, claimSet: !!fresh, waitedMs,
    };
  } catch (e) {
    return { error: String(e), kind: 'network' };
  } finally {
    clearTimeout(timer);
  }
})"#;

/// Writes down, for a request that carried a claim, which claim went out:
/// `page` (the one the page keeps under `www-claim-v2`), `snob` (one this
/// process kept from its own answers, the page keeping none) or `0`; and
/// whether the answer handed out a new one.
fn note_the_claim(answer: &Value) {
    let Some(sent) = answer.get("claim").and_then(Value::as_str) else {
        return;
    };
    let set = answer
        .get("claimSet")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    tracing::debug!(
        sent = %sent,
        set,
        "the claim a read from the tab carried, and whether its answer handed out one"
    );
}

/// Sends `request` from `world`, which [`isolated_world`] made.
pub(super) async fn fetch(
    cdp: &Cdp,
    tab: &str,
    world: i64,
    request: &PageRequest,
) -> Result<PageResponse, PageError> {
    let argument = json!({
        "method": request.method,
        "url": request.url,
        "headers": request.headers,
        "referrer": request.referrer,
        "body": request.body,
        "cap": request.cap.min(PAGE_WIRE_CAP),
        "timeout_ms": request.timeout_ms,
    });
    // Named, so the browser names it as the initiator of the request it sends,
    // and the listener does not read its answer a second time.
    let expression = format!(
        "(() => {{ {WIRE_LENGTH} return {FETCH}({argument}); }})()\n//# sourceURL={}",
        super::listen::OWN_SCRIPT
    );
    let timeout = Duration::from_millis(request.timeout_ms) + Duration::from_secs(10);
    let answer = evaluate_in(cdp, tab, Some(world), &expression, timeout)
        .await
        .map_err(broken)?;
    if let Some(error) = answer.get("error").and_then(Value::as_str) {
        return Err(match answer.get("kind").and_then(Value::as_str) {
            Some("csrf") => PageError::NoCsrfToken,
            Some("network") => PageError::Unreachable(error.to_string()),
            _ => PageError::Browser(format!("the page could not send the request: {error}")),
        });
    }
    note_the_claim(&answer);
    Ok(PageResponse {
        status: answer
            .get("status")
            .and_then(Value::as_u64)
            .and_then(|s| u16::try_from(s).ok())
            .unwrap_or(0),
        headers: answer
            .get("headers")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|pair| {
                let pair = pair.as_array()?;
                Some((
                    pair.first()?.as_str()?.to_ascii_lowercase(),
                    pair.get(1)?.as_str()?.to_string(),
                ))
            })
            .collect(),
        body: answer
            .get("body")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        url: answer
            .get("url")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        redirected: answer
            .get("redirected")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        // `manual` follows none.
        hops: 0,
        too_large: answer
            .get("tooLarge")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        // From the `fetch()` to its headers, which is when it resolves.
        waited_ms: answer
            .get("waitedMs")
            .and_then(Value::as_u64)
            .and_then(|ms| u32::try_from(ms).ok()),
    })
}

/// The script that fetches one file, as the app's own page would, and hands it
/// back as base64.
///
/// **No cookie and no header of its own**: a cross-site `fetch` carries none of
/// the site's cookies, and the browser adds the rest. **No redirect is
/// followed**, for the reason [`FETCH`] gives: it arrives as an opaque redirect,
/// status 0, and the client asks the other way, which follows the CDN's own, hop
/// by hop.
const FETCH_ASSET: &str = r#"(async (q) => {
  const abort = new AbortController();
  const timer = setTimeout(() => abort.abort(), q.timeout_ms);
  try {
    const r = await fetch(q.url, { redirect: 'manual', signal: abort.signal });
    const list = [];
    r.headers.forEach((value, name) => list.push([name, value]));
    const answer = (extra) => Object.assign({
      status: r.status, headers: list, body: '', url: r.url,
      redirected: r.redirected, tooLarge: false,
    }, extra);
    if (r.type === 'opaqueredirect') return answer({});
    const length = Number(r.headers.get('content-length') || 0);
    if (length > q.cap) return answer({ tooLarge: true });
    const bytes = new Uint8Array(await r.arrayBuffer());
    if (bytes.length > q.cap) return answer({ tooLarge: true });
    let binary = '';
    for (let at = 0; at < bytes.length; at += 0x8000) {
      binary += String.fromCharCode.apply(null, bytes.subarray(at, at + 0x8000));
    }
    return answer({ body: btoa(binary) });
  } catch (e) {
    return { error: String(e), kind: 'network' };
  } finally {
    clearTimeout(timer);
  }
})"#;

/// Fetches `url` from `world`, which [`isolated_world`] made, and hands it back
/// as [`FETCH_ASSET`] does: the body base64.
pub(super) async fn fetch_asset(
    cdp: &Cdp,
    tab: &str,
    world: i64,
    url: &str,
    cap: u64,
    timeout_ms: u64,
) -> Result<PageResponse, PageError> {
    let argument = json!({
        "url": url,
        "cap": cap.min(PAGE_WIRE_CAP / 4 * 3),
        "timeout_ms": timeout_ms,
    });
    // Named as the request script is, so the listener does not take it for
    // the app's: the browser names this as the initiator of the fetch.
    let expression = format!(
        "({FETCH_ASSET})({argument})
//# sourceURL={}",
        super::listen::OWN_SCRIPT
    );
    let timeout = Duration::from_millis(timeout_ms) + Duration::from_secs(10);
    let answer = evaluate_in(cdp, tab, Some(world), &expression, timeout)
        .await
        .map_err(broken)?;
    if let Some(error) = answer.get("error").and_then(Value::as_str) {
        return Err(match answer.get("kind").and_then(Value::as_str) {
            Some("network") => PageError::Unreachable(error.to_string()),
            _ => PageError::Browser(format!("the page could not fetch the file: {error}")),
        });
    }
    Ok(PageResponse {
        status: answer
            .get("status")
            .and_then(Value::as_u64)
            .and_then(|s| u16::try_from(s).ok())
            .unwrap_or(0),
        headers: Vec::new(),
        body: answer
            .get("body")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        url: answer
            .get("url")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        redirected: answer
            .get("redirected")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        hops: 0,
        too_large: answer
            .get("tooLarge")
            .and_then(Value::as_bool)
            .unwrap_or(false),
        // The CDN is not Instagram's API, and is not timed.
        waited_ms: None,
    })
}

/// Runs an expression in the tab and hands back its value.
pub(super) async fn evaluate(
    cdp: &Cdp,
    tab: &str,
    expression: &str,
    timeout: Duration,
) -> Result<Value> {
    evaluate_in(cdp, tab, None, expression, timeout).await
}

/// [`evaluate`], in a given world of the tab's document.
pub(super) async fn evaluate_in(
    cdp: &Cdp,
    tab: &str,
    world: Option<i64>,
    expression: &str,
    timeout: Duration,
) -> Result<Value> {
    let mut params = json!({
        "expression": expression,
        "awaitPromise": true,
        "returnByValue": true,
    });
    if let Some(world) = world {
        params["contextId"] = json!(world);
    }
    let result = cdp
        .page_call(tab, "Runtime.evaluate", params, timeout)
        .await?;
    if let Some(details) = result.get("exceptionDetails") {
        let text = details
            .get("exception")
            .and_then(|e| e.get("description"))
            .and_then(Value::as_str)
            .or_else(|| details.get("text").and_then(Value::as_str))
            .unwrap_or("an exception");
        bail!("the page threw: {text}");
    }
    Ok(result
        .get("result")
        .and_then(|r| r.get("value"))
        .cloned()
        .unwrap_or(Value::Null))
}

#[cfg(test)]
thread_local! {
    /// Set by a test: the next `Page.getFrameTree` on this thread fails as
    /// one the browser never answered.
    pub(super) static STALL_FRAME_TREE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Set by a test: claimed on the latch as that stall is met, as a
    /// push-back the listener heard on the page's own traffic just before.
    pub(super) static HEARD_BEFORE_STALL: std::cell::Cell<Option<snob_ig::client::page::PushedBack>> =
        const { std::cell::Cell::new(None) };
}

/// The world the requests are sent from, made once per document.
///
/// `Runtime.evaluate` runs in the page's main world by default, where the
/// site's scripts run too: a `fetch` they have wrapped sees every call snob
/// makes, and the page's resource timing lists each one — both measured.
pub(super) async fn isolated_world(
    cdp: &Cdp,
    listened: &listen::Shared,
    state: &mut TabState,
) -> Result<i64, PageError> {
    #[cfg(not(test))]
    let _ = listened;
    #[cfg(test)]
    if STALL_FRAME_TREE.replace(false) {
        if let Some(cause) = HEARD_BEFORE_STALL.take() {
            listened.latch.claim(cause);
        }
        return Err(PageError::Browser(
            "the browser stopped answering (Page.getFrameTree)".to_string(),
        ));
    }
    let tree = cdp
        .page_call(&state.tab, "Page.getFrameTree", json!({}), COMMAND_TIMEOUT)
        .await
        .map_err(broken)?;
    let frame = tree
        .pointer("/frameTree/frame/id")
        .and_then(Value::as_str)
        .ok_or_else(|| PageError::Browser("the tab has no document".to_string()))?
        .to_string();
    let loader = tree
        .pointer("/frameTree/frame/loaderId")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    state.frame = Some(frame.clone());
    if let Some((made_in, world)) = &state.world
        && *made_in == loader
    {
        return Ok(*world);
    }
    let made = cdp
        .page_call(
            &state.tab,
            "Page.createIsolatedWorld",
            json!({ "frameId": frame, "worldName": "" }),
            COMMAND_TIMEOUT,
        )
        .await
        .map_err(broken)?;
    let world = made
        .get("executionContextId")
        .and_then(Value::as_i64)
        .ok_or_else(|| PageError::Browser("the browser made no world".to_string()))?;
    state.world = Some((loader, world));
    state.page = page_values(cdp, &state.tab, world).await;
    Ok(world)
}

/// How much of a module's definition is handed back: far more than the
/// largest the capture showed, and a bound on what one read carries.
const DEFINITION_REACH: usize = 32 * 1024;

/// The script that hands back, for each marker, the text of the first of
/// the document's inline scripts to contain it, from the marker on; `null`
/// where none does.
const DEFINITIONS: &str = r#"((markers, reach) => markers.map((marker) => {
  for (const script of document.scripts) {
    if (script.src) continue;
    const text = script.textContent;
    const at = text.indexOf(marker);
    if (at >= 0) return text.slice(at, at + reach);
  }
  return null;
}))"#;

/// The values the document in `world` carries, read from the scripts the server
/// wrote into it.
async fn page_values(cdp: &Cdp, tab: &str, world: i64) -> PageValues {
    let markers: Vec<String> = page_values::DEFINED
        .iter()
        .map(|name| page_values::marker(name))
        .collect();
    let expression = format!("{DEFINITIONS}({}, {DEFINITION_REACH})", json!(markers));
    let mut values = match evaluate_in(cdp, tab, Some(world), &expression, COMMAND_TIMEOUT).await {
        Ok(found) => PageValues::from_definitions(|name| {
            let at = page_values::DEFINED.iter().position(|n| *n == name)?;
            found.get(at)?.as_str()
        }),
        Err(e) => {
            tracing::debug!(error = %e, "could not read the page's values");
            PageValues::default()
        }
    };
    let touch = "String(navigator.maxTouchPoints)";
    values.touch_points = evaluate_in(cdp, tab, Some(world), touch, COMMAND_TIMEOUT)
        .await
        .ok()
        .and_then(|points| page_values::touch_points(points.as_str()?).map(str::to_string));
    tracing::debug!(
        viewer = values.viewer.is_some(),
        site = values.site.is_some(),
        lsd = values.lsd.is_some(),
        relay_dtsg = values.relay_dtsg.is_some(),
        session_dtsg = values.session_dtsg.is_some(),
        bloks_version = values.bloks_version.is_some(),
        "read the values of a new document"
    );
    values
}

/// How much of the stories tray's preload is handed back, from its marker:
/// a tray of a few dozen reels, each with its owner and its latest item,
/// with room to spare.
const TRAY_REACH: usize = 512 * 1024;

/// Where the home document's preload of the stories tray starts.
const TRAY_MARKER: &str = r#""xdt_api__v1__feed__reels_tray""#;

/// The path of the tab's document, read from the isolated world: where the
/// tab really is. `None` when it cannot be read.
pub(super) async fn path_of(
    cdp: &Cdp,
    listened: &listen::Shared,
    state: &mut TabState,
) -> Option<String> {
    let world = isolated_world(cdp, listened, state).await.ok()?;
    let path = evaluate_in(
        cdp,
        &state.tab,
        Some(world),
        "location.pathname",
        COMMAND_TIMEOUT,
    )
    .await
    .ok()?;
    path.as_str().map(str::to_string)
}

/// Moves the tab's address to `path` of its own origin with
/// `history.pushState`, from the isolated world, as the app's router moves
/// it between its screens: no document is loaded and nothing is sent.
/// Hands back the path the tab is then at.
pub(super) async fn push_state(
    cdp: &Cdp,
    listened: &listen::Shared,
    state: &mut TabState,
    path: &str,
) -> Result<String, PageError> {
    let world = isolated_world(cdp, listened, state).await?;
    let expression = format!(
        "(() => {{ history.pushState(null, '', {}); return location.pathname; }})()",
        json!(path)
    );
    let at = evaluate_in(cdp, &state.tab, Some(world), &expression, COMMAND_TIMEOUT)
        .await
        .map_err(broken)?;
    at.as_str()
        .map(str::to_string)
        .ok_or_else(|| PageError::Browser("the tab said no address".to_string()))
}

/// The reels the story gallery opens over, of the stories tray the tab's
/// document was served with (`snob_ig::model::web::tray_ids`): `None` on a
/// document that preloads none, which is every one but the home page. Read
/// from the isolated world; nothing is sent.
pub(super) async fn tray(
    cdp: &Cdp,
    listened: &listen::Shared,
    state: &mut TabState,
) -> Result<Option<Vec<String>>, PageError> {
    let world = isolated_world(cdp, listened, state).await?;
    // The one script that reads a document's inline scripts, for one marker.
    let expression = format!("{DEFINITIONS}({}, {TRAY_REACH})[0]", json!([TRAY_MARKER]));
    let found = evaluate_in(cdp, &state.tab, Some(world), &expression, COMMAND_TIMEOUT)
        .await
        .map_err(broken)?;
    Ok(found.as_str().and_then(snob_ig::model::web::tray_ids))
}

/// How much of the home feed's preload is handed back, from its marker: a
/// first page of four posts was 140 to 900 KB as an answer of the app's own
/// query (captures of 2026-11-13 to 2026-12-07), with room to spare.
const FEED_REACH: usize = 2 * 1024 * 1024;

/// What the tab's document preloads of the home page
/// (`snob_ig::model::home`), the stories tray and the feed's first page as
/// asked, the path the tab is at and when its document began loading. Each
/// part is measured as it travels ([`WIRE_LENGTH`]) and one past half of
/// [`PAGE_WIRE_CAP`] is handed back as none, said `too_large`: its reach
/// counts characters, and one outside printable ASCII is six bytes on the
/// pipe. Read from the isolated world; nothing is sent.
pub(super) async fn home(
    cdp: &Cdp,
    listened: &listen::Shared,
    state: &mut TabState,
    tray: bool,
    feed: bool,
) -> Result<snob_ig::web::Home, PageError> {
    use snob_ig::model::home::{FEED_MARKER, TRAY_MARKER};
    let world = isolated_world(cdp, listened, state).await?;
    // The one script that reads a document's inline scripts, once per
    // marker asked, for its own reach.
    let part = |wanted: bool, marker: &str, reach: usize| {
        if wanted {
            format!("{DEFINITIONS}({}, {reach})[0]", json!([marker]))
        } else {
            "null".to_string()
        }
    };
    let expression = format!(
        "(() => {{ {WIRE_LENGTH} \
         const cut = (t) => t == null ? [null, false] : wire(t) > {} ? [null, true] : [t, false]; \
         const tray = cut({}); const feed = cut({}); \
         return {{ path: location.pathname, loaded: Math.floor(performance.timeOrigin), \
         tray: tray[0], feed: feed[0], tooLarge: tray[1] || feed[1] }}; }})()",
        PAGE_WIRE_CAP / 2,
        part(tray, TRAY_MARKER, TRAY_REACH),
        part(feed, FEED_MARKER, FEED_REACH),
    );
    let found = evaluate_in(cdp, &state.tab, Some(world), &expression, COMMAND_TIMEOUT)
        .await
        .map_err(broken)?;
    let text = |key: &str| found.get(key).and_then(|v| v.as_str()).map(str::to_string);
    let too_large = found
        .get("tooLarge")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false);
    if too_large {
        tracing::warn!("a preload of the home page was longer than the tab hands back");
    }
    Ok(snob_ig::web::Home {
        path: text("path").unwrap_or_default(),
        loaded_ms: found.get("loaded").and_then(serde_json::Value::as_u64),
        tray: text("tray"),
        feed: text("feed"),
        too_large,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fragment is not a redirect; a different path or query is.
    #[test]
    fn only_a_different_document_counts_as_a_redirect() {
        let asked = "https://www.instagram.com/someone/";
        assert!(same_document(
            asked,
            "https://www.instagram.com/someone/#top"
        ));
        assert!(!same_document(
            asked,
            "https://www.instagram.com/accounts/login/?next=%2Fsomeone%2F"
        ));
        assert!(!same_document(
            asked,
            "https://www.instagram.com/challenge/"
        ));
    }
}

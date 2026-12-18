//! The scenarios: each is a person doing one thing with the real app,
//! against the fake Instagram, and what they must find. **A scenario reads
//! the window as a screen reader does and acts on controls by name**, so
//! what passes here is what a person without sight, or an agent, can do.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::time::Duration;

use anyhow::{anyhow, bail};
use snob_desktop::control::{Answer, Pointing, Said};
use snob_fake_ig::world::{self, World};

use crate::drive::{Driven, Start, expect, expect_eq, label, node};

/// What every scenario is run with.
pub struct Lab {
    /// The test build of the app.
    pub exe: PathBuf,
    pub world: World,
    /// Where the fake Instagram is served.
    pub instagram: String,
    /// Whether the app's windows stay off the screen.
    pub hidden: bool,
}

impl Lab {
    /// How every app of the run starts unless a suite says more: on the
    /// fake Instagram, its windows shown or not as the run was asked.
    pub fn start(&self) -> Start {
        Start {
            instagram: Some(self.instagram.clone()),
            hidden: self.hidden,
            ..Start::default()
        }
    }
}

/// One scenario's own corner: a data directory nobody else uses, and the
/// app running in it.
pub struct Stage<'a> {
    pub lab: &'a Lab,
    pub root: PathBuf,
    pub app: Option<Driven>,
    /// How the app is started, unless a scenario says otherwise.
    pub start: Start,
    /// Where a picture is kept after every step.
    pub film: Option<PathBuf>,
}

impl Stage<'_> {
    /// Starts the app.
    pub async fn open(&mut self) -> anyhow::Result<&mut Driven> {
        let start = self.start.clone();
        self.open_with(start).await
    }

    pub async fn open_with(&mut self, start: Start) -> anyhow::Result<&mut Driven> {
        self.close().await?;
        let mut driven = Driven::start(&self.lab.exe, &self.root, &start).await?;
        if let Some(folder) = &self.film {
            std::fs::create_dir_all(folder)?;
            let frames = std::fs::read_dir(folder).map(Iterator::count).unwrap_or(0);
            driven.film = Some((folder.clone(), frames));
        }
        Ok(self.app.insert(driven))
    }

    pub fn app(&mut self) -> anyhow::Result<&mut Driven> {
        self.app
            .as_mut()
            .ok_or_else(|| anyhow!("the app is not running"))
    }

    /// Closes the app, when it runs.
    pub async fn close(&mut self) -> anyhow::Result<()> {
        match self.app.take() {
            Some(app) => app.quit().await,
            None => Ok(()),
        }
    }

    /// Signs `pk` in with a pasted session ID, from the start screen to the
    /// home screen.
    pub async fn sign_in(&mut self, pk: u64, tag: &str) -> anyhow::Result<Answer> {
        let app = self.app()?;
        app.until_screen("start").await?;
        app.click("start-paste").await?;
        app.until_screen("paste").await?;
        app.copy(&session_id(pk, tag)).await?;
        app.click("paste-paste").await?;
        app.click("paste-submit").await?;
        app.until_screen("home").await
    }
}

/// A `sessionid` of `pk`, told apart from every other scenario's by `tag`.
pub fn session_id(pk: u64, tag: &str) -> String {
    format!("{pk}%3A{tag}AbCdEfGh%3A20")
}

type Run =
    for<'a, 'b> fn(&'a mut Stage<'b>) -> Pin<Box<dyn Future<Output = anyhow::Result<()>> + 'a>>;

/// A scenario: its name, what it is about, and what runs it.
pub struct Scenario {
    pub name: &'static str,
    /// Which sections of the design it covers.
    pub covers: &'static str,
    pub run: Run,
}

macro_rules! scenario {
    ($name:literal, $covers:literal, $run:ident) => {
        Scenario {
            name: $name,
            covers: $covers,
            run: |stage| Box::pin($run(stage)),
        }
    };
}

/// Every scenario, in the order they run.
pub fn all() -> Vec<Scenario> {
    vec![
        scenario!("first start with nobody signed in", "4", first_start),
        scenario!("sign in with a pasted session ID", "4", paste_signs_in),
        scenario!(
            "a session that is already here goes home",
            "4",
            session_already_here
        ),
        scenario!(
            "an expired session asks its account back",
            "4",
            expired_session
        ),
        scenario!(
            "what is typed wrong is said under the field",
            "4",
            typed_wrong
        ),
        scenario!("an ID Instagram refuses is an error", "4", refused_id),
        scenario!(
            "the account menu and the settings",
            "3 9",
            menu_and_settings
        ),
        scenario!(
            "the frame opens on the sections and closes to add an account",
            "2 3",
            frame_and_sections
        ),
        scenario!(
            "a theme and a language chosen are kept",
            "1 9",
            theme_and_language
        ),
        scenario!("the settings are searched", "9", settings_search),
        scenario!(
            "clearing the cache keeps the session",
            "9 10",
            clearing_the_cache
        ),
        scenario!(
            "deleting history asks first and keeps the session",
            "9 10",
            forgetting_history
        ),
        scenario!(
            "the settings show one section at a time",
            "9",
            one_section_at_a_time
        ),
        scenario!("switching between two accounts", "3", switch_accounts),
        scenario!("signing out asks first", "3", signing_out),
        scenario!("the network goes and comes back", "3 5", offline),
        scenario!("the system sleeps and wakes", "5", sleep_and_wake),
        scenario!(
            "a second start hands over to the first",
            "5",
            second_instance
        ),
        scenario!(
            "the theme and the text size follow the system",
            "1 8",
            follows_the_system
        ),
        scenario!(
            "no secret reaches the log or the report",
            "9 10",
            no_secret_is_written
        ),
        scenario!("the keyboard alone signs in", "8", keyboard_alone),
        scenario!(
            "the automations are introduced once an account",
            "2 3",
            automations_introduced_once
        ),
        scenario!(
            "a profile, its lists and the consent another's asks",
            "3 8",
            profile_and_lists
        ),
        scenario!(
            "the keyboard alone copies a profile's username",
            "3 8",
            username_copied_by_keys
        ),
        scenario!(
            "about this account opens from the options and Escape gives focus back",
            "3 8",
            about_and_back
        ),
        scenario!(
            "the keyboard alone chooses every account of a list and copies them",
            "3 8",
            every_account_copied
        ),
        scenario!(
            "a scan stored opens from its details and its filters choose and narrow a set",
            "3 8",
            results_of_a_pair
        ),
        scenario!(
            "an automation's page says a run is going",
            "2 3",
            a_run_going
        ),
        scenario!(
            "a schedule chosen every month is saved",
            "2 3",
            monthly_schedule_saved
        ),
        scenario!(
            "a scan asks first; a no sends nothing; a yes scans in a job that outlives the page; Home lists it first",
            "D.1 D.2",
            a_scan_in_a_job
        ),
        scenario!(
            "a scan started goes on when the app is closed, and its end is found at the next start",
            "D.1",
            a_scan_outlives_the_app
        ),
        scenario!(
            "a scan of another account asks its consent, then shows who you follow among its followers",
            "D.1 D.2",
            another_account_scanned
        ),
        scenario!(
            "a scan cut short by Instagram says which list and shows no crossing",
            "D.1",
            a_scan_cut_short
        ),
        scenario!(
            "a scan stopped keeps what it read and the next goes on from there",
            "D.1 D.4",
            a_scan_stopped_and_resumed
        ),
        scenario!(
            "watching reels by keys and wheel, pausing when hidden",
            "E.2 E.3 E.5",
            reels_watch_and_pause
        ),
        scenario!(
            "liking reels, reading comments, and copying a link by keys",
            "E.2 E.3 E.4 F",
            reels_like_comments_and_share
        ),
        scenario!(
            "no secret or reel token reaches logs, report, or scratch after leaving",
            "E.6 F",
            reels_privacy_and_scratch
        ),
        scenario!(
            "watching the stories and the highlights of a profile by name and by keys",
            "F",
            stories_and_highlights
        ),
        scenario!(
            "with Incognito as it ships no story shown is told as seen; turned off from the viewer, the next showing is, once",
            "F",
            a_story_seen_once_incognito_is_off
        ),
        scenario!(
            "a profile's posts and reels opened from their tiles, read on and closed by keys",
            "F",
            posts_and_reels
        ),
        scenario!(
            "no secret, post code, file address or cursor of a post reaches the log, the report or the disk",
            "9 10 F",
            no_secret_from_a_post
        ),
        scenario!(
            "the keyboard alone reads the notice, chooses the diagnostic data's level and exports it",
            "8 9",
            telemetry_settings_by_keys
        ),
    ]
}

/// Presses Tab until `id` has focus, and answers with the window then.
async fn tab_to(app: &mut Driven, id: &str) -> anyhow::Result<Answer> {
    for _ in 0..60 {
        let seen = app.press("tab").await?;
        if node(&seen, id).is_ok_and(|found| found.focused == Some(true)) {
            return Ok(seen);
        }
    }
    bail!("Tab never came to {id}")
}

/// Presses Down in an open menu until `id` has focus.
async fn down_to(app: &mut Driven, id: &str) -> anyhow::Result<()> {
    for _ in 0..8 {
        let seen = app.look().await?;
        if node(&seen, id).is_ok_and(|found| found.focused == Some(true)) {
            return Ok(());
        }
        app.press("down").await?;
    }
    bail!("Down never came to {id}")
}

/// `someone` signed in, on its own profile, read.
async fn on_the_own_profile<'a>(
    stage: &'a mut Stage<'_>,
    tag: &str,
) -> anyhow::Result<&'a mut Driven> {
    stage.open().await?;
    stage.sign_in(world::SOMEONE, tag).await?;
    let app = stage.app()?;
    app.click("account").await?;
    app.click("menu-profile").await?;
    app.until("the own profile read", profile_read).await?;
    Ok(app)
}

async fn username_copied_by_keys(stage: &mut Stage<'_>) -> anyhow::Result<()> {
    let app = on_the_own_profile(stage, "username").await?;
    tab_to(app, "profile-username").await?;
    app.press("enter").await?;
    let seen = app
        .until("the username copied", |seen| seen.clipboard.is_some())
        .await?;
    expect_eq(
        seen.clipboard.as_deref(),
        Some("someone"),
        "what was copied",
    )?;
    expect_eq(
        seen.announced.as_str(),
        "Username copied",
        "said to a screen reader",
    )
}

async fn about_and_back(stage: &mut Stage<'_>) -> anyhow::Result<()> {
    let app = on_the_own_profile(stage, "about").await?;
    tab_to(app, "profile-options").await?;
    app.press("enter").await?;
    app.until("the options", |seen| node(seen, "profile-menu").is_ok())
        .await?;
    down_to(app, "profile-about-open").await?;
    app.press("enter").await?;
    let seen = app
        .until("about this account", |seen| {
            node(seen, "profile-about").is_ok()
        })
        .await?;
    expect_eq(
        node(&seen, "profile-about")?.role.as_deref(),
        Some("Dialog"),
        "its role",
    )?;
    expect_eq(
        label(&seen, "profile-about-title")?.as_str(),
        "About this account",
        "its title",
    )?;
    expect_eq(
        node(&seen, "profile-about-close")?.focused,
        Some(true),
        "focus on its button",
    )?;
    // Tab stays inside it.
    let seen = app.press("tab").await?;
    expect_eq(
        node(&seen, "profile-about-close")?.focused,
        Some(true),
        "focus after Tab",
    )?;
    app.press("escape").await?;
    let seen = app
        .until("about this account closed", |seen| {
            node(seen, "profile-about").is_err()
        })
        .await?;
    expect_eq(
        node(&seen, "profile-options")?.focused,
        Some(true),
        "focus back on the options",
    )
}

async fn every_account_copied(stage: &mut Stage<'_>) -> anyhow::Result<()> {
    let app = on_the_own_profile(stage, "choose").await?;
    tab_to(app, "profile-followers").await?;
    app.press("enter").await?;
    app.until("the own followers read", list_read).await?;
    tab_to(app, "people-options").await?;
    app.press("enter").await?;
    app.until("the list's options", |seen| {
        node(seen, "people-menu").is_ok()
    })
    .await?;
    down_to(app, "people-select").await?;
    app.press("enter").await?;
    app.until("rows to choose", |seen| {
        node(seen, "people-selection").is_ok()
    })
    .await?;
    tab_to(app, "people-select-all").await?;
    app.press("enter").await?;
    app.until("every row chosen", |seen| {
        node(seen, "people-select-all").is_ok_and(|all| all.disabled == Some(true))
    })
    .await?;
    tab_to(app, "people-copy").await?;
    app.press("enter").await?;
    let seen = app
        .until("the usernames copied", |seen| seen.clipboard.is_some())
        .await?;
    let copied = seen.clipboard.unwrap_or_default();
    let names: Vec<&str> = copied.lines().collect();
    // `someone` is followed by `user0` to `user24`.
    expect_eq(names.len(), 25, "usernames copied")?;
    for name in ["user0", "user24"] {
        expect(names.contains(&name), || format!("{name} was not copied"))?;
    }
    expect_eq(
        seen.announced.as_str(),
        "25 usernames copied",
        "said to a screen reader",
    )
}

/// The automations section, past its introduction, on its list.
async fn to_the_automations(app: &mut Driven) -> anyhow::Result<Answer> {
    app.click("rail-automations").await?;
    app.until_screen("automations").await?;
    let seen = app
        .until("the introduction or the list", |seen| {
            node(seen, "automations-begin").is_ok() || node(seen, "automation#0").is_ok()
        })
        .await?;
    if node(&seen, "automations-begin").is_ok() {
        app.click("automations-begin").await?;
    }
    app.until("the automations", |seen| node(seen, "automation#0").is_ok())
        .await
}

async fn a_run_going(stage: &mut Stage<'_>) -> anyhow::Result<()> {
    seed_automations(&stage.root)?;
    stage.open().await?;
    stage.sign_in(world::ME, "going").await?;
    let app = stage.app()?;
    to_the_automations(app).await?;
    app.click("automation#0").await?;
    let seen = app
        .until("the history", |seen| {
            node(seen, "automation-run-row#0").is_ok()
        })
        .await?;
    let newest = label(&seen, "automation-run-row#0")?;
    expect(newest.ends_with(". Running"), || {
        format!("the newest run is said as {newest:?}")
    })?;
    let before = label(&seen, "automation-run-row#1")?;
    expect(!before.contains("Running"), || {
        format!("a run that ended is said as {before:?}")
    })
}

async fn monthly_schedule_saved(stage: &mut Stage<'_>) -> anyhow::Result<()> {
    seed_automations(&stage.root)?;
    stage.open().await?;
    stage.sign_in(world::ME, "monthly").await?;
    let app = stage.app()?;
    to_the_automations(app).await?;
    app.click("automation#0").await?;
    app.until("its page", |seen| node(seen, "automation-edit").is_ok())
        .await?;
    app.click("automation-edit").await?;
    app.until("the flow", |seen| node(seen, "node#1").is_ok())
        .await?;
    app.click("node#1").await?;
    app.press("enter").await?;
    app.click("node-menu-configure").await?;
    app.until("the dialog", |seen| node(seen, "step-dialog").is_ok())
        .await?;
    let seen = app.click("schedule-frequency-month").await?;
    expect_eq(
        node(&seen, "schedule-frequency-month")?.checked,
        Some(true),
        "every month chosen",
    )?;
    // The first of the month is chosen already; the fifteenth too, and a
    // time typed where only an example of one is shown.
    app.click("schedule-date#15").await?;
    app.click("schedule-time#0").await?;
    app.type_in("09:00").await?;
    app.click("dialog-save").await?;
    app.until("the dialog closed", |seen| {
        node(seen, "step-dialog").is_err()
    })
    .await?;
    // Kept at once, as every change is.
    let paths = snob_engine::local::paths::AppPaths::rooted_at(&stage.root);
    let since = std::time::Instant::now();
    loop {
        let kept = snob_engine::automation::automations::find(&paths, "00000a01")
            .map_err(|e| anyhow!("the automation was not read back: {e}"))?
            .ok_or_else(|| anyhow!("the automation is gone"))?;
        let when = kept.nodes.iter().find_map(|node| match &node.step {
            snob_core::automation::Step::Schedule { when } => Some(when.clone()),
            _ => None,
        });
        if let Some(when) = when.as_ref().filter(|when| !when.days.is_empty()) {
            expect(when.every.is_none(), || {
                format!("every six hours is still kept: {when:?}")
            })?;
            expect_eq(when.at.clone(), vec!["09:00".to_string()], "the time kept")?;
            return expect_eq(
                when.days.clone(),
                vec!["1".to_string(), "15".to_string()],
                "the days of the month kept",
            );
        }
        expect(since.elapsed() < crate::drive::SOON, || {
            format!("no day of the month was kept: {when:?}")
        })?;
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// Whether a profile's first read has come: its first tab's posts, or why
/// there are none.
pub fn profile_read(seen: &Answer) -> bool {
    seen.screen == "profile"
        && seen.nodes.iter().any(|node| {
            [
                "profile-tile#0",
                "profile-empty",
                "profile-hidden",
                "profile-tab-failed",
            ]
            .contains(&node.id.as_str())
        })
}

/// Whether the list shown was read to its end: it says when it was last
/// scanned, and is no longer being read.
pub fn list_read(seen: &Answer) -> bool {
    seen.screen == "people"
        && seen.nodes.iter().any(|node| {
            node.id == "people-progress"
                && node
                    .label
                    .as_deref()
                    .is_some_and(|said| said.contains("Last scan") && !said.contains("Updating"))
        })
}

/// Whether a scan's results are shown, read from what is stored: they say
/// when the scan was made.
pub fn results_shown(seen: &Answer) -> bool {
    seen.screen == "scan"
        && seen.nodes.iter().any(|node| {
            node.id == "people-progress"
                && node
                    .label
                    .as_deref()
                    .is_some_and(|said| said.contains("Last scan"))
        })
}

/// What opens a scan's details is named with what it does, then with what
/// the scan says of itself.
const SCAN_DETAILS: &str = "The scan's details: its counts and their lists.";

/// Whether a profile's scan says of itself, on the page, something `wanted`
/// takes.
pub fn scan_says(seen: &Answer, wanted: impl Fn(&str) -> bool) -> bool {
    label(seen, "profile-scan-details").is_ok_and(|name| {
        name.strip_prefix(SCAN_DETAILS)
            .is_some_and(|said| wanted(said.trim_start()))
    })
}

/// Whether the scan's details, open, offer what the scan crossed.
pub fn crossings_offered(seen: &Answer) -> bool {
    node(seen, "profile-friends").is_ok_and(|row| row.disabled != Some(true))
}

/// The scan's details, opened from the page's line.
pub async fn open_scan_details(app: &mut Driven) -> anyhow::Result<Answer> {
    app.click("profile-scan-details").await?;
    app.until("the scan's details", |seen| {
        node(seen, "scan-details").is_ok()
    })
    .await
}

/// Both of the own lists read here, a few minutes apart: a pair of one
/// moment, whatever read it, so **the scan's details open its sets, read
/// from what is stored with no list page asked**, and the filters beside
/// the rows choose a set with the keyboard and narrow it.
async fn results_of_a_pair(stage: &mut Stage<'_>) -> anyhow::Result<()> {
    let world = stage.lab.world.clone();
    let app = on_the_own_profile(stage, "results").await?;
    for side in ["profile-followers", "profile-following"] {
        app.click(side).await?;
        app.until("the own list read", list_read).await?;
        app.click("band-back").await?;
        app.until("the own profile read", profile_read).await?;
    }
    // The scan stored is read after the page is: its details open its sets
    // once its crossings show.
    open_scan_details(app).await?;
    app.until("the pair's crossings", crossings_offered).await?;
    let before = world.search_surfaces().len();
    app.click("scan-details-followers").await?;
    let seen = app.until("the scan's followers", results_shown).await?;
    expect_eq(
        label(&seen, "title")?.as_str(),
        "Followers of @someone",
        "the title",
    )?;
    app.click("people-filters").await?;
    let seen = app
        .until("the filters", |seen| {
            node(seen, "people-filters-panel").is_ok()
        })
        .await?;
    expect_eq(
        node(&seen, "people-filters-panel")?.role.as_deref(),
        Some("Complementary"),
        "the filters beside the rows",
    )?;
    expect_eq(
        node(&seen, "people-set#0")?.focused,
        Some(true),
        "focus on the set chosen",
    )?;
    tab_to(app, "people-set#3").await?;
    app.press("enter").await?;
    app.until("the fans", |seen| {
        label(seen, "title").is_ok_and(|title| title == "Your fans")
    })
    .await?;
    tab_to(app, "people-narrow#3").await?;
    app.press("enter").await?;
    app.until("the fans narrowed", |seen| {
        label(seen, "people-progress").is_ok_and(|said| said.contains("shown: Public"))
    })
    .await?;
    app.press("escape").await?;
    let seen = app
        .until("the filters closed", |seen| {
            node(seen, "people-filters-panel").is_err()
        })
        .await?;
    expect_eq(
        node(&seen, "people-filters")?.focused,
        Some(true),
        "focus back on Filters",
    )?;
    expect_eq(
        world.search_surfaces().len(),
        before,
        "list pages asked for the results",
    )
}

/// The account's own profile from its menu, its picture opened, its own
/// list read without a question, and another account's list asked about
/// first: **a no sends nothing**, a yes reads it.
async fn profile_and_lists(stage: &mut Stage<'_>) -> anyhow::Result<()> {
    let world = stage.lab.world.clone();
    stage.open().await?;
    stage.sign_in(world::SOMEONE, "profile").await?;
    let app = stage.app()?;
    app.click("account").await?;
    app.click("menu-profile").await?;
    let seen = app.until("the own profile read", profile_read).await?;
    let title = label(&seen, "title")?;
    expect(title.contains("@someone"), || {
        format!("the page's title is {title:?}")
    })?;
    // The fake Instagram's REST profile, which a build with no browser
    // reads, says nothing of stories: the ring is shown only where the
    // profile query is (`stories_and_highlights` starts the app on it).
    let story = label(&seen, "profile-picture")?.ends_with("with a story");
    let seen = app.click("profile-picture").await?;
    if story {
        expect(
            seen.nodes
                .iter()
                .any(|node| node.id == "profile-open-story"),
            || "a story up offers the story".to_string(),
        )?;
        app.click("profile-open-story").await?;
        let seen = app
            .until("the story viewer", |seen| {
                node(seen, "stories-viewer").is_ok()
            })
            .await?;
        let viewer = node(&seen, "stories-viewer")?;
        expect_eq(viewer.role.as_deref(), Some("Dialog"), "the story viewer")?;
        app.press("escape").await?;
        app.until("the story viewer closed", |seen| {
            node(seen, "stories-viewer").is_err()
        })
        .await?;
    } else {
        let viewer = node(&seen, "photo-viewer")?;
        expect_eq(viewer.role.as_deref(), Some("Dialog"), "the picture large")?;
        app.press("escape").await?;
    }

    app.click("profile-followers").await?;
    let seen = app.until("the own followers read", list_read).await?;
    expect(
        !seen.nodes.iter().any(|node| node.id == "list-question"),
        || "the own list asked a question".to_string(),
    )?;
    expect(
        label(&seen, "person#0")?.starts_with("Open the profile of @"),
        || "a row opens its profile".to_string(),
    )?;

    app.click("person#0").await?;
    app.until("their profile read", profile_read).await?;
    let before = world.search_surfaces().len();
    let seen = app.click("profile-followers").await?;
    let asked = node(&seen, "list-question")?;
    expect_eq(asked.role.as_deref(), Some("AlertDialog"), "the question")?;
    app.press("escape").await?;
    tokio::time::sleep(Duration::from_millis(600)).await;
    let seen = app.look().await?;
    expect_eq(seen.screen.as_str(), "profile", "a no stays on the profile")?;
    expect_eq(
        world.search_surfaces().len(),
        before,
        "followers pages asked after a no",
    )?;

    app.click("profile-followers").await?;
    app.click("list-question-confirm").await?;
    app.until("their followers read", list_read).await?;
    expect(world.search_surfaces().len() > before, || {
        "a yes read nothing".to_string()
    })
}

/// The own profile's Scan: **its question opens once its cost is read,
/// sending nothing**; a no sends nothing; a yes starts the command line's
/// job beside the app, which goes on when the page is left, and once both
/// lists are read its details open the scan's sets.
async fn a_scan_in_a_job(stage: &mut Stage<'_>) -> anyhow::Result<()> {
    let world = stage.lab.world.clone();
    let app = on_the_own_profile(stage, "scan").await?;
    let before = world.search_surfaces().len();
    app.click("profile-scan").await?;
    let seen = app
        .until("the scan's question", |seen| {
            node(seen, "scan-question-confirm").is_ok()
        })
        .await?;
    let asked = node(&seen, "scan-question")?;
    expect_eq(asked.role.as_deref(), Some("AlertDialog"), "the question")?;
    expect_eq(
        node(&seen, "scan-question-cancel")?.focused,
        Some(true),
        "focus on no",
    )?;
    app.press("escape").await?;
    tokio::time::sleep(Duration::from_millis(600)).await;
    let seen = app.look().await?;
    expect(node(&seen, "scan-question").is_err(), || {
        "the question stayed open".to_string()
    })?;
    expect_eq(
        world.search_surfaces().len(),
        before,
        "list pages asked after a no",
    )?;

    app.click("profile-scan").await?;
    app.until("the scan's question", |seen| {
        node(seen, "scan-question-confirm").is_ok()
    })
    .await?;
    app.click("scan-question-confirm").await?;
    // Left at once: the job goes on without the page.
    app.click("rail-home").await?;
    app.until_screen("home").await?;
    app.click("account").await?;
    app.click("menu-profile").await?;
    let seen = app
        .until("the scan done", |seen| {
            profile_read(seen) && scan_says(seen, |said| said.starts_with("Last scan"))
        })
        .await?;
    expect(world.search_surfaces().len() > before, || {
        "the scan read no list".to_string()
    })?;
    expect(node(&seen, "profile-scan-stop").is_err(), || {
        "a scan ended offers its stop".to_string()
    })?;
    open_scan_details(app).await?;
    let seen = app.until("the scan's crossings", crossings_offered).await?;
    expect(
        label(&seen, "profile-scan-said").is_ok_and(|said| said.starts_with("Last scan")),
        || "the details do not say when the lists were read".to_string(),
    )?;
    let read = world.search_surfaces().len();
    app.click("profile-fans").await?;
    app.until("the scan's fans", |seen| {
        results_shown(seen) && label(seen, "title").is_ok_and(|title| title == "Your fans")
    })
    .await?;
    expect_eq(
        world.search_surfaces().len(),
        read,
        "list pages asked for a set",
    )?;
    // Home's summary says it as its last scan, from what is stored.
    app.click("rail-home").await?;
    let seen = app
        .until("the scan on Home", |seen| {
            label(seen, "home-scan#0").is_ok_and(|said| said.contains("Last scan"))
        })
        .await?;
    expect(node(&seen, "home-last-scan").is_ok(), || {
        "the own scan is not Home's last scan".to_string()
    })?;
    expect(
        label(&seen, "home-scan#0").is_ok_and(|said| said.contains("fans")),
        || "the own scan's row says no counts".to_string(),
    )?;
    expect_eq(
        world.search_surfaces().len(),
        read,
        "list pages asked for Home",
    )?;
    let log = app.log();
    // No secret in the scan's job, the app's log or anything else written.
    expect(!log.contains("scanAbCdEfGh"), || {
        "the app's log holds the session ID".to_string()
    })?;
    let leaked = files_holding(
        &stage.root,
        "scanAbCdEfGh",
        &session_id(world::SOMEONE, "scan"),
    );
    expect(leaked.is_empty(), || {
        format!("the session ID is in plain files: {leaked:?}")
    })?;
    // The scan's start and its job, held to the sandbox.
    started_in_the_sandbox(&log, &stage.root, 1, 1)
}

/// A scan's job is the command line's, not the window's: **the app closed
/// once its job has started leaves it going**, and the next start finds
/// what it read. (The harness's own job object, which every process of
/// the run is in so the watch hears its windows, never kills on close: a
/// client job that does is what `ends_with_the_app` tells.)
async fn a_scan_outlives_the_app(stage: &mut Stage<'_>) -> anyhow::Result<()> {
    let world = stage.lab.world.clone();
    let app = on_the_own_profile(stage, "outlives").await?;
    let before = world.search_surfaces().len();
    app.click("profile-scan").await?;
    app.until("the scan's question", |seen| {
        node(seen, "scan-question-confirm").is_ok()
    })
    .await?;
    app.click("scan-question-confirm").await?;
    // Its job answered: going, or already done.
    app.until("the scan's job started", |seen| {
        node(seen, "profile-scan-stop").is_ok()
            || scan_says(seen, |said| said.starts_with("Last scan"))
    })
    .await?;
    stage.close().await?;

    let app = stage.open().await?;
    app.until_screen("home").await?;
    app.click("account").await?;
    app.click("menu-profile").await?;
    let seen = app
        .until("the scan found done at the next start", |seen| {
            profile_read(seen) && scan_says(seen, |said| said.starts_with("Last scan"))
        })
        .await?;
    expect(world.search_surfaces().len() > before, || {
        "the scan read no list".to_string()
    })?;
    expect(node(&seen, "profile-scan-stop").is_err(), || {
        "a scan ended offers its stop".to_string()
    })?;
    open_scan_details(app).await?;
    app.until("the scan's crossings", crossings_offered).await?;
    started_in_the_sandbox(&app.log(), &stage.root, 0, 1)
}

/// Another account's Scan: **its question asks the consent another's lists
/// need before anything of it is sent**, a no sends nothing, and a yes scans
/// it in a job; with the own following stored, its details then say who of
/// it the account in use follows, which opens from what is stored.
async fn another_account_scanned(stage: &mut Stage<'_>) -> anyhow::Result<()> {
    let world = stage.lab.world.clone();
    let app = on_the_own_profile(stage, "theirs").await?;
    app.click("profile-following").await?;
    app.until("the own following read", list_read).await?;
    app.click("person#0").await?;
    app.until("their profile read", profile_read).await?;
    let before = world.search_surfaces().len();
    app.click("profile-scan").await?;
    let seen = app
        .until("their scan's question", |seen| {
            node(seen, "scan-question-confirm").is_ok()
        })
        .await?;
    let asked = node(&seen, "scan-question")?;
    expect(
        asked
            .description
            .as_deref()
            .is_some_and(|said| said.contains("other people's lists")),
        || format!("the question asks no consent: {:?}", asked.description),
    )?;
    app.press("escape").await?;
    tokio::time::sleep(Duration::from_millis(600)).await;
    expect_eq(
        world.search_surfaces().len(),
        before,
        "list pages asked after a no",
    )?;

    app.click("profile-scan").await?;
    app.until("their scan's question", |seen| {
        node(seen, "scan-question-confirm").is_ok()
    })
    .await?;
    app.click("scan-question-confirm").await?;
    app.until("their scan done", |seen| {
        scan_says(seen, |said| said.starts_with("Last scan"))
    })
    .await?;
    expect(world.search_surfaces().len() > before, || {
        "their scan read no list".to_string()
    })?;
    open_scan_details(app).await?;
    app.until("who of yours follow them, counted", |seen| {
        node(seen, "profile-followed-by").is_ok()
    })
    .await?;
    let read = world.search_surfaces().len();
    app.click("profile-followed-by").await?;
    app.until("who of yours follow them", results_shown).await?;
    expect_eq(
        world.search_surfaces().len(),
        read,
        "list pages asked for a set",
    )?;
    started_in_the_sandbox(&app.log(), &stage.root, 1, 1)
}

/// A scan whose following Instagram shows only part of: **the profile says
/// which list and why, and its details offer no crossing**. The world shows it whole
/// again after, whatever the scenario came to.
async fn a_scan_cut_short(stage: &mut Stage<'_>) -> anyhow::Result<()> {
    let world = stage.lab.world.clone();
    world.cap_list(world::SOMEONE, "following");
    let came_to = cut_short(stage).await;
    world.uncap_list(world::SOMEONE, "following");
    came_to
}

async fn cut_short(stage: &mut Stage<'_>) -> anyhow::Result<()> {
    let app = on_the_own_profile(stage, "capped").await?;
    app.click("profile-scan").await?;
    app.until("the scan's question", |seen| {
        node(seen, "scan-question-confirm").is_ok()
    })
    .await?;
    app.click("scan-question-confirm").await?;
    app.until("the scan cut short", |seen| {
        node(seen, "profile-scan-stop").is_err()
            && scan_says(seen, |said| said.contains("only part of the following"))
    })
    .await?;
    let seen = open_scan_details(app).await?;
    expect(
        label(&seen, "profile-scan-said")
            .is_ok_and(|said| said.contains("only part of the following")),
        || "the details do not say which list was cut short".to_string(),
    )?;
    expect(!crossings_offered(&seen), || {
        "a list cut short was crossed".to_string()
    })?;
    started_in_the_sandbox(&app.log(), &stage.root, 1, 1)
}

/// A scan stopped half-way: **what it read is kept and the next scan goes
/// on from there**, asking fewer pages than a whole walk. Each list page
/// answers after a while here, so the stop comes while it reads.
async fn a_scan_stopped_and_resumed(stage: &mut Stage<'_>) -> anyhow::Result<()> {
    let world = stage.lab.world.clone();
    let app = on_the_own_profile(stage, "stopped").await?;
    world.slow_lists(Some(Duration::from_millis(1_500)));
    let came_to = stopped_and_resumed(&world, app).await;
    world.slow_lists(None);
    came_to?;
    started_in_the_sandbox(&app.log(), &stage.root, 2, 2)
}

async fn stopped_and_resumed(world: &World, app: &mut Driven) -> anyhow::Result<()> {
    let before = world.search_surfaces().len();
    app.click("profile-scan").await?;
    app.until("the scan's question", |seen| {
        node(seen, "scan-question-confirm").is_ok()
    })
    .await?;
    app.click("scan-question-confirm").await?;
    app.until("a page of the followers read", |seen| {
        scan_says(seen, |said| said.starts_with("Reading the followers: 12"))
    })
    .await?;
    app.click("profile-scan-stop").await?;
    app.until("the scan stopped", |seen| {
        node(seen, "profile-scan-stop").is_err()
            && scan_says(seen, |said| said.contains("Stopped."))
    })
    .await?;
    let first = world.search_surfaces().len() - before;

    world.slow_lists(None);
    let again = world.search_surfaces().len();
    app.click("profile-scan").await?;
    app.until("the scan's question", |seen| {
        node(seen, "scan-question-confirm").is_ok()
    })
    .await?;
    app.click("scan-question-confirm").await?;
    app.until("the scan done", |seen| {
        scan_says(seen, |said| said.starts_with("Last scan"))
    })
    .await?;
    open_scan_details(app).await?;
    app.until("the scan's crossings", crossings_offered).await?;
    let second = world.search_surfaces().len() - again;
    // The followers are 25 here, three pages of twelve: read whole, the
    // second scan would ask all three.
    expect(first >= 1 && second < 3, || {
        format!("{first} followers page(s) before the stop, then {second}: no resume")
    })
}

async fn first_start(stage: &mut Stage<'_>) -> anyhow::Result<()> {
    let app = stage.open().await?;
    let seen = app.until_screen("start").await?;
    expect_eq(
        label(&seen, "title")?.as_str(),
        "Let's get started.",
        "the title",
    )?;
    expect_eq(
        node(&seen, "title")?.focused,
        Some(true),
        "focus on the title",
    )?;
    expect_eq(
        label(&seen, "start-browser")?.as_str(),
        "Sign in to Instagram",
        "the main button",
    )?;
    expect_eq(
        label(&seen, "start-paste")?.as_str(),
        "Use your session ID (advanced)",
        "the second button",
    )?;
    expect_eq(
        label(&seen, "test-badge")?.as_str(),
        "TEST",
        "the test badge",
    )?;
    expect(node(&seen, "account").is_err(), || {
        "an account is shown with nobody signed in".to_string()
    })
}

async fn paste_signs_in(stage: &mut Stage<'_>) -> anyhow::Result<()> {
    stage.open().await?;
    let app = stage.app()?;
    app.until_screen("start").await?;
    app.click("start-paste").await?;
    let seen = app.until_screen("paste").await?;
    expect_eq(
        node(&seen, "paste-submit")?.disabled,
        Some(true),
        "the button, empty",
    )?;

    app.copy(&session_id(world::ME, "paste")).await?;
    let seen = app.click("paste-paste").await?;
    expect(node(&seen, "paste-submit")?.disabled != Some(true), || {
        "the button stayed off with a session ID pasted".to_string()
    })?;
    app.click("paste-submit").await?;

    let seen = app.until_screen("welcome").await?;
    expect_eq(
        label(&seen, "title")?.as_str(),
        "Welcome, @me.",
        "the welcome",
    )?;
    expect_eq(
        seen.announced.as_str(),
        "Welcome, @me.",
        "said to a screen reader",
    )?;

    let seen = app.until_screen("home").await?;
    expect_eq(
        label(&seen, "account-photo")?.as_str(),
        "Profile picture of @me",
        "the account in the band",
    )?;
    let picture = app.paths.account(world::ME.into()).viewer_picture();
    expect(picture.is_file(), || {
        format!("the picture was not kept at {}", picture.display())
    })
}

async fn session_already_here(stage: &mut Stage<'_>) -> anyhow::Result<()> {
    stage.open().await?;
    stage.sign_in(world::ME, "kept").await?;
    // The next start: no start screen, no question.
    let app = stage.open().await?;
    let seen = app.until_screen("home").await?;
    // Home's title is a greeting of the day, not the section's name.
    let title = label(&seen, "title")?;
    expect(!title.is_empty() && title != "Home", || {
        format!("the title: found {title:?}, a greeting")
    })?;
    expect_eq(
        label(&seen, "account-photo")?.as_str(),
        "Profile picture of @me",
        "the account in the band",
    )
}

async fn expired_session(stage: &mut Stage<'_>) -> anyhow::Result<()> {
    stage.open().await?;
    stage.sign_in(world::ME, "expires").await?;
    stage.close().await?;
    // What the app writes down when it finds a session dead.
    let prefs = stage.root.join("data").join("desktop.json");
    let mut kept: serde_json::Value = match std::fs::read_to_string(&prefs) {
        Ok(text) => serde_json::from_str(&text)?,
        Err(_) => serde_json::json!({}),
    };
    kept["expired"] = serde_json::json!(world::ME);
    std::fs::write(&prefs, serde_json::to_vec(&kept)?)?;

    let app = stage.open().await?;
    let seen = app.until_screen("start").await?;
    expect_eq(
        label(&seen, "expired-photo")?.as_str(),
        "Profile picture of @me",
        "whose session expired",
    )?;

    // Signing in again as it is what clears it.
    stage.sign_in(world::ME, "renewed").await?;
    let app = stage.open().await?;
    app.until_screen("home").await.map(drop)
}

async fn typed_wrong(stage: &mut Stage<'_>) -> anyhow::Result<()> {
    let app = stage.open().await?;
    app.until_screen("start").await?;
    app.click("start-paste").await?;
    app.until_screen("paste").await?;
    app.click("session-id").await?;
    app.type_in("sessionid").await?;
    let hint = "Copy only the value of the sessionid cookie.";
    let seen = app
        .until("the hint under the field", |seen| seen.announced == hint)
        .await?;
    expect_eq(
        node(&seen, "paste-submit")?.disabled,
        Some(true),
        "the button",
    )?;
    app.click("back").await?;
    app.until_screen("start").await.map(drop)
}

async fn refused_id(stage: &mut Stage<'_>) -> anyhow::Result<()> {
    let dead = session_id(world::SOMEONE, "refused");
    stage.lab.world.refuse(&dead);
    let app = stage.open().await?;
    app.until_screen("start").await?;
    app.click("start-paste").await?;
    app.until_screen("paste").await?;
    app.copy(&dead).await?;
    app.click("paste-paste").await?;
    app.click("paste-submit").await?;

    let seen = app.until_screen("failed").await?;
    let why = "That session ID no longer works. Get a new one, or sign in with the browser.";
    expect_eq(label(&seen, "error-why")?.as_str(), why, "the reason")?;
    expect_eq(seen.announced.as_str(), why, "said to a screen reader")?;
    expect_eq(
        node(&seen, "error-details")?.expanded,
        Some(false),
        "the details",
    )?;

    // The code the failure was logged under is in the log.
    app.click("error-details").await?;
    let log = app.log();
    let logged = log.lines().filter(|line| line.contains("\"id\"")).count();
    expect(logged > 0, || {
        "the failure is in no line of the log".to_string()
    })?;

    app.click("back").await?;
    app.until_screen("start").await.map(drop)
}

async fn menu_and_settings(stage: &mut Stage<'_>) -> anyhow::Result<()> {
    stage.open().await?;
    stage.sign_in(world::ME, "menu").await?;
    let app = stage.app()?;
    let seen = app.click("account").await?;
    expect_eq(
        node(&seen, "account-menu")?.role.as_deref(),
        Some("Menu"),
        "the menu's role",
    )?;
    expect_eq(
        label(&seen, "menu-add")?.as_str(),
        "Add account",
        "one account",
    )?;

    app.press("escape").await?;
    let seen = app.look().await?;
    expect(node(&seen, "account-menu").is_err(), || {
        "Escape left the menu open".to_string()
    })?;
    expect_eq(
        node(&seen, "account")?.focused,
        Some(true),
        "focus back on the picture",
    )?;

    app.click("account").await?;
    app.click("menu-settings").await?;
    app.until_settings().await?;
    app.click("settings-search").await?;
    let seen = app.type_in("diagnostic data").await?;
    expect_eq(
        node(&seen, "settings-detailed")?.checked,
        Some(false),
        "the switch",
    )?;
    let seen = app.click("settings-detailed").await?;
    expect_eq(
        node(&seen, "settings-detailed")?.checked,
        Some(true),
        "the switch, on",
    )?;
    app.click("settings-detailed").await?;

    let seen = app.click("settings-diagnostics-folder").await?;
    let logs = snob_engine::platform::log::dir(&app.paths);
    expect_eq(seen.opened.last(), Some(&logs), "the folder opened")?;

    app.click("settings-copy-report").await?;
    let seen = app
        .until("the report on the clipboard", |seen| {
            seen.clipboard.is_some()
        })
        .await?;
    let report = seen.clipboard.unwrap_or_default();
    expect(
        report.starts_with("snob desktop: diagnostic report"),
        || "what was copied is no diagnostic report".to_string(),
    )?;
    expect(!report.contains("@me"), || {
        "the report names the account".to_string()
    })?;
    // Closed, they give focus back to what opened them.
    app.click("settings-close").await?;
    let seen = app
        .until("the settings closed", |seen| !seen.settings)
        .await?;
    expect_eq(seen.screen.as_str(), "home", "the screen under them")?;
    expect_eq(
        node(&seen, "account")?.focused,
        Some(true),
        "focus back on the picture",
    )
}

/// Opens the settings by their keys.
async fn to_the_settings(app: &mut Driven) -> anyhow::Result<Answer> {
    app.press(if cfg!(target_os = "macos") {
        "cmd-,"
    } else {
        "ctrl-,"
    })
    .await?;
    app.until_settings().await
}

async fn frame_and_sections(stage: &mut Stage<'_>) -> anyhow::Result<()> {
    let app = stage.open().await?;
    let seen = app.until_screen("start").await?;
    expect(node(&seen, "rail").is_err(), || {
        "a rail before anybody is signed in".to_string()
    })?;
    stage.sign_in(world::ME, "frame").await?;
    let app = stage.app()?;
    let seen = app
        .until("the frame open", |seen| {
            bounds(seen, "panel").is_ok_and(|(left, _, width, _)| {
                left >= 63.0 && (left + width - seen.window[0]).abs() < 1.0
            })
        })
        .await?;
    expect_eq(
        node(&seen, "rail")?.role.as_deref(),
        Some("Navigation"),
        "the rail's role",
    )?;
    expect_eq(
        label(&seen, "rail-home")?.as_str(),
        "Home",
        "the first section's name",
    )?;

    // By the pointer, then by the keyboard alone.
    expect_eq(
        label(&seen, "rail-reels")?.as_str(),
        "Reels",
        "the second section's name",
    )?;
    app.click("rail-reels").await?;
    let reels = app.until_screen("reels").await?;
    expect_eq(label(&reels, "title")?.as_str(), "Reels", "the reels title")?;
    let mut pressed = 0;
    loop {
        let seen = app.press("tab").await?;
        if node(&seen, "rail-automations")?.focused == Some(true) {
            break;
        }
        pressed += 1;
        if pressed > 24 {
            bail!("Tab never reached the rail");
        }
    }
    app.press("enter").await?;
    app.until_screen("automations").await?;

    // Adding an account closes the frame around the start screen.
    app.click("account").await?;
    app.click("menu-add").await?;
    app.until_screen("start").await?;
    app.until("the rail gone", |seen| node(seen, "rail").is_err())
        .await?;
    app.click("back").await?;
    app.until_screen("home").await?;
    app.until("the rail back", |seen| node(seen, "rail").is_ok())
        .await
        .map(drop)
}

async fn theme_and_language(stage: &mut Stage<'_>) -> anyhow::Result<()> {
    stage.open().await?;
    stage.sign_in(world::ME, "theme").await?;
    let app = stage.app()?;
    let seen = to_the_settings(app).await?;
    expect_eq(seen.dark, false, "the system's light")?;
    expect_eq(
        node(&seen, "theme-system")?.checked,
        Some(true),
        "the system's theme chosen",
    )?;

    let seen = app.click("theme-dark").await?;
    expect_eq(seen.dark, true, "dark once chosen")?;
    app.say(Said::Dark(false)).await?;
    tokio::time::sleep(Duration::from_millis(200)).await;
    let seen = app.look().await?;
    expect_eq(seen.dark, true, "the system's light does not move it")?;

    let seen = app.click("settings-language").await?;
    expect_eq(
        node(&seen, "settings-language")?.expanded,
        Some(true),
        "the languages listed",
    )?;
    app.click("settings-language-option#2").await?;
    let seen = app
        .until("the words in Spanish", |seen| seen.language == "es")
        .await?;
    expect_eq(
        label(&seen, "settings")?.as_str(),
        "Configuraci\u{f3}n",
        "the settings' name in Spanish",
    )?;

    // Kept for the next start, whatever the system says then.
    let app = stage.open().await?;
    let seen = app.until_screen("home").await?;
    expect_eq(seen.dark, true, "dark after a restart")?;
    expect_eq(seen.language.as_str(), "es", "Spanish after a restart")
}

async fn settings_search(stage: &mut Stage<'_>) -> anyhow::Result<()> {
    stage.open().await?;
    stage.sign_in(world::ME, "search").await?;
    let app = stage.app()?;
    to_the_settings(app).await?;
    app.click("settings-search").await?;
    let seen = app.type_in("cach").await?;
    expect(node(&seen, "settings-clear-cache").is_ok(), || {
        "the cache is not found by its name".to_string()
    })?;
    expect(node(&seen, "settings-theme").is_err(), || {
        "the theme is shown for \"cach\"".to_string()
    })?;
    let seen = app.type_in("zzz").await?;
    expect_eq(
        label(&seen, "settings-none")?.as_str(),
        "No setting matches \u{201c}cachzzz\u{201d}",
        "what is said when nothing matches",
    )
}

async fn clearing_the_cache(stage: &mut Stage<'_>) -> anyhow::Result<()> {
    stage.open().await?;
    stage.sign_in(world::ME, "cache").await?;
    let app = stage.app()?;
    let account = app.paths.account(snob_core::Pk::new(world::ME));
    let cache = account.cache_dir();
    expect(cache.exists(), || {
        "the account's picture was kept nowhere".to_string()
    })?;
    to_the_settings(app).await?;
    // Found by its name, so its line is in view whatever the window's size.
    app.click("settings-search").await?;
    app.type_in("cache").await?;
    app.until("what is kept measured", |seen| {
        node(seen, "settings-clear-cache").is_ok_and(|button| button.disabled != Some(true))
    })
    .await?;
    app.click("settings-clear-cache").await?;
    let seen = app
        .until("the cache cleared", |seen| {
            label(seen, "settings-accounts-note").is_ok_and(|note| note.ends_with("freed"))
        })
        .await?;
    expect(
        std::fs::read_dir(&cache).map_or(true, |mut left| left.next().is_none()),
        || "files are left in the cache".to_string(),
    )?;
    expect(seen.settings, || "the settings closed".to_string())?;
    expect(account.dir().exists(), || {
        "the account's directory went with the cache".to_string()
    })?;
    // The session stays: a start goes home.
    let app = stage.open().await?;
    app.until_screen("home").await.map(drop)
}

async fn forgetting_history(stage: &mut Stage<'_>) -> anyhow::Result<()> {
    stage.open().await?;
    stage.sign_in(world::ME, "forget").await?;
    let app = stage.app()?;
    to_the_settings(app).await?;
    app.click("settings-search").await?;
    app.type_in("history").await?;
    app.until("what is kept measured", |seen| {
        node(seen, "storage-account-0-forget").is_ok_and(|button| button.disabled != Some(true))
    })
    .await?;

    // A no deletes nothing.
    app.click("storage-account-0-forget").await?;
    let seen = app
        .until("the question asked", |seen| {
            node(seen, "forget-title").is_ok()
        })
        .await?;
    expect(
        label(&seen, "forget-body")?.contains("cannot be undone"),
        || "the question does not say it cannot be undone".to_string(),
    )?;
    app.press("escape").await?;
    let seen = app
        .until("the question gone", |seen| {
            node(seen, "forget-title").is_err()
        })
        .await?;
    expect(
        !label(&seen, "storage-account-0-note")?.ends_with("freed"),
        || "a no deleted something".to_string(),
    )?;

    app.click("storage-account-0-forget").await?;
    app.until("the question asked again", |seen| {
        node(seen, "forget-title").is_ok()
    })
    .await?;
    app.click("forget-confirm").await?;
    let seen = app
        .until("the history deleted", |seen| {
            label(seen, "storage-account-0-note").is_ok_and(|note| note.ends_with("freed"))
        })
        .await?;
    expect(seen.settings, || "the settings closed".to_string())?;
    // The session stays: a start goes home.
    let app = stage.open().await?;
    app.until_screen("home").await.map(drop)
}

async fn one_section_at_a_time(stage: &mut Stage<'_>) -> anyhow::Result<()> {
    stage.open().await?;
    stage.sign_in(world::ME, "categories").await?;
    let app = stage.app()?;
    app.resize(1100.0, 640.0).await?;
    let seen = to_the_settings(app).await?;
    expect_eq(
        node(&seen, "settings-categories")?.role.as_deref(),
        Some("Navigation"),
        "the categories' role",
    )?;
    expect_eq(
        node(&seen, "settings-category-app")?.selected,
        Some(true),
        "the first category marked at first",
    )?;
    expect(node(&seen, "settings-diagnostics").is_err(), || {
        "another section is shown with the first".to_string()
    })?;
    app.click("settings-category-diagnostics").await?;
    let seen = app
        .until("the diagnostic data marked", |seen| {
            node(seen, "settings-category-diagnostics")
                .is_ok_and(|category| category.selected == Some(true))
        })
        .await?;
    expect(node(&seen, "settings-diagnostics").is_ok(), || {
        "the diagnostic data is not shown".to_string()
    })?;
    expect(node(&seen, "settings-app").is_err(), || {
        "the first section is still shown".to_string()
    })?;
    // Escape closes them over the screen they opened on.
    app.press("escape").await?;
    let seen = app
        .until("the settings closed", |seen| !seen.settings)
        .await?;
    expect_eq(seen.screen.as_str(), "home", "the screen under them")
}

async fn switch_accounts(stage: &mut Stage<'_>) -> anyhow::Result<()> {
    stage.open().await?;
    stage.sign_in(world::ME, "switch").await?;
    let app = stage.app()?;
    app.click("account").await?;
    app.click("menu-add").await?;
    stage.sign_in(world::SOMEONE, "switch").await?;

    let app = stage.app()?;
    let seen = app.look().await?;
    expect_eq(
        label(&seen, "account-photo")?.as_str(),
        "Profile picture of @someone",
        "the account that signed in last",
    )?;
    app.click("account").await?;
    let seen = app.click("menu-switch").await?;
    expect_eq(
        label(&seen, "menu-account#0")?.as_str(),
        "@me",
        "the other account",
    )?;
    app.click("menu-account#0").await?;
    let seen = app
        .until("the other account in use", |seen| {
            label(seen, "account-photo").is_ok_and(|said| said == "Profile picture of @me")
        })
        .await?;
    expect_eq(
        seen.announced.as_str(),
        "Now using @me",
        "said to a screen reader",
    )?;

    // And it is the one in use at the next start.
    let app = stage.open().await?;
    let seen = app.until_screen("home").await?;
    expect_eq(
        label(&seen, "account-photo")?.as_str(),
        "Profile picture of @me",
        "the account in use after a restart",
    )
}

async fn signing_out(stage: &mut Stage<'_>) -> anyhow::Result<()> {
    stage.open().await?;
    stage.sign_in(world::ME, "out").await?;
    let app = stage.app()?;
    app.click("account").await?;
    let seen = app.click("menu-sign-out").await?;
    expect_eq(
        label(&seen, "sign-out")?.as_str(),
        "Sign out of @me?",
        "the question",
    )?;
    expect_eq(
        node(&seen, "sign-out-cancel")?.focused,
        Some(true),
        "focus on no",
    )?;
    app.press("escape").await?;
    let seen = app.look().await?;
    expect_eq(seen.screen.as_str(), "home", "after saying no")?;

    app.click("account").await?;
    app.click("menu-sign-out").await?;
    app.click("sign-out-confirm").await?;
    app.until_screen("start").await?;
    let card = app.paths.account(world::ME.into()).viewer_card();
    expect(!card.exists(), || {
        "the account's card outlived its session".to_string()
    })?;

    let app = stage.open().await?;
    app.until_screen("start").await.map(drop)
}

async fn offline(stage: &mut Stage<'_>) -> anyhow::Result<()> {
    let app = stage.open().await?;
    app.until_screen("start").await?;
    app.say(Said::Online(false)).await?;
    let seen = app
        .until("the band says there is no network", |seen| {
            seen.status.as_deref() == Some("No internet connection")
        })
        .await?;
    expect_eq(
        seen.announced.as_str(),
        "No internet connection",
        "said to a screen reader",
    )?;
    expect_eq(
        node(&seen, "status")?.role.as_deref(),
        Some("Status"),
        "the status's role",
    )?;
    app.say(Said::Online(true)).await?;
    app.until("the band says nothing", |seen| seen.status.is_none())
        .await
        .map(drop)
}

async fn sleep_and_wake(stage: &mut Stage<'_>) -> anyhow::Result<()> {
    stage.open().await?;
    stage.sign_in(world::ME, "sleeps").await?;
    let app = stage.app()?;
    app.say(Said::Sleeping).await?;
    app.say(Said::Woke(2 * 60 * 60)).await?;
    // Back as it was: the same screen, and it still answers.
    let seen = app.click("account").await?;
    expect_eq(
        seen.screen.as_str(),
        "home",
        "the screen after two hours asleep",
    )?;
    expect(node(&seen, "account-menu").is_ok(), || {
        "the app does not answer after waking".to_string()
    })?;
    let log = app.log();
    expect(log.contains("\"slept_secs\":7200"), || {
        "how long it slept is not in the log".to_string()
    })
}

async fn second_instance(stage: &mut Stage<'_>) -> anyhow::Result<()> {
    stage.open().await?;
    let (exe, root, start) = (
        stage.lab.exe.clone(),
        stage.root.clone(),
        stage.start.clone(),
    );
    let mut second = crate::drive::spawn(&exe, &root, &start)?;
    let mut left = None;
    for _ in 0..200 {
        if let Some(status) = second.try_wait()? {
            left = Some(status);
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let Some(status) = left else {
        let _ = second.kill();
        bail!("the second start stayed open");
    };
    expect(status.success(), || {
        format!("the second start left with {status}")
    })?;

    let app = stage.app()?;
    app.until_screen("start").await?;
    let since = std::time::Instant::now();
    while !app.log().contains("brought to the front by a second start") {
        expect(since.elapsed() < Duration::from_secs(10), || {
            "the first start was never told to come to the front".to_string()
        })?;
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    Ok(())
}

async fn follows_the_system(stage: &mut Stage<'_>) -> anyhow::Result<()> {
    let app = stage.open().await?;
    let seen = app.until_screen("start").await?;
    let (_, _, _, height) = bounds(&seen, "start-browser")?;

    app.say(Said::Locale("es-ES".to_string())).await?;
    let seen = app
        .until("the words in Spanish", |seen| {
            label(seen, "title").is_ok_and(|title| title == "Empecemos.") // i18n-allow
        })
        .await?;
    expect_eq(seen.screen.as_str(), "start", "the screen after the change")?;

    app.say(Said::Dark(true)).await?;
    app.say(Said::MoreContrast(true)).await?;
    app.say(Said::TextScale(2.0)).await?;
    let seen = app
        .until("text twice as large", |seen| {
            bounds(seen, "start-browser").is_ok_and(|(_, _, _, now)| now > height * 1.8)
        })
        .await?;
    // Nothing is cut or pushed out of the window at twice the size.
    for id in ["title", "start-browser", "start-paste"] {
        let (left, top, width, tall) = bounds(&seen, id)?;
        expect(
            left >= 0.0 && top >= 0.0 && left + width <= seen.window[0] && tall > 0.0,
            || format!("{id} is cut at twice the text size"),
        )?;
    }
    Ok(())
}

async fn no_secret_is_written(stage: &mut Stage<'_>) -> anyhow::Result<()> {
    let secret = session_id(world::ME, "PrivateTokenZq");
    let dead = session_id(world::SOMEONE, "PrivateTokenZq");
    stage.lab.world.refuse(&dead);

    stage.open().await?;
    let app = stage.app()?;
    app.until_screen("start").await?;
    app.click("start-paste").await?;
    app.until_screen("paste").await?;
    app.copy(&dead).await?;
    app.click("paste-paste").await?;
    // Shown to the eye is still not read out.
    let seen = app.click("paste-reveal").await?;
    for found in &seen.nodes {
        for said in [&found.label, &found.value, &found.description]
            .into_iter()
            .flatten()
        {
            expect(!said.contains("PrivateTokenZq"), || {
                format!("{} tells the session ID", found.id)
            })?;
        }
    }
    app.click("paste-submit").await?;
    app.until_screen("failed").await?;
    app.click("back").await?;
    stage.sign_in(world::ME, "PrivateTokenZq").await?;

    let app = stage.app()?;
    app.click("account").await?;
    app.click("menu-settings").await?;
    app.until_settings().await?;
    app.click("settings-search").await?;
    app.type_in("diagnostic data").await?;
    app.click("settings-detailed").await?;
    app.click("settings-copy-report").await?;
    let seen = app
        .until("the report on the clipboard", |seen| {
            seen.clipboard
                .as_deref()
                .is_some_and(|text| text.starts_with("snob desktop"))
        })
        .await?;
    let report = seen.clipboard.unwrap_or_default();
    let log = app.log();
    expect(log.lines().count() > 10, || {
        "next to nothing was logged".to_string()
    })?;
    for (what, written) in [("the log", &log), ("the diagnostic report", &report)] {
        expect(!written.contains("PrivateTokenZq"), || {
            format!("{what} holds a session ID")
        })?;
    }
    expect(
        !report.contains("@me") && !report.contains("@someone"),
        || "the diagnostic report names an account".to_string(),
    )?;
    // Everything the run wrote, wherever it wrote it.
    let leaked = files_holding(&stage.root, "PrivateTokenZq", &secret);
    expect(leaked.is_empty(), || {
        format!("the session ID is in plain files: {leaked:?}")
    })?;
    // Signing in starts no process here: the scan's scenario is where one
    // is started, and where at least one is required.
    started_in_the_sandbox(&log, &stage.root, 0, 0)?;
    no_secret_or_name_is_recorded(stage).await
}

/// After the secret sign-in, the usage record holds something, and neither
/// the secret nor a name or number of the fake world.
async fn no_secret_or_name_is_recorded(stage: &mut Stage<'_>) -> anyhow::Result<()> {
    stage.close().await?;
    let telemetry = stage.root.join("data").join("telemetry");
    let held: u64 = std::fs::read_dir(&telemetry)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| entry.metadata().ok())
        .map(|meta| meta.len())
        .sum();
    expect(held > 0, || "nothing was recorded".to_string())?;
    let named = recorded_names(&stage.root);
    expect(named.is_empty(), || {
        format!("the usage record names somebody: {named:?}")
    })
}

/// What nothing snob records may hold: the secret pasted, and the names
/// and numbers of the accounts of the fake world.
const NEVER_RECORDED: [&str; 5] = ["PrivateTokenZq", "\"me\"", "someone", "Lena Hart", "9001"];

/// The files of the usage record under `root` that hold one of
/// [`NEVER_RECORDED`], each with what it holds.
fn recorded_names(root: &Path) -> Vec<(PathBuf, &'static str)> {
    let telemetry = root.join("data").join("telemetry");
    NEVER_RECORDED
        .iter()
        .flat_map(|needle| {
            files_holding(&telemetry, needle, "")
                .into_iter()
                .map(move |file| (file, *needle))
        })
        .collect()
}

/// The notice is read and its section of the settings opened, the usage
/// record switched off and on and exported, all by keys, every control
/// named as a screen reader says it; neither the file kept nor the one
/// exported names anybody.
async fn telemetry_settings_by_keys(stage: &mut Stage<'_>) -> anyhow::Result<()> {
    // Nothing said yet: the notice is due.
    std::fs::remove_file(stage.root.join("config").join("telemetry.json"))?;
    stage.open().await?;
    stage.sign_in(world::SOMEONE, "usage").await?;
    let app = stage.app()?;
    let seen = app
        .until("the notice on Home", |seen| {
            node(seen, "notice-title").is_ok()
        })
        .await?;
    expect_eq(
        label(&seen, "notice-title")?.as_str(),
        "What snob records",
        "the notice's heading",
    )?;
    tab_to(app, "notice-settings").await?;
    app.press("enter").await?;
    app.until_settings().await?;
    let seen = app
        .until("the diagnostic data's section", |seen| {
            node(seen, "diagnostics-level-stats").is_ok()
        })
        .await?;
    expect(node(&seen, "settings-telemetry-on").is_err(), || {
        "the app offers a switch that stops recording".to_string()
    })?;
    expect_eq(
        node(&seen, "diagnostics-level-stats")?.checked,
        Some(true),
        "the counts at first",
    )?;
    let setting = stage.root.join("config").join("telemetry.json");
    let noticed = std::fs::read_to_string(&setting)?;
    expect(noticed.contains("\"app\""), || {
        format!("the notice is not kept as read: {noticed}")
    })?;

    let folder = stage.root.join("handed-over");
    std::fs::create_dir_all(&folder)?;
    let app = stage.app()?;
    app.say(Said::ChosenFolder(Some(folder.clone()))).await?;
    tab_to(app, "diagnostics-level-full").await?;
    app.press("enter").await?;
    tab_to(app, "settings-diagnostics-export").await?;
    app.press("enter").await?;
    app.until("the export written", |seen| {
        label(seen, "settings-diagnostics-export-label-note")
            .is_ok_and(|note| note.starts_with("Written to "))
    })
    .await?;
    let exported: Vec<PathBuf> = std::fs::read_dir(&folder)?
        .flatten()
        .map(|entry| entry.path())
        .collect();
    expect_eq(exported.len(), 1, "one file exported")?;
    let text = std::fs::read_to_string(&exported[0])?;
    expect(
        text.contains("\"depth\": \"full\"") || text.contains("\"depth\":\"full\""),
        || "the file is not of the depth chosen".to_string(),
    )?;
    for needle in NEVER_RECORDED {
        expect(!holds(&text, needle), || {
            format!("the file exported holds {needle}")
        })?;
    }
    stage.close().await?;
    let named = recorded_names(&stage.root);
    expect(named.is_empty(), || {
        format!("the usage record names somebody: {named:?}")
    })
}

/// Every process the test app started (the engine logs each in a test
/// build) and every job it left took `--sandbox-root` and this run's root, so
/// none reads or writes the person's own files or keyring. **At least
/// `processes` were started and `jobs` left**, so the check never passes on
/// nothing to look at.
fn started_in_the_sandbox(
    log: &str,
    root: &std::path::Path,
    processes: usize,
    jobs: usize,
) -> anyhow::Result<()> {
    let named = root
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let started: Vec<&str> = log
        .lines()
        .filter(|line| line.contains("started a process"))
        .collect();
    expect(started.len() >= processes, || {
        format!(
            "{} process(es) were logged as started, fewer than the {processes} looked for",
            started.len()
        )
    })?;
    for line in started {
        expect(
            line.contains("--sandbox-root") && line.contains(&named),
            || format!("a process was started outside the sandbox: {line}"),
        )?;
    }
    let records = files_named(root, "job.json");
    expect(records.len() >= jobs, || {
        format!(
            "{} job(s) were left, fewer than the {jobs} looked for",
            records.len()
        )
    })?;
    for record in records {
        let text = std::fs::read_to_string(&record).unwrap_or_default();
        let job: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
        let globals = job["globals"].to_string();
        expect(
            globals.contains("--sandbox-root") && globals.contains(&named),
            || format!("{} runs outside the sandbox: {globals}", record.display()),
        )?;
    }
    Ok(())
}

/// Every file called `name` under `dir`.
fn files_named(dir: &std::path::Path, name: &str) -> Vec<std::path::PathBuf> {
    let mut found = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return found;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            found.extend(files_named(&path, name));
        } else if path.file_name().is_some_and(|file| file == name) {
            found.push(path);
        }
    }
    found
}

async fn keyboard_alone(stage: &mut Stage<'_>) -> anyhow::Result<()> {
    let app = stage.open().await?;
    app.until_screen("start").await?;
    // Tab to the second button, and press it.
    app.press("tab").await?;
    let seen = app.press("tab").await?;
    expect_eq(
        node(&seen, "start-paste")?.focused,
        Some(true),
        "focus after two Tabs",
    )?;
    app.press("enter").await?;
    app.until_screen("paste").await?;

    // The field is the first stop; type the ID and press Enter.
    app.press("tab").await?;
    app.type_in(&session_id(world::ME, "keys")).await?;
    app.until("the button on", |seen| {
        node(seen, "paste-submit").is_ok_and(|button| button.disabled != Some(true))
    })
    .await?;
    app.press("enter").await?;
    app.until_screen("home").await?;

    // The settings by their shortcut, and back.
    app.press(if cfg!(target_os = "macos") {
        "cmd-,"
    } else {
        "ctrl-,"
    })
    .await?;
    app.until_settings().await.map(drop)
}

/// The moment a picture's words are said against (`--fixed-now`): the
/// afternoon of the day the seeded runs ran.
pub const FIXED_NOW: i64 = 1_790_010_000;

/// Two automations and a short history of the first, kept where the app
/// finds them: what a list of them and a page with a history are shown
/// with. **The same on every run**: the moments are fixed. The newest run
/// is still going: its sign of life is this computer's moment, which is
/// what the engine judges a run going against, and is not shown. The one
/// before it keeps what it found as data, said in the app's language; the
/// others only their sentences, as a run kept before that was.
pub fn seed_automations(root: &Path) -> anyhow::Result<()> {
    use snob_core::Epoch;
    use snob_core::automation::{Account, Automation, Read, Step, Webhook};
    use snob_core::watch::schedule::Spec;
    use snob_engine::local::paths::AppPaths;
    use snob_engine::local::secrets::SecretStore;

    let paths = AppPaths::rooted_at(root);
    let every = |text: &str| Spec {
        every: Some(snob_core::duration::parse(text).unwrap_or_default()),
        ..Spec::default()
    };
    let mut daily = Automation::new("00000a01", "Daily followers");
    let trigger = daily.insert(Step::Schedule { when: every("6h") }, (-420, -40));
    let lists = daily.insert(
        Step::Read {
            account: Some(Account::own(None)),
            what: Read::Lists,
            changes: None,
        },
        (-140, -40),
    );
    let changes = daily.insert(
        Step::Filter {
            only: snob_core::automation::Only::Changes,
        },
        (140, -40),
    );
    let hook = daily.insert(
        Step::Webhook(Webhook {
            url: "https://example.com/hook".to_string(),
            ..Webhook::default()
        }),
        (420, -40),
    );
    for (from, to) in [(trigger, lists), (lists, changes), (changes, hook)] {
        daily.connect(from, to).map_err(|why| anyhow!("{why}"))?;
    }
    let mut pictures = Automation::new("00000a02", "Profile pictures");
    let weekly = Spec {
        on: vec!["mon".to_string()],
        at: vec!["09:00".to_string()],
        ..Spec::default()
    };
    pictures.insert(Step::Schedule { when: weekly }, (-345, -40));
    let secrets = SecretStore::new(paths.clone(), true);
    for automation in [&daily, &pictures] {
        snob_engine::automation::automations::save(&paths, &secrets, automation)
            .map_err(|e| anyhow!("an automation was not kept: {e}"))?;
    }
    let runs = [
        (
            1_790_000_000,
            "ok",
            14,
            "Read 120 followers and 98 following.
Two came, one went.",
        ),
        (
            1_789_978_400,
            "rate_limited",
            6,
            "Instagram asked for a pause after the first list.",
        ),
        (
            1_789_956_800,
            "ok",
            14,
            "Read 119 followers and 98 following.
Nothing changed.",
        ),
    ];
    let found = serde_json::to_string(&[seeded_tick()])?;
    for (at, outcome, requests, summary) in runs {
        let id = snob_engine::automation::automations::record_automation_run_for_test(
            &paths,
            "00000a01",
            Epoch::new(at),
        )
        .map_err(|e| anyhow!("a run was not written down: {e}"))?;
        let found = (at == runs[0].0).then_some(found.as_str());
        snob_engine::automation::automations::finish_automation_run_for_test(
            &paths,
            id,
            Epoch::new(at + 95),
            outcome,
            requests,
            summary,
            found,
        )
        .map_err(|e| anyhow!("a run was not finished: {e}"))?;
    }
    let going = snob_engine::automation::automations::record_automation_run_for_test(
        &paths,
        "00000a01",
        Epoch::new(FIXED_NOW - 300),
    )
    .map_err(|e| anyhow!("a run was not written down: {e}"))?;
    snob_engine::automation::automations::beat_automation_run_for_test(
        &paths,
        going,
        snob_core::clock::now(),
    )
    .map_err(|e| anyhow!("a run's sign of life was not written down: {e}"))?;
    Ok(())
}

/// The newest whole capture of `owner`'s `kind`, kept again by `viewer` as
/// a walk read from the browser keeps it: the same rows, in the same order,
/// each with how `viewer` stands with it as the fake's `show_many` answers
/// (`following`, `outgoing_request`). A test build reads lists over REST,
/// where a row says nothing of that, so this is how a picture shows a row's
/// standing: **through the stored list the app is served, never a row of
/// the fake's lists**. The counter has not moved, so the list is served
/// from it.
pub fn stood_as_the_browser_reads(
    root: &Path,
    world: &World,
    viewer: u64,
    owner: u64,
    kind: snob_core::model::ListKind,
) -> anyhow::Result<()> {
    use snob_core::Pk;

    let account = snob_engine::local::paths::AppPaths::rooted_at(root).account(Pk::new(viewer));
    let seen = world.account(viewer);
    snob_engine::actions::history::rewrite_latest_snapshot_for_test(
        &account,
        Pk::new(owner),
        kind,
        |row| {
            let pk = row.pk.get();
            row.you_follow = Some(seen.following.contains(&pk));
            row.you_requested = Some(seen.requested.contains(&pk));
        },
    )
}

/// What the newest seeded run found: two came and one went of 120
/// followers, and the 98 followed did not change.
fn seeded_tick() -> snob_engine::automation::automations::found::Said {
    use snob_engine::automation::automations::found::{ListSaid, Said};
    let list = |basis: &str, total, added: &[&str], removed: &[&str]| ListSaid {
        basis: basis.to_string(),
        total,
        added: added.len(),
        removed: removed.len(),
        added_names: added.iter().map(|name| (*name).to_string()).collect(),
        removed_names: removed.iter().map(|name| (*name).to_string()).collect(),
    };
    Said::Tick {
        account: Some("me".to_string()),
        pk: snob_core::Pk::new(42),
        own: true,
        refused: false,
        nothing_stored: false,
        followers: Some(list(
            "compare",
            120,
            &["new_friend", "late_comer"],
            &["gone_away"],
        )),
        following: Some(list("unchanged", 98, &[], &[])),
        renamed: 0,
        posts: None,
        limited: Vec::new(),
        refused_lists: Vec::new(),
    }
}

/// Pictures the app can draw, for every picture the fake Instagram names:
/// its own are a few bytes that only begin as a JPEG does, which no view
/// can draw. Each name has its own two colors, **the same on every run**.
/// Served on the fake's own server, ahead of its answer (`serve`).
pub struct Pictures;

impl Pictures {
    pub async fn serve(server: &wiremock::MockServer) {
        wiremock::Mock::given(wiremock::matchers::method("GET"))
            .and(wiremock::matchers::path_regex(r"^/media/.*\.jpg$"))
            .respond_with(Self)
            .with_priority(1)
            .mount(server)
            .await;
    }
}

impl wiremock::Respond for Pictures {
    fn respond(&self, request: &wiremock::Request) -> wiremock::ResponseTemplate {
        const COLORS: [[u8; 3]; 6] = [
            [0xf2, 0x9e, 0x4c],
            [0x4c, 0x8b, 0xf2],
            [0x5b, 0xc2, 0x8a],
            [0xb0, 0x6a, 0xe0],
            [0xe8, 0x5d, 0x75],
            [0x3f, 0xb8, 0xc4],
        ];
        let seed = request.url.path().bytes().fold(0usize, |seed, byte| {
            seed.wrapping_mul(31).wrapping_add(usize::from(byte))
        });
        // Two colors that are never the same one, so no picture is flat.
        let first = seed % COLORS.len();
        let (from, to) = (
            COLORS[first],
            COLORS[(first + 1 + seed / COLORS.len() % (COLORS.len() - 1)) % COLORS.len()],
        );
        const SIDE: u32 = 96;
        let picture = image::RgbImage::from_fn(SIDE, SIDE, |x, y| {
            let along = (x + y) as f32 / (2 * SIDE - 2) as f32;
            image::Rgb(std::array::from_fn(|at| {
                (f32::from(from[at]) * (1.0 - along) + f32::from(to[at]) * along) as u8
            }))
        });
        let mut png = std::io::Cursor::new(Vec::new());
        match picture.write_to(&mut png, image::ImageFormat::Png) {
            Ok(()) => {
                wiremock::ResponseTemplate::new(200).set_body_raw(png.into_inner(), "image/png")
            }
            Err(_) => wiremock::ResponseTemplate::new(500),
        }
    }
}

/// Left, top, width and height of `id`.
pub fn bounds(seen: &Answer, id: &str) -> anyhow::Result<(f32, f32, f32, f32)> {
    let [left, top, width, height] = node(seen, id)?.bounds;
    Ok((left, top, width, height))
}

/// The files under `root` that hold `needle`, but for the one the session
/// is kept in, which is what holds `whole` and is where it belongs.
/// Whether `text` holds `needle`, a number only as a whole one: the usage
/// record's own counts, times and dates hold every run of four digits
/// sooner or later, and a pk among them is a number of its own.
fn holds(text: &str, needle: &str) -> bool {
    if !needle.bytes().all(|byte| byte.is_ascii_digit()) {
        return text.contains(needle);
    }
    text.match_indices(needle).any(|(at, _)| {
        let digit_before = text[..at]
            .bytes()
            .next_back()
            .is_some_and(|b| b.is_ascii_digit());
        let digit_after = text[at + needle.len()..]
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_digit());
        !digit_before && !digit_after
    })
}

fn files_holding(root: &Path, needle: &str, whole: &str) -> Vec<PathBuf> {
    let mut holding = Vec::new();
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                folders.push(path);
                continue;
            }
            let Ok(bytes) = std::fs::read(&path) else {
                continue;
            };
            let text = String::from_utf8_lossy(&bytes);
            let is_the_session = path.file_name().is_some_and(|name| name == "session.json");
            if holds(&text, needle) && !(is_the_session && text.contains(whole)) {
                holding.push(path);
            }
        }
    }
    holding
}

/// The middle of `id` across the window.
fn middle_of(seen: &Answer, id: &str) -> anyhow::Result<f32> {
    let (left, _, width, _) = bounds(seen, id)?;
    Ok(left + width / 2.0)
}

async fn automations_introduced_once(stage: &mut Stage<'_>) -> anyhow::Result<()> {
    stage.open().await?;
    stage.sign_in(world::ME, "automations").await?;
    let app = stage.app()?;
    app.click("rail-automations").await?;
    app.until_screen("automations").await?;
    let seen = app
        .until("the introduction", |seen| {
            node(seen, "automations-begin").is_ok()
        })
        .await?;
    expect_eq(label(&seen, "title")?.as_str(), "Automations", "the title")?;
    // Under the brand, on the window's middle, not the panel's.
    let (title, brand) = (middle_of(&seen, "title")?, middle_of(&seen, "brand")?);
    expect((title - brand).abs() < 1.0, || {
        format!("the title's middle is at {title}, the brand's at {brand}")
    })?;

    app.click("automations-begin").await?;
    app.until("the list", |seen| node(seen, "automations-create").is_ok())
        .await?;

    // Not again, after a restart.
    let app = stage.open().await?;
    app.until_screen("home").await?;
    app.click("rail-automations").await?;
    app.until_screen("automations").await?;
    let seen = app
        .until("the list", |seen| node(seen, "automations-create").is_ok())
        .await?;
    expect(node(&seen, "automations-begin").is_err(), || {
        "the introduction came back after a restart".to_string()
    })?;

    // The editor: the wheel zooms its canvas, Escape comes back.
    app.click("automations-create").await?;
    let seen = app
        .until("the editor", |seen| node(seen, "editor-canvas").is_ok())
        .await?;
    expect_eq(
        label(&seen, "title")?.as_str(),
        "Edit automation",
        "the editor's title",
    )?;
    let (left, top, width, height) = bounds(&seen, "editor-canvas")?;
    app.point(
        left + width / 2.0,
        top + height / 2.0,
        Pointing::Wheel(-240.0),
    )
    .await?;
    let seen = app
        .until("the canvas zoomed", |seen| {
            label(seen, "editor-zoom-reset").is_ok_and(|said| !said.starts_with("Zoom at 100 "))
        })
        .await?;
    expect(
        label(&seen, "editor-zoom-reset")?.starts_with("Zoom at 1"),
        || "turned up, the wheel did not zoom in".to_string(),
    )?;
    app.press("escape").await?;
    app.until("the list again", |seen| {
        node(seen, "automations-create").is_ok()
    })
    .await
    .map(drop)
}

/// Whether the story viewer shows the card named `name`, its controls there
/// to press.
fn story_shown(seen: &Answer, name: &str) -> bool {
    label(seen, "stories-card").is_ok_and(|card| card == name)
        && node(seen, "stories-play-pause").is_ok()
}

/// **A story of Home's tray shown with Incognito as the app ships is told
/// to nobody**, nor is its play; turned off from the viewer's mask, the next
/// showing marks it seen once, and its ring greys.
async fn a_story_seen_once_incognito_is_off(stage: &mut Stage<'_>) -> anyhow::Result<()> {
    let world = stage.lab.world.clone();
    let start = Start {
        still_reels: true,
        through_the_browser: true,
        ..stage.start.clone()
    };
    stage.open_with(start).await?;
    stage.sign_in(world::SOMEONE, "seen").await?;
    let app = stage.app()?;
    app.until_screen("home").await?;
    app.until("the tray read", |seen| node(seen, "home-story#0").is_ok())
        .await?;
    let seens = world.story_seens().len();
    let plays = world.play_reports().len();

    app.click("home-story#0").await?;
    // Moving less, a story waits for the person: it stays.
    app.until("the story shown, Incognito on", |seen| {
        label(seen, "stories-incognito").is_ok_and(|said| said.starts_with("Incognito:"))
            && node(seen, "stories-waits").is_ok()
    })
    .await?;
    // Long enough for a seen the app had wrongly sent to reach the fake.
    tokio::time::sleep(Duration::from_secs(2)).await;
    expect_eq(
        world.story_seens().len(),
        seens,
        "the seens sent with Incognito on",
    )?;
    expect_eq(
        world.play_reports().len(),
        plays,
        "the plays reported with Incognito on",
    )?;

    app.click("stories-incognito").await?;
    app.until_settings().await?;
    app.click("settings-incognito").await?;
    app.until("Incognito off", |seen| {
        node(seen, "settings-incognito").is_ok_and(|switch| switch.checked == Some(false))
    })
    .await?;
    app.click("settings-close").await?;
    app.until("the settings closed", |seen| !seen.settings)
        .await?;
    if node(&app.look().await?, "stories-viewer").is_ok() {
        app.press("escape").await?;
    }
    app.until("the viewer closed", |seen| {
        node(seen, "stories-viewer").is_err() && node(seen, "stories-leaving").is_err()
    })
    .await?;
    expect_eq(
        world.story_seens().len(),
        seens,
        "the seens sent before a new showing",
    )?;

    app.click("home-story#0").await?;
    app.until("the story shown, Incognito off", |seen| {
        label(seen, "stories-incognito").is_ok_and(|said| said.starts_with("Incognito is off"))
    })
    .await?;
    app.until("the story marked seen", |_| {
        world.story_seens().len() == seens + 1
    })
    .await?;
    tokio::time::sleep(Duration::from_secs(1)).await;
    expect_eq(
        world.story_seens().len(),
        seens + 1,
        "the seens of one showing",
    )?;
    app.press("escape").await?;
    app.until("its ring grey", |seen| {
        label(seen, "home-story#0").is_ok_and(|said| !said.contains("not seen"))
    })
    .await?;
    Ok(())
}

/// The stories of the account in use from its picture's menu and a highlight
/// from its cover, by name and by keys: each item named as it comes, the
/// highlight beside the one shown, the options under their button, focus
/// back where the viewer was opened from, and stories going on by
/// themselves until the viewer closes after the last.
async fn stories_and_highlights(stage: &mut Stage<'_>) -> anyhow::Result<()> {
    let start = Start {
        reduce_motion: false,
        still_reels: true,
        through_the_browser: true,
        ..stage.start.clone()
    };
    stage.open_with(start).await?;
    stage.sign_in(world::SOMEONE, "stories").await?;
    let app = stage.app()?;
    app.click("account").await?;
    app.click("menu-profile").await?;
    app.until("the own profile read", profile_read).await?;
    app.until("the story's ring", |seen| {
        label(seen, "profile-picture").is_ok_and(|picture| picture.ends_with("with a story"))
    })
    .await?;

    app.click("profile-picture").await?;
    app.click("profile-open-story").await?;
    let seen = app
        .until("the viewer over the profile", |seen| {
            node(seen, "stories-play-pause").is_ok()
        })
        .await?;
    let viewer = node(&seen, "stories-viewer")?;
    expect_eq(viewer.role.as_deref(), Some("Dialog"), "the story viewer")?;
    // Held at once, so that no wait of what follows moves a story.
    app.click("stories-play-pause").await?;
    app.until("the story held", |seen| {
        label(seen, "stories-play-pause").is_ok_and(|control| control == "Play")
    })
    .await?;
    app.press("left").await?;
    let seen = app
        .until("the first story", |seen| story_shown(seen, "Story 1 of 2"))
        .await?;
    expect(node(&seen, "stories-previous").is_err(), || {
        "the first story offers one before it".to_string()
    })?;
    expect(
        label(&seen, "stories-account")?.contains("@someone"),
        || "the viewer does not say whose stories these are".to_string(),
    )?;

    app.press("right").await?;
    let seen = app
        .until("the second story", |seen| story_shown(seen, "Story 2 of 2"))
        .await?;
    expect_eq(
        label(&seen, "stories-previous")?,
        "Previous story".to_string(),
        "the way back",
    )?;
    expect_eq(
        node(&seen, "stories-advance")?.checked,
        Some(true),
        "stories go on by themselves unless told",
    )?;

    app.click("stories-options").await?;
    let seen = app
        .until("the story's options", |seen| {
            node(seen, "stories-menu").is_ok()
        })
        .await?;
    expect_eq(
        node(&seen, "stories-menu")?.role.as_deref(),
        Some("Menu"),
        "the options",
    )?;
    for row in [
        "stories-save",
        "stories-save-to",
        "stories-save-all",
        "stories-copy-link",
        "stories-open-browser",
    ] {
        expect_eq(
            node(&seen, row)?.role.as_deref(),
            Some("MenuItem"),
            &format!("the row {row}"),
        )?;
    }
    expect(
        label(&seen, "stories-open-browser")?.contains("counts it as seen"),
        || "opening on Instagram does not say what Instagram counts".to_string(),
    )?;
    app.click("stories-copy-link").await?;
    app.until("the link copied", |seen| {
        seen.announced.contains("Link copied") && node(seen, "stories-menu").is_err()
    })
    .await?;

    app.press("escape").await?;
    app.until("the viewer closed, focus back on the picture", |seen| {
        node(seen, "stories-viewer").is_err()
            && node(seen, "profile-picture").is_ok_and(|picture| picture.focused == Some(true))
    })
    .await?;

    app.click("profile-highlight#0").await?;
    app.until("the first highlight", |seen| {
        story_shown(seen, "Trips, story 1 of 2")
    })
    .await?;
    app.click("stories-play-pause").await?;
    let seen = app
        .until("the highlight held", |seen| {
            label(seen, "stories-play-pause").is_ok_and(|control| control == "Play")
                && node(seen, "stories-beside#1").is_ok()
        })
        .await?;
    let beside = label(&seen, "stories-beside#1")?;
    expect(beside.starts_with("Highlight: Food"), || {
        format!("the highlight beside is named {beside:?}")
    })?;
    app.click("stories-options").await?;
    let seen = app
        .until("the highlight's options", |seen| {
            node(seen, "stories-menu").is_ok()
        })
        .await?;
    expect_eq(
        label(&seen, "stories-save-all")?,
        "Save this highlight to Downloads".to_string(),
        "what saves the highlight whole",
    )?;
    expect_eq(
        node(&seen, "stories-save-tray")?.role.as_deref(),
        Some("MenuItem"),
        "what saves every highlight",
    )?;
    app.press("escape").await?;
    app.until("the options closed, the highlight still there", |seen| {
        node(seen, "stories-menu").is_err() && node(seen, "stories-viewer").is_ok()
    })
    .await?;
    app.press("down").await?;
    let seen = app
        .until("the second highlight", |seen| {
            story_shown(seen, "Food, story 1 of 1") && node(seen, "stories-beside#0").is_ok()
        })
        .await?;
    let beside = label(&seen, "stories-beside#0")?;
    expect(beside.starts_with("Highlight: Trips"), || {
        format!("the highlight before is named {beside:?}")
    })?;
    app.click("stories-close").await?;
    app.until("the highlights closed", |seen| {
        node(seen, "stories-viewer").is_err()
    })
    .await?;

    // Left alone, each photo stays its five seconds and the viewer closes
    // after the last: well within what a wait lasts.
    app.click("profile-picture").await?;
    app.click("profile-open-story").await?;
    app.until("the stories again", |seen| {
        node(seen, "stories-play-pause").is_ok()
    })
    .await?;
    app.until("the viewer closing after the last story", |seen| {
        node(seen, "stories-viewer").is_err()
    })
    .await
    .map(drop)
}

/// How many posts the reels tab of `someone` holds.
const REELS_OF_SOMEONE: u64 = 6;

/// What the posts the viewer opens say of themselves beyond what every post
/// of the fake says: where the carousel of `someone` was taken, too long a
/// place to share a line with its date, what its pictures show, its
/// video's length and sound, and the people it names and tags; and its
/// reels tab, its second reel's length, sound and comments.
pub fn posts_shown(world: &World) {
    world.person(world::SOMEONE, |someone| {
        someone.tab_posts = REELS_OF_SOMEONE;
    });
    world.post_shows(
        world::post_pk(world::SOMEONE, 0),
        world::PostShows {
            location: Some("Miradouro de Santa Luzia, Alfama, Lisbon, Portugal".into()),
            alt: Some("A narrow street of tiled houses in the evening light".into()),
            seconds: Some(14.0),
            sound: Some(true),
            people: true,
            ..world::PostShows::default()
        },
    );
    if let Some(reel) = world::tab_post_pk(world::SOMEONE, "reels", 1) {
        world.post_shows(
            reel,
            world::PostShows {
                seconds: Some(22.0),
                sound: Some(true),
                comments: Some(4),
                ..world::PostShows::default()
            },
        );
    }
}

/// Whether the post viewer shows a post read, its first comment in.
fn post_read(seen: &Answer) -> bool {
    node(seen, "post-owner").is_ok()
        && node(seen, "post-comment#0").is_ok()
        && node(seen, "post-loading").is_err()
}

/// The scratch files of the post viewer under `root`: what it fetched of
/// the item shown.
fn post_scratch(root: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(root.join("stories"))
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("posts-"))
        })
        .flat_map(|visit| {
            std::fs::read_dir(visit)
                .into_iter()
                .flatten()
                .flatten()
                .map(|entry| entry.path())
        })
        .collect()
}

/// The posts of `someone` from its own profile: under the pointer a tile
/// shows its counts and sends nothing; pressed, the carousel opens with its
/// first page of comments, steps both ways and stops at its ends, reads on
/// as the panel nears its end and opens a thread on a press; Escape gives
/// focus back to the tile. A reel of the Reels tab played there reports no
/// play and marks nothing as seen, and closing removes what was fetched.
async fn posts_and_reels(stage: &mut Stage<'_>) -> anyhow::Result<()> {
    let start = Start {
        reduce_motion: false,
        still_reels: true,
        through_the_browser: true,
        ..stage.start.clone()
    };
    let world = stage.lab.world.clone();
    let root = stage.root.clone();
    stage.open_with(start).await?;
    stage.sign_in(world::SOMEONE, "posts").await?;
    let app = stage.app()?;
    app.click("account").await?;
    app.click("menu-profile").await?;
    let seen = app
        .until("the own posts", |seen| node(seen, "profile-tile#0").is_ok())
        .await?;
    posts_shown(&world);

    // Under the pointer, the counts the page holds, and nothing asked.
    let reads = world.post_reads().len();
    let (left, top, width, height) = bounds(&seen, "profile-tile#0")?;
    app.point(left + width / 2.0, top + height / 2.0, Pointing::Move)
        .await?;
    let since = std::time::Instant::now();
    loop {
        // Drawn again: they fade in, and a hidden window may draw no frame
        // by itself.
        let seen = app.draw().await?;
        if node(&seen, "profile-tile-likes#0").is_ok() && node(&seen, "profile-tile-blur#0").is_ok()
        {
            break;
        }
        expect(since.elapsed() < crate::drive::SOON, || {
            "the tile under the pointer never showed its counts".to_string()
        })?;
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    expect_eq(world.post_reads().len(), reads, "reads of a post on hover")?;

    app.click("profile-tile#0").await?;
    let seen = app.until("the post read", post_read).await?;
    let viewer = node(&seen, "post-viewer")?;
    expect_eq(viewer.role.as_deref(), Some("Dialog"), "the viewer")?;
    expect_eq(
        label(&seen, "post-viewer")?.as_str(),
        "Post by @someone",
        "the viewer's name",
    )?;
    let opened = world.post_reads()[reads..].to_vec();
    expect(
        opened.len() == 2 && opened[0].ends_with("/comments/") && opened[1].ends_with("/info/"),
        || format!("an open reads its comments, then its info: {opened:?}"),
    )?;
    expect(
        label(&seen, "post-media")?.starts_with("Photo, 1 of 2"),
        || "the carousel opens on its first item".to_string(),
    )?;
    expect(node(&seen, "post-previous").is_err(), || {
        "the first item offers one before it".to_string()
    })?;

    app.press("right").await?;
    let seen = app
        .until("its second item", |seen| {
            label(seen, "post-media").is_ok_and(|said| said.starts_with("Video, 2 of 2"))
        })
        .await?;
    expect(node(&seen, "post-next").is_err(), || {
        "the last item offers one after it".to_string()
    })?;
    app.press("left").await?;
    app.until("its first item again", |seen| {
        label(seen, "post-media").is_ok_and(|said| said.starts_with("Photo, 1 of 2"))
    })
    .await?;

    // Read on once as the end nears, and no further than the last.
    let reads = world.post_reads().len();
    let seen = app.look().await?;
    let (left, top, width, height) = bounds(&seen, "post-panel-scroll")?;
    let (x, y) = (left + width / 2.0, top + height / 2.0);
    let last = format!("post-comment#{}", world::COMMENTS - 1);
    let since = std::time::Instant::now();
    loop {
        let seen = app.point(x, y, Pointing::Wheel(100_000.0)).await?;
        if node(&seen, &last).is_ok() {
            break;
        }
        expect(since.elapsed() < crate::drive::SOON, || {
            "the comments were never read to the last".to_string()
        })?;
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    app.point(x, y, Pointing::Wheel(100_000.0)).await?;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let more = world.post_reads()[reads..].to_vec();
    expect(more.len() == 1 && more[0].ends_with("/comments/"), || {
        format!("one page more and no other: {more:?}")
    })?;

    // A thread on a press, the first comment's, back at the top.
    app.point(x, y, Pointing::Wheel(-100_000.0)).await?;
    let reads = world.post_reads().len();
    app.click("post-replies#0").await?;
    app.until("the replies", |seen| node(seen, "post-reply#2").is_ok())
        .await?;
    let thread = world.post_reads()[reads..].to_vec();
    expect(
        thread.len() == 1 && thread[0].ends_with("/child_comments/"),
        || format!("a thread is one read: {thread:?}"),
    )?;

    app.press("escape").await?;
    app.until("the post closed, focus back on its tile", |seen| {
        node(seen, "post-viewer").is_err()
            && node(seen, "profile-tile#0").is_ok_and(|tile| tile.focused == Some(true))
    })
    .await?;
    expect(post_scratch(&root).is_empty(), || {
        format!(
            "scratch files left after closing: {:?}",
            post_scratch(&root)
        )
    })?;

    // A reel of the tab, played: no play reported, nothing marked as seen.
    let app = stage.app()?;
    app.click("profile-tab#1").await?;
    app.until("the reels", |seen| {
        label(seen, "profile-tile#1").is_ok_and(|said| said.starts_with("Reel"))
    })
    .await?;
    let (reports, feed) = (world.play_reports().len(), world.clips_calls().len());
    app.click("profile-tile#1").await?;
    let seen = app
        .until("the reel playing", |seen| {
            post_read(seen) && label(seen, "post-play-pause").is_ok_and(|said| said == "Pause")
        })
        .await?;
    expect_eq(
        label(&seen, "post-viewer")?.as_str(),
        "Reel by @someone",
        "the viewer's name",
    )?;
    tokio::time::sleep(Duration::from_millis(1500)).await;
    expect_eq(world.play_reports().len(), reports, "plays reported")?;
    expect_eq(
        world.clips_calls().len(),
        feed,
        "reels feed calls (where reels are marked seen)",
    )?;
    let app = stage.app()?;
    app.press("escape").await?;
    app.until("the reel closed, focus back on its tile", |seen| {
        node(seen, "post-viewer").is_err()
            && node(seen, "profile-tile#1").is_ok_and(|tile| tile.focused == Some(true))
    })
    .await?;
    expect(post_scratch(&root).is_empty(), || {
        format!(
            "scratch files left after closing: {:?}",
            post_scratch(&root)
        )
    })
}

/// A post opened, its comments read on and a thread opened: neither the log
/// nor the diagnostic report holds the session, the post's code, the
/// addresses of its files or a cursor, the report names no account, the
/// usage record names nobody, and signing out leaves no scratch file.
async fn no_secret_from_a_post(stage: &mut Stage<'_>) -> anyhow::Result<()> {
    let start = Start {
        still_reels: true,
        through_the_browser: true,
        ..stage.start.clone()
    };
    let world = stage.lab.world.clone();
    let root = stage.root.clone();
    posts_shown(&world);
    stage.open_with(start).await?;
    stage.sign_in(world::SOMEONE, "PostSecretZq").await?;
    let app = stage.app()?;
    app.click("account").await?;
    app.click("menu-profile").await?;
    app.until("the own posts", |seen| node(seen, "profile-tile#0").is_ok())
        .await?;
    app.click("profile-tile#0").await?;
    app.until("the post read", post_read).await?;
    app.press("right").await?;
    app.until("its video", |seen| label(seen, "post-play-pause").is_ok())
        .await?;
    let seen = app.look().await?;
    let (left, top, width, height) = bounds(&seen, "post-panel-scroll")?;
    let last = format!("post-comment#{}", world::COMMENTS - 1);
    let since = std::time::Instant::now();
    loop {
        let seen = app
            .point(
                left + width / 2.0,
                top + height / 2.0,
                Pointing::Wheel(100_000.0),
            )
            .await?;
        if node(&seen, &last).is_ok() {
            break;
        }
        expect(since.elapsed() < crate::drive::SOON, || {
            "the comments were never read to the last".to_string()
        })?;
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    app.point(
        left + width / 2.0,
        top + height / 2.0,
        Pointing::Wheel(-100_000.0),
    )
    .await?;
    app.click("post-replies#0").await?;
    app.until("the replies", |seen| node(seen, "post-reply#2").is_ok())
        .await?;
    expect(!post_scratch(&root).is_empty(), || {
        "nothing fetched while the post is shown".to_string()
    })?;
    app.press("escape").await?;
    app.until("the post closed", |seen| node(seen, "post-viewer").is_err())
        .await?;

    app.click("account").await?;
    app.click("menu-settings").await?;
    app.until_settings().await?;
    app.click("settings-search").await?;
    app.type_in("diagnostic data").await?;
    app.click("settings-detailed").await?;
    app.click("settings-copy-report").await?;
    let seen = app
        .until("the report on the clipboard", |seen| {
            seen.clipboard
                .as_deref()
                .is_some_and(|text| text.starts_with("snob desktop"))
        })
        .await?;
    let report = seen.clipboard.unwrap_or_default();
    let log = app.log();
    let carousel = world::post_pk(world::SOMEONE, 0);
    let never = [
        "PostSecretZq".to_string(),
        world::code_of(carousel),
        format!("/media/{carousel}-"),
        ".mp4".to_string(),
        "cached_comments_cursor".to_string(),
        "bifilter_token".to_string(),
    ];
    for (what, written) in [("the log", &log), ("the diagnostic report", &report)] {
        for needle in &never {
            expect(!written.contains(needle.as_str()), || {
                format!("{what} holds {needle}")
            })?;
        }
    }
    expect(!report.contains("@someone"), || {
        "the diagnostic report names an account".to_string()
    })?;
    // The browser's own cache keeps what it was answered, as any browser's
    // does: what snob writes itself is what is held to this.
    let cursors: Vec<PathBuf> = files_holding(&root, "cached_comments_cursor", "")
        .into_iter()
        .filter(|path| {
            !path
                .components()
                .any(|part| part.as_os_str() == "browser-profile")
        })
        .collect();
    expect(cursors.is_empty(), || {
        format!("a cursor of comments is in plain files: {cursors:?}")
    })?;

    let app = stage.app()?;
    app.press("escape").await?;
    app.until("the settings closed", |seen| !seen.settings)
        .await?;
    app.click("rail-home").await?;
    app.until_screen("home").await?;
    app.click("account").await?;
    app.click("menu-profile").await?;
    app.until("the own posts", |seen| node(seen, "profile-tile#0").is_ok())
        .await?;
    app.click("profile-tile#0").await?;
    app.until("the post read again", post_read).await?;
    app.click("account").await?;
    app.click("menu-sign-out").await?;
    app.click("sign-out-confirm").await?;
    app.until_screen("start").await?;
    expect(post_scratch(&root).is_empty(), || {
        format!(
            "scratch files left after signing out: {:?}",
            post_scratch(&root)
        )
    })?;
    no_secret_or_name_is_recorded(stage).await
}

async fn reels_watch_and_pause(stage: &mut Stage<'_>) -> anyhow::Result<()> {
    use snob_fake_ig::clips::reel_pk;

    let start = Start {
        reduce_motion: false,
        still_reels: true,
        through_the_browser: true,
        ..stage.start.clone()
    };
    stage.open_with(start).await?;
    stage.sign_in(world::ME, "reels-watch").await?;

    let world = stage.lab.world.clone();
    let root = stage.root.clone();
    let hidden = stage.start.hidden;
    let before_calls = world.clips_calls().len();
    let before_reports = world.play_reports().len();

    let app = stage.app()?;
    app.until("rail visible", |seen| {
        node(seen, "rail-reels").is_ok_and(|n| n.visible)
    })
    .await?;
    app.click("rail-reels").await?;
    app.until_screen("reels").await?;
    let seen = app
        .until("first reel playing", |seen| {
            node(seen, "reels-author").is_ok()
                && label(seen, "reels-play-pause").is_ok_and(|l| l == "Pause")
                && world.play_reports().len() > before_reports
        })
        .await?;
    let first_author = label(&seen, "reels-author")?;
    expect_eq(
        node(&seen, "reels-mute")?.checked,
        Some(true),
        "starts muted",
    )?;

    // Advance with j -> reel 1 plays, page 2 fetched with reel 0 marked shown.
    app.press("j").await?;
    let seen = app
        .until("second reel playing", |seen| {
            label(seen, "reels-author").is_ok_and(|a| a != first_author)
                && world.play_reports().len() >= before_reports + 2
        })
        .await?;
    let second_author = label(&seen, "reels-author")?;
    let new_calls = &world.clips_calls()[before_calls..];
    expect(
        new_calls
            .iter()
            .any(|c| !c.first_page && !c.apps && c.shown == vec![reel_pk(0).to_string()]),
        || format!("page 2 did not name reel 0 as shown: {new_calls:?}"),
    )?;

    // Back with k -> reel 0 plays again (fresh play start reported).
    app.press("k").await?;
    app.until("back on first reel", |seen| {
        label(seen, "reels-author").is_ok_and(|a| a == first_author)
            && world.play_reports().len() >= before_reports + 3
    })
    .await?;

    // Space pauses and resumes without sending another play report.
    let count_before_pause = world.play_reports().len();
    app.press("space").await?;
    app.until("reel paused", |seen| {
        label(seen, "reels-play-pause").is_ok_and(|l| l == "Play")
            && node(seen, "reels-paused-glyph").is_ok()
    })
    .await?;
    app.press("space").await?;
    app.until("reel resumed", |seen| {
        label(seen, "reels-play-pause").is_ok_and(|l| l == "Pause")
            && node(seen, "reels-paused-glyph").is_err()
    })
    .await?;
    expect_eq(
        world.play_reports().len(),
        count_before_pause,
        "resume sends no play report",
    )?;

    // m unmutes and holds across reels.
    app.press("m").await?;
    app.until("unmuted", |seen| {
        node(seen, "reels-mute").is_ok_and(|n| n.checked == Some(false))
    })
    .await?;
    app.press("j").await?;
    let seen = app
        .until("second reel unmuted", |seen| {
            label(seen, "reels-author").is_ok_and(|a| a == second_author)
                && world.play_reports().len() > count_before_pause
        })
        .await?;
    expect_eq(
        node(&seen, "reels-mute")?.checked,
        Some(false),
        "mute state holds across reels",
    )?;
    let last_report = world
        .play_reports()
        .last()
        .cloned()
        .ok_or_else(|| anyhow!("expected play report"))?;
    expect(!last_report.muted, || {
        "unmuted play report should say muted=false".into()
    })?;

    // Wheel over viewer moves one reel forward.
    let (left, top, width, height) = bounds(&seen, "reels-viewer")?;
    app.point(
        left + width / 2.0,
        top + height / 2.0,
        Pointing::Wheel(60.0),
    )
    .await?;
    app.until("third reel after wheel", |seen| {
        label(seen, "reels-author").is_ok_and(|a| a != first_author && a != second_author)
    })
    .await?;

    // Leaving front pauses immediately (hidden run on Windows) and never auto-resumes.
    if hidden && cfg!(windows) {
        app.say(Said::Front(false)).await?;
        app.until("paused when window leaves front", |seen| {
            label(seen, "reels-play-pause").is_ok_and(|l| l == "Play")
        })
        .await?;
        app.say(Said::Front(true)).await?;
        tokio::time::sleep(Duration::from_millis(120)).await;
        let seen = app.look().await?;
        expect_eq(
            label(&seen, "reels-play-pause")?.as_str(),
            "Play",
            "regaining front never auto-resumes",
        )?;
    }

    // Leaving Reels clears scratch.
    app.click("rail-home").await?;
    app.until_screen("home").await?;
    let stories = root.join("stories");
    let remaining_reels_scratch: Vec<PathBuf> = std::fs::read_dir(&stories)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("reels-"))
        })
        .collect();
    expect(remaining_reels_scratch.is_empty(), || {
        format!("scratch files left after leaving Reels: {remaining_reels_scratch:?}")
    })
}

async fn reels_privacy_and_scratch(stage: &mut Stage<'_>) -> anyhow::Result<()> {
    let start = Start {
        reduce_motion: false,
        still_reels: true,
        through_the_browser: true,
        ..stage.start.clone()
    };
    stage.open_with(start).await?;
    stage.sign_in(world::ME, "ReelsPrivacyZq").await?;

    let world = stage.lab.world.clone();
    let root = stage.root.clone();
    let before_reports = world.play_reports().len();
    let app = stage.app()?;
    app.until("rail visible", |seen| {
        node(seen, "rail-reels").is_ok_and(|n| n.visible)
    })
    .await?;
    app.click("rail-reels").await?;
    app.until_screen("reels").await?;
    app.until("first reel played", |seen| {
        node(seen, "reels-author").is_ok() && world.play_reports().len() > before_reports
    })
    .await?;

    // Scratch exists while watching, and clears when leaving Reels.
    let reels_scratch = || -> Vec<PathBuf> {
        std::fs::read_dir(root.join("stories"))
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("reels-"))
            })
            .collect()
    };
    expect(!reels_scratch().is_empty(), || {
        "expected fetched reel scratch while watching".to_string()
    })?;

    let report_ids: Vec<String> = world.play_reports()[before_reports..]
        .iter()
        .map(|r| r.si.clone())
        .collect();
    expect(!report_ids.is_empty(), || {
        "expected at least one play report".into()
    })?;

    app.click("rail-home").await?;
    app.until_screen("home").await?;
    expect(reels_scratch().is_empty(), || {
        format!(
            "scratch remained after leaving Reels: {:?}",
            reels_scratch()
        )
    })?;

    // Copy diagnostic report and check log, report, and disk for any leaked play id or video URL.
    app.click("account").await?;
    app.click("menu-settings").await?;
    app.until_settings().await?;
    app.click("settings-search").await?;
    app.type_in("diagnostic data").await?;
    app.click("settings-detailed").await?;
    app.click("settings-copy-report").await?;
    let seen = app
        .until("diagnostic report copied", |seen| {
            seen.clipboard
                .as_deref()
                .is_some_and(|text| text.starts_with("snob desktop"))
        })
        .await?;
    let report = seen.clipboard.unwrap_or_default();
    let log = app.log();
    for (where_name, text) in [("log", &log), ("diagnostic report", &report)] {
        for si in &report_ids {
            expect(!text.contains(si), || {
                format!("{where_name} leaked play id {si}")
            })?;
        }
        expect(!text.contains(".mp4"), || {
            format!("{where_name} leaked a video URL")
        })?;
        expect(!text.contains("logging_info_token"), || {
            format!("{where_name} leaked a tracking token")
        })?;
    }
    let prefs_file = root.join("data").join("desktop.json");
    if let Ok(prefs_text) = std::fs::read_to_string(&prefs_file) {
        for si in &report_ids {
            expect(!prefs_text.contains(si), || {
                format!("desktop.json leaked play id {si}")
            })?;
        }
        expect(!prefs_text.contains(".mp4"), || {
            "desktop.json leaked a video URL".into()
        })?;
    }

    // Re-enter Reels, then sign out -> scratch cleared on sign-out too.
    app.click("settings-close").await?;
    app.until("the settings closed", |seen| !seen.settings)
        .await?;
    app.click("rail-reels").await?;
    app.until_screen("reels").await?;
    app.until("reel shown before sign-out", |seen| {
        node(seen, "reels-author").is_ok()
    })
    .await?;
    app.click("account").await?;
    app.click("menu-sign-out").await?;
    app.click("sign-out-confirm").await?;
    app.until_screen("start").await?;
    expect(reels_scratch().is_empty(), || {
        format!("scratch remained after sign-out: {:?}", reels_scratch())
    })
}

async fn reels_like_comments_and_share(stage: &mut Stage<'_>) -> anyhow::Result<()> {
    use snob_engine::foundations::shortcode::{MediaPk, code_of};
    use snob_fake_ig::clips::reel_pk;

    let start = Start {
        reduce_motion: false,
        still_reels: true,
        through_the_browser: true,
        ..stage.start.clone()
    };
    stage.open_with(start).await?;
    stage.sign_in(world::ME, "ReelsA4Behavior").await?;

    let world = stage.lab.world.clone();
    let likes_before = world.likes().len();
    let app = stage.app()?;
    app.until("rail visible", |seen| {
        node(seen, "rail-reels").is_ok_and(|n| n.visible)
    })
    .await?;
    app.click("rail-reels").await?;
    app.until_screen("reels").await?;
    let seen = app
        .until("first reel playing", |seen| {
            node(seen, "reels-author").is_ok()
                && label(seen, "reels-play-pause").is_ok_and(|l| l == "Pause")
        })
        .await?;
    let first_author = label(&seen, "reels-author")?;

    // Tab to Like and press Space: one like seen by fake world, and no pause.
    tab_to(app, "reels-like").await?;
    app.press("space").await?;
    let seen = app
        .until("first reel liked via Tab+Space", |seen| {
            node(seen, "reels-like").is_ok_and(|n| n.checked == Some(true))
                && world.likes().len() == likes_before + 1
        })
        .await?;
    expect_eq(
        label(&seen, "reels-play-pause")?.as_str(),
        "Pause",
        "Space on focused Like button must not pause playback",
    )?;
    expect(world.is_liked(reel_pk(0)), || {
        "fake world should record reel 0 as liked".into()
    })?;

    // Move to reel 1, press l twice: one like and one unlike recorded.
    app.press("j").await?;
    let seen = app
        .until("second reel shown", |seen| {
            label(seen, "reels-author").is_ok_and(|a| a != first_author)
        })
        .await?;
    let second_author = label(&seen, "reels-author")?;
    let likes_before_twice = world.likes().len();
    app.press("l").await?;
    app.until("second reel liked", |seen| {
        node(seen, "reels-like").is_ok_and(|n| n.checked == Some(true))
            && world.likes().len() == likes_before_twice + 1
    })
    .await?;
    app.press("l").await?;
    app.until("second reel unliked", |seen| {
        node(seen, "reels-like").is_ok_and(|n| n.checked == Some(false))
            && world.likes().len() == likes_before_twice + 2
    })
    .await?;
    let pair = &world.likes()[likes_before_twice..];
    expect_eq(pair.len(), 2, "one like and one unlike recorded")?;
    expect(pair[0].like && !pair[1].like, || {
        format!("expected like then unlike, got {pair:?}")
    })?;

    // Open comments with c, press Down inside comments (scrolls, stays on same reel), Esc closes.
    app.press("c").await?;
    app.until("comments panel opened", |seen| {
        node(seen, "reels-comments-panel").is_ok() && node(seen, "reels-comment#0").is_ok()
    })
    .await?;
    app.press("down").await?;
    let seen = app.look().await?;
    expect_eq(
        label(&seen, "reels-author")?.as_str(),
        second_author.as_str(),
        "Down inside comments must stay on the same reel",
    )?;
    app.press("escape").await?;
    let seen = app
        .until("comments panel closed", |seen| {
            node(seen, "reels-comments-panel").is_err()
        })
        .await?;
    expect_eq(
        node(&seen, "reels-comments")?.focused,
        Some(true),
        "Escape returns focus to Comments button",
    )?;

    // Open share menu with s, Copy link by keyboard -> clean https://www.instagram.com/reel/<code>/.
    app.press("s").await?;
    app.until("share menu opened", |seen| {
        node(seen, "reels-share-menu").is_ok() && node(seen, "reels-copy-link").is_ok()
    })
    .await?;
    down_to(app, "reels-copy-link").await?;
    app.press("enter").await?;
    let expected_url = format!(
        "https://www.instagram.com/reel/{}/",
        code_of(MediaPk::new(reel_pk(1)))
    );
    let seen = app
        .until("reel link copied", |seen| {
            node(seen, "reels-share-menu").is_err()
                && seen.clipboard.as_deref() == Some(expected_url.as_str())
        })
        .await?;
    expect_eq(
        seen.clipboard.as_deref(),
        Some(expected_url.as_str()),
        "clean reel link on clipboard",
    )?;
    expect_eq(
        node(&seen, "reels-share")?.focused,
        Some(true),
        "focus returns to Share button after copying link",
    )
}

#[cfg(test)]
mod tests {
    use super::holds;

    #[test]
    fn a_pk_is_found_as_a_number_and_not_inside_another() {
        assert!(holds(r#"{"pk": 9001}"#, "9001"));
        assert!(holds(r#"["9001"]"#, "9001"));
        assert!(!holds(r#"{"ms": 1790010, "day": 1796169001000}"#, "9001"));
        assert!(holds("the name is someone here", "someone"));
    }
}

//! The desktop app's part in keeping snob up to date: it asks whether a
//! newer version is out when it starts, fetches it when the person goes on,
//! and puts a fetched version in place when it starts again with no other
//! snob running.
//!
//! **The app updates the install it is part of**: the `snob` beside it says
//! how that install is updated ([`how`]) and which edition it is
//! ([`edition`]). Only a copy snob replaces itself, with `--auto apply`, is
//! fetched and applied by the app; any other is said in its band, as a
//! command says it.
//!
//! **A person's press asks GitHub whatever the automatic updates are**
//! ([`look`]), and a newer version is said even where the app does not
//! install it; the day's own [`check`] asks nothing with them off.
//!
//! **Applied before the app claims its one instance** ([`apply_at_start`]):
//! the version started next finds no earlier one holding it.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::store::paths::AppPaths;

use super::how::{self, Applies};
use super::state::{self, Auto, Files};
use super::version::Version;
use super::{apply, edition, github, running};

/// What the app is told of a newer version.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Offer {
    /// None is out, or none is to be said.
    Nothing,
    /// One is out, and the app fetches it and starts again into it.
    Ready,
    /// One is out, and it is put in place another way: the package manager,
    /// a command the person types, or the person.
    Elsewhere,
}

/// How long a start waits for the app it replaces to have ended.
const WAIT_FOR_THE_LAST: Duration = Duration::from_secs(15);

/// What is said of a newer version, given who puts it in place and how far
/// the person lets snob go on its own.
fn offer(applies: Applies, auto: Auto) -> Offer {
    match (applies, auto) {
        (_, Auto::Off) | (Applies::Never, _) => Offer::Nothing,
        (Applies::Itself, Auto::Apply) => Offer::Ready,
        _ => Offer::Elsewhere,
    }
}

/// The `snob` beside the running app, every link followed: the install
/// the app is part of. None for an app with no `snob` beside it.
fn snob_beside_app() -> Option<PathBuf> {
    let app = super::this_exe().ok()?;
    std::fs::canonicalize(app.parent()?.join(apply::EXE)).ok()
}

/// Asks GitHub whether a newer version is out, as the day's check does, and
/// writes down what it said.
pub async fn check(paths: &AppPaths, sandboxed: bool) -> anyhow::Result<Offer> {
    if !super::enabled(sandboxed) {
        return Ok(Offer::Nothing);
    }
    let Some(snob) = snob_beside_app() else {
        return Ok(Offer::Nothing);
    };
    let files = Files::of(paths);
    std::fs::create_dir_all(files.dir())?;
    let auto = state::load(&files).auto;
    if auto == Auto::Off {
        return Ok(Offer::Nothing);
    }
    if asked(&files, &super::origin()).await?.is_none() {
        return Ok(Offer::Nothing);
    }
    Ok(offer(how::detect(&snob, &how::System).applies(), auto))
}

/// Asks GitHub whether a newer version is out because the person pressed
/// for it: asked even with automatic updates off, and said even to a copy
/// the app does not install it in ([`Offer::Elsewhere`]): one with no
/// `snob` beside it, or installed in a way snob does not know.
/// [`Offer::Nothing`] only when GitHub names none newer.
pub async fn look(paths: &AppPaths, sandboxed: bool) -> anyhow::Result<Offer> {
    anyhow::ensure!(super::enabled(sandboxed), "this copy asks for no update");
    look_at(
        &Files::of(paths),
        &super::origin(),
        snob_beside_app().as_deref(),
    )
    .await
}

async fn look_at(
    files: &Files,
    origin: &github::Origin,
    snob: Option<&Path>,
) -> anyhow::Result<Offer> {
    std::fs::create_dir_all(files.dir())?;
    if asked(files, origin).await?.is_none() {
        return Ok(Offer::Nothing);
    }
    let applies = snob.map_or(Applies::Never, |snob| {
        how::detect(snob, &how::System).applies()
    });
    Ok(match offer(applies, state::load(files).auto) {
        Offer::Nothing => Offer::Elsewhere,
        offered => offered,
    })
}

/// The newer version GitHub names, a failure written down.
async fn asked(files: &Files, origin: &github::Origin) -> anyhow::Result<Option<Version>> {
    let newer = super::check(files, origin).await;
    if let Err(e) = &newer {
        super::note_failure(files, &format!("{e:#}"));
    }
    newer
}

/// Fetches the newer version [`check`] found, telling `told` how far it has
/// come as a whole number from 0 to 100 when the size is known. Whether it
/// is ready to start again into.
pub async fn fetch(
    paths: &AppPaths,
    sandboxed: bool,
    told: &(dyn Fn(Option<u8>) + Send + Sync),
) -> anyhow::Result<bool> {
    if !super::enabled(sandboxed) {
        return Ok(false);
    }
    let Some(snob) = snob_beside_app() else {
        return Ok(false);
    };
    let files = Files::of(paths);
    let state = state::load(&files);
    let Some(latest) = state
        .latest
        .as_deref()
        .and_then(Version::parse)
        .filter(|latest| Some(*latest) > Version::current())
    else {
        return Ok(false);
    };
    let method = how::detect(&snob, &how::System);
    if offer(method.applies(), state.auto) != Offer::Ready {
        return Ok(false);
    }
    let percent = |fetched: github::Fetched| told(percent(fetched));
    let staged = super::stage_for(&files, &super::origin(), latest, &method, &snob, &percent).await;
    if let Err(e) = &staged {
        super::note_failure(&files, &format!("{e:#}"));
    }
    staged.map(|()| true)
}

/// How far a download has come, from 0 to 100, when its size is known.
fn percent(fetched: github::Fetched) -> Option<u8> {
    let of = fetched.of.filter(|of| *of > 0)?;
    let part = fetched.read.min(of).saturating_mul(100) / of;
    u8::try_from(part).ok()
}

/// Puts a fetched version in place when the app starts with no other snob
/// running, waiting a moment for the app it replaces to end. The app to
/// start again ([`start_again`]) when one was put in place.
pub fn apply_at_start(paths: &AppPaths, sandboxed: bool) -> Option<PathBuf> {
    if !super::enabled(sandboxed) {
        return None;
    }
    let snob = snob_beside_app()?;
    let app = super::this_exe().ok()?;
    apply::sweep_old(&snob);
    apply::sweep_old(&app);
    apply::sweep_old(&edition::ffmpeg_beside(&snob));
    let files = Files::of(paths);
    let state = state::load(&files);
    let staged = state.staged.as_ref()?;
    let method = how::detect(&snob, &how::System);
    if offer(method.applies(), state.auto) != Offer::Ready {
        return None;
    }
    let deadline = Instant::now() + WAIT_FOR_THE_LAST;
    let alone = loop {
        if let Some(alone) = running::alone(&files.running_lock()) {
            break alone;
        }
        if Instant::now() >= deadline {
            return None;
        }
        std::thread::sleep(Duration::from_millis(250));
    };
    let applied = super::put_in_place(&snob, staged);
    drop(alone);
    match applied {
        Ok(()) => {
            super::note_applied(&files, &staged.version);
            Some(app)
        }
        Err(e) => {
            let _ = state::change(&files, |s| s.staged = None);
            super::note_failure(&files, &format!("{e:#}"));
            crate::telemetry::failed(&e);
            None
        }
    }
}

/// Starts the app at `app`, just put in place, with this process's
/// arguments. On Unix this process becomes it and this returns only on a
/// failure; on Windows it is started beside this one, which is to end.
pub fn start_again(app: &Path) -> std::io::Result<()> {
    crate::telemetry::flush(crate::telemetry::FINISH_WAIT);
    #[cfg(unix)]
    {
        Err(apply::run_again(app))
    }
    #[cfg(not(unix))]
    {
        std::process::Command::new(app)
            .args(std::env::args_os().skip(1))
            .spawn()
            .map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_copy_snob_replaces_itself_and_may_apply_is_fetched_by_the_app() {
        assert_eq!(offer(Applies::Itself, Auto::Apply), Offer::Ready);
        for auto in [Auto::Notify, Auto::Download] {
            assert_eq!(offer(Applies::Itself, auto), Offer::Elsewhere);
        }
        for applies in [Applies::Manager, Applies::ByHand] {
            assert_eq!(offer(applies, Auto::Apply), Offer::Elsewhere);
        }
        assert_eq!(offer(Applies::Never, Auto::Apply), Offer::Nothing);
        assert_eq!(offer(Applies::Itself, Auto::Off), Offer::Nothing);
    }

    mod looked {
        use url::Url;
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        use super::*;

        /// GitHub answering `status` with its latest release `tag`, and the
        /// updater's files, automatic updates off.
        async fn github(status: u16, tag: &str) -> (MockServer, tempfile::TempDir, Files) {
            let server = MockServer::start().await;
            let release = format!(r#"{{"tag_name":"{tag}","draft":false,"prerelease":false}}"#);
            Mock::given(method("GET"))
                .and(path("/repos/dennisgr7/snob/releases/latest"))
                .respond_with(ResponseTemplate::new(status).set_body_string(release))
                .expect(1)
                .mount(&server)
                .await;
            let root = tempfile::tempdir().unwrap();
            let files = Files::of(&AppPaths::rooted_at(root.path()));
            std::fs::create_dir_all(files.dir()).unwrap();
            state::change(&files, |s| s.auto = Auto::Off).unwrap();
            (server, root, files)
        }

        fn origin(server: &MockServer) -> github::Origin {
            github::Origin::at(&Url::parse(&server.uri()).unwrap())
        }

        #[tokio::test]
        async fn a_press_asks_github_with_automatic_updates_off_and_no_snob_beside() {
            let (server, _root, files) = github(200, "v999.0.0").await;
            let looked = look_at(&files, &origin(&server), None).await.unwrap();
            assert_eq!(looked, Offer::Elsewhere, "out, and not installed here");
        }

        #[tokio::test]
        async fn up_to_date_is_said_only_when_github_names_nothing_newer() {
            let (server, _root, files) = github(200, "v0.0.1").await;
            let looked = look_at(&files, &origin(&server), None).await.unwrap();
            assert_eq!(looked, Offer::Nothing);

            let (server, _root, files) = github(500, "v999.0.0").await;
            assert!(look_at(&files, &origin(&server), None).await.is_err());
            assert!(
                state::load(&files).error.is_some(),
                "the failure is written"
            );
        }
    }

    #[test]
    fn a_download_is_told_in_whole_percents_once_its_size_is_known() {
        let at = |read, of| percent(github::Fetched { read, of });
        assert_eq!(at(0, None), None);
        assert_eq!(at(10, Some(0)), None);
        assert_eq!(at(0, Some(200)), Some(0));
        assert_eq!(at(127, Some(200)), Some(63));
        assert_eq!(at(250, Some(200)), Some(100));
    }
}

//! The desktop app's part in keeping snob up to date: it asks whether a
//! newer version is out when it starts, fetches it when the person goes on,
//! and puts a fetched version in place when it starts again with no other
//! snob running.
//!
//! **The app updates the install it is part of**: the `snob` beside it says
//! how that install is updated ([`how`]) and which edition it is
//! ([`edition`]). Only a copy snob replaces itself is fetched and applied
//! by the app; any other is said in its band, as a command says it.
//!
//! **A person's press asks GitHub whatever the automatic updates are**
//! ([`look`]), and a newer version is said even where the app does not
//! install it; the day's own [`check`] asks nothing with them off. In a
//! copy snob replaces itself whose `auto` stops short of applying, what
//! that check finds is offered for a press to fetch ([`Offer::OnAsk`]).
//!
//! **What the app fetches and applies on its own is what `--auto apply`
//! allows; a person's press goes further for one version**: in a copy snob
//! replaces itself, the version a press found is fetched ([`fetch`]) and
//! written down as asked for (`State::asked`), and the next start puts it
//! in place ([`apply_at_start`]) whatever `auto` is, which the press leaves
//! as it was. A version `--auto download` fetched with no press, or one
//! other than the one asked for, waits for `snob update` as before. The
//! command line's own start applies only what `auto` lets it, an asked-for
//! version included; `snob update` applies whatever is out, and any version
//! applied takes the consent with it.
//!
//! **Applied before the app claims its one instance** ([`apply_at_start`]):
//! the version started next finds no earlier one holding it.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::store::paths::AppPaths;

use super::how::{self, Applies, Method};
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
    /// One is out, and the app fetches it when the person asks: a copy snob
    /// replaces itself whose automatic updates stop short of applying.
    OnAsk,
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
        (Applies::Itself, _) => Offer::OnAsk,
        _ => Offer::Elsewhere,
    }
}

/// What is said of a newer version a person pressed for: the press is
/// consent to fetch and apply it in a copy snob replaces itself.
fn pressed(applies: Applies) -> Offer {
    match applies {
        Applies::Itself => Offer::Ready,
        Applies::Manager | Applies::ByHand | Applies::Never => Offer::Elsewhere,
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
/// for it, whatever the automatic updates are. [`Offer::Ready`] in a copy
/// snob replaces itself; [`Offer::Elsewhere`] in any other: one a package
/// manager owns, the `.deb`, the macOS bundle, one with no `snob` beside
/// it, or one installed in a way snob does not know. [`Offer::Nothing`]
/// only when GitHub names none newer.
pub async fn look(paths: &AppPaths, sandboxed: bool) -> anyhow::Result<Offer> {
    anyhow::ensure!(super::enabled(sandboxed), "this copy asks for no update");
    let applies = snob_beside_app().map_or(Applies::Never, |snob| {
        how::detect(&snob, &how::System).applies()
    });
    look_at(&Files::of(paths), &super::origin(), applies).await
}

async fn look_at(
    files: &Files,
    origin: &github::Origin,
    applies: Applies,
) -> anyhow::Result<Offer> {
    std::fs::create_dir_all(files.dir())?;
    if asked(files, origin).await?.is_none() {
        return Ok(Offer::Nothing);
    }
    Ok(pressed(applies))
}

/// The newer version GitHub names, a failure written down.
async fn asked(files: &Files, origin: &github::Origin) -> anyhow::Result<Option<Version>> {
    let newer = super::check(files, origin).await;
    if let Err(e) = &newer {
        super::note_failure(files, &format!("{e:#}"));
    }
    newer
}

/// Fetches the newer version [`check`] or [`look`] found, on a person's
/// act, telling `told` how far it has come as a whole number from 0 to 100
/// when the size is known. Whether it is ready to start again into.
///
/// **The act is consent to that version**: in a copy snob replaces itself
/// it is fetched whatever `auto` is, and written down as asked for, so the
/// next start puts it in place ([`apply_at_start`]).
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
    let method = how::detect(&snob, &how::System);
    fetch_for(&Files::of(paths), &super::origin(), &snob, &method, told).await
}

/// [`fetch`] for the install whose `snob` is at `snob`, installed by
/// `method`.
async fn fetch_for(
    files: &Files,
    origin: &github::Origin,
    snob: &Path,
    method: &Method,
    told: &(dyn Fn(Option<u8>) + Send + Sync),
) -> anyhow::Result<bool> {
    let Some(latest) = state::load(files)
        .latest
        .as_deref()
        .and_then(Version::parse)
        .filter(|latest| Some(*latest) > Version::current())
    else {
        return Ok(false);
    };
    if method.applies() != Applies::Itself {
        return Ok(false);
    }
    let percent = |fetched: github::Fetched| told(percent(fetched));
    if let Err(e) = super::stage_for(files, origin, latest, method, snob, &percent).await {
        super::note_failure(files, &format!("{e:#}"));
        return Err(e);
    }
    let version = latest.to_string();
    // The day's check may have staged a newer one meanwhile, which nobody
    // asked for.
    let (ready, _) = state::change(files, |s| {
        let ready = s.staged.as_ref().is_some_and(|s| s.version == version);
        if ready {
            s.asked = Some(version);
        }
        ready
    })?;
    Ok(ready)
}

/// How far a download has come, from 0 to 100, when its size is known.
fn percent(fetched: github::Fetched) -> Option<u8> {
    let of = fetched.of.filter(|of| *of > 0)?;
    let part = fetched.read.min(of).saturating_mul(100) / of;
    u8::try_from(part).ok()
}

/// Puts a fetched version in place when the app starts with no other snob
/// running, waiting a moment for the app it replaces to end: one `auto`
/// applies on its own, or the one a person asked for. The app to start
/// again ([`start_again`]) when one was put in place.
pub fn apply_at_start(paths: &AppPaths, sandboxed: bool) -> Option<PathBuf> {
    if !super::enabled(sandboxed) {
        return None;
    }
    let snob = snob_beside_app()?;
    let app = super::this_exe().ok()?;
    apply::sweep_old(&snob);
    apply::sweep_old(&app);
    apply::sweep_old(&edition::ffmpeg_beside(&snob));
    let applies = how::detect(&snob, &how::System).applies();
    apply_staged(&Files::of(paths), &snob, applies, WAIT_FOR_THE_LAST).then_some(app)
}

/// Whether the version staged goes in place when the app starts: in a copy
/// snob replaces itself, when `auto` applies on its own or it is the one a
/// person asked for ([`fetch`]).
fn applies_at_start(applies: Applies, state: &state::State, staged: &state::Staged) -> bool {
    applies == Applies::Itself
        && (state.auto == Auto::Apply || state.asked.as_deref() == Some(staged.version.as_str()))
}

/// Puts the version staged in place of the install whose `snob` is at
/// `snob`, once no other snob runs, waiting up to `wait` for that. Whether
/// one was put in place.
fn apply_staged(files: &Files, snob: &Path, applies: Applies, wait: Duration) -> bool {
    let state = state::load(files);
    let Some(staged) = state.staged.as_ref() else {
        return false;
    };
    if !applies_at_start(applies, &state, staged) {
        return false;
    }
    let deadline = Instant::now() + wait;
    let alone = loop {
        if let Some(alone) = running::alone(&files.running_lock()) {
            break alone;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(250));
    };
    let applied = super::put_in_place(snob, staged);
    drop(alone);
    match applied {
        Ok(()) => {
            super::note_applied(files, &staged.version);
            true
        }
        Err(e) => {
            let _ = state::change(files, |s| {
                s.staged = None;
                s.asked = None;
            });
            super::note_failure(files, &format!("{e:#}"));
            crate::telemetry::failed(&e);
            false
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
    fn only_a_copy_snob_replaces_itself_and_may_apply_is_fetched_by_the_app_unasked() {
        assert_eq!(offer(Applies::Itself, Auto::Apply), Offer::Ready);
        for auto in [Auto::Notify, Auto::Download] {
            assert_eq!(offer(Applies::Itself, auto), Offer::OnAsk);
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
            let looked = look_at(&files, &origin(&server), Applies::Never)
                .await
                .unwrap();
            assert_eq!(looked, Offer::Elsewhere, "out, and not installed here");
        }

        /// What a press finds is installed only where snob replaces itself,
        /// whatever `auto` is; anywhere else it is updated where it was
        /// installed.
        #[tokio::test]
        async fn a_press_offers_the_install_only_to_a_copy_snob_replaces_itself() {
            for auto in [Auto::Off, Auto::Notify, Auto::Download, Auto::Apply] {
                for (applies, offered) in [
                    (Applies::Itself, Offer::Ready),
                    (Applies::Manager, Offer::Elsewhere),
                    (Applies::ByHand, Offer::Elsewhere),
                    (Applies::Never, Offer::Elsewhere),
                ] {
                    let (server, _root, files) = github(200, "v999.0.0").await;
                    state::change(&files, |s| s.auto = auto).unwrap();
                    let looked = look_at(&files, &origin(&server), applies).await.unwrap();
                    assert_eq!(looked, offered, "{applies:?} with {auto:?}");
                    assert_eq!(state::load(&files).auto, auto);
                }
            }
        }

        #[tokio::test]
        async fn up_to_date_is_said_only_when_github_names_nothing_newer() {
            let (server, _root, files) = github(200, "v0.0.1").await;
            let looked = look_at(&files, &origin(&server), Applies::Itself)
                .await
                .unwrap();
            assert_eq!(looked, Offer::Nothing);

            let (server, _root, files) = github(500, "v999.0.0").await;
            assert!(
                look_at(&files, &origin(&server), Applies::Itself)
                    .await
                    .is_err()
            );
            assert!(
                state::load(&files).error.is_some(),
                "the failure is written"
            );
        }
    }

    /// A release snob replaces itself with, on a fake GitHub, and an install
    /// the install script made: `snob` alone, in a directory of its own.
    #[cfg(unix)]
    mod asked_for {
        use url::Url;
        use wiremock::matchers::{method, path};
        use wiremock::{Mock, MockServer, ResponseTemplate};

        use super::*;

        const NEWER: &str = "9.9.9";

        struct Install {
            github: MockServer,
            files: Files,
            snob: PathBuf,
            _root: tempfile::TempDir,
        }

        impl Install {
            async fn new(auto: Auto) -> Self {
                let root = tempfile::tempdir().unwrap();
                let release = root.path().join("release");
                let top = format!("snob-v{NEWER}-{}", crate::platform::update::TARGET.unwrap());
                std::fs::create_dir_all(release.join(&top)).unwrap();
                std::fs::write(release.join(&top).join(apply::EXE), "new snob").unwrap();
                let name = format!("{top}.tar.gz");
                let archive = release.join(&name);
                let made = std::process::Command::new("tar")
                    .arg("-czf")
                    .arg(&archive)
                    .arg("-C")
                    .arg(&release)
                    .arg(&top)
                    .status()
                    .unwrap();
                assert!(made.success());
                let sum = github::sha256_of(&archive).unwrap();

                let github = MockServer::start().await;
                let at = format!("/dennisgr7/snob/releases/download/v{NEWER}");
                let latest =
                    format!(r#"{{"tag_name":"v{NEWER}","draft":false,"prerelease":false}}"#);
                Mock::given(method("GET"))
                    .and(path("/repos/dennisgr7/snob/releases/latest"))
                    .respond_with(ResponseTemplate::new(200).set_body_string(latest))
                    .mount(&github)
                    .await;
                Mock::given(method("GET"))
                    .and(path(format!("{at}/SHA256SUMS")))
                    .respond_with(
                        ResponseTemplate::new(200).set_body_string(format!("{sum}  {name}\n")),
                    )
                    .mount(&github)
                    .await;
                Mock::given(method("GET"))
                    .and(path(format!("{at}/{name}")))
                    .respond_with(
                        ResponseTemplate::new(200).set_body_bytes(std::fs::read(&archive).unwrap()),
                    )
                    .mount(&github)
                    .await;

                let bin = root.path().join("bin");
                std::fs::create_dir(&bin).unwrap();
                let snob = bin.join(apply::EXE);
                std::fs::write(&snob, "old snob").unwrap();
                let files = Files::of(&AppPaths::rooted_at(root.path().join("data")));
                std::fs::create_dir_all(files.dir()).unwrap();
                state::change(&files, |s| s.auto = auto).unwrap();
                Self {
                    github,
                    files,
                    snob,
                    _root: root,
                }
            }

            fn origin(&self) -> github::Origin {
                github::Origin::at(&Url::parse(&self.github.uri()).unwrap())
            }

            /// The person's press of the row's button, then of the one that
            /// fetches what it found.
            async fn pressed(&self) -> bool {
                let looked = look_at(&self.files, &self.origin(), Applies::Itself).await;
                assert_eq!(looked.unwrap(), Offer::Ready);
                fetch_for(
                    &self.files,
                    &self.origin(),
                    &self.snob,
                    &Method::Script,
                    &|_| {},
                )
                .await
                .unwrap()
            }

            /// What the day's check stages with `--auto download`, nobody
            /// pressing anything.
            async fn staged_on_its_own(&self) {
                let newer = crate::platform::update::check(&self.files, &self.origin())
                    .await
                    .unwrap()
                    .unwrap();
                crate::platform::update::stage_for(
                    &self.files,
                    &self.origin(),
                    newer,
                    &Method::Script,
                    &self.snob,
                    &|_| {},
                )
                .await
                .unwrap();
            }

            fn next_start(&self) -> bool {
                apply_staged(&self.files, &self.snob, Applies::Itself, Duration::ZERO)
            }

            fn snob(&self) -> String {
                std::fs::read_to_string(&self.snob).unwrap()
            }
        }

        #[tokio::test]
        async fn a_press_fetches_and_the_next_start_applies_whatever_auto_is() {
            for auto in [Auto::Off, Auto::Notify, Auto::Download, Auto::Apply] {
                let install = Install::new(auto).await;
                assert!(install.pressed().await, "{auto:?}: fetched");
                let state = state::load(&install.files);
                assert_eq!(
                    state.staged.map(|s| s.version).as_deref(),
                    Some(NEWER),
                    "{auto:?}"
                );
                assert_eq!(state.asked.as_deref(), Some(NEWER), "{auto:?}");
                assert_eq!(install.snob(), "old snob", "{auto:?}: not before a start");

                assert!(install.next_start(), "{auto:?}: applied");
                assert_eq!(install.snob(), "new snob", "{auto:?}");
                let state = state::load(&install.files);
                assert_eq!(state.auto, auto, "the press leaves the setting as it was");
                assert_eq!(state.staged, None);
                assert_eq!(state.asked, None, "the consent goes with its version");
                assert_eq!(state.applied.map(|a| a.to).as_deref(), Some(NEWER));
            }
        }

        #[tokio::test]
        async fn a_version_downloaded_with_no_press_is_not_applied_at_the_start() {
            let install = Install::new(Auto::Download).await;
            install.staged_on_its_own().await;
            assert!(state::load(&install.files).staged.is_some());
            assert!(!install.next_start());
            assert_eq!(install.snob(), "old snob");
            let state = state::load(&install.files);
            assert!(state.staged.is_some(), "it waits for snob update");
            assert_eq!(state.auto, Auto::Download);
        }

        #[tokio::test]
        async fn a_press_is_consent_to_its_own_version_only() {
            let install = Install::new(Auto::Download).await;
            install.staged_on_its_own().await;
            state::change(&install.files, |s| s.asked = Some("9.9.8".into())).unwrap();
            assert!(!install.next_start());
            assert_eq!(install.snob(), "old snob");

            // Asked for where snob does not replace itself: never applied.
            state::change(&install.files, |s| s.asked = Some(NEWER.into())).unwrap();
            for applies in [Applies::Manager, Applies::ByHand, Applies::Never] {
                assert!(!apply_staged(
                    &install.files,
                    &install.snob,
                    applies,
                    Duration::ZERO
                ));
            }
            assert_eq!(install.snob(), "old snob");
        }

        /// A press in a copy snob does not replace itself fetches nothing
        /// and asks for nothing.
        #[tokio::test]
        async fn a_copy_updated_elsewhere_is_never_fetched_by_the_app() {
            let install = Install::new(Auto::Off).await;
            crate::platform::update::check(&install.files, &install.origin())
                .await
                .unwrap();
            let homebrew = Method::Homebrew {
                brew: "brew".into(),
            };
            for method in [Method::Deb, Method::Bundle, Method::Unknown, homebrew] {
                let fetched = fetch_for(
                    &install.files,
                    &install.origin(),
                    &install.snob,
                    &method,
                    &|_| {},
                )
                .await
                .unwrap();
                assert!(!fetched, "{method:?}");
            }
            let state = state::load(&install.files);
            assert_eq!(state.staged, None);
            assert_eq!(state.asked, None);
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

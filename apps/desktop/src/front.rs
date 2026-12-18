//! What the app hands the engine: the binary it starts for its own processes.
//! **The engine asks nobody and draws nothing itself**; a run's progress and
//! its consent question are handed in per run (`snob_engine::foundations::host::Front`),
//! which no view does yet.

use std::ffi::OsString;
use std::path::PathBuf;

use snob_engine::Helper;

/// The `snob` that ships beside this app, when it is there.
///
/// **The engine starts a binary for the owner of the browsers, a job and an
/// update, and that binary is the command line, never this app**
/// (`snob_engine::EngineConfig::helper`): the app has none of its hidden
/// commands.
pub fn snob_beside_the_app() -> Option<PathBuf> {
    let name = if cfg!(windows) { "snob.exe" } else { "snob" };
    let beside = std::env::current_exe().ok()?.parent()?.join(name);
    beside.is_file().then_some(beside)
}

/// What the engine starts for its own processes: the `snob` beside this
/// app, each of its lines after `globals` (a test build's sandbox), the
/// owner's of the browsers too; none when there is no `snob` beside it.
pub fn helper(globals: Vec<OsString>) -> Option<Helper> {
    snob_beside_the_app().map(|program| Helper {
        program,
        owner_globals: globals.clone(),
        globals,
    })
}

/// [`helper`], looked for again each time it is asked: the `snob` beside
/// the app may be put there after the app started, by an install still
/// copying its files or a build that makes the two one after the other, and
/// an app that looked once would refuse every scan until it is started
/// again.
pub fn find_helper(globals: Vec<OsString>) -> snob_engine::FindHelper {
    std::sync::Arc::new(move || helper(globals.clone()))
}

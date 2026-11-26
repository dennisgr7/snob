//! What the app hands the engine: the binary it starts for its own processes.
//! **The engine asks nobody and draws nothing itself**; a run's progress and
//! its consent question are handed in per run (`snob_engine::runtime::host::Front`),
//! which no view does yet.

use std::path::PathBuf;

/// The `snob` that ships beside this app, when it is there.
///
/// **The engine starts a binary for the owner of the browsers, a job and an
/// update, and that binary is the command line, never this app**
/// (`snob_engine::system::exe::start_as`): the app has none of its hidden commands.
pub fn snob_beside_the_app() -> Option<PathBuf> {
    let name = if cfg!(windows) { "snob.exe" } else { "snob" };
    let beside = std::env::current_exe().ok()?.parent()?.join(name);
    beside.is_file().then_some(beside)
}

/// Points the engine at the `snob` beside this app, once, before anything runs.
/// Returns whether a `snob` to start was found.
pub fn hand_over() -> bool {
    match snob_beside_the_app() {
        Some(program) => {
            snob_engine::platform::system::exe::start_as(program);
            true
        }
        None => false,
    }
}

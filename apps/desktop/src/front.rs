use std::ffi::OsString;
use std::path::PathBuf;

use snob_engine::Helper;

pub fn snob_beside_the_app() -> Option<PathBuf> {
    let name = if cfg!(windows) { "snob.exe" } else { "snob" };
    let beside = std::env::current_exe().ok()?.parent()?.join(name);
    beside.is_file().then_some(beside)
}

pub fn helper(globals: Vec<OsString>) -> Option<Helper> {
    snob_beside_the_app().map(|program| Helper {
        program,
        owner_globals: globals.clone(),
        globals,
    })
}

pub fn find_helper(globals: Vec<OsString>) -> snob_engine::FindHelper {
    std::sync::Arc::new(move || helper(globals.clone()))
}

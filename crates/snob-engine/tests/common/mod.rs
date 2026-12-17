//! What the tests that record share: under an environment that turns
//! recording off (CI among it), a test runs again in a child with
//! `setting::VARIABLES` removed, so it is run rather than skipped.

use std::process::{Command, Stdio};

use snob_engine::telemetry::setting;

/// Whether this process records. When the environment turns recording off,
/// `test` is run again in this binary alone, without the variables that
/// did, and must pass there; this process then has nothing more to do.
pub fn records_or_ran_again(test: &str) -> bool {
    if !setting::off_by_env() {
        return true;
    }
    let mut again = Command::new(std::env::current_exe().unwrap());
    again
        .args(["--exact", test, "--nocapture"])
        .stdin(Stdio::null());
    for name in setting::VARIABLES {
        again.env_remove(name);
    }
    let ran = again.output().unwrap();
    assert!(
        ran.status.success(),
        "{test}, run again where it records: {:?}\n--- stdout\n{}\n--- stderr\n{}",
        ran.status,
        String::from_utf8_lossy(&ran.stdout),
        String::from_utf8_lossy(&ran.stderr)
    );
    false
}

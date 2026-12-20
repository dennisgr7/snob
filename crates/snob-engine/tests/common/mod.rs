use std::process::{Command, Stdio};

use snob_engine::telemetry::setting;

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

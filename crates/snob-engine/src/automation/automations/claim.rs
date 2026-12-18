//! One run of an automation at a time, on this computer: **a run holds its
//! automation's claim from before it asks whether it is due until it ends**,
//! so a system timer and the app's own timer asking together run it once.
//!
//! The claim is a lock on `automations/<id>.lock` in the data directory,
//! beside the automation's library. A scheduled run takes it without waiting
//! ([`claim`]) and leaves an automation it finds held to its holder; one by
//! hand waits for it ([`claim_when_free`]) and runs after. The holder writes
//! its start down (`Recorded::start`) before letting go, so a scheduled run
//! that takes the claim next sees it as not due.

use std::path::PathBuf;

use anyhow::Result;

use crate::store::paths::AppPaths;

/// Held for as long as the run goes; dropping it lets the next one in.
#[derive(Debug)]
pub struct Claim {
    _file: std::fs::File,
}

/// Takes the claim on `id`'s runs, or `None` when another run holds it, in
/// this process or another.
pub fn claim(paths: &AppPaths, id: &str) -> Result<Option<Claim>> {
    let path = lock_path(paths, id)?;
    if let Some(root) = path.parent()
        && !root.exists()
    {
        crate::store::fs_security::create_private_dir(root)?;
    }
    Ok(crate::store::fs_security::try_lock_file(&path)?.map(|file| Claim { _file: file }))
}

/// How often a run by hand looks again at a claim another run holds.
const LOOK_EVERY: std::time::Duration = std::time::Duration::from_secs(1);

/// Takes the claim on `id`'s runs, waiting for the run that holds it to end
/// (said once, on the host's notices), or for the process to be stopped
/// (`None`, nothing run).
pub async fn claim_when_free(paths: &AppPaths, id: &str, name: &str) -> Result<Option<Claim>> {
    waiting(paths, id, name, &crate::platform::system::interrupt::root()).await
}

async fn waiting(
    paths: &AppPaths,
    id: &str,
    name: &str,
    stop: &snob_ig::pace::CancelToken,
) -> Result<Option<Claim>> {
    let mut said = false;
    loop {
        if let Some(claim) = claim(paths, id)? {
            return Ok(Some(claim));
        }
        if !said {
            crate::foundations::host::info(&format!(
                "\"{}\" is already running on this computer; this run starts when it ends.",
                snob_core::model::printable(name)
            ));
            said = true;
        }
        if stop.sleep_or_cancel(LOOK_EVERY).await {
            return Ok(None);
        }
    }
}

/// Whether a run of `id` holds its claim now, asked without writing anything.
pub fn is_running(paths: &AppPaths, id: &str) -> bool {
    lock_path(paths, id)
        .ok()
        .and_then(|path| {
            crate::store::fs_security::lock_is_held(&path)
                .ok()
                .flatten()
        })
        .unwrap_or(false)
}

/// The words a scheduled run says when it leaves an automation to the run
/// that holds it.
pub fn already_running(name: &str) -> String {
    format!(
        "\"{}\" is already running on this computer, so this time round it is left to that run",
        snob_core::model::printable(name)
    )
}

/// `automations/<id>.lock`. An id is lowercase letters, digits and `-`, so
/// it names no directory and cannot leave this one; anything else is refused.
fn lock_path(paths: &AppPaths, id: &str) -> Result<PathBuf> {
    anyhow::ensure!(
        !id.is_empty()
            && id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'),
        "\"{}\" cannot be an automation's id",
        snob_core::model::printable(id)
    );
    Ok(paths
        .data_dir()
        .join("automations")
        .join(format!("{id}.lock")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_held_claim_keeps_a_second_run_out_until_it_is_let_go() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        assert!(!is_running(&paths, "abcd1234"));
        let first = claim(&paths, "abcd1234").unwrap().expect("free");
        assert!(is_running(&paths, "abcd1234"));
        assert!(claim(&paths, "abcd1234").unwrap().is_none(), "held");
        assert!(
            claim(&paths, "other-id").unwrap().is_some(),
            "another's own"
        );
        drop(first);
        assert!(!is_running(&paths, "abcd1234"));
        let _again = claim(&paths, "abcd1234").unwrap().unwrap();
    }

    /// Two runs by hand one after the other: the second waits for the first
    /// to let go, and a stop while it waits starts nothing.
    #[tokio::test]
    async fn a_run_by_hand_waits_for_the_claim_and_a_stop_ends_the_wait() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        let stop = snob_ig::pace::CancelToken::default();
        let first = claim(&paths, "abcd1234").unwrap().unwrap();
        let letting_go = tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(300)).await;
            drop(first);
        });
        let second = waiting(&paths, "abcd1234", "Mine", &stop).await.unwrap();
        assert!(second.is_some());
        letting_go.await.unwrap();

        stop.cancel();
        let stopped = waiting(&paths, "abcd1234", "Mine", &stop).await.unwrap();
        assert!(stopped.is_none(), "held by `second`, and stopped");
    }

    #[test]
    fn an_id_that_could_name_another_path_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        for id in ["", "../x", "a/b", "A", "a.b"] {
            assert!(claim(&paths, id).is_err(), "{id}");
            assert!(!is_running(&paths, id), "{id}");
        }
    }
}

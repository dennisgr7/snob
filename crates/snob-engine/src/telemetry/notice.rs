//! The one sentence that tells a person snob records its use, shown once on
//! each front ([`due`], [`shown`]). **One home for the words**: a front says
//! [`TEXT`] and never words of its own.

use snob_core::telemetry::Front;

use super::setting;
use crate::store::paths::AppPaths;

pub const TEXT: &str = "snob keeps a record of how it runs, on this computer only: it is never \
                        sent and holds no name; you can read it and export it, and snob \
                        telemetry off turns it off.";

/// Whether `front` has yet to say [`TEXT`]: it records, and has not.
pub fn due(paths: &AppPaths, front: Front) -> bool {
    !setting::off_by_env() && due_by_file(paths, front)
}

/// Whether the file alone has `front` say it.
fn due_by_file(paths: &AppPaths, front: Front) -> bool {
    setting::stored(paths).is_ok_and(|stored| stored.enabled && !stored.noticed(front))
}

/// Keeps that `front` said it. A setting that does not read is left as it
/// is: rewriting it would turn back on what the person may have turned off.
pub fn shown(paths: &AppPaths, front: Front) {
    let Ok(mut stored) = setting::stored(paths) else {
        return;
    };
    if stored.noticed(front) {
        return;
    }
    stored.noticed.push(front.as_str().to_string());
    if let Err(e) = setting::keep(paths, &stored) {
        tracing::debug!(error = %e, "that the notice was shown was not kept");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_notice_is_due_once_a_front() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        assert!(due_by_file(&paths, Front::Cli));
        shown(&paths, Front::Cli);
        assert!(!due_by_file(&paths, Front::Cli));
        assert!(due_by_file(&paths, Front::App), "each front says it once");
        shown(&paths, Front::Cli);
        assert_eq!(setting::stored(&paths).unwrap().noticed, ["cli"]);
    }

    #[test]
    fn turned_off_there_is_no_notice() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        setting::keep(
            &paths,
            &setting::Stored {
                enabled: false,
                ..setting::Stored::default()
            },
        )
        .unwrap();
        assert!(!due(&paths, Front::Cli));
    }
}

use std::path::Path;

const MOST_BYTES: u64 = 96 * 1024 * 1024;

pub(super) const PAGES_BYTES: u64 = 100 * 1024 * 1024;

const MADE_AGAIN: [&str; 9] = [
    "Default/Code Cache",
    "Default/GPUCache",
    "Default/DawnGraphiteCache",
    "Default/DawnWebGPUCache",
    "GrShaderCache",
    "GraphiteDawnCache",
    "ShaderCache",
    "GPUPersistentCache",
    "optimization_guide_model_store",
];

pub(crate) fn trim(profile: &Path) {
    trim_past(profile, MOST_BYTES);
}

fn trim_past(profile: &Path, most: u64) {
    let held: u64 = MADE_AGAIN
        .iter()
        .map(|name| bytes_in(&profile.join(name)))
        .sum();
    if held <= most {
        return;
    }
    for name in MADE_AGAIN {
        match crate::store::fs_security::remove_tree(&profile.join(name)) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                tracing::debug!(error = %e, name, "could not remove a cache of the browser's profile");
            }
        }
    }
    tracing::info!(
        megabytes = held / (1024 * 1024),
        "removed the caches the browser makes again"
    );
}

fn bytes_in(dir: &Path) -> u64 {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| match entry.metadata() {
            Ok(found) if found.is_dir() => bytes_in(&entry.path()),
            Ok(found) => found.len(),
            Err(_) => 0,
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEPT: [&str; 7] = [
        "Local State",
        "snob-profile.json",
        "Default/Preferences",
        "Default/Network/Cookies",
        "Default/Cookies",
        "Default/Local Storage/leveldb/000003.log",
        "Default/Service Worker/ScriptCache/index",
    ];

    fn a_profile(root: &Path) {
        for name in KEPT {
            write(&root.join(name), 10);
        }
        for name in MADE_AGAIN {
            write(&root.join(name).join("js/data_1"), 100);
        }
    }

    fn write(file: &Path, bytes: usize) {
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, vec![0; bytes]).unwrap();
    }

    #[test]
    fn caches_past_their_size_go_and_the_session_stays() {
        let tmp = tempfile::tempdir().unwrap();
        a_profile(tmp.path());
        let held = 100 * MADE_AGAIN.len() as u64;

        trim_past(tmp.path(), held);
        for name in MADE_AGAIN {
            assert!(tmp.path().join(name).exists(), "{name} was within the size");
        }

        trim_past(tmp.path(), held - 1);
        for name in MADE_AGAIN {
            assert!(!tmp.path().join(name).exists(), "{name}");
        }
        for name in KEPT {
            assert!(tmp.path().join(name).is_file(), "{name} is not a cache");
        }
        trim_past(tmp.path(), 0);
    }
}

//! `AGENTS.md` stays an index: at most [`AT_MOST`] bytes, naming every file of
//! `docs/` and no file that is not there.
//!
//! Some agent harnesses cut an instruction file past a size of their own
//! and say nothing, so a rule written below the cut would silently stop
//! being read. Detail has one home, in the doc of its area.

mod common;
use std::collections::BTreeSet;

use common::repo_root;

/// What `AGENTS.md` may weigh.
const AT_MOST: usize = 16_000;

/// The `docs/<name>.md` files `text` links to.
fn linked(text: &str) -> BTreeSet<String> {
    text.split("](docs/")
        .skip(1)
        .filter_map(|rest| rest.split(')').next())
        .filter(|name| name.ends_with(".md") && !name.contains('/'))
        .map(str::to_string)
        .collect()
}

#[test]
fn agents_md_stays_under_its_size_and_indexes_every_doc() {
    let Some(root) = repo_root() else {
        return;
    };
    let agents = std::fs::read_to_string(root.join("AGENTS.md")).expect("AGENTS.md reads");
    assert!(
        agents.len() <= AT_MOST,
        "AGENTS.md is {} bytes, over its {AT_MOST}: move detail to the doc of its area",
        agents.len()
    );

    let named = linked(&agents);
    assert!(!named.is_empty(), "AGENTS.md links no doc");
    for name in &named {
        assert!(
            root.join("docs").join(name).is_file(),
            "AGENTS.md links docs/{name}, which is not there"
        );
    }
    // Only what git would commit: a note kept beside the docs and ignored is
    // nobody's doc.
    let tracked = std::process::Command::new("git")
        .args([
            "ls-files",
            "--cached",
            "--others",
            "--exclude-standard",
            "docs",
        ])
        .current_dir(&root)
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map(|out| String::from_utf8_lossy(&out.stdout).into_owned());
    let Some(tracked) = tracked else {
        return;
    };
    for file in tracked.lines() {
        let Some(name) = file.strip_prefix("docs/") else {
            continue;
        };
        if name.ends_with(".md") && !name.contains('/') {
            assert!(
                named.contains(name),
                "docs/{name} is not in the index of AGENTS.md"
            );
        }
    }
}

#[test]
fn only_a_link_to_a_file_of_docs_is_read_as_one() {
    let text = "[engine](docs/engine.md) · [x](docs/sub/y.md) · [z](other/z.md) · [w](docs/w.txt)";
    assert_eq!(linked(text), BTreeSet::from(["engine.md".to_string()]));
}

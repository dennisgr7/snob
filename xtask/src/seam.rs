//! `seam`: the second of CI's two test lines. The first runs every test of
//! snob as it ships; this one builds the `testing` seam in and runs the
//! tests the first did not, which are those only the seam builds and those
//! ignored without it.
//!
//! **Which they are is asked of nextest, never kept in a list**: it lists
//! the tests each build runs, and what the second holds and the first does
//! not is the filterset of the run. A test is in one of the two lines
//! whatever gate it is under, and a new one needs nothing said here.
//!
//! A test of both builds runs with the seam in `test`, `affected` and
//! `quick-ci`, and in the Linux container, whose second line still runs
//! every test; in CI it runs as it ships alone. Run whole, the second line
//! repeated 3,480 tests of its 3,936, 193 s of its 707 s on windows-latest
//! (measured 2026-12-09); with the rest alone it took 282 s and 296 s there,
//! its build included (2026-12-10).

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::ExitCode;

use crate::args::{Args, filtersets_of};
use crate::parts;
use crate::step::{self, Dir, Step};

/// The tests a build runs, by their binary's id.
type Listed = BTreeMap<String, BTreeSet<String>>;

/// The longest filterset handed to nextest on Windows, whose command line
/// holds 32,767 characters (`CreateProcessW`), the rest of the line counted.
const LONGEST_FILTERSET: usize = 30_000;

/// How nextest is asked for the tests a build runs: a line a test, and no
/// colors, which CI turns on for every cargo (`CARGO_TERM_COLOR`) and which
/// would be read as part of the names.
const LIST: [&str; 5] = ["list", "--message-format", "oneline", "--color", "never"];

/// What that printed: on each line a binary's id, a space and a test's
/// name. Nothing else is printed there, and a line of another shape, or one
/// that holds more than a name is written with, is refused rather than left
/// out.
fn listed(oneline: &str) -> Result<Listed, String> {
    let mut listed = Listed::new();
    for line in oneline.lines().filter(|line| !line.trim().is_empty()) {
        let (binary, test) = line
            .trim()
            .split_once(' ')
            .filter(|_| line.trim().chars().all(in_a_name))
            .filter(|(_, test)| !test.contains(' '))
            .ok_or_else(|| format!("not a line of nextest's list: `{line}`"))?;
        listed
            .entry(binary.to_string())
            .or_default()
            .insert(test.to_string());
    }
    Ok(listed)
}

/// Whether a line of the list may hold `c`: what a binary's id and a
/// test's path are written with, and the space between them.
fn in_a_name(c: char) -> bool {
    c.is_ascii_alphanumeric() || "_-:/. ".contains(c)
}

/// How many tests of `with` are not of `without`, and the filterset that
/// matches them alone: a binary `without` lacks by its id, and of one it
/// holds each test by its whole name. `None` when there is none.
fn only_in(with: &Listed, without: &Listed) -> Option<(usize, String)> {
    let mut count = 0;
    let mut terms = Vec::new();
    for (binary, tests) in with {
        let Some(shared) = without.get(binary) else {
            count += tests.len();
            terms.push(format!("binary_id(={binary})"));
            continue;
        };
        let only: Vec<String> = tests
            .difference(shared)
            .map(|test| format!("test(={test})"))
            .collect();
        if !only.is_empty() {
            count += only.len();
            terms.push(format!("(binary_id(={binary}) & ({}))", only.join(" | ")));
        }
    }
    (count > 0).then(|| (count, terms.join(" | ")))
}

/// The line that lists what a build runs, or runs it, with what both take
/// after `--` (`--target`) and the filterset that narrows both.
fn nextest(verb: &[&str], features: &[&str], rest: &[String], filterset: Option<&str>) -> Step {
    let mut step = Step::cargo(
        Dir::Root,
        &[
            &["nextest"],
            verb,
            &["--profile", "ci", "--workspace"],
            features,
            &["--locked"],
        ]
        .concat(),
    )
    .with_args(rest);
    if let Some(filterset) = filterset {
        step = step.with_args(&["-E", filterset]);
    }
    step
}

/// Lists both builds, then runs with the seam what the first does not.
pub fn run(root: &Path, args: &Args) -> ExitCode {
    match planned(root, args) {
        Ok(Some(run)) => step::run_all(root, &[run], false),
        Ok(None) => ExitCode::SUCCESS,
        Err(why) => {
            eprintln!("xtask: {why}");
            ExitCode::from(2)
        }
    }
}

/// The run's one step, or none when only printing or nothing is left to
/// run.
fn planned(root: &Path, args: &Args) -> Result<Option<Step>, String> {
    if let Some(word) = args.words.first() {
        return Err(format!("seam takes no `{word}`"));
    }
    let (theirs, rest) = filtersets_of(&args.extra)?;
    let theirs = parts::all_of(&theirs);
    let list = |features: &[&str]| nextest(&LIST, features, &rest, theirs.as_deref());
    let (shipped, seam) = (list(&[]), list(&["--all-features"]));
    if args.print {
        let run = nextest(
            &["run"],
            &["--all-features"],
            &rest,
            Some("<what the second list holds and the first does not>"),
        );
        for step in [&shipped, &seam, &run] {
            println!("  {}", step.shown());
        }
        return Ok(None);
    }
    let without = listed(&step::said(root, &shipped)?)?;
    let with = listed(&step::said(root, &seam)?)?;
    let Some((count, only)) = only_in(&with, &without) else {
        println!("xtask: the seam adds no test to those snob runs as it ships");
        return Ok(None);
    };
    let filterset = match &theirs {
        Some(theirs) => format!("({only}) & ({theirs})"),
        None => only,
    };
    if cfg!(windows) && filterset.len() > LONGEST_FILTERSET {
        return Err(format!(
            "the filterset of the {count} tests the seam adds is {} bytes, more than a \
             command line holds on Windows (xtask/src/seam.rs)",
            filterset.len()
        ));
    }
    println!(
        "xtask: {count} tests only the seam builds or runs, of {} with it",
        with.values().map(BTreeSet::len).sum::<usize>()
    );
    Ok(Some(nextest(
        &["run"],
        &["--all-features"],
        &rest,
        Some(&filterset),
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHIPPED: &str = "\
snob-core doc::tests::a_document_keeps_its_fields
snob-engine store::tests::a_row_is_read_back
snob-engine::cache a_page_is_kept
snob-cli::bin/snob tests::the_version_is_said
";

    const SEAM: &str = "\
snob-core doc::tests::a_document_keeps_its_fields
snob-engine store::tests::a_row_is_read_back
snob-engine store::tests::a_row_seeded_by_hand_is_read_back
snob-engine client::tests::a_mock_server_is_reached
snob-engine::cache a_page_is_kept
snob-cli::cache a_page_is_kept
snob-cli::bin/snob tests::the_version_is_said
snob-cli::headless a_login_is_driven
snob-cli::headless a_walk_is_driven
";

    #[test]
    fn what_the_seam_adds_is_each_test_the_first_line_does_not_run_and_no_other() {
        let (count, filterset) =
            only_in(&listed(SEAM).unwrap(), &listed(SHIPPED).unwrap()).unwrap();
        assert_eq!(count, 5);
        assert_eq!(
            filterset,
            "binary_id(=snob-cli::cache) | binary_id(=snob-cli::headless) | \
             (binary_id(=snob-engine) & (test(=client::tests::a_mock_server_is_reached) | \
             test(=store::tests::a_row_seeded_by_hand_is_read_back)))"
        );
    }

    #[test]
    fn a_test_of_the_same_name_in_another_binary_is_not_taken_for_run() {
        let with = listed("snob-cli::cache a_page_is_kept\n").unwrap();
        let without = listed("snob-engine::cache a_page_is_kept\n").unwrap();
        assert_eq!(
            only_in(&with, &without),
            Some((1, "binary_id(=snob-cli::cache)".to_string()))
        );
    }

    #[test]
    fn two_builds_that_run_the_same_tests_leave_nothing() {
        let listed = listed(SHIPPED).unwrap();
        assert_eq!(only_in(&listed, &listed), None);
        // What only the build as shipped runs is the first line's.
        assert_eq!(only_in(&Listed::new(), &listed), None);
    }

    #[test]
    fn a_line_that_is_no_test_is_refused() {
        assert!(listed("snob-core\n").is_err());
        assert!(listed("snob-core a test\n").is_err());
        assert!(listed("\u{1b}[35;1msnob-core\u{1b}[0m a_test\n").is_err());
        assert_eq!(listed("\n").unwrap(), Listed::new());
    }

    #[test]
    fn both_lists_and_the_run_take_the_target_and_the_filterset_alike() {
        let rest = vec!["--target".to_string(), "x-musl".to_string()];
        assert_eq!(
            nextest(&LIST, &[], &rest, Some("not binary(browser_pipe)")).shown(),
            "cargo nextest list --message-format oneline --color never --profile ci --workspace \
             --locked --target x-musl -E 'not binary(browser_pipe)'"
        );
        assert_eq!(
            nextest(&["run"], &["--all-features"], &[], None).shown(),
            "cargo nextest run --profile ci --workspace --all-features --locked"
        );
    }
}

mod common;
use common::{relative, repo_root, source_files};

const SEAM: [&str; 27] = [
    "scripted_window",
    "point_every_client_at",
    "SANDBOX_BASE",
    "sandbox_root",
    "ig_base_url",
    "--ig-base-url",
    "with_page",
    "mod sandbox",
    "Sandbox::under",
    "--test-root",
    "--instagram",
    "--simulate-system",
    "--browsers",
    "listing_browsers",
    "--fixed-storage",
    "fixing_storage",
    "--fixed-now",
    "fix_now",
    "--hidden-window",
    "hiding_windows",
    "at_one_scale",
    "pub mod hidden",
    "--still-reels",
    "still_reels",
    "--through-the-browser",
    "through_the_browser",
    "mod control",
];

#[test]
fn the_sandbox_seam_stays_behind_its_feature() {
    let Some(root) = repo_root() else {
        return;
    };

    let mut violations = Vec::new();
    for file in source_files(&root, &["rs"]) {
        let relative = relative(&root, &file);

        let under = |dir: &str| {
            relative.contains(&format!("/{dir}/")) || relative.contains(&format!("\\{dir}\\"))
        };
        let segments: Vec<&str> = relative.split(['/', '\\']).collect();
        let an_example = segments
            .iter()
            .take_while(|segment| **segment != "src")
            .any(|segment| *segment == "examples");
        if under("tests") || relative.ends_with("/tests.rs") || an_example {
            continue;
        }

        let Ok(contents) = std::fs::read_to_string(&file) else {
            continue;
        };
        violations.extend(unguarded_in(&relative, &contents));
    }

    assert!(
        violations.is_empty(),
        "{} line(s) put the sandbox seam in a released binary:\n{}",
        violations.len(),
        violations.join("\n")
    );
}

const FIXTURE: [&str; 6] = [
    "fixtures",
    "testing",
    "test_fixtures",
    "with_base_url",
    "unlimited",
    "record_from_store",
];

#[test]
fn the_fixtures_stay_behind_their_feature() {
    let Some(root) = repo_root() else {
        return;
    };

    let mut violations = Vec::new();
    for file in source_files(&root, &["rs"]) {
        let relative = relative(&root, &file);
        let under = |dir: &str| {
            relative.contains(&format!("/{dir}/")) || relative.contains(&format!("\\{dir}\\"))
        };
        let an_example = relative
            .split(['/', '\\'])
            .take_while(|segment| *segment != "src")
            .any(|segment| segment == "examples");
        if under("tests") || relative.ends_with("/tests.rs") || an_example {
            continue;
        }
        let Ok(contents) = std::fs::read_to_string(&file) else {
            continue;
        };
        violations.extend(fixtures_unguarded_in(&relative, &contents));
    }

    assert!(
        violations.is_empty(),
        "{} fixture(s) defined where a released binary compiles them; gate each \
         with #[cfg(any(test, feature = \"fixtures\"))]:\n{}",
        violations.len(),
        violations.join("\n")
    );
}

fn fixtures_unguarded_in(relative: &str, contents: &str) -> Vec<String> {
    let lines: Vec<&str> = contents.lines().collect();
    let mut violations = Vec::new();
    let mut number = 0;
    while number < lines.len() {
        let line = lines[number];
        let negated = line.contains("not(test") || line.contains("not(feature = \"fixtures\"");
        if (is_a_test_gate(line) || is_the_fixtures_gate(line)) && !negated {
            number += lines_in_the_item_after(&lines[number..]);
            continue;
        }
        number += 1;
        if line.trim_start().starts_with("//") {
            continue;
        }
        if defined_names(line).into_iter().any(is_a_fixture) {
            violations.push(format!("{relative}:{number}: {}", line.trim()));
        }
    }
    violations
}

fn defined_names(line: &str) -> Vec<&str> {
    let words: Vec<&str> = line
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .filter(|word| !word.is_empty())
        .collect();
    words
        .windows(2)
        .filter(|pair| pair[0] == "fn" || pair[0] == "mod")
        .map(|pair| pair[1])
        .collect()
}

fn is_a_fixture(name: &str) -> bool {
    name.contains("for_test") || FIXTURE.contains(&name)
}

fn is_the_fixtures_gate(line: &str) -> bool {
    line.contains("#[cfg(") && line.contains("feature = \"fixtures\"")
}

#[test]
fn the_guard_would_notice_an_ungated_fixture() {
    let gated = "\
/// Lifts the cooldown.
#[cfg(any(test, feature = \"fixtures\"))]
#[doc(hidden)]
pub fn clear_session_cooldown_for_test(account: &AccountPaths) -> Result<()> {
    Ok(())
}

#[cfg(any(test, feature = \"fixtures\"))]
#[doc(hidden)]
pub mod fixtures;

#[cfg(any(test, feature = \"fixtures\"))]
impl App {
    pub fn for_test_in_memory(client: IgClient) -> Self {
        todo!()
    }
}

#[cfg(test)]
mod test_fixtures;
";
    assert_eq!(
        fixtures_unguarded_in("x.rs", gated),
        Vec::<String>::new(),
        "a gated fixture is not a breach"
    );

    let bare = "\
impl App {
    /// An app wired by hand.
    #[doc(hidden)]
    pub fn for_test_at(client: IgClient) -> Self {
        todo!()
    }
}

#[doc(hidden)]
pub mod fixtures;

#[cfg(feature = \"testing\")]
pub fn with_base_url(self, base: Url) -> Self {
    self
}

pub fn clear_session_cooldown_for_test(account: &AccountPaths) {}

#[cfg(not(feature = \"fixtures\"))]
pub fn seed_sitting_for_test() {}
";
    assert_eq!(
        fixtures_unguarded_in("x.rs", bare),
        [
            "x.rs:4: pub fn for_test_at(client: IgClient) -> Self {",
            "x.rs:10: pub mod fixtures;",
            "x.rs:13: pub fn with_base_url(self, base: Url) -> Self {",
            "x.rs:17: pub fn clear_session_cooldown_for_test(account: &AccountPaths) {}",
            "x.rs:20: pub fn seed_sitting_for_test() {}",
        ],
        "ungated, behind the seam's gate or behind one that drops it from tests, each is one"
    );

    assert_eq!(
        fixtures_unguarded_in(
            "x.rs",
            "// the fn for_test_at helper\nfn not_for_tests() {}\n"
        ),
        ["x.rs:2: fn not_for_tests() {}"],
        "a comment defines nothing; a name that says it is for tests is one"
    );
}

fn unguarded_in(relative: &str, contents: &str) -> Vec<String> {
    let lines: Vec<&str> = contents.lines().collect();
    let mut violations = Vec::new();

    let mut number = 0;
    while number < lines.len() {
        let line = lines[number];

        if is_a_test_gate(line) {
            number += lines_in_the_item_after(&lines[number..]);
            continue;
        }

        number += 1;

        if line.trim_start().starts_with("//") {
            continue;
        }
        if !SEAM.iter().any(|name| line.contains(name)) {
            continue;
        }

        let mut guarded = false;
        for above in lines[..number].iter().rev() {
            if above.trim().is_empty() {
                break;
            }
            if is_the_feature_gate(above) {
                guarded = true;
                break;
            }
        }
        if !guarded {
            violations.push(format!("{relative}:{}: {}", number, line.trim()));
        }
    }

    violations
}

fn lines_in_the_item_after(rest: &[&str]) -> usize {
    let mut depth = 0i32;
    let mut opened = false;
    for (offset, line) in rest.iter().enumerate() {
        for byte in line.chars() {
            match byte {
                '{' => {
                    depth += 1;
                    opened = true;
                }
                '}' => depth -= 1,
                _ => {}
            }
        }
        if opened && depth <= 0 {
            return offset + 1;
        }
        if !opened && offset > 0 && line.trim_end().ends_with(';') {
            return offset + 1;
        }
    }
    rest.len()
}

fn is_the_feature_gate(line: &str) -> bool {
    line.contains("#[cfg(") && line.contains("feature = \"testing\"")
}

fn is_a_test_gate(line: &str) -> bool {
    let line = line.trim();
    line.starts_with("#[cfg(") && (line.contains("(test)") || line.contains("(test,"))
}

#[test]
fn the_guard_would_notice_an_unguarded_flag() {
    let guarded = "\
#[cfg(feature = \"testing\")]
#[arg(long, global = true)]
pub ig_base_url: Option<Url>,
";
    let bare = "\
/// Ask this server instead
pub ig_base_url: Option<Url>,
";
    let gate_with_test = "\
#[cfg(all(test, feature = \"testing\"))]
fn only_a_test_reaches(cli: &Cli) -> bool { cli.ig_base_url.is_some() }
";
    let borrowed_from_the_item_above = "\
#[cfg(feature = \"testing\")]
pub sandbox_root: Option<PathBuf>,

/// Ask this server instead of Instagram
pub ig_base_url: Option<Url>,
";

    assert!(
        unguarded_in("x.rs", guarded).is_empty(),
        "a guarded field is not a breach"
    );
    let bare_page = "\
/// The same client, sending through `page`.
pub fn with_page(mut self, page: Arc<dyn Page>) -> Self {
";
    assert_eq!(
        unguarded_in("x.rs", bare_page).len(),
        1,
        "a page handed in from outside is the seam too"
    );
    assert_eq!(
        unguarded_in("x.rs", bare).len(),
        1,
        "an unguarded one is, and this has to see it"
    );
    assert!(
        unguarded_in("x.rs", gate_with_test).is_empty(),
        "`all(test, feature = ...)` is the same gate spelled longer"
    );
    assert_eq!(
        unguarded_in("x.rs", borrowed_from_the_item_above),
        vec!["x.rs:5: pub ig_base_url: Option<Url>,".to_string()],
        "the guard above the blank line belongs to the field above it"
    );

    let a_gated_helper_then_an_unguarded_field = "#[cfg(test)]
fn a_helper() -> bool {
    true
}

/// Ask this server instead
pub ig_base_url: Option<Url>,
";
    assert_eq!(
        unguarded_in("x.rs", a_gated_helper_then_an_unguarded_field),
        vec!["x.rs:7: pub ig_base_url: Option<Url>,".to_string()],
        "a lone #[cfg(test)] item must not stop the walk for the rest of the file"
    );

    let the_trailing_test_module = "pub sandbox_root: Option<PathBuf>,

#[cfg(test)]
mod tests {
    fn uses_the_seam() -> &'static str {
        \"--ig-base-url\"
    }
}
";
    assert!(
        unguarded_in("x.rs", the_trailing_test_module)
            .iter()
            .all(|found| !found.contains("ig-base-url")),
        "the test module is test code and is not examined"
    );
}

#[test]
fn the_guard_would_notice_an_ungated_control_module_or_browser_flag() {
    for (bare, guarded) in [
        (
            "pub mod control;\n",
            "#[cfg(feature = \"testing\")]\npub mod control;\n",
        ),
        (
            "globals.push(\"--through-the-browser\".into());\n",
            "#[cfg(feature = \"testing\")]\nglobals.push(\"--through-the-browser\".into());\n",
        ),
    ] {
        assert_eq!(unguarded_in("x.rs", bare).len(), 1, "{bare}");
        assert!(unguarded_in("x.rs", guarded).is_empty(), "{guarded}");
    }
}

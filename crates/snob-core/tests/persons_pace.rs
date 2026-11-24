//! The person's pace is the Reels section's alone.
//!
//! `Pacer::clear_for_the_person` charges nothing and waits for nothing: a
//! cancel and a cooldown are all that stop a request paid with it (AGENTS.md,
//! "Hard lines", "Talking to Instagram"). Called anywhere else it would take
//! a list walk, the monitor or a follow off every budget at once, and compile
//! and pass every other test while it did. So this reads the source, as the
//! sibling guards do: the calls stand only where the section's asks are paid
//! (`client/ask.rs`, in their arms) and before each file of a reel
//! (`snob-engine`'s `reels/fetch.rs`, once it exists), and a reel's like
//! never shares an arm or a function with the write bucket's wait.

mod common;
use common::{relative, repo_root, source_files};

/// The method, as a call spells it.
const CALL: &str = ".clear_for_the_person(";

/// The method however it is named: a call, a path to it, a function taken.
const MENTION: &str = "clear_for_the_person";

/// Where it is defined, and tested.
const PACE: &str = "crates/snob-ig/src/pace.rs";

/// Where the section's asks are paid: each call on the line of its arm.
const ASK: &str = "crates/snob-ig/src/client/ask.rs";

/// The arms of `ask_page` that pay with it: the section's asks and a reel's
/// play report, each an arm of its own.
const ARMS: [&str; 2] = ["Ask::Reels(", "Ask::Played"];

/// The one alternative an arm paying with it may hold: a reel's like and its
/// undo, `Ask::Write` of either.
const LIKE_PAIR: &str = "Mutation::LikeReel | Mutation::UnlikeReel";

/// Where each file of a reel is fetched from the CDN, which has no pacer:
/// allowed before it exists, and once it does it must call it.
const FETCH: &str = "crates/snob-engine/src/reels/fetch.rs";

/// What pays the write bucket, or waits for it before a write.
const WRITE_PACE: [&str; 3] = [
    ".clear_to_send_write(",
    ".rested_for_a_write(",
    ".write_from_the_page(",
];

/// The like's two mutations, by their variants.
const LIKE: [&str; 2] = ["LikeReel", "UnlikeReel"];

#[test]
fn the_persons_pace_is_the_reels_sections_alone() {
    let Some(root) = repo_root() else {
        return; // packaged build, nothing to walk
    };
    let mut wrong = Vec::new();
    let mut walked = 0;
    for file in source_files(&root, &["rs"]) {
        let name = relative(&root, &file);
        let Ok(contents) = std::fs::read_to_string(&file) else {
            continue;
        };
        walked += 1;
        wrong.extend(misplaced_calls(&name, &contents));
        wrong.extend(likes_on_the_write_pace(&name, &contents));
    }
    assert!(walked > 100, "the walk read {walked} files");
    let fetch = root.join(FETCH);
    if let Ok(contents) = std::fs::read_to_string(&fetch) {
        assert!(
            contents.contains(CALL),
            "{FETCH} fetches a reel's files from the CDN, which has no pacer: \
             each has to be preceded by the person's pace, which stops it in a cooldown"
        );
    }
    let ask = std::fs::read_to_string(root.join(ASK)).unwrap_or_default();
    assert!(
        ask.contains(CALL),
        "{ASK} no longer pays the section's asks with the person's pace"
    );
    assert!(
        wrong.is_empty(),
        "{} line(s) pace something other than the Reels section as the person:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

/// The calls of `contents` (the file `name`) that are not where the
/// person's pace may be paid.
fn misplaced_calls(name: &str, contents: &str) -> Vec<String> {
    if name == PACE || name == FETCH || name == "crates/snob-core/tests/persons_pace.rs" {
        return Vec::new();
    }
    contents
        .lines()
        .enumerate()
        .filter(|(_, line)| line.contains(MENTION) && !line.trim_start().starts_with("//"))
        .filter(|(_, line)| !(name == ASK && on_an_allowed_arm(line)))
        .map(|(index, line)| format!("{name}:{}: {}", index + 1, line.trim()))
        .collect()
}

/// Whether `line` is an arm of the section's own, with the call after its
/// `=>`: an arm whose pattern names nothing else beside it (`Ask::Reels(_) |
/// Ask::Query { .. }` would take every query off the budgets).
fn on_an_allowed_arm(line: &str) -> bool {
    let Some((head, _)) = line.split_once("=>") else {
        return false;
    };
    let head = head.trim().replace(LIKE_PAIR, "LIKES");
    if head.contains('|') {
        return false;
    }
    ARMS.iter().any(|arm| head.starts_with(arm))
        || (head.starts_with("Ask::Write")
            && (head.contains("LIKES") || LIKE.iter().any(|variant| names_variant(&head, variant))))
}

/// A line naming a like's mutation in the same arm, or the same function
/// body outside any arm, as a line that pays or waits for the write bucket.
fn likes_on_the_write_pace(name: &str, contents: &str) -> Vec<String> {
    if name == "crates/snob-core/tests/persons_pace.rs" {
        return Vec::new();
    }
    let lines: Vec<&str> = contents.lines().collect();
    let mut found = Vec::new();
    for (start, end) in functions(&lines) {
        let span = start..=end;
        let pace: Vec<usize> = span
            .clone()
            .filter(|i| WRITE_PACE.iter().any(|call| lines[*i].contains(call)))
            .collect();
        let like: Vec<usize> = span
            .filter(|i| LIKE.iter().any(|variant| names_variant(lines[*i], variant)))
            .collect();
        for l in &like {
            for p in &pace {
                let (arm_l, arm_p) = (arm_of(&lines, start, *l), arm_of(&lines, start, *p));
                if arm_l == start || arm_p == start || arm_l == arm_p {
                    found.push(format!(
                        "{name}:{}: {} (beside {name}:{}: {})",
                        l + 1,
                        lines[*l].trim(),
                        p + 1,
                        lines[*p].trim()
                    ));
                }
            }
        }
    }
    found
}

/// Whether `line` names `variant` as a whole word: `UnlikeReel` is not a
/// `LikeReel`.
fn names_variant(line: &str, variant: &str) -> bool {
    line.match_indices(variant).any(|(at, _)| {
        let before = line[..at].chars().next_back();
        let after = line[at + variant.len()..].chars().next();
        !before.is_some_and(|c| c.is_alphanumeric() || c == '_')
            && !after.is_some_and(|c| c.is_alphanumeric() || c == '_')
    })
}

/// The functions of `lines`, as rustfmt lays them out: from a line opening
/// one to the next line closing it at its indentation.
fn functions(lines: &[&str]) -> Vec<(usize, usize)> {
    let mut spans = Vec::new();
    for (start, line) in lines.iter().enumerate() {
        let trimmed = line.trim_start();
        let opens = ["fn ", "pub fn ", "async fn ", "pub async fn "]
            .iter()
            .any(|head| trimmed.starts_with(head))
            || (trimmed.starts_with("pub(") && trimmed.contains(" fn "));
        if !opens || trimmed.ends_with(';') {
            continue;
        }
        let indent = line.len() - trimmed.len();
        let close = format!("{}}}", " ".repeat(indent));
        let end = lines[start..]
            .iter()
            .position(|l| l.trim_end() == close)
            .map_or(lines.len() - 1, |at| start + at);
        spans.push((start, end));
    }
    spans
}

/// The line that opens the match arm `at` is in: the nearest line from
/// `start` up to `at` holding `=>`, or `start` itself, the function's
/// opening, when there is none.
fn arm_of(lines: &[&str], start: usize, at: usize) -> usize {
    (start..=at)
        .rev()
        .find(|i| lines[*i].contains("=>"))
        .unwrap_or(start)
}

/// The guard finds what it is looking for when it is there.
#[test]
fn the_guard_sees_the_persons_pace_and_the_like_where_they_must_not_be() {
    let planted = "        self.pacer.clear_for_the_person().await?;\n";
    assert_eq!(
        misplaced_calls("crates/snob-cli/src/commands/list.rs", planted).len(),
        1
    );
    assert_eq!(
        misplaced_calls("crates/snob-engine/src/watch/tick.rs", planted).len(),
        1
    );
    assert_eq!(
        misplaced_calls(ASK, planted).len(),
        1,
        "an ask.rs line outside the arms"
    );
    let in_its_arm = "            Ask::Reels(_) => self.pacer.clear_for_the_person().await?,\n";
    assert!(misplaced_calls(ASK, in_its_arm).is_empty());
    let a_play_report = "            Ask::Played(_) => self.pacer.clear_for_the_person().await?,\n";
    assert!(misplaced_calls(ASK, a_play_report).is_empty());
    let like_arm = "            Ask::Write { mutation: Mutation::LikeReel | Mutation::UnlikeReel, .. } => self.pacer.clear_for_the_person().await?,\n";
    assert!(misplaced_calls(ASK, like_arm).is_empty());
    for widened in [
        "            Ask::Reels(_) | Ask::Query { .. } => self.pacer.clear_for_the_person().await?,\n",
        "            Ask::Played(_) | Ask::Rest(_) => self.pacer.clear_for_the_person().await?,\n",
        "            _ => self.pacer.clear_for_the_person().await?,\n",
        "            Ask::Write { .. } => self.pacer.clear_for_the_person().await?, // LikeReel\n",
        "            if mutation != Mutation::LikeReel { self.pacer.clear_for_the_person().await?; }\n",
    ] {
        assert_eq!(misplaced_calls(ASK, widened).len(), 1, "{widened}");
    }
    let by_path = "        Pacer::clear_for_the_person(&self.pacer).await?;\n";
    assert_eq!(
        misplaced_calls("crates/snob-engine/src/watch/tick.rs", by_path).len(),
        1
    );
    let said = "    /// paid as the person's pace (`Pacer::clear_for_the_person`).\n";
    assert!(misplaced_calls("crates/snob-ig/src/web.rs", said).is_empty());

    let one_arm = r#"
    async fn paid(&self, ask: Ask) -> Result<(), IgError> {
        match ask {
            Ask::Write { mutation, .. } => {
                if mutation == Mutation::LikeReel {
                    tracing::debug!("a like");
                }
                self.pacer.clear_to_send_write().await?;
            }
            _ => {}
        }
    }
"#;
    assert_eq!(
        likes_on_the_write_pace("crates/snob-ig/src/client/ask.rs", one_arm).len(),
        1
    );

    let one_body = r#"
    pub async fn like_from_the_page(&self, reel: LikedReel) -> Result<(), IgError> {
        let mutation = Mutation::UnlikeReel;
        self.pacer.rested_for_a_write().await?;
        Ok(())
    }
"#;
    assert_eq!(
        likes_on_the_write_pace("crates/snob-ig/src/client/write.rs", one_body).len(),
        1
    );

    let apart = r#"
    async fn paid(&self, ask: Ask) -> Result<(), IgError> {
        match ask {
            Ask::Write { mutation: Mutation::LikeReel | Mutation::UnlikeReel, .. } => {
                self.pacer.clear_for_the_person().await?;
            }
            Ask::Write { .. } => {
                self.pacer.clear_to_send_write().await?;
            }
            _ => {}
        }
    }
"#;
    assert!(likes_on_the_write_pace("crates/snob-ig/src/client/ask.rs", apart).is_empty());
    assert!(names_variant("Mutation::LikeReel,", "LikeReel"));
    assert!(!names_variant("Mutation::UnlikeReel,", "LikeReel"));
    assert!(!names_variant("LikeReels", "LikeReel"));
}

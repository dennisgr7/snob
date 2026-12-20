mod common;
use common::{relative, repo_root, source_files};

const CALL: &str = ".clear_for_the_person(";

const MENTION: &str = "clear_for_the_person";

const PACE: &str = "crates/snob-ig/src/pace.rs";

const ASK: &str = "crates/snob-ig/src/client/ask.rs";

const ARMS: [&str; 4] = [
    "Ask::Reels(",
    "Ask::Played",
    "Ask::StorySeen(",
    "Ask::StoryPlayed(",
];

const PRESSES: [&str; 2] = [
    "Mutation::LikeReel | Mutation::UnlikeReel | Mutation::LikePost | Mutation::UnlikePost \
     | Mutation::SavePost | Mutation::UnsavePost | Mutation::UndoRepost | Mutation::LikeStory \
     | Mutation::UnlikeStory",
    "Mutation::LikeReel | Mutation::UnlikeReel",
];

const FETCHES: [&str; 2] = [
    "crates/snob-engine/src/reels/fetch.rs",
    "crates/snob-engine/src/reels/save.rs",
];

const WRITE_PACE: [&str; 4] = [
    ".clear_to_send_write(",
    ".clear_to_send_pressed_write(",
    ".rested_for_a_write(",
    ".write_from_the_page(",
];

const LIKE: [&str; 9] = [
    "LikeReel",
    "UnlikeReel",
    "LikePost",
    "UnlikePost",
    "SavePost",
    "UnsavePost",
    "UndoRepost",
    "LikeStory",
    "UnlikeStory",
];

#[test]
fn the_persons_pace_is_the_reels_sections_alone() {
    let Some(root) = repo_root() else {
        return;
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
    for fetch in FETCHES {
        if let Ok(contents) = std::fs::read_to_string(root.join(fetch)) {
            assert!(
                contents.contains(CALL),
                "{fetch} fetches a reel's files from the CDN, which has no pacer: \
                 each has to be preceded by the person's pace, which stops it in a cooldown"
            );
        }
    }
    let ask = std::fs::read_to_string(root.join(ASK)).unwrap_or_default();
    assert!(
        ask.contains(CALL),
        "{ASK} no longer pays the section's asks with the person's pace"
    );
    assert!(
        wrong.is_empty(),
        "{} line(s) pace something other than the Reels section as the person. \
         `Pacer::clear_for_the_person` charges nothing and waits for nothing, so called elsewhere \
         it would take a list walk, the monitor or a follow off every budget at once \
         (docs/instagram.md, \"Pace\"). Pay with it only where the section's asks are paid, a \
         person's press on a post, a story the app showed alone and before each file of a reel; \
         a repost is never on it:\n{}",
        wrong.len(),
        wrong.join("\n")
    );
}

fn misplaced_calls(name: &str, contents: &str) -> Vec<String> {
    if name == PACE || FETCHES.contains(&name) || name == "crates/snob-core/tests/persons_pace.rs" {
        return Vec::new();
    }
    let lines: Vec<&str> = contents.lines().collect();
    lines
        .iter()
        .enumerate()
        .filter(|(_, line)| line.contains(MENTION) && !line.trim_start().starts_with("//"))
        .filter(|(index, _)| !(name == ASK && on_an_allowed_arm(&lines, *index)))
        .map(|(index, line)| format!("{name}:{}: {}", index + 1, line.trim()))
        .collect()
}

fn on_an_allowed_arm(lines: &[&str], at: usize) -> bool {
    let Some(head) = head_of(lines, at) else {
        return false;
    };
    let head = PRESSES
        .iter()
        .fold(head, |head, presses| head.replace(presses, "LIKES"));
    if head.contains('|') {
        return false;
    }
    ARMS.iter().any(|arm| head.starts_with(arm))
        || (head.starts_with("Ask::Write")
            && (head.contains("LIKES") || LIKE.iter().any(|variant| names_variant(&head, variant))))
}

fn head_of(lines: &[&str], at: usize) -> Option<String> {
    let (head, _) = lines[at].split_once("=>")?;
    let mut parts = vec![head.trim()];
    if head.trim_start().starts_with('}') {
        let mut opened = None;
        for index in (0..at).rev() {
            let line = lines[index].trim();
            if line.contains("=>") || line.ends_with(';') || line.ends_with('}') {
                return None;
            }
            parts.push(line);
            if line.ends_with('{') {
                opened = Some(index);
                break;
            }
        }
        opened?;
    }
    parts.reverse();
    Some(
        parts
            .join(" ")
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" "),
    )
}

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

fn names_variant(line: &str, variant: &str) -> bool {
    line.match_indices(variant).any(|(at, _)| {
        let before = line[..at].chars().next_back();
        let after = line[at + variant.len()..].chars().next();
        !before.is_some_and(|c| c.is_alphanumeric() || c == '_')
            && !after.is_some_and(|c| c.is_alphanumeric() || c == '_')
    })
}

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

fn arm_of(lines: &[&str], start: usize, at: usize) -> usize {
    let pattern = |line: &str| {
        let line = line.trim_end();
        !(line.ends_with(';') || line.ends_with('{'))
    };
    let closes = (at..lines.len()).find(|i| lines[*i].contains("=>") || !pattern(lines[*i]));
    if let Some(close) = closes
        && close > at
        && lines[close].contains("=>")
        && lines[close].trim_start().starts_with('}')
    {
        return close;
    }
    (start..=at)
        .rev()
        .find(|i| lines[*i].contains("=>"))
        .unwrap_or(start)
}

#[test]
fn the_guard_sees_the_persons_pace_and_the_like_where_they_must_not_be() {
    let planted = "        self.pacer.clear_for_the_person().await?;\n";
    assert_eq!(
        misplaced_calls("crates/snob-cli/src/commands/list.rs", planted).len(),
        1
    );
    assert_eq!(
        misplaced_calls("crates/snob-engine/src/automation/monitor/tick.rs", planted).len(),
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
    let spread = concat!(
        "            Ask::Write {\n",
        "                mutation: Mutation::LikeReel | Mutation::UnlikeReel,\n",
        "                ..\n",
        "            } => self.pacer.clear_for_the_person().await?,\n",
    );
    assert!(misplaced_calls(ASK, spread).is_empty());
    let presses = concat!(
        "            Ask::Write {\n",
        "                mutation:\n",
        "                    Mutation::LikeReel\n",
        "                    | Mutation::UnlikeReel\n",
        "                    | Mutation::LikePost\n",
        "                    | Mutation::UnlikePost\n",
        "                    | Mutation::SavePost\n",
        "                    | Mutation::UnsavePost\n",
        "                    | Mutation::UndoRepost\n",
        "                    | Mutation::LikeStory\n",
        "                    | Mutation::UnlikeStory,\n",
        "                ..\n",
        "            } => self.pacer.clear_for_the_person().await?,\n",
    );
    assert!(misplaced_calls(ASK, presses).is_empty());
    let with_a_follow = presses.replace(
        "Mutation::UnlikeStory,",
        "Mutation::UnlikeStory | Mutation::Follow,",
    );
    assert_eq!(misplaced_calls(ASK, &with_a_follow).len(), 1);
    let with_a_repost = presses.replace(
        "Mutation::SavePost\n",
        "Mutation::SavePost | Mutation::Repost\n",
    );
    assert_eq!(misplaced_calls(ASK, &with_a_repost).len(), 1);
    let a_repost = concat!(
        "            Ask::Write {\n",
        "                mutation: Mutation::Repost,\n",
        "                ..\n",
        "            } => self.pacer.clear_for_the_person().await?,\n",
    );
    assert_eq!(misplaced_calls(ASK, a_repost).len(), 1);
    for widened in [
        concat!(
            "            Ask::Write { .. }\n",
            "            | Ask::Query { .. } => self.pacer.clear_for_the_person().await?,\n",
        ),
        concat!(
            "            Ask::Played(_)\n",
            "            | Ask::Write {\n",
            "                mutation: Mutation::LikeReel,\n",
            "                ..\n",
            "            } => self.pacer.clear_for_the_person().await?,\n",
        ),
        concat!(
            "            Ask::Write {\n",
            "                mutation: Mutation::LikeReel | Mutation::Follow,\n",
            "                ..\n",
            "            } => self.pacer.clear_for_the_person().await?,\n",
        ),
        concat!(
            "            Ask::Write {\n",
            "                mutation, ..\n",
            "            } => self.pacer.clear_for_the_person().await?, // LikeReel\n",
        ),
        concat!(
            "        let x = Mutation::LikeReel;\n",
            "        } => self.pacer.clear_for_the_person().await?,\n",
        ),
    ] {
        assert_eq!(misplaced_calls(ASK, widened).len(), 1, "{widened}");
    }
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
        misplaced_calls("crates/snob-engine/src/automation/monitor/tick.rs", by_path).len(),
        1
    );
    let saved = "        client.pacer().clear_for_the_person().await?;\n";
    assert!(misplaced_calls("crates/snob-engine/src/reels/save.rs", saved).is_empty());
    assert_eq!(
        misplaced_calls("crates/snob-engine/src/actions/posts/save.rs", saved).len(),
        1,
        "a post's save is no reel's"
    );
    let said = "    /// paid as the person's pace (`Pacer::clear_for_the_person`).\n";
    assert!(misplaced_calls("crates/snob-ig/src/web/reels.rs", said).is_empty());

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

    let spread_apart = r#"
    async fn paid(&self, ask: Ask) -> Result<(), IgError> {
        match ask {
            Ask::Asset { .. } => {
                self.pacer.clear_to_send_write().await?;
            }
            Ask::Write {
                mutation: Mutation::LikeReel | Mutation::UnlikeReel,
                ..
            } => self.pacer.clear_for_the_person().await?,
            Ask::Write { .. } => self.pacer.clear_to_send_write().await?,
            _ => {}
        }
    }
"#;
    assert!(likes_on_the_write_pace("crates/snob-ig/src/client/ask.rs", spread_apart).is_empty());
    let spread_together = r#"
    async fn paid(&self, ask: Ask) -> Result<(), IgError> {
        match ask {
            Ask::Write {
                mutation: Mutation::LikeReel | Mutation::UnlikeReel,
                ..
            } => self.pacer.clear_to_send_write().await?,
            _ => {}
        }
    }
"#;
    assert_eq!(
        likes_on_the_write_pace("crates/snob-ig/src/client/ask.rs", spread_together).len(),
        1
    );
    assert!(names_variant("Mutation::LikeReel,", "LikeReel"));
    assert!(!names_variant("Mutation::UnlikeReel,", "LikeReel"));
    assert!(!names_variant("LikeReels", "LikeReel"));
}

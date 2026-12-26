mod common;
use std::collections::BTreeMap;
use std::path::Path;

use common::{is_test_file, production_lines, relative, repo_root, source_files, test_modules};

const UI: &str = "apps/desktop/src/ui/";
const TOKENS: &str = "apps/desktop/src/theme/tokens.rs";
const SEMANTIC: &str = "apps/desktop/src/theme/semantic.rs";
const MOTION: &str = "apps/desktop/src/theme/motion.rs";
const PARTS: &str = "apps/desktop/src/ui/parts.rs";
const THIS_FILE: &str = "crates/snob-core/tests/design.rs";

const KIT: [&str; 11] = [
    "apps/desktop/src/ui/arrive.rs",
    "apps/desktop/src/ui/assets.rs",
    "apps/desktop/src/ui/glow.rs",
    "apps/desktop/src/ui/lively.rs",
    "apps/desktop/src/ui/look.rs",
    "apps/desktop/src/ui/parts.rs",
    "apps/desktop/src/ui/parts/",
    "apps/desktop/src/ui/pictures.rs",
    "apps/desktop/src/ui/scroll.rs",
    "apps/desktop/src/ui/toast.rs",
    "apps/desktop/src/ui/turns.rs",
];

const SCHEME: &str = "a choice by `Scheme`";
const COLOR: &str = "a color";
const SHADOW: &str = "a shadow";
const TIME: &str = "a time without a name";

const ROWS: [(&str, &str, &str); 8] = [
    (
        "apps/desktop/src/ui/screens/automation_editor.rs",
        SHADOW,
        "a step on the canvas, whose size follows the zoom",
    ),
    (
        "apps/desktop/src/ui/screens/automations.rs",
        SCHEME,
        "the strength of the drifting grid behind the introduction, a drawing of its own",
    ),
    (
        "apps/desktop/src/ui/screens/automations.rs",
        SHADOW,
        "the editor's panels over its canvas",
    ),
    (
        "apps/desktop/src/ui/screens/feed.rs",
        SHADOW,
        "the stories tray's arrows",
    ),
    (
        "apps/desktop/src/ui/screens/people.rs",
        SHADOW,
        "the sheet of filters in a narrow window",
    ),
    (
        "apps/desktop/src/ui/screens/search.rs",
        SCHEME,
        "the strength of the rings behind the introduction, a drawing of its own",
    ),
    (
        "apps/desktop/src/ui/screens/settings.rs",
        SCHEME,
        "GitHub's mark, white on a dark panel and black on a light one",
    ),
    (
        "apps/desktop/src/ui/screens/settings.rs",
        COLOR,
        "GitHub's mark, which is black or white and never another color",
    ),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Space,
    Words,
    Weight,
    Tint,
    Radius,
    Button,
    Hover,
    Heading,
}

const KINDS: [Kind; 8] = [
    Kind::Space,
    Kind::Words,
    Kind::Weight,
    Kind::Tint,
    Kind::Radius,
    Kind::Button,
    Kind::Hover,
    Kind::Heading,
];

const LEFT: [(&str, [usize; 8]); 32] = [
    ("detached.rs", [0, 1, 0, 0, 0, 0, 0, 0]),
    ("frame.rs", [8, 5, 2, 3, 0, 3, 1, 0]),
    ("menu.rs", [7, 11, 3, 0, 0, 1, 0, 0]),
    ("overlays.rs", [16, 16, 2, 1, 1, 3, 0, 0]),
    ("palette.rs", [11, 5, 2, 0, 0, 1, 0, 0]),
    ("rail.rs", [0, 0, 0, 1, 1, 1, 0, 0]),
    ("screens/automation_dialogs.rs", [16, 20, 2, 1, 0, 1, 0, 1]),
    ("screens/automation_editor.rs", [33, 18, 7, 9, 1, 3, 0, 2]),
    ("screens/automation_menu.rs", [0, 1, 0, 0, 0, 0, 0, 0]),
    ("screens/automation_page.rs", [27, 13, 7, 4, 0, 1, 1, 1]),
    ("screens/automations.rs", [23, 6, 3, 3, 0, 1, 0, 1]),
    ("screens/changes.rs", [4, 12, 4, 2, 0, 2, 0, 0]),
    ("screens/comments.rs", [19, 21, 4, 2, 0, 2, 1, 0]),
    ("screens/failed.rs", [4, 4, 1, 0, 0, 1, 0, 0]),
    ("screens/feed.rs", [22, 7, 2, 3, 0, 5, 0, 0]),
    ("screens/home.rs", [36, 31, 11, 0, 0, 1, 0, 4]),
    ("screens/mod.rs", [3, 0, 0, 0, 0, 0, 0, 0]),
    ("screens/paste.rs", [15, 7, 3, 2, 0, 1, 0, 1]),
    ("screens/people.rs", [22, 18, 4, 3, 0, 2, 1, 2]),
    ("screens/post.rs", [40, 27, 5, 9, 0, 9, 0, 1]),
    ("screens/profile.rs", [55, 22, 6, 4, 0, 5, 3, 1]),
    ("screens/reels.rs", [22, 17, 4, 7, 0, 2, 1, 1]),
    ("screens/reels_comments.rs", [14, 3, 1, 0, 0, 1, 0, 1]),
    ("screens/search.rs", [7, 2, 1, 2, 0, 0, 0, 0]),
    ("screens/settings.rs", [76, 22, 8, 2, 5, 7, 0, 2]),
    ("screens/settings/clients.rs", [2, 0, 0, 0, 0, 0, 0, 0]),
    ("screens/splash.rs", [0, 0, 1, 0, 0, 0, 0, 0]),
    ("screens/start.rs", [3, 1, 1, 0, 0, 0, 0, 0]),
    ("screens/stories.rs", [27, 14, 3, 8, 0, 5, 0, 0]),
    ("screens/waiting.rs", [2, 1, 0, 0, 0, 0, 0, 0]),
    ("screens/welcome.rs", [0, 2, 2, 0, 0, 0, 0, 1]),
    ("start_offer.rs", [0, 2, 0, 0, 0, 0, 0, 0]),
];

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Self::Space => "space",
            Self::Words => "text size or line",
            Self::Weight => "font weight",
            Self::Tint => "tint",
            Self::Radius => "radius",
            Self::Button => "button made by hand",
            Self::Hover => "hover made by hand",
            Self::Heading => "heading made by hand",
        }
    }
}

const SPACES: [&str; 17] = [
    "gap", "gap_x", "gap_y", "p", "px", "py", "pt", "pb", "pl", "pr", "m", "mx", "my", "mt", "mb",
    "ml", "mr",
];

const CORNERS: [&str; 9] = [
    "rounded",
    "rounded_t",
    "rounded_b",
    "rounded_l",
    "rounded_r",
    "rounded_tl",
    "rounded_tr",
    "rounded_bl",
    "rounded_br",
];

const SIZED_WORDS: [&str; 7] = [
    "text_xs",
    "text_sm",
    "text_base",
    "text_lg",
    "text_xl",
    "text_2xl",
    "text_3xl",
];

const WEIGHTED_WORDS: [&str; 6] = [
    "font_normal",
    "font_medium",
    "font_semibold",
    "font_bold",
    "font_extrabold",
    "font_black",
];

const COLORS_BY_HAND: [&str; 7] = [
    "Rgb::hex",
    "Rgb",
    "rgb",
    "rgba",
    "hsla",
    "gpui_kit::white",
    "gpui_kit::black",
];

struct Joined {
    text: String,
    starts: Vec<(usize, usize)>,
}

impl Joined {
    fn of(contents: &str) -> Self {
        let mut text = String::new();
        let mut starts = Vec::new();
        for (number, line) in production_lines(contents) {
            starts.push((text.len(), number));
            text.push_str(line);
            text.push('\n');
        }
        Self { text, starts }
    }

    fn line(&self, at: usize) -> usize {
        let after = self.starts.partition_point(|(start, _)| *start <= at);
        self.starts[after.saturating_sub(1)].1
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Call {
    line: usize,
    name: String,
    arguments: String,
}

impl Call {
    fn shown(&self) -> String {
        format!("{}({})", self.name, self.arguments)
    }
}

fn in_a_name(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn arguments(rest: &str) -> Option<String> {
    let mut depth = 0usize;
    for (at, c) in rest.char_indices() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    let inside = rest[1..at].split_whitespace().collect::<Vec<_>>().join(" ");
                    return Some(inside.trim_end_matches(',').to_string());
                }
            }
            _ => {}
        }
    }
    None
}

fn calls(joined: &Joined, name: &str) -> Vec<Call> {
    joined
        .text
        .match_indices(name)
        .filter(|(at, _)| {
            let before = joined.text[..*at].chars().next_back();
            name.starts_with('.') || !before.is_some_and(|c| in_a_name(c) || c == '.')
        })
        .filter_map(|(at, _)| {
            let rest = &joined.text[at + name.len()..];
            rest.starts_with('(')
                .then(|| arguments(rest))
                .flatten()
                .map(|arguments| Call {
                    line: joined.line(at),
                    name: name.to_string(),
                    arguments,
                })
        })
        .collect()
}

fn numbers(expression: &str) -> Vec<f32> {
    let mut found = Vec::new();
    let mut before = ' ';
    let mut rest = expression;
    while let Some(c) = rest.chars().next() {
        if c.is_ascii_digit() && !in_a_name(before) && before != '.' {
            let end = rest
                .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '_'))
                .unwrap_or(rest.len());
            let written = rest[..end].replace('_', "");
            if let Ok(number) = written.trim_end_matches('.').parse::<f32>()
                && number != 0.0
            {
                found.push(number);
            }
            before = '0';
            rest = &rest[end..];
        } else {
            before = c;
            rest = &rest[c.len_utf8()..];
        }
    }
    found
}

fn last_argument(arguments: &str) -> &str {
    let mut depth = 0usize;
    let mut start = 0;
    for (at, c) in arguments.char_indices() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => start = at + 1,
            _ => {}
        }
    }
    arguments[start..].trim()
}

fn by_hand(contents: &str) -> Vec<(Kind, Call)> {
    let joined = Joined::of(contents);
    let mut found = Vec::new();
    let mut take = |kind: Kind, name: &str, keeps: &dyn Fn(&Call) -> bool| {
        found.extend(
            calls(&joined, name)
                .into_iter()
                .filter(keeps)
                .map(|call| (kind, call)),
        );
    };
    let numbered = |call: &Call| !numbers(&call.arguments).is_empty();
    let always = |_: &Call| true;
    for name in SPACES {
        take(Kind::Space, &format!(".{name}"), &numbered);
    }
    for name in ["text_size", "line_height"] {
        take(Kind::Words, &format!(".{name}"), &numbered);
    }
    for name in SIZED_WORDS {
        take(Kind::Words, &format!(".{name}"), &always);
    }
    take(Kind::Weight, ".font_weight", &always);
    for name in WEIGHTED_WORDS {
        take(Kind::Weight, &format!(".{name}"), &always);
    }
    for name in ["color_at", "Lively::tint"] {
        take(Kind::Tint, name, &|call| {
            !numbers(last_argument(&call.arguments)).is_empty()
        });
    }
    for name in CORNERS {
        take(Kind::Radius, &format!(".{name}"), &numbered);
    }
    take(Kind::Button, "Button::new", &always);
    take(Kind::Hover, ".hover", &always);
    for (at, _) in joined.text.match_indices("Role::Heading") {
        found.push((
            Kind::Heading,
            Call {
                line: joined.line(at),
                name: "Role::Heading".into(),
                arguments: String::new(),
            },
        ));
    }
    found.extend(preset_steps(&joined));
    found.sort_by_key(|(kind, call)| (*kind, call.line));
    found
}

fn preset_steps(joined: &Joined) -> Vec<(Kind, Call)> {
    let mut found = Vec::new();
    for (names, kind) in [(&SPACES[..], Kind::Space), (&CORNERS[..], Kind::Radius)] {
        for name in names {
            let start = format!(".{name}_");
            for (at, _) in joined.text.match_indices(&start) {
                let rest = &joined.text[at + start.len()..];
                let step: String = rest.chars().take_while(|c| in_a_name(*c)).collect();
                let preset = match kind {
                    Kind::Space => step.starts_with(|c: char| c.is_ascii_digit() && c != '0'),
                    _ => ["xs", "sm", "md", "lg", "xl", "2xl", "3xl"].contains(&step.as_str()),
                };
                if preset && rest[step.len()..].starts_with("()") {
                    found.push((
                        kind,
                        Call {
                            line: joined.line(at),
                            name: format!("{start}{step}"),
                            arguments: String::new(),
                        },
                    ));
                }
            }
        }
    }
    found
}

fn never(contents: &str) -> Vec<(&'static str, Call)> {
    let joined = Joined::of(contents);
    let mut found = Vec::new();
    for name in COLORS_BY_HAND {
        let written = calls(&joined, name).into_iter().filter(|call| {
            name.starts_with("gpui_kit::") || {
                let first = call.arguments.trim_start().chars().next();
                first.is_some_and(|c| c.is_ascii_digit())
            }
        });
        found.extend(written.map(|call| (COLOR, call)));
    }
    for (at, _) in joined.text.match_indices(".shadow_") {
        let name: String = joined.text[at..]
            .chars()
            .take_while(|c| in_a_name(*c) || *c == '.')
            .collect();
        found.push((
            SHADOW,
            Call {
                line: joined.line(at),
                name,
                arguments: String::new(),
            },
        ));
    }
    for name in ["Scheme::Light", "Scheme::Dark"] {
        for (at, _) in joined.text.match_indices(name) {
            found.push((
                SCHEME,
                Call {
                    line: joined.line(at),
                    name: name.into(),
                    arguments: String::new(),
                },
            ));
        }
    }
    let named = |at: usize| {
        let before = &joined.text[..at];
        let start = before.rfind([';', '{', '}']).map_or(0, |end| end + 1);
        before[start..].contains("const ")
    };
    for name in ["Duration::from_millis", "Duration::from_secs_f32"] {
        for (at, _) in joined.text.match_indices(name) {
            let Some(arguments) = arguments(&joined.text[at + name.len()..]) else {
                continue;
            };
            let line = joined.line(at);
            if !numbers(&arguments).is_empty() && !named(at) {
                found.push((
                    TIME,
                    Call {
                        line,
                        name: name.into(),
                        arguments,
                    },
                ));
            }
        }
    }
    found.sort_by_key(|(what, call)| (*what, call.line));
    found
}

#[derive(Debug, PartialEq)]
struct Role {
    name: String,
    size: f32,
    line: f32,
    weight: String,
}

struct Tokens {
    space: Vec<(String, f32)>,
    radius: Vec<(String, f32)>,
    media: Vec<(String, f32)>,
    words: Vec<Role>,
}

fn constants(source: &str, module: &str) -> Vec<(String, f32)> {
    source
        .lines()
        .skip_while(|line| *line != format!("pub mod {module} {{"))
        .take_while(|line| *line != "}")
        .filter_map(|line| {
            let (name, value) = line.trim().strip_prefix("pub const ")?.split_once(':')?;
            let (_, value) = value.split_once('=')?;
            match numbers(value)[..] {
                [value] => Some((name.to_string(), value)),
                _ => None,
            }
        })
        .collect()
}

impl Tokens {
    fn read(source: &str) -> Self {
        let words = source
            .lines()
            .filter_map(|line| {
                let (name, set) = line
                    .trim()
                    .strip_prefix("Self::")?
                    .split_once(" => Type::of(")?;
                let (measures, weight) = set.split_once("FontWeight::")?;
                match numbers(measures)[..] {
                    [size, line] => Some(Role {
                        name: name.to_string(),
                        size,
                        line,
                        weight: weight.trim_end_matches([')', ',']).to_string(),
                    }),
                    _ => None,
                }
            })
            .collect();
        Self {
            space: constants(source, "space"),
            radius: constants(source, "shape")
                .into_iter()
                .filter(|(name, _)| name.ends_with("_RADIUS") && name != "KEY_RADIUS")
                .collect(),
            media: constants(source, "media"),
            words,
        }
    }

    fn worded(&self, fits: impl Fn(&Role) -> bool) -> String {
        listed(
            self.words
                .iter()
                .filter(|role| fits(role))
                .map(|role| format!("`.worded(Words::{})`", role.name)),
        )
    }

    fn for_call(&self, kind: Kind, call: &Call) -> String {
        let written = numbers(&call.arguments);
        match kind {
            Kind::Space if written.is_empty() => "a step of `space::` in theme/tokens.rs".into(),
            Kind::Space => each(&written, |v| nearest("space", &self.space, v)),
            Kind::Radius if written.is_empty() || call.arguments.contains("RADIUS") => {
                "a radius of `shape::` in theme/tokens.rs, as it is".into()
            }
            Kind::Radius => each(&written, |v| nearest("shape", &self.radius, v)),
            Kind::Words => {
                let of_a_line = call.name == ".line_height";
                let measure = |role: &Role| if of_a_line { role.line } else { role.size };
                let steps: Vec<(String, f32)> = self
                    .words
                    .iter()
                    .map(|role| (role.name.clone(), measure(role)))
                    .collect();
                each(&written, |v| {
                    let sizes: Vec<f32> = around(&steps, v).iter().map(|(_, v)| *v).collect();
                    self.worded(|role| sizes.contains(&measure(role)))
                })
            }
            Kind::Weight => {
                let named =
                    self.worded(|role| call.arguments == format!("FontWeight::{}", role.weight));
                if named.is_empty() {
                    "`.worded(Words::…)`, which sets the weight too".into()
                } else {
                    named
                }
            }
            Kind::Tint => self.for_a_tint(call),
            Kind::Button => "`parts::button`, `parts::small_button` or `parts::icon_button`; a \
                             new shape of button is written in ui/parts"
                .into(),
            Kind::Hover => "a child `Lively::flat(&look.theme)`, or `Lively::on_panel` on a \
                            control with an edge"
                .into(),
            Kind::Heading => "`parts::title` for a screen's title; `Dialog` heads itself; a \
                              section's heading is written in ui/parts"
                .into(),
        }
    }

    fn for_a_tint(&self, call: &Call) -> String {
        let (over, strength) = call
            .arguments
            .rsplit_once(',')
            .unwrap_or(("", &call.arguments));
        if call.name == "Lively::tint" {
            "`Lively::flat(&look.theme)`".into()
        } else if over.contains("accent") {
            "`look.theme.accent.soft`, or `look.theme.accent.chosen` for what is chosen".into()
        } else if ["media::", "INK", "SHADE"].iter().any(|m| over.contains(m)) {
            each(&numbers(strength), |v| nearest("media", &self.media, v))
        } else if over.contains("text") {
            "`look.theme.fill.hover`, `look.theme.fill.press`, `look.theme.fill.selected` or \
             `look.theme.fill.waiting`"
                .into()
        } else {
            "a color of `look.theme`, or a new one in theme/semantic.rs".into()
        }
    }
}

fn listed(items: impl Iterator<Item = String>) -> String {
    items.collect::<Vec<_>>().join(" or ")
}

fn each(written: &[f32], of: impl Fn(f32) -> String) -> String {
    let mut said: Vec<String> = Vec::new();
    for value in written {
        let one = of(*value);
        if !said.contains(&one) {
            said.push(one);
        }
    }
    said.join(", ")
}

fn around(tokens: &[(String, f32)], value: f32) -> Vec<(String, f32)> {
    let same = |a: f32, b: f32| (a - b).abs() < 0.001;
    let exact: Vec<_> = tokens.iter().filter(|(_, v)| same(*v, value)).collect();
    if !exact.is_empty() {
        return exact.into_iter().cloned().collect();
    }
    let below = tokens.iter().map(|(_, v)| *v).filter(|v| *v < value);
    let above = tokens.iter().map(|(_, v)| *v).filter(|v| *v > value);
    let edges = [below.reduce(f32::max), above.reduce(f32::min)];
    tokens
        .iter()
        .filter(|(_, v)| edges.contains(&Some(*v)))
        .cloned()
        .collect()
}

fn nearest(module: &str, tokens: &[(String, f32)], value: f32) -> String {
    let most = tokens.iter().map(|(_, v)| *v).fold(0.0, f32::max);
    if module != "media" && value > most {
        return "a `const` named for what it measures: it is no step of the scale".into();
    }
    listed(
        around(tokens, value)
            .into_iter()
            .map(|(name, step)| format!("`{module}::{name}` ({step})")),
    )
}

fn in_the_kit(name: &str) -> bool {
    KIT.iter()
        .any(|kit| name == *kit || (kit.ends_with('/') && name.starts_with(kit)))
}

fn views(root: &Path) -> Vec<(String, String)> {
    let sources: Vec<(String, String)> = source_files(root, &["rs"])
        .into_iter()
        .filter_map(|file| {
            let name = relative(root, &file);
            name.starts_with(UI)
                .then(|| Some((name, std::fs::read_to_string(&file).ok()?)))?
        })
        .collect();
    for kit in KIT {
        assert!(
            sources.iter().any(|(name, _)| name.starts_with(kit)),
            "{kit} is not there: take it out of `KIT` in {THIS_FILE}, or say where it went"
        );
    }
    let tests = test_modules(&sources);
    let views: Vec<(String, String)> = sources
        .into_iter()
        .filter(|(name, _)| !in_the_kit(name) && !is_test_file(name, &tests))
        .collect();
    assert!(
        views.len() > 30,
        "the walk read {} views: it is not reading {UI}",
        views.len()
    );
    views
}

fn counted(found: &[(Kind, Call)]) -> [usize; KINDS.len()] {
    KINDS.map(|kind| found.iter().filter(|(of, _)| *of == kind).count())
}

fn grouped(tokens: &Tokens, kind: Kind, found: &[(Kind, Call)]) -> String {
    let mut lines: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (_, call) in found.iter().filter(|(of, _)| *of == kind) {
        let shown = match kind {
            Kind::Space | Kind::Words | Kind::Weight | Kind::Tint | Kind::Radius => call.shown(),
            _ => call.name.clone(),
        };
        lines
            .entry(format!("    `{shown}` -> {}", tokens.for_call(kind, call)))
            .or_default()
            .push(call.line);
    }
    lines
        .into_iter()
        .map(|(what, at)| {
            let at: Vec<String> = at.iter().map(usize::to_string).collect();
            format!("{what} (line {})", at.join(", "))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn row(name: &str, counts: [usize; KINDS.len()]) -> String {
    format!("    (\"{}\", {counts:?}),", name.trim_start_matches(UI))
}

#[test]
fn a_view_writes_no_more_of_its_look_by_hand_than_it_already_did() {
    let Some(root) = repo_root() else {
        return;
    };
    let tokens = Tokens::read(&std::fs::read_to_string(root.join(TOKENS)).expect("the tokens"));
    let views = views(&root);
    let mut more = Vec::new();
    let mut rows = Vec::new();
    for (name, contents) in &views {
        let found = by_hand(contents);
        let now = counted(&found);
        let left = LEFT
            .iter()
            .find(|(file, _)| name.strip_prefix(UI) == Some(file))
            .map_or([0; KINDS.len()], |(_, left)| *left);
        for (at, kind) in KINDS.into_iter().enumerate() {
            if now[at] > left[at] {
                more.push(format!(
                    "  {name}: {} of {}, {} allowed\n{}",
                    now[at],
                    kind.name(),
                    left[at],
                    grouped(&tokens, kind, &found)
                ));
            } else if now[at] < left[at] && !rows.contains(&row(name, now)) {
                rows.push(row(name, now));
            }
        }
    }
    for (file, _) in LEFT {
        if !views
            .iter()
            .any(|(name, _)| name.strip_prefix(UI) == Some(file))
        {
            rows.push(format!("    {file} is gone: delete its row"));
        }
    }
    assert!(
        more.is_empty(),
        "a view takes its look from the tokens and from the parts in ui/parts \
         (docs/DESIGN.md). One of these is new; write what follows its arrow:\n{}",
        more.join("\n")
    );
    assert!(
        rows.is_empty(),
        "less is written by hand than `LEFT` in {THIS_FILE} says, and it never goes back up: \
         put these rows there, and delete one that is all zeros:\n{}",
        rows.join("\n")
    );
}

fn instead(what: &str, call: &Call, motion: &[(String, f32)]) -> String {
    match what {
        COLOR => "a color of `look.theme`, or of `media::` over a picture; a new one goes in \
                  `Palette`, in theme/tokens.rs"
            .into(),
        SHADOW => "`parts::glass::surface`: only what floats has a shadow".into(),
        SCHEME => "a color of `look.theme`: `Theme::of`, in theme/semantic.rs, is where the \
                   scheme chooses"
            .into(),
        _ => {
            let near = each(&numbers(&call.arguments), |v| nearest("motion", motion, v));
            format!("{near} through `look.moved`; a wait that moves nothing is a `const`")
        }
    }
}

fn durations(source: &str) -> Vec<(String, f32)> {
    source
        .lines()
        .filter_map(|line| {
            let (name, value) = line
                .strip_prefix("pub const ")?
                .split_once(": Duration = Duration::from_millis(")?;
            Some((name.to_string(), *numbers(value).first()?))
        })
        .collect()
}

#[test]
fn no_view_makes_a_color_a_shadow_or_a_time_or_chooses_by_the_scheme() {
    let Some(root) = repo_root() else {
        return;
    };
    let motion = durations(&std::fs::read_to_string(root.join(MOTION)).expect("the motion"));
    let mut violations = Vec::new();
    let mut used = [false; ROWS.len()];
    for (name, contents) in views(&root) {
        for (what, call) in never(&contents) {
            let row = ROWS
                .iter()
                .position(|(file, of, _)| *file == name && *of == what);
            match row {
                Some(row) => used[row] = true,
                None => violations.push(format!(
                    "{name}:{}: {what}, `{}` -> {}",
                    call.line,
                    call.name,
                    instead(what, &call, &motion)
                )),
            }
        }
    }
    for ((file, what, _), used) in ROWS.iter().zip(used) {
        if !used {
            violations.push(format!("{file}: has {what} no more: delete its row"));
        }
    }
    assert!(
        violations.is_empty(),
        "theme/ chooses every color, shadow and duration, once for the seven looks \
         (docs/DESIGN.md). Write what follows the arrow; a drawing with a reason of its own \
         has a row in `ROWS`, in {THIS_FILE}:\n{}",
        violations.join("\n")
    );
}

#[test]
fn what_the_messages_say_to_use_is_there() {
    let Some(root) = repo_root() else {
        return;
    };
    let read = |file: &str| std::fs::read_to_string(root.join(file)).expect(file);
    let tokens = Tokens::read(&read(TOKENS));
    assert!(tokens.space.len() >= 8, "{:?}", tokens.space);
    assert!(tokens.radius.len() >= 5, "{:?}", tokens.radius);
    assert!(tokens.media.len() >= 5, "{:?}", tokens.media);
    assert!(tokens.words.len() >= 9, "{:?}", tokens.words);
    assert!(durations(&read(MOTION)).len() > 10);
    for (file, said) in [
        (PARTS, "pub fn button("),
        (PARTS, "pub fn small_button("),
        (PARTS, "pub fn icon_button("),
        (PARTS, "pub fn title("),
        ("apps/desktop/src/ui/parts/glass.rs", "pub fn surface<"),
        (
            "apps/desktop/src/ui/lively.rs",
            "pub fn flat(theme: &Theme)",
        ),
        ("apps/desktop/src/ui/lively.rs", "pub fn on_panel("),
        (
            "apps/desktop/src/ui/look.rs",
            "fn worded(self, words: Words)",
        ),
        ("apps/desktop/src/ui/look.rs", "pub fn moved("),
        ("apps/desktop/src/ui/look.rs", "pub theme: Theme"),
        (SEMANTIC, "pub accent: Accents"),
        (SEMANTIC, "pub soft: Veiled"),
        (SEMANTIC, "pub chosen: Veiled"),
        (SEMANTIC, "pub fill: Fills"),
        (SEMANTIC, "pub hover: Veiled"),
        (SEMANTIC, "pub press: Veiled"),
        (SEMANTIC, "pub selected: Veiled"),
        (SEMANTIC, "pub waiting: Veiled"),
    ] {
        assert!(
            read(file).contains(said),
            "{file} has no `{said}`, which the messages of {THIS_FILE} say to use"
        );
    }
}

const SAMPLE_TOKENS: &str = "\
pub mod shape {
    pub const CONTROL_RADIUS: f32 = 6.0;
    pub const CARD_RADIUS: f32 = 10.0;
    pub const TINT: f32 = 0.07;
}
pub mod media {
    pub const INK: Rgb = Rgb::hex(0xffffff);
    pub const SCRIM: f32 = 0.55;
    pub const SCRIM_STRONG: f32 = 0.78;
}
pub mod space {
    pub const S: Rems = at(8.0);
    pub const M: Rems = at(12.0);
}
            Self::Label => Type::of(14.0, 20.0, FontWeight::MEDIUM),
            Self::Text => Type::of(14.0, 20.0, FontWeight::NORMAL),
            Self::Small => Type::of(13.0, 18.0, FontWeight::NORMAL),
";

#[test]
fn what_is_written_by_hand_is_found_with_the_token_it_should_be() {
    let tokens = Tokens::read(SAMPLE_TOKENS);
    let view = r#"
fn row(look: &Look) -> Div {
    div()
        .gap(sp(12.))
        .mx(px(10. * zoom))
        .p_4()
        .text_size(sp(14.))
        .font_weight(FontWeight::MEDIUM)
        .bg(color_at(
            look.palette.accent,
            0.14,
        ))
        .bg(color_at(media::SHADE, 0.6))
        .rounded(px(7.))
        .hover(move |style| style.bg(color(palette.hover)))
        .child(Button::new("row").role(Role::Heading))
        .child(Lively::tint(&palette, 0.08))
}
"#;
    let found: Vec<(usize, Kind, String)> = by_hand(view)
        .iter()
        .map(|(kind, call)| (call.line, *kind, tokens.for_call(*kind, call)))
        .collect();
    let of = |line: usize, kind: Kind, said: &str| (line, kind, said.to_string());
    assert_eq!(
        found[..9],
        [
            of(4, Kind::Space, "`space::M` (12)"),
            of(5, Kind::Space, "`space::S` (8) or `space::M` (12)"),
            of(6, Kind::Space, "a step of `space::` in theme/tokens.rs"),
            of(
                7,
                Kind::Words,
                "`.worded(Words::Label)` or `.worded(Words::Text)`"
            ),
            of(8, Kind::Weight, "`.worded(Words::Label)`"),
            of(
                9,
                Kind::Tint,
                "`look.theme.accent.soft`, or `look.theme.accent.chosen` for what is chosen"
            ),
            of(
                13,
                Kind::Tint,
                "`media::SCRIM` (0.55) or `media::SCRIM_STRONG` (0.78)"
            ),
            of(17, Kind::Tint, "`Lively::flat(&look.theme)`"),
            of(
                14,
                Kind::Radius,
                "`shape::CONTROL_RADIUS` (6) or `shape::CARD_RADIUS` (10)"
            ),
        ]
    );
    let made: Vec<(usize, Kind)> = found[9..]
        .iter()
        .map(|(line, kind, _)| (*line, *kind))
        .collect();
    assert_eq!(
        made,
        [(16, Kind::Button), (15, Kind::Hover), (16, Kind::Heading)]
    );
}

#[test]
fn what_takes_its_look_from_the_tokens_is_left_alone() {
    let view = r#"
const ROW: f32 = 56.0;
const STAYS: Duration =
    Duration::from_millis(2800);
fn row(look: &Look) -> Div {
    div()
        .gap(space::M)
        .p(px(0.))
        .mt_auto()
        .px(sp(drawn.0))
        .h(sp(ROW))
        .size(sp(20.))
        .worded(Words::Body)
        .bg(look.theme.fill.hover)
        .bg(color_at(palette.text, shape::TINT))
        .rounded(px(shape::CARD_RADIUS))
        .rounded_full()
        .child(parts::button("go", label, Kind::Primary, true, look))
}
#[cfg(test)]
mod tests {
    fn t() { div().gap(sp(3.)).shadow_md().bg(rgb(0xff00ff)); }
}
"#;
    assert_eq!(by_hand(view), []);
    assert_eq!(never(view), []);
}

#[test]
fn a_color_a_shadow_a_scheme_and_a_time_are_caught() {
    let view = r#"
let ink = if look.scheme == Scheme::Dark { gpui_kit::white() } else { color(Rgb::hex(0x101010)) };
let wash = gpui_kit::rgb(0xff00ff);
let own = Rgb(0xff, 0xff, 0xff);
div().shadow_md();
eased(since, Duration::from_millis(250), window);
"#;
    let found: Vec<(&str, usize)> = never(view)
        .iter()
        .map(|(what, call)| (*what, call.line))
        .collect();
    assert_eq!(
        found,
        [
            (SCHEME, 2),
            (COLOR, 2),
            (COLOR, 2),
            (COLOR, 3),
            (COLOR, 4),
            (SHADOW, 5),
            (TIME, 6),
        ]
    );
}

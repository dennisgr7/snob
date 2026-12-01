//! Instagram's "Download your information" archive, read: the same
//! relationships the live lists give, worked out of the export's two lists
//! (`snob import dyi`, and the app's import).
//!
//! - **It stores nothing and sends nothing.** The export names accounts by
//!   username, and everything in the database is keyed by the numeric id,
//!   which an export never carries.
//! - **It crosses nothing live.** Both lists here come out of one export,
//!   written at one instant, which is what makes the username arithmetic below
//!   sound.
//!
//! **The file names are English whatever language the account is set to; the
//! contents of the HTML form are not**: headings and dates come out in the
//! account's language, which is why nothing below reads a heading or a date,
//! and every name is taken from the profile link instead.

use std::collections::HashSet;
use std::io::Read;
use std::path::Path;

use anyhow::{Context, Result, bail};
use serde_json::Value;

/// Ceiling on everything pulled out of the export, across all its files.
///
/// The largest real follower list runs to a few megabytes, so this is already
/// generous by an order of magnitude. It is a total rather than a per-file
/// limit because the number of matching files is not bounded either:
/// `followers_1` through `followers_9999` are all valid names, and deflate
/// packs about a thousand to one, so a per-file cap leaves a one-megabyte
/// archive able to ask for gigabytes.
const MAX_TOTAL_BYTES: u64 = 64 * 1024 * 1024;

/// How far below the folder it was pointed at the reader looks.
///
/// The lists sit two levels down (`connections/followers_and_following/`), and
/// an export extracted into a folder of its own, inside another, is still
/// well within this. What it stops is a walk of a whole drive because somebody
/// pointed at the wrong folder.
const MAX_FOLDER_DEPTH: u8 = 6;

/// How many files and folders the walk will look at before deciding it was
/// not pointed at an export. A real one holds a few thousand, most of them
/// message attachments.
const MAX_FOLDER_ENTRIES: usize = 100_000;

/// What an export says: its form, the size of each list, and the three
/// crossings, sorted.
pub fn read(path: &Path) -> Result<(Shape, Analysis)> {
    let (shape, export) = read_export(path)?;
    Ok((shape, analyze(&export)))
}

/// Sets rather than lists: Instagram repeats accounts across the split files,
/// so the duplicates have to go anyway, and a set drops them as they arrive
/// instead of in a pass of its own afterwards.
#[derive(Debug, Default)]
struct Export {
    followers: HashSet<String>,
    following: HashSet<String>,
}

/// The crossings of an export's two lists, by username.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Analysis {
    pub followers: usize,
    pub following: usize,
    pub friends: Vec<String>,
    pub fans: Vec<String>,
    pub unfollowers: Vec<String>,
}

/// The set arithmetic, on usernames.
///
/// Everywhere else the tool crosses lists by numeric id, because a username can
/// be given up and taken by somebody else between two walks. Here it is safe:
/// both lists were written by the same export at the same instant, so no rename
/// can have happened in between.
fn analyze(export: &Export) -> Analysis {
    let (followers, following) = (&export.followers, &export.following);

    fn sorted<'a>(names: impl Iterator<Item = &'a String>) -> Vec<String> {
        let mut names: Vec<String> = names.cloned().collect();
        names.sort();
        names
    }

    Analysis {
        followers: followers.len(),
        following: following.len(),
        friends: sorted(followers.intersection(following)),
        fans: sorted(followers.difference(following)),
        unfollowers: sorted(following.difference(followers)),
    }
}

/// Which of the two lists a file inside the export belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Which {
    Followers,
    Following,
}

/// The two forms Instagram offers the export in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Shape {
    Json,
    Html,
}

impl Shape {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Json => "JSON",
            Self::Html => "HTML",
        }
    }
}

/// What a file's name says about it: which list, in which form.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Listed {
    which: Which,
    shape: Shape,
}

/// Recognizes `followers.json`, `followers_1.html`, `following.json` and so on,
/// wherever they sit in the export.
///
/// The numeric suffix is checked rather than assumed, so neighbors like
/// `follow_requests_sent.json` are not swept in — they hold different
/// relationships and would corrupt every count.
fn list_in(name: &str) -> Option<Listed> {
    let file = name.rsplit(['/', '\\']).next()?;
    let (stem, shape) = if let Some(stem) = file.strip_suffix(".json") {
        (stem, Shape::Json)
    } else {
        let stem = file.strip_suffix(".html")?;
        (stem, Shape::Html)
    };

    for (prefix, which) in [
        ("followers", Which::Followers),
        ("following", Which::Following),
    ] {
        let Some(rest) = stem.strip_prefix(prefix) else {
            continue;
        };
        let numbered = rest
            .strip_prefix('_')
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
        if rest.is_empty() || numbered {
            return Some(Listed { which, shape });
        }
    }
    None
}

/// What a walk of the export accumulates, whichever container it came in.
///
/// The two containers — a zip and a folder — only differ in how a file is
/// found and opened; everything after that is the same, and lives here so
/// that it is the same. A file is offered by name first ([`Intake::wanted`])
/// and opened only if the name says it is a list, so a folder walk does not
/// open a thousand message attachments to find out they are not.
#[derive(Default)]
struct Intake {
    export: Export,
    /// The forms of the lists actually read. More than one is two exports on
    /// top of each other, and is refused in [`Intake::finish`].
    shapes: HashSet<Shape>,
    json_seen: bool,
    html_seen: bool,
    spent: u64,
}

impl Intake {
    /// Notes that a file exists and says whether it is one of the lists.
    fn wanted(&mut self, name: &str) -> Option<Listed> {
        self.json_seen |= name.ends_with(".json");
        self.html_seen |= name.ends_with(".html");
        list_in(name)
    }

    /// Reads one list file, within the total budget, and adds its names.
    fn read(&mut self, name: &str, listed: Listed, reader: impl Read) -> Result<()> {
        let left = MAX_TOTAL_BYTES - self.spent;
        let mut text = String::new();
        let read = reader
            .take(left + 1)
            .read_to_string(&mut text)
            .with_context(|| format!("could not read {name} out of the export"))?
            as u64;
        if read > left {
            bail!(
                "the lists in that export add up to more than {} MB, which no real \
                 export does",
                MAX_TOTAL_BYTES / (1024 * 1024)
            );
        }
        self.spent += read;

        let names = match listed.shape {
            Shape::Json => usernames_from_json(&text, listed.which),
            Shape::Html => usernames_from_html(&text),
        }
        .with_context(|| format!("could not make sense of {name}"))?;
        self.shapes.insert(listed.shape);
        match listed.which {
            // Instagram splits a long list over followers_1, followers_2 and so
            // on, so these accumulate rather than replace.
            Which::Followers => self.export.followers.extend(names),
            Which::Following => self.export.following.extend(names),
        }
        Ok(())
    }

    /// The export, once everything in the container has been offered.
    ///
    /// `container` is the word for what was pointed at, for the messages.
    fn finish(self, container: &str) -> Result<(Shape, Export)> {
        let mut shapes = self.shapes.into_iter();
        let shape = match (shapes.next(), shapes.next()) {
            (Some(shape), None) => shape,
            (Some(_), Some(_)) => bail!(
                "that {container} holds the lists in both HTML and JSON, which is two \
                 exports on top of each other; point at one of them"
            ),
            (None, _) if self.json_seen || self.html_seen => bail!(
                "that {container} has no followers or following lists in it. They live \
                 under connections/followers_and_following/ — check the export included \
                 \"Followers and following\""
            ),
            (None, _) => bail!(
                "that {container} is not an Instagram export: it holds neither the HTML \
                 nor the JSON form"
            ),
        };
        Ok((shape, self.export))
    }
}

/// Reads an export, from the zip Instagram hands over or the folder it was
/// extracted into.
fn read_export(path: &Path) -> Result<(Shape, Export)> {
    let mut intake = Intake::default();
    if path.is_dir() {
        read_folder(path, &mut intake)?;
        intake.finish("folder")
    } else {
        read_archive(path, &mut intake)?;
        intake.finish("archive")
    }
}

#[cfg(feature = "dyi-zip")]
fn read_archive(path: &Path, intake: &mut Intake) -> Result<()> {
    let file =
        std::fs::File::open(path).with_context(|| format!("could not open {}", path.display()))?;
    let mut archive = zip::ZipArchive::new(file)
        .with_context(|| format!("{} is not a readable zip archive", path.display()))?;

    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        if !entry.is_file() {
            continue;
        }
        // Since zip 9 a name that is neither UTF-8 nor CP437 is an error.
        let Ok(name) = entry.name().map(std::borrow::Cow::into_owned) else {
            continue;
        };
        if let Some(listed) = intake.wanted(&name) {
            intake.read(&name, listed, entry.by_ref())?;
        }
    }
    Ok(())
}

/// The `zip` crate arrives with the `dyi-zip` feature, and a build made
/// without it can still read the export, extracted.
#[cfg(not(feature = "dyi-zip"))]
fn read_archive(path: &Path, _intake: &mut Intake) -> Result<()> {
    if !path.exists() {
        bail!("could not open {}", path.display());
    }
    bail!(
        "this build cannot open a zip archive; extract {} and point at the folder",
        path.display()
    )
}

/// Walks a folder for the lists, without following links out of it.
///
/// Symbolic links are skipped rather than followed: the walk should stay
/// inside what it was pointed at, and a link is the one way a folder can
/// reach outside itself.
fn read_folder(root: &Path, intake: &mut Intake) -> Result<()> {
    let mut pending = vec![(root.to_path_buf(), 0u8)];
    let mut visited = 0usize;

    while let Some((dir, depth)) = pending.pop() {
        let entries =
            std::fs::read_dir(&dir).with_context(|| format!("could not list {}", dir.display()))?;
        for entry in entries {
            let entry = entry.with_context(|| format!("could not list {}", dir.display()))?;
            visited += 1;
            if visited > MAX_FOLDER_ENTRIES {
                bail!(
                    "that folder holds more than {MAX_FOLDER_ENTRIES} files and folders, \
                     which no export does; point at the export itself"
                );
            }

            let kind = entry
                .file_type()
                .with_context(|| format!("could not read {}", entry.path().display()))?;
            if kind.is_symlink() {
                continue;
            }
            if kind.is_dir() {
                if depth < MAX_FOLDER_DEPTH {
                    pending.push((entry.path(), depth + 1));
                }
                continue;
            }

            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            if let Some(listed) = intake.wanted(name) {
                let path = entry.path();
                let file = std::fs::File::open(&path)
                    .with_context(|| format!("could not open {}", path.display()))?;
                intake.read(name, listed, file)?;
            }
        }
    }
    Ok(())
}

/// Instagram has spelled the JSON payload two ways over the years: a bare
/// array, or an object wrapping one under `relationships_followers` and
/// friends.
///
/// The key belonging to *this* list is tried first, then the shape, because the
/// naming is what has moved. Taking the first array of whichever key happened
/// to come first would let a file carrying both hand back the wrong one and
/// swap fans with unfollowers. An object holding more than one unnamed array is
/// refused rather than guessed at, for the same reason.
fn entries(value: &Value, which: Which) -> Option<&[Value]> {
    if let Some(items) = value.as_array() {
        return Some(items);
    }

    let map = value.as_object()?;
    let expected = match which {
        Which::Followers => "relationships_followers",
        Which::Following => "relationships_following",
    };
    if let Some(items) = map.get(expected).and_then(Value::as_array) {
        return Some(items);
    }

    let mut arrays = map.values().filter_map(Value::as_array);
    let only = arrays.next()?;
    arrays.next().is_none().then_some(only.as_slice())
}

/// The names in one JSON list file.
///
/// An entry is an object with `title`, `media_list_data` and
/// `string_list_data`, whose first element carries `href`, `value` and a
/// `timestamp`. The HTML form is rendered from the same data, and it shows the
/// two lists filling those fields differently: a follower has an empty `title`
/// and the name in `value`; a followed account has the name in `title`, the
/// app's `/_u/NAME` deep link in `href`, and for link text — which is where
/// `value` lands on the page — the address rather than the name. Whether the
/// JSON's `value` is the name or the address there has not been checked
/// against a JSON export; the page says address. So the name is read out of
/// `href` first, which both lists have and which is unambiguous, and `value`
/// and `title` are the fallbacks, each accepted only if it looks like a name.
/// Reading `value` alone would risk taking one list as names and the other
/// as addresses and crossing them into nothing.
fn usernames_from_json(text: &str, which: Which) -> Result<Vec<String>> {
    let value: Value = serde_json::from_str(text).context("it is not valid JSON")?;
    let Some(items) = entries(&value, which) else {
        bail!("expected a list of accounts and found something else");
    };

    let names: Vec<String> = items.iter().filter_map(username_in_entry).collect();

    // A list with entries in it that yields no names at all means the shape
    // moved again.
    if names.is_empty() && !items.is_empty() {
        bail!(
            "it holds {} entries but no usernames, so the export's shape is not the one \
             this understands",
            items.len()
        );
    }
    Ok(names)
}

/// The name in one JSON entry, wherever this export put it.
fn username_in_entry(entry: &Value) -> Option<String> {
    let first = entry
        .get("string_list_data")
        .and_then(Value::as_array)
        .and_then(|data| data.first());
    let field = |key: &str| first.and_then(|data| data.get(key)).and_then(Value::as_str);

    field("href")
        .and_then(username_in_profile_link)
        .or_else(|| {
            field("value")
                .and_then(|value| username_in_profile_link(value).or_else(|| plain_username(value)))
        })
        .or_else(|| {
            entry
                .get("title")
                .and_then(Value::as_str)
                .and_then(plain_username)
        })
}

/// The names in one page of the HTML export.
///
/// The page is one `<div>` per account inside `<main>`, and the two lists do
/// not render alike. A follower is
/// `<a href="https://www.instagram.com/NAME">NAME</a>` and a date; a followed
/// account is `<h2>NAME</h2>`, then
/// `<a href="https://www.instagram.com/_u/NAME">https://www.instagram.com/_u/NAME</a>`
/// and a date — the address is the app's deep link, and the link text is the
/// address rather than the name. The link's target is the one thing both
/// have, so that is what is read, and the heading and the date, which are in
/// the account's language, are not.
///
/// Read with string searches rather than an HTML parser on purpose: the
/// page is machine-written and regular, a parser is a dependency this binary
/// would carry for one file, and the only thing wanted out of the page is a
/// list of attribute values.
fn usernames_from_html(text: &str) -> Result<Vec<String>> {
    // Everything before <main> is boilerplate: a stylesheet, a logo, a heading
    // and the moment the export was built.
    let body = text.find("<main").map_or(text, |at| &text[at..]);

    let names: Vec<String> = hrefs_in(body)
        .filter_map(|href| username_in_profile_link(&decode_entities(href)))
        .collect();

    // The same guard as the JSON reader's: a page with rows on it that yields
    // no names means the shape moved, and an empty list would be a wrong
    // answer rather than a partial one.
    if names.is_empty() && body.contains("<div") {
        bail!(
            "it has rows on it but no profile links, so the export's shape is not the \
             one this understands"
        );
    }
    Ok(names)
}

/// Every `href` attribute value in the markup, undecoded.
fn hrefs_in(html: &str) -> impl Iterator<Item = &str> {
    html.match_indices("href=").filter_map(move |(at, found)| {
        let rest = &html[at + found.len()..];
        let quote = rest.chars().next()?;
        if quote != '"' && quote != '\'' {
            return None;
        }
        let rest = &rest[1..];
        let end = rest.find(quote)?;
        Some(&rest[..end])
    })
}

/// The longest entity read, `&#x10FFFF;`, with room to spare.
const MAX_ENTITY_BYTES: usize = 12;

/// The five named entities and the numeric ones. That is the whole of what
/// the export writes into an attribute — `&amp;` in an address, `&#064;` for
/// an at sign — and anything else is left as it came.
fn decode_entities(text: &str) -> String {
    if !text.contains('&') {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        // Looked for close by: a run of ampersands with no semicolon is not
        // searched to the end of the text once for each of them.
        let end = rest
            .bytes()
            .take(MAX_ENTITY_BYTES)
            .position(|byte| byte == b';');
        let decoded = end.and_then(|end| match &rest[1..end] {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            entity => entity.strip_prefix('#').and_then(|number| {
                let code = match number.strip_prefix(['x', 'X']) {
                    Some(hex) => u32::from_str_radix(hex, 16).ok(),
                    None => number.parse().ok(),
                };
                code.and_then(char::from_u32)
            }),
        });
        match (decoded, end) {
            (Some(c), Some(end)) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            _ => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Paths under instagram.com that are not profiles, so a link to one is not
/// read as an account named `p` or `explore`. Instagram reserves these names.
const NOT_A_PROFILE: [&str; 8] = [
    "p", "reel", "reels", "explore", "stories", "accounts", "direct", "_u",
];

/// The account a link points at, if it is a profile link on instagram.com.
///
/// Both spellings the export uses resolve here: `instagram.com/NAME`, and the
/// app's deep link `instagram.com/_u/NAME`. Anything on another host, or
/// pointing at a post rather than a profile, is not a name.
fn username_in_profile_link(href: &str) -> Option<String> {
    let rest = href.trim();
    let rest = rest
        .strip_prefix("https://")
        .or_else(|| rest.strip_prefix("http://"))?;
    let (host, path) = rest.split_at(rest.find('/')?);
    if !host.eq_ignore_ascii_case("www.instagram.com")
        && !host.eq_ignore_ascii_case("instagram.com")
    {
        return None;
    }

    let path = path.trim_start_matches('/');
    let path = match path.strip_prefix("_u/") {
        Some(deep) if !deep.is_empty() => deep,
        _ => path,
    };
    let segment = path.split(['/', '?', '#']).next()?;
    if NOT_A_PROFILE.contains(&segment) {
        return None;
    }
    plain_username(segment)
}

/// A name as Instagram allows one to be spelled: letters, digits, `.` and
/// `_`, nothing else. Lowercased, because usernames are case-insensitive and
/// the export has been seen to disagree with itself about capitalization —
/// crossing two lists that spell one account differently would invent both an
/// unfollower and a fan out of one person.
///
/// The alphabet check is what keeps a display name, an address on another
/// host or a stray piece of markup from being counted as an account.
fn plain_username(text: &str) -> Option<String> {
    let name = text.trim();
    let allowed = !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_');
    allowed.then(|| name.to_ascii_lowercase())
}

#[cfg(test)]
mod tests;

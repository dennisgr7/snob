//! The arguments every flow shares: words, a few flags, and what comes after
//! `--`, which is handed on untouched.

/// What a flow was asked for, before the flow judges its words.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Args {
    pub words: Vec<String>,
    pub print: bool,
    pub browser: bool,
    /// Also snob-engine's `browser_pipe` where nothing hides its login
    /// window, off Windows: a real browser window on this desktop.
    pub browser_window: bool,
    pub no_desktop: bool,
    pub lint: bool,
    pub fast: bool,
    pub base: Option<String>,
    pub extra: Vec<String>,
}

/// The flags a flow takes besides `--print`, which every flow takes.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Flag {
    Browser,
    BrowserWindow,
    NoDesktop,
    Lint,
    Fast,
    Base,
}

impl Flag {
    fn spelling(self) -> &'static str {
        match self {
            Flag::Browser => "--browser",
            Flag::BrowserWindow => "--open-browser-window",
            Flag::NoDesktop => "--no-desktop",
            Flag::Lint => "--lint",
            Flag::Fast => "--fast",
            Flag::Base => "--base",
        }
    }
}

pub fn parse(args: &[String], takes: &[Flag]) -> Result<Args, String> {
    let mut parsed = Args::default();
    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        i += 1;
        let takes_it = |flag: Flag| takes.contains(&flag);
        match arg {
            "--" => {
                parsed.extra.extend(args[i..].iter().cloned());
                break;
            }
            "--print" => parsed.print = true,
            "--browser" if takes_it(Flag::Browser) => parsed.browser = true,
            "--open-browser-window" if takes_it(Flag::BrowserWindow) => {
                parsed.browser_window = true
            }
            "--no-desktop" if takes_it(Flag::NoDesktop) => parsed.no_desktop = true,
            "--lint" if takes_it(Flag::Lint) => parsed.lint = true,
            "--fast" if takes_it(Flag::Fast) => parsed.fast = true,
            "--base" if takes_it(Flag::Base) => {
                let rev = args.get(i).ok_or("--base takes a revision")?;
                parsed.base = Some(rev.clone());
                i += 1;
            }
            _ if takes_it(Flag::Base) && arg.starts_with("--base=") => {
                let rev = &arg["--base=".len()..];
                if rev.is_empty() {
                    return Err("--base takes a revision".to_string());
                }
                parsed.base = Some(rev.to_string());
            }
            _ if arg.starts_with('-') => {
                let known: Vec<&str> = takes.iter().map(|flag| flag.spelling()).collect();
                let known = if known.is_empty() {
                    "--print".to_string()
                } else {
                    format!("--print, {}", known.join(", "))
                };
                return Err(format!(
                    "unknown flag `{arg}` (this flow takes {known}; pass the rest after `--`)"
                ));
            }
            _ => parsed.words.push(arg.to_string()),
        }
    }
    Ok(parsed)
}

/// Whether nextest arguments already choose a profile, so none is added.
pub fn chooses_a_profile(extra: &[String]) -> bool {
    extra
        .iter()
        .any(|arg| arg == "--profile" || arg == "-P" || arg.starts_with("--profile="))
}

/// Whether nextest arguments set aside the profile's default filter, which
/// is what keeps the browser-driven tests out of the `agent` profile.
pub fn ignores_the_default_filter(extra: &[String]) -> bool {
    extra.iter().any(|arg| arg == "--ignore-default-filter")
}

/// The filtersets among nextest arguments (`-E`, `--filterset` and its old
/// name `--filter-expr`, in every spelling clap reads), and the rest, in
/// their order. Nothing after a `--` of nextest's own is read: that goes to
/// the test binaries.
pub fn filtersets_of(extra: &[String]) -> Result<(Vec<String>, Vec<String>), String> {
    let mut filtersets = Vec::new();
    let mut rest = Vec::new();
    let mut args = extra.iter();
    while let Some(arg) = args.next() {
        if arg == "--" {
            rest.push(arg.clone());
            rest.extend(args.by_ref().cloned());
            break;
        }
        if matches!(arg.as_str(), "-E" | "--filterset" | "--filter-expr") {
            let value = args
                .next()
                .ok_or_else(|| format!("`{arg}` takes a filterset"))?;
            filtersets.push(value.clone());
            continue;
        }
        let joined = ["--filterset=", "--filter-expr=", "-E="]
            .iter()
            .find_map(|prefix| arg.strip_prefix(prefix))
            .or_else(|| arg.strip_prefix("-E").filter(|value| !value.is_empty()));
        match joined {
            Some(value) => filtersets.push(value.to_string()),
            None => rest.push(arg.clone()),
        }
    }
    Ok((filtersets, rest))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(words: &[&str]) -> Vec<String> {
        words.iter().map(|word| word.to_string()).collect()
    }

    #[test]
    fn words_flags_and_what_follows_the_separator_are_told_apart() {
        let parsed = parse(
            &strings(&[
                "core",
                "--print",
                "engine",
                "--browser",
                "--",
                "--no-capture",
                "x",
            ]),
            &[Flag::Browser],
        )
        .unwrap();
        assert_eq!(parsed.words, ["core", "engine"]);
        assert!(parsed.print);
        assert!(parsed.browser);
        assert_eq!(parsed.extra, ["--no-capture", "x"]);
    }

    #[test]
    fn a_flag_after_the_separator_is_handed_on_not_read() {
        let parsed = parse(&strings(&["--", "--print", "--browser"]), &[Flag::Browser]).unwrap();
        assert!(!parsed.print);
        assert!(!parsed.browser);
        assert_eq!(parsed.extra, ["--print", "--browser"]);
    }

    #[test]
    fn a_flag_the_flow_does_not_take_is_refused() {
        let refused = parse(&strings(&["--browser"]), &[Flag::NoDesktop]).unwrap_err();
        assert!(refused.contains("--browser"), "{refused}");
        assert!(refused.contains("--no-desktop"), "{refused}");
    }

    #[test]
    fn base_is_read_in_either_spelling_and_never_empty() {
        let spaced = parse(&strings(&["--base", "dev"]), &[Flag::Base]).unwrap();
        assert_eq!(spaced.base.as_deref(), Some("dev"));
        let joined = parse(&strings(&["--base=0144733"]), &[Flag::Base]).unwrap();
        assert_eq!(joined.base.as_deref(), Some("0144733"));
        assert!(parse(&strings(&["--base"]), &[Flag::Base]).is_err());
        assert!(parse(&strings(&["--base="]), &[Flag::Base]).is_err());
    }

    #[test]
    fn every_spelling_of_a_filterset_is_taken_out_and_the_rest_kept_in_order() {
        let (filtersets, rest) = filtersets_of(&strings(&[
            "-E",
            "test(a)",
            "--no-capture",
            "--filterset=test(b)",
            "-Etest(c)",
            "-E=test(d)",
            "--filter-expr",
            "test(e)",
            "name",
            "--",
            "-E",
            "for-the-binary",
        ]))
        .unwrap();
        assert_eq!(
            filtersets,
            ["test(a)", "test(b)", "test(c)", "test(d)", "test(e)"]
        );
        assert_eq!(rest, ["--no-capture", "name", "--", "-E", "for-the-binary"]);
        assert!(filtersets_of(&strings(&["-E"])).is_err());
    }

    #[test]
    fn a_profile_named_after_the_separator_in_any_spelling_is_seen() {
        assert!(chooses_a_profile(&strings(&["--profile", "ci"])));
        assert!(chooses_a_profile(&strings(&["-P", "ci"])));
        assert!(chooses_a_profile(&strings(&["--profile=ci"])));
        assert!(!chooses_a_profile(&strings(&["--no-capture"])));
    }
}

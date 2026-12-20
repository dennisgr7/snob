use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::Deserialize;

use crate::automation::{VideoQuality, WebhookFormat};
use crate::duration;
use crate::watch::schedule::Spec;
use crate::{Epoch, Pk};

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct WatchConfig {
    #[serde(default = "one")]
    pub schema: u32,

    #[serde(default, deserialize_with = "duration_opt")]
    pub every: Option<Duration>,
    #[serde(default)]
    pub at: Vec<String>,
    #[serde(default)]
    pub on: Vec<String>,
    #[serde(default)]
    pub months: Vec<String>,
    #[serde(default)]
    pub days: Vec<String>,
    #[serde(default)]
    pub cron: Option<String>,
    #[serde(default, deserialize_with = "duration_opt")]
    pub jitter: Option<Duration>,

    #[serde(default)]
    pub webhook: Option<WebhookConfig>,

    #[serde(default, rename = "account")]
    pub accounts: Vec<AccountConfig>,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct WebhookConfig {
    pub url: String,
    #[serde(default)]
    pub headers: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    pub heartbeat: bool,
    #[serde(default)]
    pub format: WebhookFormat,
}

#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct AccountConfig {
    pub target: String,
    #[serde(default)]
    pub viewer: Option<Pk>,
    #[serde(default)]
    pub consent: Option<ConsentConfig>,
    #[serde(default = "yes")]
    pub lists: bool,
    #[serde(default)]
    pub posts: Option<PostsConfig>,
}

impl AccountConfig {
    pub fn lists_of(target: String, viewer: Option<Pk>, consent: Option<ConsentConfig>) -> Self {
        Self {
            target,
            viewer,
            consent,
            lists: true,
            posts: None,
        }
    }

    pub fn is_own(&self) -> bool {
        self.target
            .trim_start_matches('@')
            .eq_ignore_ascii_case("self")
    }
}

#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ConsentConfig {
    pub agreed_at: Epoch,
}

#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PostsConfig {
    #[serde(default)]
    pub save_to: Option<PathBuf>,
    #[serde(default)]
    pub quality: Option<VideoQuality>,
}

fn yes() -> bool {
    true
}

fn one() -> u32 {
    1
}

pub const SCHEMA: u32 = 3;

const WITHOUT_MONTH_DAYS: u32 = 2;

fn understood(schema: u32) -> bool {
    (1..=SCHEMA).contains(&schema)
}

fn duration_opt<'de, D>(deserializer: D) -> Result<Option<Duration>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    use serde::de::Error;
    let text = Option::<String>::deserialize(deserializer)?;
    text.map(|t| duration::parse(&t).map_err(D::Error::custom))
        .transpose()
}

#[derive(Debug, thiserror::Error)]
pub enum ParseError {
    #[error("{path} could not be read: {message}")]
    Invalid { path: PathBuf, message: String },
    #[error(
        "{path} says it is schema {found}, and this version of snob understands up to {SCHEMA}.\n\
         It was probably written by a newer snob; update, or move that file aside."
    )]
    Unknown { path: PathBuf, found: u32 },
}

pub fn parse(text: &str, path: &Path) -> Result<WatchConfig, ParseError> {
    #[derive(serde::Deserialize)]
    struct Version {
        #[serde(default)]
        schema: u32,
    }
    if let Ok(Version { schema }) = toml::from_str::<Version>(text)
        && !understood(schema)
        && schema != 0
    {
        return Err(ParseError::Unknown {
            path: path.to_path_buf(),
            found: schema,
        });
    }

    let config: WatchConfig = toml::from_str(text).map_err(|e| ParseError::Invalid {
        path: path.to_path_buf(),
        message: e.to_string(),
    })?;

    if !understood(config.schema) {
        return Err(ParseError::Unknown {
            path: path.to_path_buf(),
            found: config.schema,
        });
    }

    let other = [
        ("at", &config.at),
        ("on", &config.on),
        ("days", &config.days),
        ("months", &config.months),
    ]
    .into_iter()
    .find_map(|(key, values)| (!values.is_empty()).then_some(key));
    if config.cron.is_some()
        && let Some(other) = other
    {
        return Err(ParseError::Invalid {
            path: path.to_path_buf(),
            message: format!(
                "\"cron\" and \"{other}\" are two ways of saying the same thing, and only \
                 \"cron\" would be used. Keep whichever one you meant."
            ),
        });
    }
    if !config.on.is_empty() && !config.days.is_empty() {
        return Err(ParseError::Invalid {
            path: path.to_path_buf(),
            message: "\"on\" and \"days\" are two ways of choosing days, the days of the week \
                      and the days of the month. Keep one."
                .to_string(),
        });
    }

    for account in &config.accounts {
        if !account.lists && account.posts.is_none() {
            return Err(ParseError::Invalid {
                path: path.to_path_buf(),
                message: format!(
                    "the entry for {} watches nothing: it says \"lists = false\" and has no \
                     [account.posts] table. Remove the entry, or say what to watch.",
                    quote(&account.target)
                ),
            });
        }
        if let Some(dir) = account.posts.as_ref().and_then(|p| p.save_to.as_ref())
            && !dir.is_absolute()
        {
            return Err(ParseError::Invalid {
                path: path.to_path_buf(),
                message: format!(
                    "save_to for {} is {}, which is not a whole path: a run on a timer \
                     starts in a directory of its own. Write it from the root of a drive.",
                    quote(&account.target),
                    quote(&dir.to_string_lossy())
                ),
            });
        }
    }

    Ok(config)
}

pub fn template(
    config: &WatchConfig,
    signed: bool,
    name_of: impl Fn(Pk) -> Option<String>,
) -> String {
    let mut out = String::new();
    out.push_str(
        "# snob watch. Written by \"snob watch setup\", and safe to edit by hand.\n\
         #\n\
         # Times are your local ones. Durations are written the way you would say\n\
         # them: 30m, 6h, 2d, 2w.\n\n",
    );
    out.push_str(&format!("schema = {}\n\n", config.written_schema()));

    out.push_str("# When to run.\n");
    if let Some(every) = config.every {
        out.push_str(&format!("every = \"{}\"\n", duration::format(every)));
    }
    if !config.on.is_empty() {
        out.push_str(&format!("on = [{}]\n", quoted_list(&config.on)));
    }
    if !config.days.is_empty() {
        out.push_str(
            "# Days of the month: a date, \"15\", or a weekday of the month, \"first mon\"\n\
             # to \"fourth mon\" or \"last mon\". A day either one names is a day it runs.\n",
        );
        out.push_str(&format!("days = [{}]\n", quoted_list(&config.days)));
    }
    if !config.months.is_empty() {
        out.push_str("# Only in these months.\n");
        out.push_str(&format!("months = [{}]\n", quoted_list(&config.months)));
    }
    if !config.at.is_empty() {
        out.push_str(&format!("at = [{}]\n", quoted_list(&config.at)));
    }
    if let Some(cron) = &config.cron {
        out.push_str(&format!("cron = {}\n", quote(cron)));
    }

    if let Some(jitter) = config.jitter {
        out.push_str(
            "\n# How far each run may be pushed past its due moment, so the walks do\n\
             # not start on the same second every day. \"0\" turns it off.\n",
        );
        out.push_str(&format!("jitter = \"{}\"\n", duration::format(jitter)));
    }

    if let Some(webhook) = &config.webhook {
        out.push_str("\n[webhook]\n");
        out.push_str(&format!("url = {}\n", quote(&webhook.url)));
        out.push_str(
            "# Send a report even when nothing changed, so something watching for\n\
             # silence can tell \"nothing happened\" from \"it stopped running\".\n",
        );
        out.push_str(&format!("heartbeat = {}\n", webhook.heartbeat));
        if webhook.format != WebhookFormat::Json {
            out.push_str(
                "# What the body is: \"json\" (the report, for a program), or the\n\
                 # summary as \"slack\", \"discord\", \"ntfy\" or \"text\" want it.\n",
            );
            out.push_str(&format!("format = \"{}\"\n", webhook.format.as_str()));
        }
        if signed {
            out.push_str(
                "# The body is signed: the key is in the system keyring, not here.\n\
                 # So is any token below that you gave to \"snob watch setup\".\n",
            );
        }
        if !webhook.headers.is_empty() {
            out.push_str("\n[webhook.headers]\n");
            for (name, value) in &webhook.headers {
                out.push_str(&format!("{} = {}\n", quote(name), quote(value)));
            }
        }
    }

    if config.accounts.iter().any(|a| a.viewer.is_some()) {
        out.push_str(
            "\n# viewer names the signed-in account an entry below is read as.\n\
             # An entry that names none is read as the account snob is using.\n",
        );
    }
    for account in &config.accounts {
        out.push_str("\n[[account]]\n");
        out.push_str(&format!("target = {}\n", quote(&account.target)));
        if let Some(viewer) = account.viewer {
            out.push_str(&format!("viewer = {viewer}"));
            if let Some(name) = name_of(viewer).filter(|n| !n.chars().any(char::is_control)) {
                out.push_str(&format!("  # @{name}"));
            }
            out.push('\n');
        }
        if !account.lists {
            out.push_str("# Its followers and following are not watched.\n");
            out.push_str("lists = false\n");
        }
        if let Some(consent) = account.consent {
            out.push_str(
                "# You were asked whether this may read that account's lists, and you\n\
                 # said yes. A scheduled run cannot ask, so it reads this instead.\n",
            );
            out.push_str("[account.consent]\n");
            out.push_str(&format!("agreed_at = {}\n", consent.agreed_at));
        }
        if let Some(posts) = &account.posts {
            out.push_str(
                "# Its new posts are reported. \"save_to\" keeps their photos and videos\n\
                 # in that directory (by hand, a Windows path goes in single quotes,\n\
                 # 'D:\\media', where a backslash is only a backslash); \"quality\" is\n\
                 # \"best\" (needs ffmpeg) or \"compat\".\n",
            );
            out.push_str("[account.posts]\n");
            if let Some(dir) = &posts.save_to {
                out.push_str(&format!("save_to = {}\n", quote(&dir.to_string_lossy())));
            }
            if let Some(quality) = posts.quality {
                out.push_str(&format!("quality = \"{}\"\n", quality.as_str()));
            }
        }
    }
    out
}

impl Default for WatchConfig {
    fn default() -> Self {
        Self {
            schema: WITHOUT_MONTH_DAYS,
            every: None,
            at: vec![],
            on: vec![],
            months: vec![],
            days: vec![],
            cron: None,
            jitter: None,
            webhook: None,
            accounts: vec![],
        }
    }
}

impl WatchConfig {
    pub fn spec(&self) -> Spec {
        Spec {
            every: self.every,
            on: self.on.clone(),
            at: self.at.clone(),
            months: self.months.clone(),
            days: self.days.clone(),
            cron: self.cron.clone(),
            jitter: self.jitter,
        }
    }

    pub fn upgrade(&mut self, viewer: Pk) {
        if self.accounts.is_empty() {
            self.accounts
                .push(AccountConfig::lists_of("self".to_string(), None, None));
        }
        for account in &mut self.accounts {
            account.viewer.get_or_insert(viewer);
        }
        self.schema = self.written_schema();
    }

    pub fn written_schema(&self) -> u32 {
        if self.months.is_empty() && self.days.is_empty() {
            WITHOUT_MONTH_DAYS
        } else {
            SCHEMA
        }
    }
}

fn quoted_list(values: &[String]) -> String {
    values
        .iter()
        .map(|value| quote(value))
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn quote(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\u{:04X}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quoted_value_with_any_control_character_reads_back() {
        let pasted = "a\u{0c}b\"c\\d\ne\u{1b}[2K";
        let text = format!(
            "schema = 1\nevery = \"6h\"\n\n[webhook]\nurl = \"https://h.test/x\"\n[webhook.headers]\nX-Note = {}\n",
            quote(pasted)
        );
        let config = parse(&text, Path::new("watch.toml")).expect("it parses");
        assert_eq!(
            config
                .webhook
                .unwrap()
                .headers
                .get("X-Note")
                .map(String::as_str),
            Some(pasted)
        );
    }

    fn at(text: &str) -> Result<WatchConfig, ParseError> {
        parse(text, Path::new("watch.toml"))
    }

    #[test]
    fn it_reads_an_interval_and_a_webhook() {
        let config = at(r#"
schema = 1
every = "6h"
jitter = "15m"

[webhook]
url = "https://n8n.local/webhook/snob"
heartbeat = true

[webhook.headers]
"X-Source" = "homelab"
"#)
        .unwrap();

        assert_eq!(config.every, Some(Duration::from_secs(21_600)));
        assert_eq!(config.jitter, Some(Duration::from_secs(900)));
        let webhook = config.webhook.unwrap();
        assert_eq!(webhook.url, "https://n8n.local/webhook/snob");
        assert!(webhook.heartbeat);
        assert_eq!(webhook.headers["X-Source"], "homelab");
        assert_eq!(webhook.format, WebhookFormat::Json, "the default");
    }

    #[test]
    fn a_webhook_format_is_one_of_five_words() {
        let read = |format: &str| {
            at(&format!(
                "schema = 1\n[webhook]\nurl = \"https://ntfy.sh/x\"\nformat = \"{format}\"\n"
            ))
            .map(|config| config.webhook.map(|webhook| webhook.format))
        };
        assert_eq!(read("ntfy").unwrap(), Some(WebhookFormat::Ntfy));
        assert_eq!(read("slack").unwrap(), Some(WebhookFormat::Slack));
        assert!(
            read("teams").is_err(),
            "a misspelling is refused, not ignored"
        );
    }

    #[test]
    fn a_file_cannot_name_a_schedule_twice() {
        let both = at(r#"
schema = 1
cron = "0 9 * * 1"
at = ["21:00"]
"#)
        .unwrap_err();
        let message = both.to_string();
        assert!(message.contains("cron"), "{message}");
        assert!(message.contains("at"), "{message}");

        assert!(
            at(r#"
schema = 1
cron = "0 9 * * 1"
on = ["thu"]
"#)
            .is_err(),
            "the day half names it twice just as much as the time half"
        );
        for half in [r#"days = ["1"]"#, r#"months = ["jan"]"#] {
            let error = at(&format!("schema = 3\ncron = \"0 9 * * 1\"\n{half}\n")).unwrap_err();
            assert!(
                matches!(error, ParseError::Invalid { .. }),
                "{half}: {error}"
            );
        }

        assert!(
            at(r#"
schema = 1
cron = "0 9 * * 1"
every = "2w"
"#)
            .is_ok()
        );
    }

    #[test]
    fn days_of_the_week_beside_days_of_the_month_are_refused() {
        let error = at(r#"
schema = 3
on = ["mon"]
days = ["15"]
at = ["09:00"]
"#)
        .unwrap_err();
        assert!(matches!(error, ParseError::Invalid { .. }), "{error}");
        assert!(error.to_string().contains("\"days\""), "{error}");
    }

    #[test]
    fn it_reads_a_calendar() {
        let config = at(r#"
schema = 1
on = ["mon", "thu"]
at = ["09:00", "21:00"]
"#)
        .unwrap();
        assert_eq!(config.on, vec!["mon", "thu"]);
        assert_eq!(config.at, vec!["09:00", "21:00"]);
    }

    #[test]
    fn a_key_that_is_not_a_key_is_refused_rather_than_ignored() {
        let error = at("schema = 1\nevry = \"6h\"\n").unwrap_err();
        assert!(matches!(error, ParseError::Invalid { .. }), "{error}");
        assert!(error.to_string().contains("evry"), "{error}");
    }

    #[test]
    fn a_file_from_a_newer_version_says_so() {
        let error = at("schema = 99\n").unwrap_err();
        assert!(
            matches!(error, ParseError::Unknown { found: 99, .. }),
            "{error}"
        );
        assert!(error.to_string().contains("update"), "{error}");
    }

    #[test]
    fn a_newer_file_is_refused_for_its_schema_even_when_it_carries_a_key_this_version_never_had() {
        for text in [
            "schema = 99\nsomething_new = true\n",
            "schema = 99\n[webhook]\nurl = \"https://n8n.local/hook\"\nretries = 3\n",
        ] {
            let error = at(text).unwrap_err();
            assert!(
                matches!(error, ParseError::Unknown { found: 99, .. }),
                "{text:?} was refused as a typo rather than as a newer file: {error}"
            );
        }

        let typo = at("schema = 1\nsomething_new = true\n").unwrap_err();
        assert!(matches!(typo, ParseError::Invalid { .. }), "{typo}");
    }

    #[test]
    fn a_duration_that_is_not_one_is_refused_where_it_is_written() {
        let error = at("schema = 1\nevery = \"six hours\"\n").unwrap_err();
        assert!(
            error.to_string().contains("not a valid duration"),
            "{error}"
        );
    }

    #[test]
    fn a_third_party_carries_when_it_was_agreed_to() {
        let config = at(r#"
schema = 1
every = "6h"

[[account]]
target = "self"

[[account]]
target = "someone"
[account.consent]
agreed_at = 1786925176
"#)
        .unwrap();

        assert_eq!(config.accounts.len(), 2);
        assert!(config.accounts[0].is_own());
        assert!(config.accounts[0].consent.is_none());
        assert_eq!(
            config.accounts[1].consent.unwrap().agreed_at,
            Epoch::new(1_786_925_176)
        );
    }

    #[test]
    fn what_the_template_writes_is_what_the_parser_reads() {
        let whole =
            |windows: &str, unix: &str| PathBuf::from(if cfg!(windows) { windows } else { unix });
        let name_of = |pk: Pk| Some(format!("user{pk}"));
        let calendar = WatchConfig {
            schema: SCHEMA,
            every: Some(Duration::from_secs(1_209_600)),
            at: vec!["09:00".to_string(), "21:30".to_string()],
            on: vec!["mon".to_string(), "thu".to_string()],
            months: vec!["jan".to_string(), "jul".to_string()],
            days: vec![],
            cron: None,
            jitter: Some(Duration::from_secs(900)),
            webhook: Some(WebhookConfig {
                url: r#"https://n8n.local/webhook/a"b\c"#.to_string(),
                headers: [
                    ("X-Source".to_string(), "homelab".to_string()),
                    ("X-Odd".to_string(), "a\"b".to_string()),
                ]
                .into_iter()
                .collect(),
                heartbeat: true,
                format: WebhookFormat::Discord,
            }),
            accounts: vec![
                AccountConfig::lists_of("self".to_string(), Some(Pk::new(1)), None),
                AccountConfig::lists_of(
                    "someone".to_string(),
                    Some(Pk::new(2)),
                    Some(ConsentConfig {
                        agreed_at: Epoch::new(1_700_000_000),
                    }),
                ),
                AccountConfig {
                    posts: Some(PostsConfig {
                        save_to: Some(whole(r"D:\media\school", "/srv/media/school")),
                        quality: Some(VideoQuality::Compat),
                    }),
                    lists: false,
                    ..AccountConfig::lists_of("school".to_string(), Some(Pk::new(1)), None)
                },
                AccountConfig {
                    posts: Some(PostsConfig::default()),
                    ..AccountConfig::lists_of(
                        "friend".to_string(),
                        Some(Pk::new(2)),
                        Some(ConsentConfig {
                            agreed_at: Epoch::new(1_700_000_001),
                        }),
                    )
                },
                AccountConfig {
                    posts: Some(PostsConfig {
                        save_to: Some(whole(r"C:\Users\o'brien\media", "/srv/media/o'brien")),
                        quality: Some(VideoQuality::Best),
                    }),
                    ..AccountConfig::lists_of("self".to_string(), Some(Pk::new(2)), None)
                },
            ],
        };
        assert_eq!(
            at(&template(&calendar, true, name_of)).expect("the template has to parse"),
            calendar,
            "a field the template does not write is a setting that disappears"
        );

        let cron = WatchConfig {
            cron: Some("0 9 * * 1,4".to_string()),
            ..Default::default()
        };
        assert_eq!(at(&template(&cron, false, name_of)).unwrap(), cron);
        assert_eq!(cron.schema, 2, "a file without months or days");

        let month_days = WatchConfig {
            schema: SCHEMA,
            at: vec!["09:00".to_string()],
            days: vec!["1".to_string(), "first mon".to_string()],
            months: vec!["jan".to_string()],
            ..Default::default()
        };
        assert_eq!(
            at(&template(&month_days, false, name_of)).unwrap(),
            month_days
        );

        assert_eq!(
            at(&template(&calendar, false, name_of)).unwrap(),
            at(&template(&calendar, true, name_of)).unwrap(),
            "the signing note is prose, not configuration"
        );
    }

    #[test]
    fn the_default_is_an_empty_file_of_this_schema() {
        assert_eq!(at("schema = 2\n").unwrap(), WatchConfig::default());
        assert_eq!(
            at(&template(&WatchConfig::default(), false, |_| None)).unwrap(),
            WatchConfig::default()
        );
    }

    #[test]
    fn a_file_without_months_or_days_still_says_schema_2() {
        let read = at("schema = 3\nevery = \"6h\"\n").unwrap();
        assert_eq!(read.schema, 3);
        assert_eq!(read.written_schema(), 2);
        assert!(template(&read, false, |_| None).contains("schema = 2\n"));

        let mut upgraded = at("schema = 1\nevery = \"6h\"\n").unwrap();
        upgraded.upgrade(Pk::new(7));
        assert_eq!(upgraded.schema, 2);

        let monthly = WatchConfig {
            at: vec!["09:00".to_string()],
            months: vec!["jan".to_string()],
            ..Default::default()
        };
        assert_eq!(monthly.written_schema(), SCHEMA);
        assert!(template(&monthly, false, |_| None).contains(&format!("schema = {SCHEMA}\n")));
    }

    #[test]
    fn every_schema_up_to_this_one_reads() {
        let entry = "[[account]]\ntarget = \"friend\"\n";
        let old = at(&format!("schema = 1\nevery = \"6h\"\n\n{entry}")).unwrap();
        assert_eq!(old.schema, 1);
        assert_eq!(old.accounts[0].viewer, None);

        let new = at(&format!(
            "schema = 2\nevery = \"6h\"\n\n{entry}viewer = 42\n"
        ))
        .unwrap();
        assert_eq!(new.schema, 2);
        assert_eq!(new.accounts[0].viewer, Some(Pk::new(42)));

        let newest = at("schema = 3\ndays = [\"last fri\"]\nat = [\"18:00\"]\n").unwrap();
        assert_eq!(newest.schema, 3);
        assert_eq!(newest.days, ["last fri"]);

        let newer = at("schema = 4\n").unwrap_err();
        assert!(
            matches!(newer, ParseError::Unknown { found: 4, .. }),
            "{newer}"
        );
    }

    #[test]
    fn the_viewer_is_written_with_its_name_before_the_consent() {
        let config = WatchConfig {
            every: Some(Duration::from_secs(21_600)),
            accounts: vec![AccountConfig::lists_of(
                "friend".to_string(),
                Some(Pk::new(42)),
                Some(ConsentConfig {
                    agreed_at: Epoch::new(1_700_000_000),
                }),
            )],
            ..Default::default()
        };
        let text = template(&config, false, |pk| {
            (pk == Pk::new(42)).then(|| "me".to_string())
        });
        let viewer = text.find("viewer = 42  # @me\n").expect(&text);
        let consent = text.find("[account.consent]").expect(&text);
        assert!(viewer < consent, "{text}");
        assert_eq!(at(&text).unwrap(), config);

        let text = template(&config, false, |_| Some("me\nevery = \"1m\"".to_string()));
        assert!(text.contains("viewer = 42\n"), "{text}");
        assert_eq!(at(&text).unwrap(), config);
    }

    #[test]
    fn a_schema_1_file_upgrades_to_its_one_account() {
        let me = Pk::new(7);
        let mut listed = at(
            "schema = 1\nevery = \"6h\"\n\n[[account]]\ntarget = \"self\"\n\n\
             [[account]]\ntarget = \"friend\"\n",
        )
        .unwrap();
        listed.upgrade(me);
        assert_eq!(listed.schema, 2, "a file without months or days");
        assert!(listed.accounts.iter().all(|a| a.viewer == Some(me)));
        assert_eq!(listed.accounts.len(), 2);

        let mut empty = at("schema = 1\nevery = \"6h\"\n").unwrap();
        empty.upgrade(me);
        assert_eq!(
            empty.accounts,
            vec![AccountConfig::lists_of("self".to_string(), Some(me), None)]
        );
        assert_eq!(at(&template(&empty, false, |_| None)).unwrap(), empty);
    }

    #[test]
    fn an_entry_that_watches_nothing_is_refused() {
        let error =
            at("schema = 2\n[[account]]\ntarget = \"school\"\nlists = false\n").unwrap_err();
        assert!(matches!(error, ParseError::Invalid { .. }), "{error}");
        assert!(error.to_string().contains("watches nothing"), "{error}");

        let posts_only =
            at("schema = 2\n[[account]]\ntarget = \"school\"\nlists = false\n[account.posts]\n")
                .unwrap();
        assert!(!posts_only.accounts[0].lists);
        assert_eq!(posts_only.accounts[0].posts, Some(PostsConfig::default()));
    }

    #[test]
    fn a_relative_save_to_is_refused() {
        let error = at(
            "schema = 2\n[[account]]\ntarget = \"school\"\n[account.posts]\nsave_to = \"media\"\n",
        )
        .unwrap_err();
        assert!(matches!(error, ParseError::Invalid { .. }), "{error}");
        assert!(error.to_string().contains("save_to"), "{error}");

        let whole = if cfg!(windows) {
            r"'D:\media'"
        } else {
            "'/srv/media'"
        };
        assert!(
            at(&format!(
                "schema = 2\n[[account]]\ntarget = \"school\"\n[account.posts]\nsave_to = {whole}\n"
            ))
            .is_ok()
        );
    }

    #[test]
    fn a_file_written_before_posts_existed_reads_as_lists_only() {
        let config = at("schema = 2\nevery = \"6h\"\n[[account]]\ntarget = \"self\"\n").unwrap();
        assert!(config.accounts[0].lists);
        assert_eq!(config.accounts[0].posts, None);
        let text = template(&config, false, |_| None);
        assert!(!text.contains("lists"), "{text}");
        assert!(!text.contains("posts"), "{text}");
    }

    #[test]
    fn an_unknown_key_under_posts_is_refused() {
        let error =
            at("schema = 2\n[[account]]\ntarget = \"school\"\n[account.posts]\nsave = \"/x\"\n")
                .unwrap_err();
        assert!(error.to_string().contains("save"), "{error}");
        assert!(
            at("schema = 2\n[[account]]\ntarget = \"school\"\n[account.posts]\nquality = \"4k\"\n")
                .is_err(),
            "a quality is one of two words"
        );
    }

    #[test]
    fn a_schedule_on_its_own_is_a_whole_file() {
        let config = at("schema = 1\nevery = \"6h\"\n").unwrap();
        assert!(config.webhook.is_none());
        assert!(config.accounts.is_empty());
    }

    use proptest::prelude::*;

    proptest! {
        #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::with_cases(128) })]

        #[test]
        fn parsing_a_watch_config_never_panics_on_any_text(
            text in prop_oneof![
                any::<String>(),
                any::<String>().prop_map(|body| format!("schema = 2\n{body}")),
            ],
        ) {
            let _ = at(&text);
        }
    }
}

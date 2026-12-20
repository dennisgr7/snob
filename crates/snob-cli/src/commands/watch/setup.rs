use anyhow::{Context, Result, bail};
use snob_core::model::printable;
use snob_core::outcome::Outcome;
use snob_core::secret::Secret;
use snob_core::{Epoch, Pk};
use snob_core::{duration, watch::schedule};
use snob_engine::actions::lists::{target, walk};
use snob_engine::automation::monitor::check::{CheckReport, Verdict, What};
use snob_engine::automation::monitor::webhook::{self, Webhook};
use snob_engine::foundations::exit::ExitError;
use snob_engine::foundations::ig::a_client_would_use_a_page;
use snob_engine::foundations::pace::{ACCOUNTS_PER_PAGE, PAGES_PER_SITTING};
use snob_engine::local::paths::{AccountPaths, AppPaths};
use snob_engine::local::secrets::{Kind, SecretStore};
use snob_engine::local::watch_config::{
    self, AccountConfig, ConsentConfig, PostsConfig, WatchConfig, WebhookConfig,
};
use snob_engine::session::account::{self, Registry};

use crate::cli::WatchSetupArgs;
use crate::ui;

use super::preflight::{baseline_now, describe_check, preflight};
use super::schedule::{calendar_from, schedule_from};
use super::status::describe_config;
use crate::report::plural;

pub async fn setup(
    args: WatchSetupArgs,
    secrets: SecretStore,
    paths: &AppPaths,
    account: Option<&AccountPaths>,
) -> Result<Outcome> {
    if !ui::can_show_a_menu() {
        return Err(ExitError::new(
            Outcome::Interrupted,
            "\"snob watch setup\" asks questions and there is no terminal to ask at.\n\
             Write the file by hand, or run this where you can answer."
                .to_string(),
        )
        .into());
    }

    let existing = existing_to_replace(paths, args.dry_run)?;
    if let Some(existing) = &existing {
        ui::info(&format!(
            "There is already a configuration at {}.",
            watch_config::path(paths).display()
        ));
        describe_config(existing)
            .iter()
            .for_each(|l| eprintln!("  {l}"));
        if !ui::confirm("Replace it?", false)? {
            return Err(
                ExitError::new(Outcome::Interrupted, "nothing was changed".to_string()).into(),
            );
        }
    }

    let mut config = ask_schedule()?;
    let answers = ask_webhook()?;
    let own = account.and_then(|a| {
        account::username(&Registry::load(paths).unwrap_or_default(), a.pk()).map(str::to_string)
    });
    let accounts = ask_accounts(answers.url.as_deref(), own.as_deref())?;

    let replaced = existing.or_else(|| watch_config::load(paths).ok().flatten());
    config.webhook = answers.url.as_ref().map(|url| WebhookConfig {
        url: url.clone(),
        headers: answers.headers.iter().cloned().collect(),
        heartbeat: answers.heartbeat,
        format: replaced
            .as_ref()
            .and_then(|e| e.webhook.as_ref())
            .filter(|w| &w.url == url)
            .map_or_else(|| format_for(url), |w| w.format),
    });
    config.accounts = entries_to_write(accounts, account.map(|a| a.pk()), replaced.as_ref());

    let registry = Registry::load(paths).unwrap_or_default();
    let text = watch_config::template(&config, answers.signing_key.is_some(), |pk| {
        account::username(&registry, pk).map(str::to_string)
    });

    watch_config::parse(&text, &watch_config::path(paths))
        .context("the configuration this produced could not be read back; this is a bug")?;

    if args.dry_run {
        crate::ui::say!("{text}");
        ui::info("Nothing was written.");
        return Ok(Outcome::Ok);
    }

    let written = watch_config::write(paths, &text)?;
    answers.store_secrets(&secrets)?;

    ui::info(&format!("Written to {}.", written.display()));

    crate::ui::say!();
    let report = preflight(&Default::default(), &secrets, paths, account).await?;
    for line in describe_check(&report) {
        crate::ui::say!("{line}");
    }

    offer_the_baseline(&report, &secrets, paths, account).await?;

    ui::info("Start it with \"snob watch\", or print a timer for it with \"snob watch unit\".");
    Ok(Outcome::Ok)
}

fn existing_to_replace(paths: &AppPaths, dry_run: bool) -> Result<Option<WatchConfig>> {
    if dry_run {
        return Ok(None);
    }
    Ok(watch_config::load(paths)?)
}

fn entries_to_write(
    answered: Vec<Answered>,
    in_use: Option<Pk>,
    replaced: Option<&WatchConfig>,
) -> Vec<AccountConfig> {
    let others = replaced
        .into_iter()
        .flat_map(|config| &config.accounts)
        .filter(|entry| {
            in_use.is_some() && entry.viewer.is_some_and(|viewer| Some(viewer) != in_use)
        })
        .cloned();
    let answered = answered.into_iter().map(|answer| AccountConfig {
        lists: answer.lists,
        posts: answer.posts,
        ..AccountConfig::lists_of(
            answer.target,
            in_use,
            answer.consent.map(|agreed_at| ConsentConfig { agreed_at }),
        )
    });
    others.chain(answered).collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Answered {
    target: String,
    consent: Option<Epoch>,
    lists: bool,
    posts: Option<PostsConfig>,
}

impl Answered {
    fn lists(target: &str, consent: Option<Epoch>) -> Self {
        Self {
            target: target.to_string(),
            consent,
            lists: true,
            posts: None,
        }
    }
}

struct BaselineCost {
    accounts: usize,
    followers: u64,
    following: u64,
    pages: u64,
    requests: u64,
    uncounted: usize,
    posts: usize,
}

const POSTS_BASELINE_REQUESTS: u64 = 6;

impl BaselineCost {
    fn sentence(&self) -> String {
        let posts = match self.posts {
            0 => String::new(),
            n => format!(", and reading the newest posts of {n} account{}", plural(n)),
        };
        let mut line = format!(
            "Taking it now means walking {} followers and {} following across {} account{}{posts}: \
             roughly {} requests, {}.",
            self.followers,
            self.following,
            self.accounts,
            plural(self.accounts),
            self.requests,
            self.how_long()
        );
        if self.uncounted > 0 {
            line.push_str(&format!(
                " {} of them could not be counted, so it is longer than that.",
                self.uncounted
            ));
        }
        line
    }

    fn how_long(&self) -> String {
        let per_sitting = u64::from(PAGES_PER_SITTING);
        if self.pages <= per_sitting {
            return "a few minutes".to_string();
        }
        let rests = (self.pages - 1) / per_sitting;
        let rests = format!(
            "{rests} pause{} of five to fifteen minutes, one about every {} accounts",
            plural(rests as usize),
            per_sitting * u64::from(ACCOUNTS_PER_PAGE)
        );
        let ceiling = u64::from(snob_core::budget::accounts_per_day(
            None,
            snob_core::clock::EpochMs::new(0),
        ));
        if self.followers + self.following > ceiling {
            format!(
                "over more than a day, since at most {ceiling} accounts are read in a day, and {rests}"
            )
        } else {
            format!("with {rests}")
        }
    }
}

fn baseline_cost(report: &CheckReport, browser: bool) -> BaselineCost {
    let mut cost = BaselineCost {
        accounts: 0,
        followers: 0,
        following: 0,
        pages: 0,
        requests: 0,
        uncounted: 0,
        posts: 0,
    };
    for checked in &report.checked {
        if let What::Posts {
            baseline_at: None, ..
        } = &checked.what
        {
            cost.posts += 1;
            cost.requests += POSTS_BASELINE_REQUESTS;
            continue;
        }
        let What::Account {
            followers,
            following,
            lists: true,
            ..
        } = &checked.what
        else {
            continue;
        };
        cost.accounts += 1;
        match (followers, following) {
            (Some(a), Some(b)) => {
                cost.followers += a;
                cost.following += b;
                cost.pages += walk::pages_to_walk(*a) + walk::pages_to_walk(*b);
                cost.requests +=
                    walk::requests_to_walk(*a, browser) + walk::requests_to_walk(*b, browser);
            }
            _ => cost.uncounted += 1,
        }
    }
    cost
}

async fn offer_the_baseline(
    report: &CheckReport,
    secrets: &SecretStore,
    paths: &AppPaths,
    account: Option<&AccountPaths>,
) -> Result<()> {
    if report.verdict() == Verdict::Failed {
        return Ok(());
    }
    if !report.wants_a_baseline() || !ui::can_show_a_menu() {
        return Ok(());
    }

    crate::ui::say!();
    ui::info(&format!(
        "There is no capture to compare against yet, so the first scheduled run \
         will lay one down and report nothing.\n{}",
        baseline_cost(report, a_client_would_use_a_page()).sentence()
    ));
    if !ui::confirm("Take the first capture now?", false)? {
        ui::info("Left for the first scheduled run, which will report nothing and say so.");
        return Ok(());
    }

    let configured = watch_config::load(paths)?;
    baseline_now(paths, configured.as_ref(), secrets, account).await
}

fn store_secret(secrets: &SecretStore, kind: Kind, value: Option<Secret>) -> Result<()> {
    match value {
        Some(secret) => secrets.save_secret(kind, &secret).with_context(|| {
            "the secret could not be stored in the keyring. Pass it on the command line \
             instead -- \"--sign-with\" or \"--header\" -- where a systemd unit can supply it \
             from an environment file."
        })?,
        None => secrets.forget_secret(kind)?,
    }
    Ok(())
}

fn ask_schedule() -> Result<WatchConfig> {
    let choice = ui::menu::choose(
        "How often should it look?",
        &[
            "Every so often (6h, 2d, 2w)",
            "On certain days, at certain times",
            "On certain days of the month (1,15 or first mon)",
            "A cron expression I already have",
        ],
    )?
    .ok_or_else(|| ExitError::new(Outcome::Interrupted, "nothing was changed".to_string()))?;

    let mut config = WatchConfig::default();

    match choice {
        0 => {
            config.every = Some(asked_until_it_holds(
                "How often? (for example 6h)",
                interval_of,
            )?)
        }
        1 => loop {
            let days = ui::prompt_line("Which days? (mon,thu -- or blank for every day)")?;
            let times = ui::prompt_line("At what times? (09:00 or 09:00,21:00)")?;
            match calendar_of(&days, &times) {
                Ok((on, at)) => {
                    config.on = on;
                    config.at = at;
                    break;
                }
                Err(e) => ui::warn(&format!("{e:#}; once more")),
            }
        },
        2 => loop {
            let days = ui::prompt_line("Which days of the month? (1,15 or first mon)")?;
            let months = ui::prompt_line("In which months? (jan,jul -- or blank for every month)")?;
            let times = ui::prompt_line("At what times? (09:00 or 09:00,21:00)")?;
            match month_calendar_of(&days, &months, &times) {
                Ok((days, months, at)) => {
                    config.days = days;
                    config.months = months;
                    config.at = at;
                    break;
                }
                Err(e) => ui::warn(&format!("{e:#}; once more")),
            }
        },
        _ => {
            config.cron = Some(asked_until_it_holds(
                "The expression? (for example 0 9 * * 1,4)",
                cron_of,
            )?);
        }
    }

    let schedule = schedule_from(&Default::default(), Some(&config))?;
    config.jitter = ask_jitter(&schedule)?;

    Ok(config)
}

fn ask_jitter(schedule: &schedule::Schedule) -> Result<Option<std::time::Duration>> {
    let room = room_for(schedule);
    if room.is_zero() {
        ui::info(
            "This schedule has no room to be pushed later: the gap between two runs is \
             already the smallest one allowed, so every run happens on its moment.",
        );
        return Ok(None);
    }

    let question = format!(
        "How far may a run be pushed later, so it does not land on the same second every \
         time? (blank for {}, \"0\" for none, at most {})",
        duration::format(schedule.jitter()),
        duration::format(room)
    );
    asked_until_it_holds(&question, |typed| jitter_of(schedule, typed))
}

fn jitter_of(schedule: &schedule::Schedule, typed: &str) -> Result<Option<std::time::Duration>> {
    if typed.trim().is_empty() {
        return Ok(None);
    }
    let wanted = duration::parse(typed.trim()).map_err(|e| anyhow::anyhow!(e))?;
    if schedule.clone().with_jitter(wanted).jitter() < wanted {
        bail!(
            "{} is more room than this schedule has. At most {} can be taken out of the gap \
             between two runs without costing the next one.",
            duration::format(wanted),
            duration::format(room_for(schedule))
        );
    }
    Ok(Some(wanted))
}

fn asked_until_it_holds<T>(question: &str, holds: impl Fn(&str) -> Result<T>) -> Result<T> {
    loop {
        let answer = ui::prompt_line(question)?;
        match holds(&answer) {
            Ok(value) => return Ok(value),
            Err(e) => ui::warn(&format!("{e:#}; once more")),
        }
    }
}

fn room_for(schedule: &schedule::Schedule) -> std::time::Duration {
    schedule
        .clone()
        .with_jitter(std::time::Duration::MAX)
        .jitter()
}

fn interval_of(text: &str) -> Result<std::time::Duration> {
    let every = duration::parse(text).map_err(|e| anyhow::anyhow!(e))?;
    schedule::Schedule::every(every)?;
    Ok(every)
}

fn listed(text: &str) -> Vec<&str> {
    text.split(',')
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .collect()
}

fn calendar_of(days: &str, times: &str) -> Result<(Vec<String>, Vec<String>)> {
    let days = listed(days);
    let times = listed(times);

    calendar_from(&days, &times)?;

    Ok((
        days.iter().map(|d| (*d).to_string()).collect(),
        times.iter().map(|t| (*t).to_string()).collect(),
    ))
}

fn month_calendar_of(
    days: &str,
    months: &str,
    times: &str,
) -> Result<(Vec<String>, Vec<String>, Vec<String>)> {
    let owned =
        |text: &str| -> Vec<String> { listed(text).into_iter().map(String::from).collect() };
    let spec = schedule::Spec {
        days: owned(days),
        months: owned(months),
        at: owned(times),
        ..Default::default()
    };
    if spec.days.is_empty() {
        bail!("which days of the month? try 1,15 or first mon");
    }
    spec.build()?;
    Ok((spec.days, spec.months, spec.at))
}

fn cron_of(expression: &str) -> Result<String> {
    schedule::Schedule::cron(expression)?;
    Ok(expression.trim().to_string())
}

struct WebhookAnswers {
    url: Option<String>,
    heartbeat: bool,
    headers: Vec<(String, String)>,
    signing_key: Option<Secret>,
    token: Option<Secret>,
}

impl WebhookAnswers {
    fn store_secrets(self, secrets: &SecretStore) -> Result<()> {
        store_secret(secrets, Kind::WatchSigningKey, self.signing_key)?;
        store_secret(secrets, Kind::WatchToken, self.token)?;
        Ok(())
    }
}

fn ask_webhook() -> Result<WebhookAnswers> {
    if !ui::confirm("Send each report to a webhook?", true)? {
        ui::info(
            "Nothing will be sent. \"snob watch --json >> events.ndjson\" is a complete way to \
             use it without one.",
        );
        return Ok(WebhookAnswers {
            url: None,
            heartbeat: false,
            headers: vec![],
            signing_key: None,
            token: None,
        });
    }

    let (url, parsed) = asked_until_it_holds("Where? (https://n8n.local/webhook/snob)", |url| {
        let parsed = url::Url::parse(url.trim()).context("what was typed is not an address")?;
        Ok((url.to_string(), parsed))
    })?;

    let mut typed = Vec::new();
    if ui::confirm(
        "Does it need any other headers? (written into watch.toml as they are; a token goes \
         in the next question, which keeps it in the keyring)",
        false,
    )? {
        loop {
            let line = ui::prompt_line(
                "Name: value (blank when there are no more, a name typed twice keeps the last)",
            )?;
            let line = line.trim();
            if line.is_empty() {
                break;
            }
            let Some((name, value)) = line.split_once(':') else {
                ui::warn(&format!(
                    "\"{}\" is not a header; write it as \"Name: value\"",
                    printable(line)
                ));
                continue;
            };
            if name.trim().eq_ignore_ascii_case("authorization") {
                ui::warn(
                    "an Authorization header is a secret and is not written into watch.toml. \
                     Answer the next question instead: it stores the value in the system keyring.",
                );
                continue;
            }
            typed.push((name.trim().to_string(), value.trim().to_string()));
        }
    }
    let headers = last_of_each(typed);

    webhook::check(&Webhook {
        url: parsed,
        headers: headers.clone(),
        key: None,
        token: None,
    })?;

    let mut token = None;
    if ui::confirm("Does it need an Authorization header?", false)? {
        loop {
            let value = ui::prompt_secret("The header value (for example \"Bearer abc123\")")?;
            if value.trim().is_empty() {
                ui::warn("an Authorization value cannot be empty; once more");
                continue;
            }
            token = Some(Secret::new(value.to_string()));
            break;
        }
    }

    let signing_key = if ui::confirm(
        "Sign the body, so the receiver can check it came from here?",
        true,
    )? {
        loop {
            let value = ui::prompt_secret("A shared secret (at least 32 characters, random)")?;
            match crate::cli::signing_secret(&value) {
                Ok(value) => break Some(Secret::new(value)),
                Err(why) => ui::warn(&format!("{why}; once more")),
            }
        }
    } else {
        None
    };

    let heartbeat = ui::confirm(
        "Send a report even when nothing changed, so silence means it stopped?",
        false,
    )?;

    Ok(WebhookAnswers {
        url: Some(url.trim().to_string()),
        heartbeat,
        headers,
        signing_key,
        token,
    })
}

fn last_of_each(typed: Vec<(String, String)>) -> Vec<(String, String)> {
    let mut headers = std::collections::BTreeMap::new();
    for (name, value) in typed {
        headers.insert(name, value);
    }
    headers.into_iter().collect()
}

fn refused_name(name: &str, own: Option<&str>, answered: &[Answered]) -> Option<String> {
    if !snob_core::model::possible_username(name) {
        return Some(format!(
            "\"{}\" cannot be a username: letters, digits, dots and underscores only",
            printable(name)
        ));
    }
    if name.eq_ignore_ascii_case("self") || own.is_some_and(|own| own.eq_ignore_ascii_case(name)) {
        return Some("that is your own account, which is watched already".to_string());
    }
    if answered
        .iter()
        .any(|entry| entry.target.eq_ignore_ascii_case(name))
    {
        return Some(format!("@{} is in the list already", printable(name)));
    }
    None
}

fn ask_accounts(webhook: Option<&str>, own_name: Option<&str>) -> Result<Vec<Answered>> {
    let mut own = Answered::lists("self", None);
    if ui::confirm("Report your own new posts too?", false)? {
        own.posts = Some(ask_posts()?);
    }
    let mut accounts = vec![own];

    if ui::confirm("Also watch somebody else's account?", false)? {
        loop {
            let name = ui::prompt_line("Whose? (their username, or blank to stop)")?;
            let name = target::clean(name.trim());
            if name.is_empty() {
                break;
            }
            if let Some(why) = refused_name(name, own_name, &accounts) {
                ui::warn(&why);
                continue;
            }
            let what = ui::menu::choose(
                &format!("What of @{} should be watched?", printable(name)),
                &["Their followers and following", "Their new posts", "Both"],
            )?;
            let Some(what) = what else {
                continue;
            };
            let (lists, posts) = (what != 1, what != 0);
            let consent = if lists {
                ui::warn(
                    "reading somebody else's lists is a heavier request than reading your \
                     own, and Instagram is readier to refuse it. A scheduled run cannot ask, \
                     so the answer is recorded in the file.",
                );
                if !ui::confirm(&consent_question(name, webhook), false)? {
                    continue;
                }
                Some(snob_core::clock::now())
            } else {
                None
            };
            accounts.push(Answered {
                target: name.to_string(),
                consent,
                lists,
                posts: if posts { Some(ask_posts()?) } else { None },
            });
        }
    }
    Ok(accounts)
}

fn ask_posts() -> Result<PostsConfig> {
    loop {
        let answer = ui::prompt_line(
            "Save their photos and videos in which directory? (a whole path, or blank to \
             save nothing)",
        )?;
        match save_to_of(&answer) {
            Ok(save_to) => {
                return Ok(PostsConfig {
                    save_to,
                    quality: None,
                });
            }
            Err(why) => ui::warn(&why),
        }
    }
}

fn save_to_of(answer: &str) -> std::result::Result<Option<std::path::PathBuf>, String> {
    let answer = answer.trim();
    if answer.is_empty() {
        return Ok(None);
    }
    let dir = std::path::PathBuf::from(answer);
    if dir.is_absolute() {
        Ok(Some(dir))
    } else {
        Err(format!(
            "{} is not a whole path; write it from the root of a drive",
            printable(answer)
        ))
    }
}

fn consent_question(name: &str, webhook: Option<&str>) -> String {
    match webhook {
        Some(url) => format!(
            "Record that you agreed to read @{}'s lists, and to have what changes in them sent \
             to {}?",
            printable(name),
            webhook::shown(url)
        ),
        None => format!(
            "Record that you agreed to read @{}'s lists?",
            printable(name)
        ),
    }
}

fn format_for(url: &str) -> snob_engine::local::watch_config::WebhookFormat {
    use snob_engine::local::watch_config::WebhookFormat;
    let Ok(url) = url::Url::parse(url) else {
        return WebhookFormat::Json;
    };
    match url.host_str().unwrap_or_default() {
        "hooks.slack.com" => WebhookFormat::Slack,
        "discord.com" | "discordapp.com" if url.path().starts_with("/api/webhooks/") => {
            WebhookFormat::Discord
        }
        "ntfy.sh" => WebhookFormat::Ntfy,
        _ => WebhookFormat::Json,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::watch::fixtures::watch_toml;
    use snob_engine::automation::monitor::check::Checked;

    #[test]
    fn a_dry_run_does_not_read_the_file_it_will_not_touch() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        watch_config::write(
            &paths,
            "schema = 1
evry = \"6h\"
",
        )
        .unwrap();

        assert!(
            existing_to_replace(&paths, true).unwrap().is_none(),
            "a dry run writes nothing, so it has nothing to ask about replacing"
        );
        assert!(
            existing_to_replace(&paths, false).is_err(),
            "a real run is about to overwrite it, so it still has to read it"
        );
    }

    #[test]
    fn the_offer_describes_the_walk_it_is_about_to_make() {
        let account = |followers, following| Checked {
            what: What::Account {
                target: None,
                pk: Some(Pk::new(1)),
                followers,
                following,
                may_run_unattended: true,
                lists: true,
            },
            verdict: Verdict::Ok,
            problem: None,
        };

        let both = CheckReport {
            checked: vec![account(Some(512), Some(340)), account(Some(88), Some(12))],
        };
        let cost = baseline_cost(&both, true);
        assert_eq!(
            (cost.accounts, cost.followers, cost.following),
            (2, 600, 352),
            "every account the walk covers, not the first one with counters on it"
        );
        assert_eq!(
            cost.pages,
            72 + 9,
            "counted per account, because each of them pages on its own"
        );
        assert_eq!(
            cost.requests,
            146 + 20,
            "each list opened, and each page followed by its show_many"
        );

        let sentence = cost.sentence();
        assert!(sentence.contains("600 followers"), "{sentence}");
        assert!(sentence.contains("2 accounts"), "{sentence}");
        assert!(
            sentence.ends_with(
                "roughly 166 requests, with 2 pauses of five to fifteen minutes, \
                 one about every 480 accounts."
            ),
            "eighty-one pages fill two sittings: {sentence}"
        );

        let partial = CheckReport {
            checked: vec![account(Some(512), Some(340)), account(None, None)],
        };
        let cost = baseline_cost(&partial, true);
        assert_eq!((cost.accounts, cost.uncounted), (2, 1));
        assert_eq!((cost.pages, cost.requests), (72, 146));
        assert!(
            cost.sentence().contains("could not be counted"),
            "{}",
            cost.sentence()
        );
    }

    #[test]
    fn the_offer_names_how_long_the_walk_takes() {
        let cost = |followers: u64, following: u64| BaselineCost {
            accounts: 1,
            followers,
            following,
            pages: walk::pages_to_walk(followers) + walk::pages_to_walk(following),
            requests: walk::requests_to_walk(followers, true)
                + walk::requests_to_walk(following, true),
            uncounted: 0,
            posts: 0,
        };

        let one_sitting = cost(300, 180).sentence();
        assert!(
            one_sitting.ends_with("roughly 82 requests, a few minutes."),
            "{one_sitting}"
        );

        let one_rest = cost(300, 192).sentence();
        assert!(
            one_rest.ends_with(
                "roughly 84 requests, with 1 pause of five to fifteen minutes, \
                 one about every 480 accounts."
            ),
            "{one_rest}"
        );

        let past_the_day = cost(1_800, 600).sentence();
        assert!(
            past_the_day.contains(
                "roughly 402 requests, over more than a day, since at most 2000 accounts \
                 are read in a day, and 4 pauses"
            ),
            "{past_the_day}"
        );
    }

    #[test]
    fn the_consent_question_names_where_the_names_are_sent() {
        let asked = consent_question("friend", Some("https://n8n.local/webhook/snob"));
        assert!(asked.contains("@friend"), "{asked}");
        assert!(asked.contains("https://n8n.local/webhook/snob"), "{asked}");

        let plain = consent_question("friend", None);
        assert!(plain.contains("@friend"), "{plain}");
        assert!(!plain.contains("sent to"), "{plain}");

        let both = describe_config(&watch_toml(
            "schema = 1\nevery = \"6h\"\n\n[webhook]\nurl = \"https://n8n.local/hook\"\n\n\
             [[account]]\ntarget = \"self\"\n\n[[account]]\ntarget = \"friend\"\n\
             [account.consent]\nagreed_at = 1\n",
        ))
        .join("\n");
        assert!(
            both.contains("go to https://n8n.local/hook"),
            "watching somebody else and sending it somewhere is one fact: {both}"
        );

        let alone = describe_config(&watch_toml(
            "schema = 1\nevery = \"6h\"\n\n[webhook]\nurl = \"https://n8n.local/hook\"\n",
        ))
        .join("\n");
        assert!(!alone.contains("Their usernames"), "{alone}");
    }

    #[test]
    fn each_webhook_secret_is_stored_under_the_kind_that_says_what_it_is_for() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = AppPaths::rooted_at(tmp.path());
        let secrets = SecretStore::new(paths, true).with_service(&format!(
            "snob-ig-test-webhook-answers-{}",
            std::process::id()
        ));

        let answers = WebhookAnswers {
            url: Some("https://n8n.local/webhook/snob".to_string()),
            heartbeat: false,
            headers: vec![],
            signing_key: Some(Secret::new("signing-key-never-leaves-this-machine")),
            token: Some(Secret::new("Bearer token-the-receiver-already-has")),
        };

        if answers.store_secrets(&secrets).is_err() {
            return;
        }

        let stored = |kind| {
            secrets
                .load_secret(kind)
                .unwrap()
                .found()
                .map(|s| s.expose().to_string())
        };

        assert_eq!(
            stored(Kind::WatchSigningKey).as_deref(),
            Some("signing-key-never-leaves-this-machine"),
            "the signing key became the Authorization value, and is now sent to the \
             receiver on every request"
        );
        assert_eq!(
            stored(Kind::WatchToken).as_deref(),
            Some("Bearer token-the-receiver-already-has"),
            "the token became the signing key, so every signature is computed with a \
             value the receiver already holds"
        );

        secrets.forget_secret(Kind::WatchSigningKey).unwrap();
        secrets.forget_secret(Kind::WatchToken).unwrap();
    }

    #[test]
    fn a_header_named_twice_does_not_produce_a_file_the_tool_cannot_read() {
        let headers = last_of_each(vec![
            ("X-Api-Key".to_string(), "a".to_string()),
            ("X-Api-Key".to_string(), "b".to_string()),
        ]);

        let text = watch_config::template(
            &watch_toml(&format!(
                "schema = 1\nevery = \"6h\"\n\n[webhook]\nurl = \"https://n8n.local/hook\"\n\n\
                 [webhook.headers]\n{}\n",
                headers
                    .iter()
                    .map(|(name, value)| format!("\"{name}\" = \"{value}\""))
                    .collect::<Vec<_>>()
                    .join("\n")
            )),
            false,
            |_| None,
        );
        let parsed = watch_config::parse(&text, std::path::Path::new("watch.toml"))
            .expect("the wizard must not write a file it cannot read back");

        assert_eq!(
            parsed.webhook.unwrap().headers["X-Api-Key"],
            "b",
            "the value typed last is the one that was meant"
        );
    }

    #[test]
    fn a_schedule_below_the_floor_is_refused_at_setup() {
        assert!(interval_of("5m").is_err(), "five minutes is too often");
        assert!(
            cron_of("*/5 * * * *").is_err(),
            "the same five minutes, written the other way"
        );
        assert!(
            calendar_of("", "09:00,09:05").is_err(),
            "and again, as two moments five minutes apart"
        );

        assert_eq!(
            interval_of("6h").unwrap(),
            std::time::Duration::from_secs(21_600)
        );
        assert_eq!(cron_of(" 0 9 * * 1,4 ").unwrap(), "0 9 * * 1,4");
        assert_eq!(
            calendar_of("mon, thu", "09:00, 21:00").unwrap(),
            (
                vec!["mon".to_string(), "thu".to_string()],
                vec!["09:00".to_string(), "21:00".to_string()]
            )
        );
        assert!(
            calendar_of("", "09:00").unwrap().0.is_empty(),
            "no days means every day, and no `on` key at all"
        );
    }

    #[test]
    fn the_wizard_reads_a_calendar_the_way_a_run_does() {
        for (days, times) in [
            ("mon,thu", "09:00"),
            ("", "09:00,21:00"),
            ("tues", "09:00"),
            ("mon", "25:00"),
            ("", "09:00,09:05"),
        ] {
            let wizard = calendar_of(days, times);
            let run = calendar_from(
                &days
                    .split(',')
                    .map(str::trim)
                    .filter(|d| !d.is_empty())
                    .collect::<Vec<_>>(),
                &times
                    .split(',')
                    .map(str::trim)
                    .filter(|t| !t.is_empty())
                    .collect::<Vec<_>>(),
            );

            assert_eq!(
                wizard.is_ok(),
                run.is_ok(),
                "{days:?} {times:?}: the wizard and a run disagree"
            );
            if let (Err(a), Err(b)) = (&wizard, &run) {
                assert_eq!(a.to_string(), b.to_string(), "{days:?} {times:?}");
            }
        }
    }

    #[test]
    fn the_wizard_reads_days_of_the_month_as_a_run_reads_them() {
        for (days, months, times) in [
            ("1, 15", "", "09:00"),
            ("first mon,last fri", "jan, jul", "09:00,21:00"),
            ("32", "", "09:00"),
            ("fifth mon", "", "09:00"),
            ("1", "smarch", "09:00"),
            ("1", "", "09:00,09:05"),
            ("1", "", ""),
        ] {
            let typed = |text: &str| -> Vec<String> {
                text.split(',')
                    .map(str::trim)
                    .filter(|item| !item.is_empty())
                    .map(String::from)
                    .collect()
            };
            let file = WatchConfig {
                days: typed(days),
                months: typed(months),
                at: typed(times),
                ..Default::default()
            };
            let wizard = month_calendar_of(days, months, times);
            let run = schedule_from(&Default::default(), Some(&file));
            assert_eq!(
                wizard.is_ok(),
                run.is_ok(),
                "{days:?} {months:?} {times:?}: the wizard and a run disagree"
            );
            match (&wizard, &run) {
                (Ok((d, m, t)), Ok(_)) => {
                    assert_eq!((d, m, t), (&file.days, &file.months, &file.at));
                }
                (Err(a), Err(b)) => assert_eq!(a.to_string(), b.to_string()),
                _ => unreachable!(),
            }
        }
        assert!(
            month_calendar_of("", "jan", "09:00").is_err(),
            "no day of the month is not every day here"
        );
    }

    #[test]
    fn the_wizard_offers_only_the_jitter_the_schedule_can_absorb() {
        let interval = schedule::Schedule::every(std::time::Duration::from_secs(21_600)).unwrap();
        assert_eq!(
            room_for(&interval),
            std::time::Duration::from_secs(21_600),
            "an interval has no grid to miss, so the interval is the bound"
        );

        for none_at_all in [
            schedule::Schedule::cron("*/15 * * * *").unwrap(),
            schedule::Schedule::days(
                &[snob_core::watch::schedule::Weekday::Mon],
                std::time::Duration::from_secs(14 * 24 * 3_600),
            )
            .unwrap(),
        ] {
            assert!(
                room_for(&none_at_all).is_zero(),
                "{none_at_all:?} has no room, and the question must not be asked"
            );
            assert_eq!(
                ask_jitter(&none_at_all).unwrap(),
                None,
                "nothing to ask, so nothing is written"
            );
        }

        let daily = schedule::Schedule::cron("0 9 * * *").unwrap();
        let room = room_for(&daily);
        assert!(!room.is_zero(), "a daily schedule has a day to play with");
        assert_eq!(
            daily
                .clone()
                .with_jitter(room + std::time::Duration::from_secs(60))
                .jitter(),
            room,
            "the clamp is what the wizard has to refuse in front of, not repeat"
        );
    }

    #[test]
    fn setup_keeps_the_entries_of_other_viewers() {
        let existing = watch_toml(
            r#"
schema = 2
every = "6h"

[[account]]
target = "self"
viewer = 1

[[account]]
target = "friend"
viewer = 1
[account.consent]
agreed_at = 5

[[account]]
target = "self"
viewer = 2

[[account]]
target = "old"
viewer = 2
[account.consent]
agreed_at = 6
"#,
        );

        let written = entries_to_write(
            vec![
                Answered::lists("self", None),
                Answered::lists("new", Some(Epoch::new(9))),
            ],
            Some(Pk::new(2)),
            Some(&existing),
        );

        let shape: Vec<_> = written
            .iter()
            .map(|entry| {
                (
                    entry.target.as_str(),
                    entry.viewer,
                    entry.consent.map(|c| c.agreed_at),
                )
            })
            .collect();
        assert_eq!(
            shape,
            [
                ("self", Some(Pk::new(1)), None),
                ("friend", Some(Pk::new(1)), Some(Epoch::new(5))),
                ("self", Some(Pk::new(2)), None),
                ("new", Some(Pk::new(2)), Some(Epoch::new(9))),
            ],
            "@2's entries are the answers; @1's are untouched"
        );

        let text = watch_config::template(
            &WatchConfig {
                accounts: written,
                ..existing
            },
            false,
            |pk| (pk == Pk::new(2)).then(|| "me".to_string()),
        );
        assert!(
            text.contains(
                "viewer = 2  # @me
"
            ),
            "{text}"
        );
        assert_eq!(watch_toml(&text).accounts.len(), 4, "{text}");
    }

    #[test]
    fn setup_with_nobody_signed_in_replaces_every_entry() {
        let existing = watch_toml(
            r#"
schema = 2
every = "6h"

[[account]]
target = "self"
viewer = 1
"#,
        );

        let written = entries_to_write(
            vec![
                Answered::lists("self", None),
                Answered::lists("friend", Some(Epoch::new(9))),
            ],
            None,
            Some(&existing),
        );

        let shape: Vec<_> = written
            .iter()
            .map(|entry| (entry.target.as_str(), entry.viewer))
            .collect();
        assert_eq!(shape, [("self", None), ("friend", None)]);
    }

    #[test]
    fn a_posts_only_answer_is_written_as_one_and_others_keep_their_posts() {
        let existing = watch_toml(
            r#"
schema = 2
every = "6h"

[[account]]
target = "school"
viewer = 1
lists = false
[account.posts]
"#,
        );
        let dir = if cfg!(windows) {
            r"D:\media"
        } else {
            "/srv/media"
        };
        let written = entries_to_write(
            vec![Answered {
                target: "club".into(),
                consent: None,
                lists: false,
                posts: Some(PostsConfig {
                    save_to: Some(dir.into()),
                    quality: None,
                }),
            }],
            Some(Pk::new(2)),
            Some(&existing),
        );
        assert_eq!(written.len(), 2);
        assert!(
            !written[0].lists && written[0].posts.is_some(),
            "kept as it was"
        );
        assert!(!written[1].lists);
        assert_eq!(written[1].consent, None);
        let text = watch_config::template(
            &WatchConfig {
                accounts: written.clone(),
                ..existing
            },
            false,
            |_| None,
        );
        assert_eq!(watch_toml(&text).accounts, written, "{text}");
    }

    #[test]
    fn the_offer_counts_the_posts_it_reads_and_not_the_lists_it_leaves_alone() {
        let report = CheckReport {
            checked: vec![
                Checked {
                    what: What::Account {
                        target: Some("school".into()),
                        pk: Some(Pk::new(7)),
                        followers: Some(5_000),
                        following: Some(10),
                        may_run_unattended: true,
                        lists: false,
                    },
                    verdict: Verdict::Ok,
                    problem: None,
                },
                Checked {
                    what: What::Posts {
                        target: Some("school".into()),
                        save_to: None,
                        baseline_at: None,
                    },
                    verdict: Verdict::Warned,
                    problem: None,
                },
            ],
        };
        let cost = baseline_cost(&report, true);
        assert_eq!((cost.accounts, cost.followers, cost.posts), (0, 0, 1));
        assert_eq!(cost.requests, POSTS_BASELINE_REQUESTS);
        assert!(
            cost.sentence().contains("the newest posts of 1 account"),
            "{}",
            cost.sentence()
        );
    }

    #[test]
    fn a_name_that_cannot_be_watched_is_asked_again() {
        let answered = [
            Answered::lists("self", None),
            Answered::lists("friend", Some(Epoch::new(1))),
        ];
        assert!(refused_name("john doe", Some("me"), &answered).is_some());
        assert!(refused_name("self", Some("me"), &answered).is_some());
        assert!(refused_name("ME", Some("me"), &answered).is_some());
        assert!(refused_name("Friend", Some("me"), &answered).is_some());
        assert_eq!(refused_name("other.one", Some("me"), &answered), None);
    }

    #[test]
    fn a_jitter_answer_holds_or_says_why_not() {
        let schedule =
            schedule::Schedule::every(std::time::Duration::from_secs(6 * 3_600)).unwrap();
        assert_eq!(jitter_of(&schedule, " ").unwrap(), None);
        assert_eq!(
            jitter_of(&schedule, "10m").unwrap(),
            Some(std::time::Duration::from_secs(600))
        );
        assert!(jitter_of(&schedule, "soon").is_err());
        let tight = schedule::Schedule::cron("*/15 * * * *").unwrap();
        assert!(jitter_of(&tight, "10m").is_err());
    }

    #[test]
    fn a_directory_answer_is_blank_or_a_whole_path() {
        assert_eq!(save_to_of("  "), Ok(None));
        assert!(
            save_to_of("media").is_err(),
            "a relative path is asked again"
        );
        let whole = if cfg!(windows) {
            r"D:\media"
        } else {
            "/srv/media"
        };
        assert_eq!(save_to_of(whole), Ok(Some(whole.into())));
    }

    #[test]
    fn an_address_on_a_known_service_is_set_up_in_its_format() {
        use watch_config::WebhookFormat;
        for (url, format) in [
            (
                "https://hooks.slack.com/services/T0/B0/x",
                WebhookFormat::Slack,
            ),
            (
                "https://discord.com/api/webhooks/1/abc",
                WebhookFormat::Discord,
            ),
            ("https://ntfy.sh/my-topic", WebhookFormat::Ntfy),
            ("https://n8n.local/webhook/snob", WebhookFormat::Json),
            ("https://discord.com/channels/1", WebhookFormat::Json),
        ] {
            assert_eq!(format_for(url), format, "{url}");
        }
    }
}

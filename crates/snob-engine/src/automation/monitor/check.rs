use crate::store::db::snapshots;
use crate::store::db::watch as watch_store;
use crate::store::secrets::SecretStore;
use snob_core::{Epoch, Pk};

use crate::store::config::WatchConfig;
use snob_core::outcome::Outcome;
use snob_core::watch::schedule::{self, Schedule};

use crate::session::app::{Acting, Held};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Verdict {
    Ok,
    Warned,
    Failed,
}

impl Verdict {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Warned => "warning",
            Self::Failed => "failed",
        }
    }

    pub fn exit_code(self) -> Outcome {
        match self {
            Self::Failed => Outcome::Error,
            Self::Ok | Self::Warned => Outcome::Ok,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Checked {
    pub what: What,
    pub verdict: Verdict,
    pub problem: Option<Problem>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    NothingConfigured,
    NeverFires,
    Unbuildable(String),
    NoSchedule,
    InCooldown { held: Held },
    NoRecordedConsent { in_cooldown: bool },
    SessionSilent,
    NoSession,
    SignedOutHere,
    NoUsername,
    CountersUnknowable,
    FirstRunLaysTheBaseline,
    NotPosted,
    PostsNeedABrowser,
    PostsHidden,
    NoFfmpeg,
    CannotSaveTo(String),
    FirstRunLaysThePostsBaseline,
    Foreign(String),
}

#[derive(Debug, Clone)]
pub enum What {
    NotConfigured,
    Schedule {
        next: Vec<Epoch>,
    },
    Session {
        viewer: Option<String>,
        backend: &'static str,
    },
    Account {
        target: Option<String>,
        pk: Option<Pk>,
        followers: Option<u64>,
        following: Option<u64>,
        may_run_unattended: bool,
        lists: bool,
    },
    Webhook {
        destination: String,
        status: Option<u16>,
        signed: bool,
    },
    Baseline {
        taken_at: Vec<(snob_core::model::ListKind, Epoch)>,
    },
    Posts {
        target: Option<String>,
        save_to: Option<String>,
        baseline_at: Option<Epoch>,
    },
}

#[derive(Debug, Clone, Default)]
pub struct CheckReport {
    pub checked: Vec<Checked>,
}

impl CheckReport {
    pub fn verdict(&self) -> Verdict {
        self.checked
            .iter()
            .map(|c| c.verdict)
            .max()
            .unwrap_or(Verdict::Ok)
    }

    pub fn wants_a_baseline(&self) -> bool {
        self.checked.iter().any(|c| wants_a_baseline(&c.what))
    }

    fn push(&mut self, what: What, verdict: Verdict, problem: Option<Problem>) {
        self.checked.push(Checked {
            what,
            verdict,
            problem,
        });
    }
}

const MOMENTS_SHOWN: usize = 3;

pub fn schedule_of(schedule: &Schedule, now: Epoch) -> Checked {
    let mut next = Vec::new();
    let mut at = now;
    let zone = jiff::tz::TimeZone::system();
    for _ in 0..MOMENTS_SHOWN {
        match schedule::next_after(schedule, Some(at), at, &zone) {
            Some(moment) if moment > at => {
                next.push(moment);
                at = moment;
            }
            _ => break,
        }
    }

    let verdict = if next.is_empty() {
        Verdict::Failed
    } else {
        Verdict::Ok
    };
    let problem = next.is_empty().then_some(Problem::NeverFires);

    Checked {
        what: What::Schedule { next },
        verdict,
        problem,
    }
}

pub fn without_a_session(
    configured: Option<&WatchConfig>,
    schedule: Option<&Result<Schedule, String>>,
    now: Epoch,
) -> CheckReport {
    let mut report = CheckReport::default();

    if configured.is_none() {
        report.push(
            What::NotConfigured,
            Verdict::Warned,
            Some(Problem::NothingConfigured),
        );
    }

    match schedule {
        Some(Ok(schedule)) => report.checked.push(schedule_of(schedule, now)),
        Some(Err(why)) => report.push(
            What::Schedule { next: Vec::new() },
            Verdict::Failed,
            Some(Problem::Unbuildable(why.clone())),
        ),
        None => {}
    }

    report
}

pub async fn with_a_session(
    app: &Acting,
    secrets: &SecretStore,
    watched: &[super::Watched],
    report: &mut CheckReport,
) {
    match app.held() {
        Ok(Some(held)) => {
            report.checked.push(waiting_out(
                What::Session {
                    viewer: app.viewer().username.clone(),
                    backend: secrets.backend().as_str(),
                },
                held.clone(),
            ));
            for account in watched {
                report.checked.push(not_asked_about(account, held.clone()));
            }
            return;
        }
        Ok(None) => {}
        Err(e) => {
            report.checked.push(Checked {
                what: What::Session {
                    viewer: app.viewer().username.clone(),
                    backend: secrets.backend().as_str(),
                },
                verdict: Verdict::Failed,
                problem: Some(Problem::Foreign(e.to_string())),
            });
            return;
        }
    }

    let session = match app.client().validate().await {
        Ok(()) => Checked {
            what: What::Session {
                viewer: app.viewer().username.clone(),
                backend: secrets.backend().as_str(),
            },
            verdict: Verdict::Ok,
            problem: None,
        },
        Err(e) => Checked {
            what: What::Session {
                viewer: app.viewer().username.clone(),
                backend: secrets.backend().as_str(),
            },
            verdict: Verdict::Failed,
            problem: Some(Problem::Foreign(
                crate::foundations::sentences::what_instagram_said(&e),
            )),
        },
    };
    let session_works = session.verdict == Verdict::Ok;
    report.checked.push(session);

    for (asked, account) in watched.iter().enumerate() {
        if asked > 0
            && let Ok(Some(held)) = app.held()
        {
            for remaining in &watched[asked..] {
                report
                    .checked
                    .push(not_asked_about(remaining, held.clone()));
            }
            return;
        }

        let (checked, pk, shown) = account_of(app, account, session_works).await;
        report.checked.push(checked);
        if let Some(pk) = pk
            && account.lists()
        {
            report.checked.push(baseline_of(app, pk));
        }
        if account.posts().is_some() {
            report.checked.push(posts_of(app, account, pk, shown));
        }
    }
}

pub fn posts_of(
    app: &Acting,
    watched: &super::Watched,
    pk: Option<Pk>,
    shown: Option<bool>,
) -> Checked {
    let entry = watched.posts().cloned().unwrap_or_default();
    let baseline_at = pk.and_then(|pk| {
        crate::store::db::watch_posts::mark(app.db().conn(), pk)
            .ok()
            .flatten()
            .map(|mark| mark.baseline_at)
    });
    let what = What::Posts {
        target: watched.name().map(str::to_string),
        save_to: entry
            .save_to
            .as_ref()
            .map(|dir| dir.to_string_lossy().into_owned()),
        baseline_at,
    };
    let (verdict, problem) = if !app.client().has_page() {
        (Verdict::Warned, Some(Problem::PostsNeedABrowser))
    } else if shown == Some(false) {
        (Verdict::Warned, Some(Problem::PostsHidden))
    } else if entry.save_to.is_some()
        && entry.quality == Some(crate::store::config::VideoQuality::Best)
        && crate::platform::ffmpeg::Ffmpeg::find(None).is_none()
    {
        (Verdict::Failed, Some(Problem::NoFfmpeg))
    } else if let Some(dir) = entry.save_to.as_deref()
        && !could_be_made(dir)
    {
        (
            Verdict::Warned,
            Some(Problem::CannotSaveTo(dir.to_string_lossy().into_owned())),
        )
    } else if baseline_at.is_none() {
        (Verdict::Warned, Some(Problem::FirstRunLaysThePostsBaseline))
    } else {
        (Verdict::Ok, None)
    };
    Checked {
        what,
        verdict,
        problem,
    }
}

fn could_be_made(dir: &std::path::Path) -> bool {
    let mut at = Some(dir);
    while let Some(here) = at {
        if here.exists() {
            return here.is_dir()
                && std::fs::metadata(here).is_ok_and(|meta| !meta.permissions().readonly());
        }
        at = here.parent();
    }
    false
}

fn waiting_out(what: What, held: Held) -> Checked {
    Checked {
        what,
        verdict: Verdict::Warned,
        problem: Some(Problem::InCooldown { held }),
    }
}

fn not_asked_about(account: &super::Watched, held: Held) -> Checked {
    let may_run_unattended = account.may_run_unattended();
    let what = What::Account {
        target: account.name().map(str::to_string),
        pk: None,
        followers: None,
        following: None,
        may_run_unattended,
        lists: account.lists(),
    };

    if may_run_unattended {
        return waiting_out(what, held);
    }
    Checked {
        what,
        verdict: Verdict::Failed,
        problem: Some(Problem::NoRecordedConsent { in_cooldown: true }),
    }
}

async fn account_of(
    app: &Acting,
    watched: &super::Watched,
    ask: bool,
) -> (Checked, Option<Pk>, Option<bool>) {
    let target = watched.name().map(str::to_string);
    let may_run_unattended = watched.may_run_unattended();

    let mut what = What::Account {
        target: target.clone(),
        pk: None,
        followers: None,
        following: None,
        may_run_unattended,
        lists: watched.lists(),
    };

    if !ask {
        return (
            Checked {
                what,
                verdict: Verdict::Warned,
                problem: Some(Problem::SessionSilent),
            },
            None,
            None,
        );
    }

    let name = match &target {
        Some(name) => name.clone(),
        None => match &app.viewer().username {
            Some(name) => name.clone(),
            None => match app.client().resolve_username(app.viewer().pk).await {
                Ok(Some(name)) => name,
                Ok(None) => {
                    return (
                        Checked {
                            what,
                            verdict: Verdict::Warned,
                            problem: Some(Problem::NoUsername),
                        },
                        None,
                        None,
                    );
                }
                Err(e) => {
                    return (
                        Checked {
                            what,
                            verdict: Verdict::Failed,
                            problem: Some(Problem::Foreign(
                                crate::foundations::sentences::what_instagram_said(&e),
                            )),
                        },
                        None,
                        None,
                    );
                }
            },
        },
    };

    let known = match &target {
        None => Some(app.viewer().pk),
        Some(_) => crate::actions::lists::target::known_pk(app, &name)
            .ok()
            .flatten(),
    };
    match app.client().profile_named(&name, known).await {
        Ok(profile) => {
            let shown = crate::actions::lists::target::shown_to(&profile, app.viewer().pk);
            what = What::Account {
                target,
                pk: Some(profile.id),
                followers: profile.follower_count(),
                following: profile.following_count(),
                may_run_unattended,
                lists: watched.lists(),
            };
            let counters_unknown = !profile.counters_are_knowable();
            let verdict = if !may_run_unattended {
                Verdict::Failed
            } else if counters_unknown {
                Verdict::Warned
            } else {
                Verdict::Ok
            };
            let problem = if !may_run_unattended {
                Some(Problem::NoRecordedConsent { in_cooldown: false })
            } else if counters_unknown {
                Some(Problem::CountersUnknowable)
            } else {
                None
            };
            (
                Checked {
                    what,
                    verdict,
                    problem,
                },
                Some(profile.id),
                Some(shown),
            )
        }
        Err(e) => (
            Checked {
                what,
                verdict: Verdict::Failed,
                problem: Some(Problem::Foreign(
                    crate::foundations::sentences::what_instagram_said(&e),
                )),
            },
            None,
            None,
        ),
    }
}

pub const PREFLIGHT_EVENT: &str = "watch.preflight";

pub async fn webhook_of(
    client: &crate::automation::monitor::webhook::WebhookClient,
    destination: String,
    signed: bool,
    run_id: &str,
    body: &str,
    content_type: &str,
) -> Checked {
    use crate::automation::monitor::webhook::Attempt;

    match client
        .post(body, content_type, PREFLIGHT_EVENT, run_id, 1)
        .await
    {
        Attempt::Delivered { status } => Checked {
            what: What::Webhook {
                destination,
                status: Some(status),
                signed,
            },
            verdict: Verdict::Ok,
            problem: None,
        },
        other => Checked {
            what: What::Webhook {
                destination,
                status: other.status(),
                signed,
            },
            verdict: Verdict::Failed,
            problem: Some(Problem::Foreign(other.error().to_string())),
        },
    }
}

fn wants_a_baseline(what: &What) -> bool {
    matches!(what, What::Baseline { taken_at } if taken_at.len() < 2)
        || matches!(
            what,
            What::Posts {
                baseline_at: None,
                ..
            }
        )
}

fn reported_baseline(
    app: &Acting,
    pk: Pk,
    kind: snob_core::model::ListKind,
) -> Result<Option<Epoch>, crate::store::db::StoreError> {
    let Some(id) = watch_store::mark(app.db().conn(), pk, kind)?.and_then(|m| m.snapshot_id) else {
        return Ok(None);
    };
    Ok(snapshots::find_usable(app.db().conn(), id)?.map(|s| s.taken_at.unwrap_or_default()))
}

pub fn baseline_of(app: &Acting, pk: Pk) -> Checked {
    let mut taken_at = Vec::new();
    for kind in [
        snob_core::model::ListKind::Followers,
        snob_core::model::ListKind::Following,
    ] {
        match reported_baseline(app, pk, kind) {
            Ok(Some(at)) => taken_at.push((kind, at)),
            Ok(None) => {}
            Err(e) => {
                return Checked {
                    what: What::Baseline { taken_at },
                    verdict: Verdict::Warned,
                    problem: Some(Problem::Foreign(e.to_string())),
                };
            }
        }
    }

    let what = What::Baseline { taken_at };
    let wants = wants_a_baseline(&what);
    Checked {
        what,
        verdict: if wants { Verdict::Warned } else { Verdict::Ok },
        problem: wants.then_some(Problem::FirstRunLaysTheBaseline),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn a_schedule_the_scheduler_refuses_is_reported_rather_than_omitted() {
        let configured = crate::store::config::parse(
            "schema = 1\nevery = \"5m\"\n",
            std::path::Path::new("watch.toml"),
        )
        .expect("config::parse reads TOML and a schema number, not what the values mean");
        let refused: Result<Schedule, String> = Err("5m is too often".to_string());

        let report =
            without_a_session(Some(&configured), Some(&refused), Epoch::new(1_700_000_000));

        assert_eq!(report.verdict(), Verdict::Failed);
        assert_eq!(report.checked.len(), 1, "{:?}", report.checked);
        assert!(
            matches!(
                &report.checked[0].problem,
                Some(Problem::Unbuildable(why)) if why.contains("5m is too often")
            ),
            "the line has to carry what the scheduler said: {:?}",
            report.checked
        );
    }

    #[test]
    fn a_verdict_decides_one_exit_code() {
        assert_eq!(Verdict::Failed.exit_code(), Outcome::Error);

        assert_eq!(Verdict::Warned.exit_code(), Outcome::Ok);
        assert_eq!(Verdict::Ok.exit_code(), Outcome::Ok);
    }

    #[test]
    fn a_schedule_names_the_moments_it_will_fire_at() {
        let schedule = Schedule::every(Duration::from_secs(6 * 3_600)).unwrap();
        let checked = schedule_of(&schedule, Epoch::new(1_700_000_000));

        assert_eq!(checked.verdict, Verdict::Ok);
        let What::Schedule { next } = checked.what else {
            panic!("a schedule check is about a schedule");
        };
        assert_eq!(next.len(), MOMENTS_SHOWN);
        assert!(
            next.windows(2).all(|pair| pair[1] > pair[0]),
            "they have to be in the future and in order: {next:?}"
        );
    }

    #[test]
    fn a_schedule_that_never_fires_is_a_failure_rather_than_a_wait() {
        let schedule = Schedule::cron("0 0 31 2 *").unwrap();
        let checked = schedule_of(&schedule, Epoch::new(1_700_000_000));

        assert_eq!(checked.verdict, Verdict::Failed);
        assert!(checked.problem.is_some());
    }

    #[test]
    fn nothing_configured_is_reported_rather_than_passed_over() {
        let report = without_a_session(None, None, Epoch::new(1_700_000_000));

        assert_eq!(report.verdict(), Verdict::Warned);
        assert!(matches!(
            report.checked.first().map(|c| &c.what),
            Some(What::NotConfigured)
        ));
    }

    #[test]
    fn the_verdict_is_the_worst_of_them() {
        let mut report = CheckReport::default();
        assert_eq!(
            report.verdict(),
            Verdict::Ok,
            "nothing checked is not a fail"
        );

        report.push(What::NotConfigured, Verdict::Ok, None);
        report.push(What::NotConfigured, Verdict::Failed, None);
        report.push(What::NotConfigured, Verdict::Warned, None);
        assert_eq!(report.verdict(), Verdict::Failed);
    }
}

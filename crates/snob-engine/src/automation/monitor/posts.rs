use std::time::Duration;

use crate::store::db::{accounts, users, watch_posts};
use anyhow::Result;
use snob_core::model::{StopReason, User};
use snob_core::watch::posts::{self as domain, Basis};
use snob_core::{Epoch, Pk};
use snob_ig::pace::Pace;
use snob_ig::shortcode::MediaPk;

use crate::actions::lists::target;
use crate::actions::posts::{self, Post};
use crate::automation::monitor::Watched;
use crate::session::app::Acting;
use snob_core::outcome::Outcome;

pub const READ_AT_MOST_EVERY: Duration = Duration::from_secs(60 * 60);

pub const KNOWN_TO_STOP_AT: usize = 12;

const AHEAD_AT_MOST: Duration = Duration::from_secs(24 * 60 * 60);

fn compare(
    known: &std::collections::HashSet<u64>,
    mark: Option<&watch_posts::Mark>,
    read: &domain::Read<'_>,
    now: Epoch,
) -> domain::Compared {
    let latest = now + AHEAD_AT_MOST;
    let before = mark.map(|mark| match mark.newest_taken_at {
        floor if floor > latest => mark.read_at.min(now),
        floor => floor,
    });
    let mut compared = domain::compare(known, before, read);
    compared.floor = read
        .posts
        .iter()
        .map(|post| post.taken_at)
        .filter(|taken_at| *taken_at <= latest)
        .chain(before)
        .max()
        .unwrap_or_default();
    compared
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PostsSkipped {
    Cooldown,
    ReadRecently,
    Incomplete(StopReason, Option<Outcome>),
    Hidden,
    NoBrowser,
}

impl PostsSkipped {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Cooldown | Self::ReadRecently => "not_verified",
            Self::Incomplete(..) => "incomplete",
            Self::Hidden => "hidden",
            Self::NoBrowser => "no_browser",
        }
    }
}

#[derive(Debug, Clone)]
pub struct PostsReport {
    pub basis: Basis,
    pub since: Option<Epoch>,
    pub until: Epoch,
    pub news: Vec<Post>,
    pub pages: u32,
    pub complete: bool,
    pub saved: Vec<SavedPost>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedPost {
    pub pk: MediaPk,
    pub directory: String,
    pub files: Vec<String>,
    pub failed: usize,
    pub left: usize,
}

impl PostsReport {
    pub fn saved_of(&self, pk: MediaPk) -> Option<&SavedPost> {
        self.saved.iter().find(|saved| saved.pk == pk)
    }
}

#[derive(Debug)]
pub struct PostsLook {
    pub pk: Option<Pk>,
    pub skipped: Option<PostsSkipped>,
    pub report: Option<PostsReport>,
    pub read: Vec<Post>,
    pub(crate) commit: Option<watch_posts::Commit>,
}

impl PostsLook {
    fn skipped(pk: Option<Pk>, why: PostsSkipped) -> Self {
        Self {
            pk,
            skipped: Some(why),
            report: None,
            read: Vec::new(),
            commit: None,
        }
    }
}

pub async fn look(
    app: &mut Acting,
    watched: &Watched,
    after_lists: bool,
    battery_said: bool,
) -> Result<Option<PostsLook>> {
    let Some(entry) = watched.posts() else {
        return Ok(None);
    };
    let has_files = entry.save_to.is_some();

    let power_stop =
        !app.cancel().is_canceled() && app.stop_between_pages().is_some_and(|stop| stop());
    if app.cancel().is_canceled() || power_stop {
        if power_stop && !battery_said {
            app.warn(crate::foundations::sentences::BATTERY_CRITICAL_SKIP);
        }
        return Ok(Some(PostsLook::skipped(
            None,
            PostsSkipped::Incomplete(StopReason::Canceled, None),
        )));
    }
    if app.held()?.is_some() {
        return Ok(Some(PostsLook::skipped(None, PostsSkipped::Cooldown)));
    }
    if !app.client().has_page() {
        return Ok(Some(PostsLook::skipped(None, PostsSkipped::NoBrowser)));
    }

    let known = match watched.name() {
        None => Some(app.viewer().pk),
        Some(name) => target::known_pk(app, name)?,
    };
    let now = snob_core::clock::now();
    if let Some(pk) = known
        && let Some(mark) = watch_posts::mark(app.db().conn(), pk)?
        && now - mark.read_at < READ_AT_MOST_EVERY.as_secs() as i64
        && now >= mark.read_at
    {
        return Ok(Some(PostsLook::skipped(
            Some(pk),
            PostsSkipped::ReadRecently,
        )));
    }

    match read(app, watched, known, after_lists, has_files).await {
        Ok(look) => Ok(Some(look)),
        Err(e) if crate::foundations::exit::exit_code_for(&e) == Outcome::RateLimited => {
            Ok(Some(PostsLook::skipped(
                known,
                PostsSkipped::Incomplete(StopReason::RateLimit, Some(Outcome::RateLimited)),
            )))
        }
        Err(e) => Err(e),
    }
}

async fn read(
    app: &mut Acting,
    watched: &Watched,
    known: Option<Pk>,
    after_lists: bool,
    has_files: bool,
) -> Result<PostsLook> {
    let canceled = || PostsSkipped::Incomplete(StopReason::Canceled, None);
    let opened = app.resolved_target(watched.name());

    let (pk, username, declared) = match opened {
        Some(target) => {
            if app.client().step_between(&Pace::default()).await {
                return Ok(PostsLook::skipped(Some(target.pk), canceled()));
            }
            let name = target
                .username
                .or_else(|| watched.name().map(|name| target::clean(name).to_string()))
                .or_else(|| app.viewer().username.clone())
                .unwrap_or_default();
            (target.pk, name, None)
        }
        None => {
            if after_lists && app.client().step_between(&Pace::default()).await {
                return Ok(PostsLook::skipped(known, canceled()));
            }
            let typed = match watched.name() {
                Some(name) => target::clean(name).to_string(),
                None => match app.viewer().username.clone() {
                    Some(own) => own,
                    None => app
                        .client()
                        .resolve_username(app.viewer().pk)
                        .await?
                        .ok_or_else(|| anyhow::anyhow!("your account's name is not known"))?,
                },
            };
            let info = app.profile_named(&typed, known).await?;
            let is_self = info.id == app.viewer().pk;
            users::upsert(
                app.db().conn(),
                &User::named(info.id, info.username.clone()),
            )?;
            accounts::upsert(app.db().conn(), info.id, is_self)?;
            if !target::shown_to(&info, app.viewer().pk) {
                return Ok(PostsLook::skipped(Some(info.id), PostsSkipped::Hidden));
            }
            (info.id, info.username, info.posts.map(|posts| posts.count))
        }
    };

    let conn = app.db().conn();
    let mark = watch_posts::mark(conn, pk)?;
    let until: Vec<MediaPk> = match mark {
        Some(_) => watch_posts::newest(conn, pk, KNOWN_TO_STOP_AT)?
            .into_iter()
            .map(MediaPk::new)
            .collect(),
        None => Vec::new(),
    };
    let pages = if mark.is_some() {
        posts::UNTIL_PAGES
    } else {
        1
    };

    let (grid, how, ended) = if declared == Some(0) {
        (Vec::new(), posts::GridRead::default(), true)
    } else {
        let (grid, how) = posts::read_pages(app, &username, pages, 0, &until).await?;
        if app.cancel().is_canceled() {
            return Ok(PostsLook::skipped(Some(pk), canceled()));
        }
        let ended = grid.next.is_none();
        (grid.posts, how, ended)
    };
    let conn = app.db().conn();

    let seen: Vec<domain::Seen> = grid
        .iter()
        .map(|post| domain::Seen {
            pk: post.pk.get(),
            taken_at: post.taken_at,
            pinned: post.pinned,
        })
        .collect();
    let pks: Vec<u64> = seen.iter().map(|post| post.pk).collect();
    let known_posts = watch_posts::known(conn, pk, &pks)?;
    let compared = compare(
        &known_posts,
        mark.as_ref(),
        &domain::Read {
            posts: &seen,
            ended,
            stopped_at_known: how.reached.is_some(),
        },
        snob_core::clock::now(),
    );

    let news: Vec<Post> = grid
        .iter()
        .filter(|post| compared.news.contains(&post.pk.get()))
        .cloned()
        .collect();
    let commit = watch_posts::Commit {
        seen: grid
            .iter()
            .map(|post| watch_posts::Seen {
                media_pk: post.pk.get(),
                code: post.code.clone(),
                taken_at: post.taken_at,
                pinned: post.pinned,
            })
            .collect(),
        news: compared.news.clone(),
        saved: Vec::new(),
        floor: compared.floor,
        has_files,
    };

    Ok(PostsLook {
        pk: Some(pk),
        skipped: None,
        report: Some(PostsReport {
            basis: compared.basis,
            since: mark.map(|mark| mark.read_at),
            until: snob_core::clock::now(),
            news,
            pages: how.pages,
            complete: compared.complete,
            saved: Vec::new(),
        }),
        read: grid,
        commit: Some(commit),
    })
}

pub const SAVE_AT_MOST: u64 = crate::agents::mcp_server::SAVE_AT_MOST;

pub const SAVE_WITHIN: Duration = Duration::from_secs(10 * 60);

pub fn videos_for(watched: &Watched) -> Result<Option<posts::Videos>> {
    let Some(entry) = watched.posts() else {
        return Ok(None);
    };
    if entry.save_to.is_none() {
        return Ok(None);
    }
    posts::Videos::resolve(entry.quality, None).map(Some)
}

pub fn refuse_what_cannot_be_saved(watched: &[Watched]) -> Result<()> {
    for entry in watched {
        videos_for(entry)?;
    }
    Ok(())
}

pub async fn save_new(app: &Acting, tick: &mut super::TickReport, watched: &Watched) -> Result<()> {
    let Some(dir) = watched.posts().and_then(|entry| entry.save_to.clone()) else {
        return Ok(());
    };
    let Some(report) = tick.report.posts.as_ref() else {
        return Ok(());
    };
    let Some(videos) = videos_for(watched)? else {
        return Ok(());
    };

    let owed: Vec<u64> = watch_posts::pending_saves(app.db().conn(), tick.report.account_pk)?
        .into_iter()
        .map(|(pk, _)| pk)
        .collect();
    let mut to_save: Vec<(Post, bool)> = report
        .news
        .iter()
        .map(|post| (post.clone(), true))
        .collect();
    to_save.extend(
        tick.read_posts
            .iter()
            .filter(|post| owed.contains(&post.pk.get()))
            .filter(|post| !report.news.iter().any(|new| new.pk == post.pk))
            .map(|post| (post.clone(), false)),
    );

    let started = std::time::Instant::now();
    let mut fetched: u64 = 0;
    let mut done = Vec::new();
    let mut said = Vec::new();
    for (post, new) in to_save {
        let bounds = crate::actions::media::Bounds {
            bytes: Some(SAVE_AT_MOST.saturating_sub(fetched)),
            within: Some(SAVE_WITHIN.saturating_sub(started.elapsed())),
        };
        let files = videos.prepare(posts::files_of(&[&post]));
        let item_count = files.len();
        match posts::save_telling(app, &post, files, &dir, bounds).await {
            Ok((document, failed)) => {
                fetched = fetched.saturating_add(document["bytes"].as_u64().unwrap_or(0));
                let left = document["left"].as_array().map_or(0, Vec::len);
                let names: Vec<String> = document["saved"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|saved| saved["file"].as_str().map(str::to_string))
                    .collect();
                if failed == 0 && left == 0 {
                    done.push(post.pk);
                }
                if new {
                    said.push(SavedPost {
                        pk: post.pk,
                        directory: document["directory"]
                            .as_str()
                            .map_or_else(|| dir.to_string_lossy().into_owned(), str::to_string),
                        files: names,
                        failed,
                        left,
                    });
                }
            }
            Err(e) if crate::foundations::exit::exit_code_for(&e) == Outcome::Interrupted => {
                return Err(e);
            }
            Err(e) if crate::actions::media::stopped_the_run(&e) => {
                crate::foundations::host::warn(&format!(
                    "saving the new posts stopped: {e:#}. What was not saved is owed to a later \
                     run."
                ));
                break;
            }
            Err(e) => {
                crate::foundations::host::warn(&format!(
                    "the new posts could not be saved to {}: {e:#}",
                    snob_core::model::printable(&dir.to_string_lossy())
                ));
                if new {
                    said.push(SavedPost {
                        pk: post.pk,
                        directory: dir.to_string_lossy().into_owned(),
                        files: Vec::new(),
                        failed: item_count,
                        left: 0,
                    });
                }
                break;
            }
        }
    }
    tick.record_saves(done, said);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::automation::monitor::PostsWatch;

    #[tokio::test]
    async fn without_a_browser_posts_are_skipped_and_nothing_is_sent() {
        let server = wiremock::MockServer::start().await;
        let session = snob_core::session::Session::from_sessionid(
            "42%3AAbCdEfGh%3A20",
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
             (KHTML, like Gecko) Chrome/138.0.0.0 Safari/537.36",
            snob_core::session::SessionOrigin::Paste,
        )
        .unwrap();
        let client = snob_ig::client::IgClient::new(session, snob_ig::pace::Pacer::unlimited())
            .unwrap()
            .with_base_url(url::Url::parse(&server.uri()).unwrap());
        let mut app = Acting::for_test(
            client,
            crate::store::db::Store::in_memory().unwrap(),
            crate::session::app::Viewer {
                pk: Pk::new(42),
                username: Some("me".into()),
            },
        );
        let watched =
            Watched::asking("someone".into()).watching(false, Some(PostsWatch::default()));

        let looked = look(&mut app, &watched, false, false)
            .await
            .unwrap()
            .expect("the posts are watched");
        assert_eq!(looked.skipped, Some(PostsSkipped::NoBrowser));
        assert!(looked.report.is_none());
        assert!(
            server
                .received_requests()
                .await
                .unwrap_or_default()
                .is_empty()
        );

        assert!(
            look(&mut app, &Watched::own(), false, false)
                .await
                .unwrap()
                .is_none()
        );
    }

    fn seen(pk: u64, taken_at: i64) -> domain::Seen {
        domain::Seen {
            pk,
            taken_at: Epoch::new(taken_at),
            pinned: false,
        }
    }

    fn mark(floor: i64, read_at: i64) -> watch_posts::Mark {
        watch_posts::Mark {
            account_pk: Pk::new(7),
            baseline_at: Epoch::new(0),
            read_at: Epoch::new(read_at),
            reported_at: None,
            newest_taken_at: Epoch::new(floor),
        }
    }

    fn read(posts: &[domain::Seen]) -> domain::Read<'_> {
        domain::Read {
            posts,
            ended: false,
            stopped_at_known: true,
        }
    }

    #[test]
    fn a_post_dated_far_ahead_is_news_once_and_never_the_floor() {
        const NOW: i64 = 1_800_000_000;
        const FAR: i64 = 4_000_000_000;
        let now = Epoch::new(NOW);
        let known = |pks: &[u64]| pks.iter().copied().collect();

        let posts = [seen(9, FAR), seen(8, NOW - 50), seen(7, NOW - 100)];
        let first = compare(
            &known(&[7]),
            Some(&mark(NOW - 100, NOW - 3_600)),
            &read(&posts),
            now,
        );
        assert_eq!(first.news, vec![9, 8], "the post itself is not lost");
        assert_eq!(first.floor, Epoch::new(NOW - 50));

        let later = Epoch::new(NOW + 3_600);
        let posts = [seen(10, NOW + 1_800), seen(9, FAR), seen(8, NOW - 50)];
        let second = compare(
            &known(&[9, 8, 7]),
            Some(&mark(first.floor.get(), NOW)),
            &read(&posts),
            later,
        );
        assert_eq!(second.news, vec![10]);
        assert_eq!(second.floor, Epoch::new(NOW + 1_800));

        let baseline = compare(
            &known(&[]),
            None,
            &read(&[seen(9, FAR), seen(8, NOW - 50)]),
            now,
        );
        assert!(baseline.news.is_empty());
        assert_eq!(baseline.floor, Epoch::new(NOW - 50));
        let nothing_else = compare(&known(&[]), None, &read(&[seen(9, FAR)]), now);
        assert_eq!(nothing_else.floor, Epoch::default());
    }

    #[test]
    fn a_post_dated_within_a_day_ahead_still_moves_the_floor() {
        const NOW: i64 = 1_800_000_000;
        let ahead = NOW + 14 * 3_600;
        let compared = compare(
            &[7].into_iter().collect(),
            Some(&mark(NOW - 100, NOW - 3_600)),
            &read(&[seen(8, ahead), seen(7, NOW - 100)]),
            Epoch::new(NOW),
        );
        assert_eq!(compared.news, vec![8]);
        assert_eq!(compared.floor, Epoch::new(ahead));
        assert_eq!(AHEAD_AT_MOST, Duration::from_secs(86_400));
    }

    #[test]
    fn a_floor_stored_far_ahead_is_not_compared_against() {
        const NOW: i64 = 1_800_000_000;
        let stored = mark(4_000_000_000, NOW - 3_600);
        let posts = [seen(10, NOW - 60), seen(6, NOW - 7_200)];
        let compared = compare(
            &[5].into_iter().collect(),
            Some(&stored),
            &read(&posts),
            Epoch::new(NOW),
        );
        assert_eq!(compared.news, vec![10], "taken since the last read");
        assert_eq!(compared.floor, Epoch::new(NOW - 60));
    }

    #[test]
    fn the_posts_of_an_account_are_read_at_most_once_an_hour() {
        assert_eq!(READ_AT_MOST_EVERY, Duration::from_secs(3_600));
        assert_eq!(KNOWN_TO_STOP_AT, 12);
    }

    #[test]
    fn a_run_saves_at_most_a_gibibyte_within_ten_minutes() {
        assert_eq!(SAVE_AT_MOST, 1_073_741_824);
        assert_eq!(SAVE_WITHIN, Duration::from_secs(600));
        const _: () = assert!(SAVE_WITHIN.as_secs() < 15 * 60);
    }
}

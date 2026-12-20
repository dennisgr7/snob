use rusqlite::{Connection, TransactionBehavior, params};

use super::{Store, StoreError, pk_from_sql, pk_to_sql};
use snob_core::doc::mcp::AgentKind;
use snob_core::{EpochMs, Pk};

pub const WRITES_A_DAY: u32 = 10;

pub const MOST_WRITES_A_DAY: u32 = super::rate_budget::WRITES_IN_A_DAY;

pub const DAY_MS: i64 = 86_400_000;

const KEPT_MS: i64 = 7 * DAY_MS;

pub fn is_write(action: &str) -> bool {
    WRITES.contains(&action)
}

pub const WRITES: [&str; 8] = [
    "follow",
    "unfollow",
    "like",
    "unlike",
    "save",
    "unsave",
    "repost",
    "undo_repost",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Via {
    Form,
    Elicitation,
    Chat,
    Card,
    Allowed,
}

impl Via {
    pub const ALL: [Self; 5] = [
        Self::Form,
        Self::Elicitation,
        Self::Chat,
        Self::Card,
        Self::Allowed,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Form => "form",
            Self::Elicitation => "elicitation",
            Self::Chat => "chat",
            Self::Card => "card",
            Self::Allowed => "allowed",
        }
    }

    pub fn parse(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|via| via.as_str() == word)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NewAct<'a> {
    pub action: &'a str,
    pub target: Option<&'a str>,
    pub via: Via,
    pub client: Option<&'a str>,
    pub agent: Option<AgentKind>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Act {
    pub at: EpochMs,
    pub action: String,
    pub target_pk: Option<Pk>,
    pub target_name: Option<String>,
    pub via: String,
    pub client: Option<String>,
    pub agent: Option<AgentKind>,
}

impl Act {
    pub fn is_write(&self) -> bool {
        is_write(&self.action)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recorded {
    Done(i64),
    Capped { writes: u32, free_at: EpochMs },
}

pub fn record(
    store: &mut Store,
    act: &NewAct<'_>,
    cap: Option<u32>,
    now: EpochMs,
) -> Result<Recorded, StoreError> {
    let tx = store
        .conn_mut()
        .transaction_with_behavior(TransactionBehavior::Immediate)?;
    if let Some(cap) = cap.filter(|_| is_write(act.action))
        && let Some(capped) = over_the_cap(&tx, cap, now)?
    {
        return Ok(capped);
    }
    tx.execute(
        "DELETE FROM mcp_acts WHERE at_ms <= ?1",
        params![now.get() - KEPT_MS],
    )?;
    tx.execute(
        "INSERT INTO mcp_acts (at_ms, action, target_name, via, client, agent)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            now.get(),
            act.action,
            act.target,
            act.via.as_str(),
            act.client,
            act.agent.map(AgentKind::as_str)
        ],
    )?;
    let id = tx.last_insert_rowid();
    tx.commit()?;
    Ok(Recorded::Done(id))
}

pub const SIGN_IN: &str = "login";

pub const BY_THE_PERSON: &str = "person";

pub fn signed_in(
    store: &mut Store,
    via: Option<Via>,
    client: Option<&str>,
    agent: Option<AgentKind>,
    now: EpochMs,
) -> Result<(), StoreError> {
    let tx = store
        .conn_mut()
        .transaction_with_behavior(TransactionBehavior::Immediate)?;
    tx.execute(
        "DELETE FROM mcp_acts WHERE at_ms <= ?1",
        params![now.get() - KEPT_MS],
    )?;
    tx.execute(
        "INSERT INTO mcp_acts (at_ms, action, target_name, via, client, agent)
         VALUES (?1, ?2, NULL, ?3, ?4, ?5)",
        params![
            now.get(),
            SIGN_IN,
            via.map_or(BY_THE_PERSON, Via::as_str),
            client,
            agent.map(AgentKind::as_str)
        ],
    )?;
    tx.commit()?;
    Ok(())
}

pub fn over_the_cap(
    conn: &Connection,
    cap: u32,
    now: EpochMs,
) -> Result<Option<Recorded>, StoreError> {
    let writes = writes_since(conn, now.get() - DAY_MS)?;
    let counted = u32::try_from(writes.len()).unwrap_or(u32::MAX);
    if counted < cap {
        return Ok(None);
    }
    let index = writes.len() - cap as usize;
    let oldest = writes.get(index).copied().unwrap_or(now.get());
    Ok(Some(Recorded::Capped {
        writes: counted,
        free_at: EpochMs::new(oldest.max(now.get() - DAY_MS) + DAY_MS),
    }))
}

pub fn writes_in_the_day(conn: &Connection, now: EpochMs) -> Result<u32, StoreError> {
    let writes = writes_since(conn, now.get() - DAY_MS)?;
    Ok(u32::try_from(writes.len()).unwrap_or(u32::MAX))
}

fn writes_since(conn: &Connection, after_ms: i64) -> Result<Vec<i64>, StoreError> {
    let mut statement = conn.prepare_cached(
        "SELECT at_ms FROM mcp_acts
         WHERE at_ms > ?1 AND action IN (?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9) ORDER BY at_ms",
    )?;
    let [a, b, c, d, e, f, g, h] = WRITES;
    let rows = statement.query_map(params![after_ms, a, b, c, d, e, f, g, h], |row| row.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub fn resolved(conn: &Connection, id: i64, pk: Pk) -> Result<(), StoreError> {
    conn.execute(
        "UPDATE mcp_acts SET target_pk = ?1 WHERE id = ?2",
        params![pk_to_sql(pk), id],
    )?;
    Ok(())
}

pub fn last_day(conn: &Connection, now: EpochMs) -> Result<Vec<Act>, StoreError> {
    let mut statement = conn.prepare_cached(
        "SELECT at_ms, action, target_pk, target_name, via, client, agent FROM mcp_acts
         WHERE at_ms > ?1 ORDER BY at_ms, id",
    )?;
    let rows = statement.query_map(params![now.get() - DAY_MS], |row| {
        Ok(Act {
            at: EpochMs::new(row.get(0)?),
            action: row.get(1)?,
            target_pk: row.get::<_, Option<i64>>(2)?.map(pk_from_sql),
            target_name: row.get(3)?,
            via: row.get(4)?,
            client: row.get(5)?,
            agent: row
                .get::<_, Option<String>>(6)?
                .as_deref()
                .and_then(AgentKind::parse),
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

#[cfg(any(test, feature = "fixtures"))]
#[doc(hidden)]
pub fn count(conn: &Connection) -> Result<i64, StoreError> {
    use rusqlite::OptionalExtension;

    Ok(conn
        .query_row("SELECT count(*) FROM mcp_acts", [], |row| row.get(0))
        .optional()?
        .unwrap_or(0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn act(action: &str) -> NewAct<'_> {
        NewAct {
            action,
            target: Some("someone"),
            via: Via::Chat,
            client: Some("test 0"),
            agent: None,
        }
    }

    #[test]
    fn an_act_is_recorded_before_the_request() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("account.db");
        let mut store = Store::open_at(&path).unwrap();
        let now = EpochMs::new(1_000 * DAY_MS);
        let Recorded::Done(id) = record(&mut store, &act("unfollow"), Some(10), now).unwrap()
        else {
            panic!("under the cap");
        };
        let other = Store::open_at(&path).unwrap();
        let seen = last_day(other.conn(), now).unwrap();
        assert_eq!(seen.len(), 1);
        assert_eq!(seen[0].action, "unfollow");
        assert_eq!(seen[0].target_name.as_deref(), Some("someone"));
        assert_eq!(seen[0].target_pk, None, "not resolved yet");
        assert_eq!(seen[0].via, "chat");
        assert_eq!(seen[0].client.as_deref(), Some("test 0"));
        assert_eq!(seen[0].agent, None, "no grant named it");
        assert!(seen[0].is_write());

        resolved(store.conn(), id, Pk::new(9001)).unwrap();
        assert_eq!(
            last_day(other.conn(), now).unwrap()[0].target_pk,
            Some(Pk::new(9001))
        );
    }

    #[test]
    fn the_writes_of_the_day_are_what_the_cap_counts() {
        let mut store = Store::in_memory().unwrap();
        let start = EpochMs::new(1_000 * DAY_MS);
        assert_eq!(writes_in_the_day(store.conn(), start).unwrap(), 0);
        for action in ["follow", "followers", "like"] {
            record(&mut store, &act(action), Some(10), start).unwrap();
        }
        assert_eq!(writes_in_the_day(store.conn(), start).unwrap(), 2);
        let next_day = EpochMs::new(start.get() + DAY_MS);
        assert_eq!(writes_in_the_day(store.conn(), next_day).unwrap(), 0);
    }

    #[test]
    fn the_write_cap_counts_only_the_last_day() {
        let mut store = Store::in_memory().unwrap();
        let start = EpochMs::new(1_000 * DAY_MS);
        let at = |ms: i64| EpochMs::new(start.get() + ms);
        for hour in 0..3 {
            let now = at(hour * 3_600_000);
            assert!(matches!(
                record(&mut store, &act("follow"), Some(3), now).unwrap(),
                Recorded::Done(_)
            ));
            assert!(matches!(
                record(&mut store, &act("followers"), Some(3), now).unwrap(),
                Recorded::Done(_)
            ));
        }
        let later = at(5 * 3_600_000);
        assert_eq!(
            record(&mut store, &act("unfollow"), Some(3), later).unwrap(),
            Recorded::Capped {
                writes: 3,
                free_at: at(DAY_MS)
            },
            "free when the first of the three leaves the day"
        );
        assert_eq!(count(store.conn()).unwrap(), 6);
        assert!(matches!(
            record(&mut store, &act("fans"), Some(3), later).unwrap(),
            Recorded::Done(_)
        ));
        assert!(matches!(
            record(&mut store, &act("follow"), None, later).unwrap(),
            Recorded::Done(_)
        ));
        let next_day = at(DAY_MS + 1);
        assert_eq!(
            record(&mut store, &act("unfollow"), Some(3), next_day).unwrap(),
            Recorded::Capped {
                writes: 3,
                free_at: at(DAY_MS + 3_600_000)
            }
        );
        assert!(matches!(
            record(&mut store, &act("unfollow"), Some(4), next_day).unwrap(),
            Recorded::Done(_)
        ));
        let shown = last_day(store.conn(), next_day).unwrap();
        assert_eq!(
            shown.iter().filter(|act| act.is_write()).count(),
            4,
            "the first write is a day old"
        );
    }

    #[test]
    fn a_like_counts_toward_the_agents_writes() {
        assert!(is_write("like") && is_write("unlike"));
        assert!(!is_write("likers") && !is_write("posts"));
        let mut store = Store::in_memory().unwrap();
        let now = EpochMs::new(1_000 * DAY_MS);
        for action in ["follow", "like", "unlike"] {
            assert!(matches!(
                record(&mut store, &act(action), Some(3), now).unwrap(),
                Recorded::Done(_)
            ));
        }
        assert!(matches!(
            record(&mut store, &act("likers"), Some(3), now).unwrap(),
            Recorded::Done(_)
        ));
        for action in ["like", "unfollow"] {
            assert_eq!(
                record(&mut store, &act(action), Some(3), now).unwrap(),
                Recorded::Capped {
                    writes: 3,
                    free_at: EpochMs::new(now.get() + DAY_MS)
                },
                "{action}"
            );
        }
        assert!(matches!(
            over_the_cap(store.conn(), 3, now).unwrap(),
            Some(Recorded::Capped { writes: 3, .. })
        ));
        let shown = last_day(store.conn(), now).unwrap();
        assert_eq!(shown.iter().filter(|act| act.is_write()).count(), 3);
    }

    #[test]
    fn the_cap_can_be_asked_about_without_recording_anything() {
        let mut store = Store::in_memory().unwrap();
        let now = EpochMs::new(1_000 * DAY_MS);
        assert_eq!(over_the_cap(store.conn(), 1, now).unwrap(), None);
        record(&mut store, &act("follow"), Some(1), now).unwrap();
        let later = EpochMs::new(now.get() + 60_000);
        let asked = over_the_cap(store.conn(), 1, later).unwrap();
        assert_eq!(
            asked,
            Some(Recorded::Capped {
                writes: 1,
                free_at: EpochMs::new(now.get() + DAY_MS)
            })
        );
        assert_eq!(count(store.conn()).unwrap(), 1, "asking wrote nothing");
        assert_eq!(
            Some(record(&mut store, &act("unfollow"), Some(1), later).unwrap()),
            asked
        );
    }

    #[test]
    fn a_week_old_act_is_pruned_and_a_future_one_still_counts() {
        let mut store = Store::in_memory().unwrap();
        let start = EpochMs::new(1_000 * DAY_MS);
        record(&mut store, &act("follow"), None, start).unwrap();
        let back = EpochMs::new(start.get() - 3_600_000);
        assert!(matches!(
            record(&mut store, &act("follow"), Some(1), back).unwrap(),
            Recorded::Capped { writes: 1, .. }
        ));
        let week_on = EpochMs::new(start.get() + KEPT_MS + 1);
        record(&mut store, &act("fans"), None, week_on).unwrap();
        assert_eq!(count(store.conn()).unwrap(), 1, "only the new one is kept");
    }

    #[test]
    fn the_largest_cap_is_what_the_write_bucket_allows_in_a_day() {
        assert_eq!(MOST_WRITES_A_DAY, 99);
        const { assert!(WRITES_A_DAY < MOST_WRITES_A_DAY) };
    }

    #[test]
    fn the_agent_a_grant_names_is_kept() {
        let mut store = Store::in_memory().unwrap();
        let now = EpochMs::new(1_000 * DAY_MS);
        let grok = NewAct {
            agent: Some(AgentKind::Grok),
            ..act("follow")
        };
        record(&mut store, &grok, Some(10), now).unwrap();
        signed_in(&mut store, None, None, Some(AgentKind::Claude), now).unwrap();
        store
            .conn()
            .execute(
                "INSERT INTO mcp_acts (at_ms, action, via, agent) VALUES (?1, 'fans', 'chat', 'gemini')",
                params![now.get()],
            )
            .unwrap();
        let seen = last_day(store.conn(), now).unwrap();
        let agents: Vec<Option<AgentKind>> = seen.iter().map(|act| act.agent).collect();
        assert_eq!(
            agents,
            [Some(AgentKind::Grok), Some(AgentKind::Claude), None]
        );
    }
}

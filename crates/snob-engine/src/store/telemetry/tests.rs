use super::*;
use snob_core::telemetry::samples;

fn opened() -> (tempfile::TempDir, AppPaths, Telemetry) {
    let tmp = tempfile::tempdir().unwrap();
    let paths = AppPaths::rooted_at(tmp.path());
    paths.ensure_dirs().unwrap();
    let telemetry = Telemetry::open(&paths)
        .unwrap()
        .expect("the data directory is there");
    (tmp, paths, telemetry)
}

/// `n` records of every kind in turn, one run, a quarter of a second apart
/// from `from`.
fn records(n: usize, from: i64) -> Vec<Record> {
    let events = samples::events();
    (0..n)
        .map(|seq| Record {
            at: EpochMs::new(from + seq as i64 * 250),
            run: u64::MAX - 7,
            seq: seq as u32,
            event: events[seq % events.len()].clone(),
        })
        .collect()
}

fn count(telemetry: &Telemetry) -> i64 {
    telemetry
        .conn
        .query_row("SELECT count(*) FROM events", [], |row| row.get(0))
        .unwrap()
}

#[test]
fn the_migration_chain_is_valid() {
    MIGRATIONS.validate().unwrap();
}

#[test]
fn a_batch_is_read_back_as_it_was_written() {
    let (_tmp, _paths, mut telemetry) = opened();
    let written = records(samples::events().len(), 1_764_547_200_000);
    telemetry.write(&written).unwrap();
    let read: Vec<Record> = telemetry
        .newest(1_000)
        .unwrap()
        .into_iter()
        .map(|kept| kept.record)
        .collect();
    assert_eq!(read, written, "a run past i64::MAX included");

    let newest = telemetry.newest(2).unwrap();
    assert_eq!(
        newest
            .iter()
            .map(|kept| kept.record.seq)
            .collect::<Vec<_>>(),
        [written.len() as u32 - 2, written.len() as u32 - 1],
        "the newest, in the order they were recorded"
    );
    assert_eq!(telemetry.all().unwrap().len(), written.len());
}

#[test]
fn a_record_written_twice_is_kept_once() {
    let (_tmp, _paths, mut telemetry) = opened();
    let written = records(10, 1_000);
    telemetry.write(&written).unwrap();
    telemetry.write(&written[5..]).unwrap();
    assert_eq!(count(&telemetry), 10);
}

#[test]
fn kind_and_grade_are_copied_out_of_the_event() {
    let (_tmp, _paths, mut telemetry) = opened();
    let written = records(samples::events().len(), 1_000);
    telemetry.write(&written).unwrap();
    let mut statement = telemetry
        .conn
        .prepare("SELECT kind, grade FROM events ORDER BY id")
        .unwrap();
    let rows: Vec<(String, i64)> = statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    for (record, (kind, grade)) in written.iter().zip(rows) {
        assert_eq!(kind, record.event.kind().as_str());
        assert_eq!(grade, record.event.grade() as i64);
    }
}

#[test]
fn what_is_older_than_it_is_kept_for_goes() {
    let (_tmp, _paths, mut telemetry) = opened();
    let now = EpochMs::new(100 * 24 * 3600 * 1000);
    let old = now - KEPT_FOR - Duration::from_secs(1);
    telemetry.write(&records(3, old.get())).unwrap();
    let mut recent = records(3, now.get());
    for record in &mut recent {
        record.run = 1;
    }
    telemetry.write(&recent).unwrap();

    assert!(telemetry.sweep(now).unwrap());
    assert_eq!(count(&telemetry), 3, "only the recent ones are left");
    assert!(
        !telemetry.sweep(now + Duration::from_secs(60)).unwrap(),
        "at most once an hour"
    );
    assert!(telemetry.sweep(now + Duration::from_secs(3601)).unwrap());
}

/// Past the cap, the oldest go until the file is under nine tenths of it,
/// and the pages they held go back to the disk.
#[test]
fn past_its_size_the_oldest_go() {
    let (_tmp, paths, mut telemetry) = opened();
    let file = paths.telemetry_dir().join(FILE);
    telemetry.write(&records(4_000, 1_000)).unwrap();
    let full = telemetry.used().unwrap();
    let caps = Caps {
        kept_for: KEPT_FOR,
        at_most: full / 2,
    };

    telemetry.sweep_within(EpochMs::new(2_000), caps).unwrap();
    let used = telemetry.used().unwrap();
    assert!(used <= caps.at_most / 10 * 9, "{used} of {}", caps.at_most);
    assert!(count(&telemetry) > 0, "not everything");
    let first: i64 = telemetry
        .conn
        .query_row("SELECT min(seq) FROM events", [], |row| row.get(0))
        .unwrap();
    assert!(first > 0, "the oldest went first");

    telemetry
        .conn
        .execute_batch("PRAGMA wal_checkpoint(TRUNCATE)")
        .unwrap();
    let on_disk = std::fs::metadata(&file).unwrap().len();
    assert!(on_disk < full, "{on_disk} on the disk, {full} before");
}

/// What [`AT_MOST`] is worked out from: an event's row is about
/// [`ROW_BYTES`].
#[test]
fn a_row_weighs_what_the_cap_assumes() {
    let (_tmp, _paths, mut telemetry) = opened();
    let n = 5_000;
    let empty = telemetry.used().unwrap();
    telemetry.write(&records(n, 1_000)).unwrap();
    let per_row = (telemetry.used().unwrap() - empty) / n as u64;
    assert!(
        (ROW_BYTES / 2..=ROW_BYTES * 2).contains(&per_row),
        "{per_row} bytes a row"
    );
}

#[test]
fn an_answer_s_structure_is_kept_once_however_often_it_is_met() {
    let (_tmp, _paths, telemetry) = opened();
    let skeleton = Skeleton::of(r#"{"user":{"pk":"1","username":"someone"}}"#).unwrap();
    let first = telemetry
        .shape(Op::ProfilePage, &skeleton, EpochMs::new(1_000), 1)
        .unwrap();
    let again = telemetry
        .shape(Op::ProfilePage, &skeleton, EpochMs::new(2_000), 3)
        .unwrap();
    assert_eq!(first, again);
    assert_eq!(first, skeleton.id());

    let shapes = telemetry.shapes().unwrap();
    assert_eq!(shapes.len(), 1);
    let shape = &shapes[0];
    assert_eq!(shape.skeleton, skeleton);
    assert_eq!(shape.op, Some(Op::ProfilePage));
    assert_eq!(
        (shape.first, shape.last, shape.times),
        (EpochMs::new(1_000), EpochMs::new(2_000), 4),
        "met once, then three times before one write"
    );
    let text: String = telemetry
        .conn
        .query_row("SELECT shape FROM shapes", [], |row| row.get(0))
        .unwrap();
    assert!(!text.contains("someone"), "{text}");
}

#[test]
fn the_events_around_one_are_its_own_run_s() {
    let (_tmp, _paths, mut telemetry) = opened();
    let mut other = records(20, 1_000);
    for record in &mut other {
        record.run = 2;
    }
    let mut mixed = records(20, 1_000);
    mixed.extend(other);
    telemetry.write(&mixed).unwrap();
    let tenth = telemetry
        .all()
        .unwrap()
        .into_iter()
        .find(|kept| kept.record.seq == 10 && kept.record.run == u64::MAX - 7)
        .unwrap();

    let around = telemetry.around(tenth.id, 3, 2).unwrap();
    assert_eq!(
        around
            .iter()
            .map(|kept| (kept.record.run, kept.record.seq))
            .collect::<Vec<_>>(),
        (7..=12).map(|seq| (u64::MAX - 7, seq)).collect::<Vec<_>>()
    );
    assert!(telemetry.around(-1, 3, 2).unwrap().is_empty());
}

#[test]
fn the_weight_says_how_many_and_from_when() {
    let (_tmp, _paths, mut telemetry) = opened();
    assert_eq!(
        telemetry.weigh().unwrap(),
        Weight {
            bytes: telemetry.used().unwrap(),
            ..Weight::default()
        }
    );
    telemetry.write(&records(4, 1_000)).unwrap();
    let weight = telemetry.weigh().unwrap();
    assert_eq!(weight.events, 4);
    assert_eq!(weight.oldest, Some(EpochMs::new(1_000)));
    assert_eq!(weight.newest, Some(EpochMs::new(1_750)));
    assert!(weight.bytes > 0);
}

#[test]
fn a_token_and_a_moment_are_kept_and_forgotten() {
    let (_tmp, _paths, telemetry) = opened();
    assert_eq!(telemetry.token(Meta::Offer).unwrap(), None);
    telemetry.set_token(Meta::Offer, Some("crash")).unwrap();
    assert_eq!(
        telemetry.token(Meta::Offer).unwrap().as_deref(),
        Some("crash")
    );
    telemetry.set_token(Meta::Offer, None).unwrap();
    assert_eq!(telemetry.token(Meta::Offer).unwrap(), None);
    telemetry
        .set_moment(Meta::SuggestedMs, EpochMs::new(42))
        .unwrap();
    assert_eq!(
        telemetry.moment(Meta::SuggestedMs).unwrap(),
        Some(EpochMs::new(42))
    );
}

/// The data directory a purge took is never made again, nor is anything
/// in it.
#[test]
fn without_a_data_directory_nothing_is_made() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = AppPaths::rooted_at(tmp.path().join("gone"));
    assert!(Telemetry::open(&paths).unwrap().is_none());
    assert!(!paths.data_dir().exists());
    assert!(Telemetry::open_existing(&paths).unwrap().is_none());
}

#[test]
fn forgetting_removes_the_directory() {
    let (_tmp, paths, mut telemetry) = opened();
    telemetry.write(&records(3, 1_000)).unwrap();
    drop(telemetry);
    forget(&paths).unwrap();
    assert!(!paths.telemetry_dir().exists());
    forget(&paths).unwrap();
    assert!(Telemetry::open_existing(&paths).unwrap().is_none());
}

#[test]
fn a_damaged_file_is_started_again() {
    let tmp = tempfile::tempdir().unwrap();
    let paths = AppPaths::rooted_at(tmp.path());
    paths.ensure_dirs().unwrap();
    std::fs::create_dir_all(paths.telemetry_dir()).unwrap();
    let file = paths.telemetry_dir().join(FILE);
    std::fs::write(&file, vec![b'x'; 8_192]).unwrap();

    let mut telemetry = Telemetry::open(&paths).unwrap().unwrap();
    assert_eq!(count(&telemetry), 0);
    telemetry.write(&records(2, 1_000)).unwrap();
    assert_eq!(count(&telemetry), 2);
}

#[test]
fn a_file_from_a_newer_snob_is_left_as_it_is() {
    let (_tmp, paths, telemetry) = opened();
    telemetry
        .conn
        .pragma_update(None, "user_version", CHAIN.len() as i64 + 1)
        .unwrap();
    drop(telemetry);
    let refused = Telemetry::open(&paths).err().expect("refused");
    assert!(matches!(refused, StoreError::SchemaFromNewerSnob { .. }));
    assert!(paths.telemetry_dir().join(FILE).exists());
}

/// Many processes record at once: the command line, the app, the MCP
/// server, jobs. Each waits its turn rather than failing.
#[test]
fn two_writers_at_once_both_get_in() {
    let (_tmp, paths, telemetry) = opened();
    let writers: Vec<_> = (0..2u64)
        .map(|run| {
            let paths = paths.clone();
            std::thread::spawn(move || {
                let mut telemetry = Telemetry::open(&paths).unwrap().unwrap();
                for batch in 0..20 {
                    let mut records = records(10, 1_000);
                    for (n, record) in records.iter_mut().enumerate() {
                        record.run = run;
                        record.seq = batch * 10 + n as u32;
                    }
                    telemetry.write(&records).unwrap();
                }
            })
        })
        .collect();
    for writer in writers {
        writer.join().unwrap();
    }
    assert_eq!(count(&telemetry), 400);
}

#[test]
fn the_table_rejects_the_wrong_types() {
    let (_tmp, _paths, telemetry) = opened();
    let result = telemetry.conn.execute(
        "INSERT INTO events (at_ms, run, seq, kind, grade, body) VALUES ('x', 1, 1, 'k', 0, '{}')",
        [],
    );
    assert!(result.is_err(), "STRICT is not active");
}

//! The tests of `secrets`.

use super::*;
use snob_core::session::SessionOrigin;

const UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/138.0.0.0 Safari/537.36";
const SID: &str = "71234567890%3AAbCdEfGhIjKl%3A20";
/// The account `SID` belongs to.
const ME: snob_core::Pk = snob_core::Pk::new(71_234_567_890);
/// A second account, whose session one test keeps beside `ME`'s.
const OTHER: snob_core::Pk = snob_core::Pk::new(81_234_567_890);

/// A keyring service name of its own for each test, for the reason
/// `SecretStore::service` gives. **The moment is in it** because Windows
/// hands a process id out again: under nextest every test is a process,
/// and a name of the id alone found what an earlier one left.
fn test_service() -> String {
    static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let at = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_nanos());
    format!("snob-ig-test-{}-{at}-{n}", std::process::id())
}

/// The keyring held for one test, and **everything it wrote there under
/// its service taken back when it ends**, a panic included: a credential
/// left behind stays in this machine's store, and a thousand of them
/// filled Windows' until it refused every write.
struct Held {
    store: SecretStore,
    _lock: std::sync::MutexGuard<'static, ()>,
}

impl Drop for Held {
    fn drop(&mut self) {
        let _ = self.store.delete_all(&[ME, OTHER]);
    }
}

/// Serializes the tests that reach the keyring.
///
/// The credential store belongs to the operating system, and touching it
/// from several threads at once is not reliable here: an entry written by
/// one test came back missing to another, roughly one run in ten, in
/// whichever test happened to be running at the time. Not a collision
/// between the tests — each already has a service name of its own — so the
/// race is below this code and cannot be fixed from here. Running them one
/// at a time is the whole fix, and it costs milliseconds.
///
/// The guard is handed back by `file_store` so a test that goes through it
/// cannot forget to take it. One test does not go through it --
/// `the_session_lands_where_the_probe_said_it_would` builds a
/// keyring-backed store on purpose -- and it takes the lock by hand.
///
/// **It does not reach across test binaries**, which a `static` cannot do,
/// and `snob-cli` runs its own in parallel. That is why this is a reduction
/// in a failure rate rather than a fix: what is left is one operating
/// system credential store being written by two processes at once, which
/// nothing in this repository can serialize.
fn keyring_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn file_store() -> (tempfile::TempDir, SecretStore, Held) {
    let lock = keyring_lock();
    let tmp = tempfile::tempdir().unwrap();
    let paths = AppPaths::rooted_at(tmp.path());
    let store = SecretStore::new(paths, true).with_service(&test_service());
    let held = Held {
        store: store.clone(),
        _lock: lock,
    };
    (tmp, store, held)
}

/// The session of the account `SID` belongs to.
fn mine(store: &SecretStore) -> SessionStore {
    store.session_of(&store.paths.account(ME))
}

/// The real service name must not appear in any test.
#[test]
fn tests_never_point_at_the_real_keyring() {
    let (_tmp, store, _keyring) = file_store();
    assert_ne!(store.service, KEYRING_SERVICE);
    assert!(store.service.starts_with("snob-ig-test-"));
}

/// Every kind has an entry name, and no two share one.
///
/// Two kinds pointing at one entry would have the second silently overwrite
/// the first — the signing key landing on top of the token, with nothing
/// failing anywhere.
#[test]
fn every_kind_has_a_name_of_its_own() {
    // `ALL` is the list `purge` walks, and every test of it -- including
    // this one -- walks the same list, so shrinking `ALL` is invisible to
    // them: drop `WatchSigningKey` from it and `snob purge` leaves the
    // signing key in the user's keyring forever, with nothing failing.
    //
    // Two guards, because they catch opposite mistakes. The match is
    // exhaustive, so a variant added later stops this compiling until
    // somebody looks at `ALL`; the count catches a variant taken out of
    // `ALL` while the type keeps it.
    fn is_a_kind(kind: Kind) -> bool {
        match kind {
            Kind::WatchToken | Kind::WatchSigningKey | Kind::McpKey => true,
        }
    }
    assert!(Kind::ALL.into_iter().all(is_a_kind));
    assert_eq!(
        Kind::ALL.len(),
        3,
        "a kind left `ALL`, so `purge` no longer removes it"
    );

    let names: Vec<&str> = Kind::ALL.iter().map(|k| k.entry_name()).collect();
    let unique: std::collections::BTreeSet<_> = names.iter().collect();
    assert_eq!(
        names.len(),
        unique.len(),
        "two kinds share an entry: {names:?}"
    );
    assert!(!names.contains(&KEYRING_PROBE_USER));
    assert!(!names.contains(&KEYRING_USER));
}

/// The guard `snob purge` rests on. Its whole promise is that afterwards
/// there is nothing of this tool left on the machine, and a webhook token
/// forgotten in the keyring is precisely the failure it exists to prevent.
///
/// Walking `Kind::ALL` rather than naming the two, so a secret added
/// later is covered by this test the moment it joins the list — the same
/// shape as the test that walks every `StopReason`.
#[test]
fn purging_takes_every_kind_of_secret_with_it() {
    let (_tmp, store, _keyring) = file_store();
    mine(&store)
        .save(&Session::from_sessionid(SID, UA, SessionOrigin::Paste).unwrap())
        .unwrap();

    if !save_the_monitors_secrets(&store) {
        return;
    }

    store.delete_all(&[ME]).unwrap();

    assert!(
        mine(&store).load().unwrap().is_none(),
        "the session is still there"
    );
    for kind in Kind::ALL {
        assert!(
            store.load_secret(kind).unwrap().found().is_none(),
            "{kind:?} survived a purge"
        );
    }
}

/// Stores one secret for every kind. Returns false when
/// there is no keyring to store them in, which `save_secret` documents and
/// is not what any of these tests are about.
fn save_the_monitors_secrets(store: &SecretStore) -> bool {
    for kind in Kind::ALL {
        if store.save_secret(kind, &Secret::new("a secret")).is_err() {
            return false;
        }
    }
    true
}

/// The keyring's size ceiling is the keyring's, not the file's.
#[test]
fn the_file_backend_does_not_shrink_to_fit_a_keyring() {
    let (_tmp, store, _keyring) = file_store();
    let store = store.using(Backend::File);

    let mut session = Session::from_sessionid(SID, UA, SessionOrigin::Paste).unwrap();
    session.csrftoken = Some(Secret::new("a-csrf-token"));
    // Long enough that the whole thing is past the keyring ceiling.
    session.ig_did = Some("x".repeat(MAX_KEYRING_SECRET_BYTES));

    mine(&store).save(&session).unwrap();

    let back = mine(&store).load().unwrap().expect("it was just saved");
    assert!(
        back.csrftoken.is_some(),
        "a file has no size ceiling, so nothing may be dropped to fit one"
    );
}

/// `snob logout` takes the session and nothing else, which is what its help
/// says in those words; `SecretStore::delete_all` says why the split
/// matters.
#[test]
fn logging_out_leaves_the_monitors_secrets_alone() {
    let (_tmp, store, _keyring) = file_store();
    mine(&store)
        .save(&Session::from_sessionid(SID, UA, SessionOrigin::Paste).unwrap())
        .unwrap();

    if !save_the_monitors_secrets(&store) {
        return;
    }

    mine(&store).delete().unwrap();

    assert!(
        mine(&store).load().unwrap().is_none(),
        "the session should be gone"
    );
    for kind in Kind::ALL {
        assert!(
            store.load_secret(kind).unwrap().found().is_some(),
            "logout took {kind:?} with it"
        );
    }
}

#[test]
fn a_stored_secret_reads_back_and_can_be_forgotten() {
    let (_tmp, store, _keyring) = file_store();
    if store
        .save_secret(Kind::WatchToken, &Secret::new("Bearer abc"))
        .is_err()
    {
        return; // no keyring on this machine; see `save_secret`
    }

    assert_eq!(
        store
            .load_secret(Kind::WatchToken)
            .unwrap()
            .found()
            .unwrap()
            .expose(),
        "Bearer abc"
    );
    store.forget_secret(Kind::WatchToken).unwrap();
    assert!(
        store
            .load_secret(Kind::WatchToken)
            .unwrap()
            .found()
            .is_none()
    );
    // Forgetting one that is not there is not an error: `setup` run again
    // with no token has to be able to clear whatever was there before.
    store.forget_secret(Kind::WatchToken).unwrap();
}

/// The MCP key is kept where the monitor's secrets are, under an entry
/// of its own, and `snob mcp key revoke` takes it out again. On the
/// file backend too, since it has no file form: `--no-keyring` is about
/// where the session goes.
#[test]
fn the_mcp_key_is_saved_read_and_forgotten() {
    let (_tmp, store, _keyring) = file_store();
    let key = "snob_mcp_AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
    if store.save_secret(Kind::McpKey, &Secret::new(key)).is_err() {
        return; // no keyring on this machine; see `save_secret`
    }

    assert_eq!(
        store
            .load_secret(Kind::McpKey)
            .unwrap()
            .found()
            .unwrap()
            .expose(),
        key
    );
    assert_eq!(store.secrets_stored(), vec![Kind::McpKey]);
    assert!(
        store
            .load_secret(Kind::WatchToken)
            .unwrap()
            .found()
            .is_none(),
        "the key is under its own entry, not the monitor's"
    );

    store.forget_secret(Kind::McpKey).unwrap();
    assert!(matches!(
        store.load_secret(Kind::McpKey).unwrap(),
        Stored::Nothing
    ));
    assert!(store.secrets_stored().is_empty());
}

/// A session is reported with the backend it was found in, so that it
/// can be written back there.
#[test]
fn the_backend_a_session_was_found_in_is_reported() {
    let (_tmp, store, _keyring) = file_store();
    let store = mine(&store);
    assert!(store.load_located().unwrap().is_none());
    let original = Session::from_sessionid(SID, UA, SessionOrigin::Paste).unwrap();
    store.save(&original).unwrap();
    let (found, backend) = store.load_located().unwrap().unwrap();
    assert_eq!(backend, Backend::File);
    assert_eq!(found.ds_user_id, original.ds_user_id);
}

#[test]
fn file_round_trip() {
    let (_tmp, store, _keyring) = file_store();
    let original = Session::from_sessionid(SID, UA, SessionOrigin::Paste).unwrap();

    assert_eq!(store.probe_writable().unwrap(), Backend::File);
    mine(&store).save(&original).unwrap();

    let recovered = mine(&store)
        .load()
        .unwrap()
        .expect("there should be a session");
    assert_eq!(recovered.sessionid, original.sessionid);
    assert_eq!(recovered.ds_user_id, original.ds_user_id);
    assert_eq!(recovered.user_agent, original.user_agent);
}

/// The promise `probe_writable` makes: whatever backend it names is where
/// the session actually lands. A machine with no keyring — a server, a
/// container, WSL — gets the file instead of a refusal, and the caller is
/// told so rather than left to discover it.
///
/// Which branch runs here depends on the machine: with a working keyring it
/// proves the keyring path, without one it proves the fallback. The
/// assertion is the same either way, which is the point — the answer and
/// the destination cannot disagree.
#[test]
fn the_session_lands_where_the_probe_said_it_would() {
    // The lock, taken by hand because this test builds a keyring-backed
    // store rather than going through `file_store`.
    let lock = keyring_lock();
    let tmp = tempfile::tempdir().unwrap();
    let paths = AppPaths::rooted_at(tmp.path());
    let store = SecretStore::new(paths, false).with_service(&test_service());
    let _held = Held {
        store: store.clone(),
        _lock: lock,
    };

    let landed = store.probe_writable().unwrap();
    let account = store.paths.account(ME);
    let store = store.using(landed).session_of(&account);

    let session = Session::from_sessionid(SID, UA, SessionOrigin::Paste).unwrap();
    store.save(&session).unwrap();

    assert_eq!(
        account.session_file().exists(),
        landed == Backend::File,
        "the file should exist exactly when the probe named the file"
    );
    let read_back = load_settled(&store);
    assert_eq!(
        read_back
            .expect("the session was just written and has to read back")
            .sessionid
            .expose(),
        session.sessionid.expose()
    );

    store.delete().unwrap();
}

/// The Windows credential stays on the machine it was created on.
///
/// `entry_for` asks for local persistence rather than the store's roaming
/// default, and this is what stops that being a comment: the modifier is a
/// string, a typo in it is accepted by the type system, and nothing else
/// in the suite would notice.
///
/// Its own throwaway service name, like every other test that reaches the
/// credential store, and it deletes what it wrote.
#[cfg(windows)]
#[test]
fn the_windows_credential_is_local_to_this_machine() {
    let lock = keyring_lock();
    let tmp = tempfile::tempdir().unwrap();
    let paths = AppPaths::rooted_at(tmp.path());
    let store = SecretStore::new(paths, false).with_service(&test_service());
    let _held = Held {
        store: store.clone(),
        _lock: lock,
    };

    let entry = store
        .entry_for("persistence-check")
        .expect("Windows always has a Credential Manager");
    entry.set_password("not a session").expect("it writes");

    let attributes = entry
        .get_attributes()
        .expect("the store says what it wrote");
    assert_eq!(
        attributes.get("persistence").map(String::as_str),
        Some("Local"),
        "the credential roams: {attributes:?}"
    );

    entry
        .delete_credential()
        .expect("it cleans up after itself");
}

/// Reads the session back, waiting out the credential store if it needs it.
///
/// Not a retry bolted on to make a red test green. What it waits for was
/// measured: this suite creates and deletes dozens of credentials in
/// parallel, and two or three runs in fifty ended with `save` reporting the
/// write to the Windows Credential Manager as successful and the read
/// immediately after it answering `NoEntry` — the credential is not
/// missing, it is not visible yet.
///
/// The delay is the whole mechanism, which is why an immediate second
/// attempt did not help: both landed inside the same window, microseconds
/// apart. Adding any tracing to the path made it stop reproducing, which is
/// the other reason to believe it is a timing window rather than logic.
///
/// The real store is deliberately kept rather than faked. What this test is
/// for is that the answer `probe_writable` gave and the place `save` put it
/// cannot disagree, and against an in-memory double that proves nothing
/// about the platform it is asserting.
fn load_settled(store: &SessionStore) -> Option<Session> {
    for attempt in 0..5 {
        if let Some(session) = store.load().unwrap() {
            return Some(session);
        }
        std::thread::sleep(std::time::Duration::from_millis(20 * (attempt + 1)));
    }
    store.load().unwrap()
}

#[test]
fn with_no_session_stored_it_returns_none() {
    let (_tmp, store, _keyring) = file_store();
    assert!(mine(&store).load().unwrap().is_none());
}

#[test]
fn delete_removes_the_session() {
    let (_tmp, store, _keyring) = file_store();
    let store = mine(&store);
    let s = Session::from_sessionid(SID, UA, SessionOrigin::Paste).unwrap();
    store.save(&s).unwrap();
    store.delete().unwrap();
    assert!(store.load().unwrap().is_none());
}

/// Having nothing to delete is the result being asked for, not a refusal.
///
/// `delete` reports what would not go, and the keyring's way of saying
/// "there was nothing here" is `keyring_core::Error::NoEntry` — an answer,
/// not a failure. Reading it as one would make every `logout` on a clean
/// machine exit non-zero.
#[test]
fn nothing_stored_is_not_a_refusal() {
    let (_tmp, store, _keyring) = file_store();
    mine(&store).delete().unwrap();
}

/// One copy refusing must not spare the others, and must still be reported.
///
/// The keyring branch cannot be driven from a test — reaching a fake store
/// means depending on `keyring-core` directly, which `entry_for` documents
/// as the thing not to do, and no test may touch the real one. So the shape
/// is pinned through the filesystem, which the keyring branch shares: every
/// location is attempted, and the refusal comes back at the end rather than
/// short-circuiting, which would leave the copies after the failure alive.
///
/// A directory standing where the file goes is how the refusal is arranged:
/// `remove_file` fails on one on every platform, which a permission bit
/// does not — Windows governs deletion by the file's read-only attribute
/// and Unix by the parent's write bit. What is being tested is the
/// reporting, not the reason the operating system said no.
#[test]
fn a_copy_that_will_not_go_is_reported_and_does_not_stop_the_others() {
    let (_tmp, store, _keyring) = file_store();
    let s = Session::from_sessionid(SID, UA, SessionOrigin::Paste).unwrap();
    mine(&store).save(&s).unwrap();

    // The single-account layout's copy, which `delete_all` removes after
    // every account's. It is the one after the refusal, and it still has
    // to go.
    store.legacy_session().save(&s).unwrap();
    let previous = store.paths.legacy_session_file();

    let holding = store.paths.account(ME).session_file();
    std::fs::remove_file(&holding).unwrap();
    std::fs::create_dir(&holding).unwrap();

    let result = store.delete_all(&[ME]);

    assert!(
        matches!(result, Err(SecretsError::Write { .. })),
        "the refusal has to reach the caller, or purge claims the session is gone"
    );
    assert!(
        holding.exists(),
        "the test did not arrange what it meant to"
    );
    assert!(
        !previous.exists(),
        "the copy after the refusal was skipped, which is the failure the loop exists to avoid"
    );
}

/// A save killed between writing its temporary and moving it into place
/// leaves the cookie in that temporary. Signing out takes it too.
#[test]
fn signing_out_removes_what_a_killed_save_left_beside_the_file() {
    let (_tmp, store, _keyring) = file_store();
    let session = Session::from_sessionid(SID, UA, SessionOrigin::Paste).unwrap();
    mine(&store).save(&session).unwrap();
    let left = temporary_beside(&store.paths.account(ME).session_file());
    std::fs::write(&left, b"what a killed save left").unwrap();

    mine(&store).delete().unwrap();
    assert!(!left.exists(), "the temporary outlived the sign-out");
    assert!(!store.paths.account(ME).session_file().exists());
}

/// What is read back from the store goes into headers as it is. A stored
/// session with a line break in a cookie or in its User-Agent is refused,
/// by the name of the field and with nothing of what it holds.
#[test]
fn a_stored_session_no_login_could_have_stored_is_refused_by_its_field() {
    let (_tmp, store, _keyring) = file_store();
    let whole = Session::from_sessionid(SID, UA, SessionOrigin::Paste).unwrap();
    let refused = |session: &Session| {
        mine(&store).save(session).unwrap();
        mine(&store).load().unwrap_err().to_string()
    };

    let mut cookie = whole.clone();
    cookie.mid = Some("abc\r\nX-Injected: yes".to_string());
    let said = refused(&cookie);
    assert!(said.contains("mid"), "{said}");
    assert!(!said.contains("Injected"), "{said}");

    let mut agent = whole.clone();
    agent.user_agent = format!("{UA}\r\nCookie: stolen");
    let said = refused(&agent);
    assert!(said.contains("User-Agent"), "{said}");
    assert!(!said.contains("stolen"), "{said}");

    let mut another = whole.clone();
    another.ds_user_id = snob_core::Pk::new(1);
    let said = refused(&another);
    assert!(said.contains("another account's"), "{said}");
    assert!(!said.contains("AbCdEfGhIjKl"), "{said}");

    mine(&store).save(&whole).unwrap();
    assert!(mine(&store).load().unwrap().is_some());
}

/// A session's file is a few kilobytes. One far past that is not read
/// whole into memory to find out it is no session.
#[test]
fn a_session_file_larger_than_any_session_is_refused_unread() {
    let (_tmp, store, _keyring) = file_store();
    let account = store.paths.account(ME);
    account.ensure_dirs().unwrap();
    let huge = vec![b' '; MAX_SESSION_FILE_BYTES as usize + 1];
    std::fs::write(account.session_file(), huge).unwrap();

    let said = mine(&store).load().unwrap_err().to_string();
    assert!(said.contains("larger than any session"), "{said}");
}

#[test]
fn a_corrupt_file_gives_a_clear_error() {
    let (_tmp, store, _keyring) = file_store();
    let account = store.paths.account(ME);
    account.ensure_dirs().unwrap();
    std::fs::write(account.session_file(), b"this is not json").unwrap();
    assert!(matches!(mine(&store).load(), Err(SecretsError::Corrupt(_))));
}

/// serde's own sentence quotes the value it tripped on. A keyring entry or
/// a file holding the cookie as a bare string, as somebody pasting one in
/// by hand leaves it, is refused without the cookie in the error, which
/// is printed and, for an agent, handed back as JSON.
#[test]
fn a_stored_session_that_does_not_parse_is_not_quoted_in_the_error() {
    let bare = format!("\"{SID}\"");

    let from_the_keyring = parse_session(&bare).unwrap_err().to_string();
    assert!(
        !from_the_keyring.contains("AbCdEfGhIjKl"),
        "{from_the_keyring}"
    );
    assert!(from_the_keyring.contains("line 1"), "{from_the_keyring}");

    let (_tmp, store, _keyring) = file_store();
    let account = store.paths.account(ME);
    account.ensure_dirs().unwrap();
    std::fs::write(account.session_file(), &bare).unwrap();
    let from_the_file = mine(&store).load().unwrap_err().to_string();
    assert!(!from_the_file.contains("AbCdEfGhIjKl"), "{from_the_file}");
}

#[test]
fn the_backend_token_is_stable() {
    assert_eq!(Backend::Keyring.as_str(), "keyring");
    assert_eq!(Backend::File.as_str(), "file");
}

/// The header says what the backends do, and no more than that.
///
/// That bullet is what a person reads before deciding whether to back up a
/// profile or hand on a disk image, so it gets a test rather than a
/// proofread. `include_str!` because the claim is the artifact under test;
/// there is nothing else to call.
///
/// It must not promise that every backend keeps the secret on this
/// computer: outside Windows `protect` stores `Protection::Plain`, plain
/// JSON at `0600` that is a working session on any machine it is copied
/// to. And it must name the persistence the Windows credential really has,
/// the local one `entry_for` asks for, not the roaming one: the two
/// spellings differ by one word, and the wrong one reads as an answer.
#[test]
fn the_header_does_not_promise_more_than_the_backends_do() {
    let header = include_str!("../secrets.rs")
        .lines()
        .take_while(|line| line.starts_with("//!"))
        .collect::<Vec<_>>()
        .join("\n");

    assert!(
        !header.contains("ties the secret to this user on this computer"),
        "the header promises the secret cannot travel, and one backend lets it"
    );
    assert!(
        header.contains("CRED_PERSIST_LOCAL_MACHINE"),
        "the Windows credential stays on this machine, and the header is where \
             that is read"
    );
    assert!(
        !header.contains("CRED_PERSIST_ENTERPRISE"),
        "the header still describes the roaming credential this stopped writing"
    );
    assert!(
        header.contains("Protection::Plain"),
        "the file fallback outside Windows is plain JSON, and the header is \
             where that is read"
    );
}

#[test]
#[cfg(windows)]
fn on_windows_the_file_does_not_hold_the_credential_in_the_clear() {
    let (_tmp, store, _keyring) = file_store();
    let s = Session::from_sessionid(SID, UA, SessionOrigin::Paste).unwrap();
    mine(&store).save(&s).unwrap();
    let raw = std::fs::read_to_string(store.paths.account(ME).session_file()).unwrap();
    assert!(
        !raw.contains("AbCdEfGhIjKl"),
        "the sessionid appears in the clear in the file"
    );
}

#[test]
#[cfg(unix)]
fn on_unix_the_file_is_private() {
    use std::os::unix::fs::PermissionsExt;
    let (_tmp, store, _keyring) = file_store();
    let s = Session::from_sessionid(SID, UA, SessionOrigin::Paste).unwrap();
    mine(&store).save(&s).unwrap();
    let mode = std::fs::metadata(store.paths.account(ME).session_file())
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600, "actual mode: {:o}", mode & 0o777);
}

/// Each account has an entry of its own, and none of them is the
/// single-account layout's or one of the monitor's.
#[test]
fn every_account_has_an_entry_of_its_own() {
    let paths = AppPaths::rooted_at("/tmp/test");
    let a = Place::Account(paths.account(snob_core::Pk::new(1))).entry_name();
    let b = Place::Account(paths.account(snob_core::Pk::new(2))).entry_name();
    assert_eq!(a, "session.1");
    assert_ne!(a, b);
    assert_ne!(a, Place::Legacy(paths.clone()).entry_name());
    for kind in Kind::ALL {
        assert_ne!(a, kind.entry_name());
    }
}

/// Two accounts' sessions live side by side, and removing one leaves the
/// other where it was.
///
/// On whatever backend the probe lands on, like
/// `the_session_lands_where_the_probe_said_it_would`: the keyring is where
/// the two could collide, under one entry name, and a file store alone
/// would not see it.
#[test]
fn two_accounts_keep_two_sessions() {
    let lock = keyring_lock();
    let tmp = tempfile::tempdir().unwrap();
    let paths = AppPaths::rooted_at(tmp.path());
    let store = SecretStore::new(paths.clone(), false).with_service(&test_service());
    let _held = Held {
        store: store.clone(),
        _lock: lock,
    };
    let landed = store.probe_writable().unwrap();
    let store = store.using(landed);

    let other = OTHER;
    let a = store.session_of(&paths.account(ME));
    let b = store.session_of(&paths.account(other));
    a.save(&Session::from_sessionid(SID, UA, SessionOrigin::Paste).unwrap())
        .unwrap();
    b.save(
        &Session::from_sessionid("81234567890%3AZyXwVuTsRqPo%3A20", UA, SessionOrigin::Paste)
            .unwrap(),
    )
    .unwrap();

    assert_eq!(load_settled(&a).unwrap().ds_user_id, ME);
    assert_eq!(load_settled(&b).unwrap().ds_user_id, other);

    a.delete().unwrap();
    assert!(a.load().unwrap().is_none(), "the deleted session is back");
    assert_eq!(
        load_settled(&b)
            .expect("deleting one account took the other")
            .ds_user_id,
        other
    );

    b.delete().unwrap();
}

/// `purge` takes the single-account layout's session too, from every
/// place it can be, beside every account's.
#[test]
fn purging_takes_the_single_account_session_with_it() {
    let (_tmp, store, _keyring) = file_store();
    let session = Session::from_sessionid(SID, UA, SessionOrigin::Paste).unwrap();
    store.legacy_session().save(&session).unwrap();
    mine(&store).save(&session).unwrap();

    store.delete_all(&[ME]).unwrap();

    assert!(!store.legacy_session().something_is_stored());
    assert!(!mine(&store).something_is_stored());
    for file in [
        store.paths.legacy_session_file(),
        store.paths.account(ME).session_file(),
    ] {
        assert!(!file.exists(), "{} survived a purge", file.display());
    }
}

/// What `purge` lists is what `delete_all` takes: the named accounts'
/// sessions and the single-account layout's, and no other account's.
#[test]
fn a_stored_session_is_found_where_purge_will_look() {
    let (_tmp, store, _keyring) = file_store();
    let session = Session::from_sessionid(SID, UA, SessionOrigin::Paste).unwrap();
    let other = snob_core::Pk::new(81_234_567_890);
    assert!(!store.sessions_stored(&[ME, other]));

    mine(&store).save(&session).unwrap();
    assert!(store.sessions_stored(&[ME]));
    assert!(!store.sessions_stored(&[other]));

    store.delete_all(&[ME]).unwrap();
    store.legacy_session().save(&session).unwrap();
    assert!(store.sessions_stored(&[]));
    store.delete_all(&[]).unwrap();
}

/// A webhook's secrets are its step's alone, and go with its automation.
#[test]
fn a_webhook_s_secrets_are_kept_by_its_step_and_forgotten_with_it() {
    let (_tmp, store, _keyring) = file_store();
    if store
        .save_webhook_secret("ab12cd34", 4, WebhookSecret::Token, &Secret::new("t"))
        .is_err()
    {
        return;
    }
    store
        .save_webhook_secret("ab12cd34", 4, WebhookSecret::SigningKey, &Secret::new("k"))
        .unwrap();
    let token = store
        .load_webhook_secret("ab12cd34", 4, WebhookSecret::Token)
        .unwrap()
        .found()
        .unwrap();
    assert_eq!(token.expose(), "t");
    assert!(
        store
            .load_webhook_secret("ab12cd34", 5, WebhookSecret::Token)
            .unwrap()
            .found()
            .is_none(),
        "another step's"
    );
    store.forget_webhook_secrets("ab12cd34", [4]).unwrap();
    for which in WebhookSecret::ALL {
        assert!(
            store
                .load_webhook_secret("ab12cd34", 4, which)
                .unwrap()
                .found()
                .is_none()
        );
    }
}

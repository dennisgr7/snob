//! Scripted local storage, preferences, updates, logging and diagnostic reports.

use std::path::PathBuf;

use snob_core::{Epoch, Pk};
use tokio::sync::{oneshot, watch};

use super::{Asked, Script, Scripted};
use crate::backend::{AccountStorage, Answer, Cleared, Forgotten, Storage, StorageBackend};
use crate::state::flow::Update;
use crate::state::prefs::{Appearance, Placement};
use crate::state::updates::Looked;

impl Scripted {
    /// Where the window was last said to be.
    pub fn window(&self) -> Option<Placement> {
        self.state().placed
    }
}

impl Script<'_> {
    pub fn crash(&mut self, report: &str) -> &mut Self {
        self.0.crash = Some(report.to_string());
        self
    }

    pub fn update(&mut self, update: Update) -> &mut Self {
        self.0.update = update;
        self
    }

    /// What a check the person asks for answers, where that is not what
    /// the start's check does: nobody reached, or a copy that asks for none.
    pub fn looked(&mut self, looked: Looked) -> &mut Self {
        self.0.looked = Some(looked);
        self
    }

    /// From now on the update check never answers.
    pub fn check_never_answers(&mut self) -> &mut Self {
        self.0.stalled = Some(Vec::new());
        self
    }

    pub fn fetch(&mut self, progress: Vec<Option<u8>>, ready: bool) -> &mut Self {
        self.0.fetch = (progress, ready);
        self
    }

    /// What is said to be kept: `kinds` by size in bytes, and each account
    /// signed in holding `each` of history and `each` of cache, on a disk of
    /// a thousand times what is kept, half of it free. Clearing the cache
    /// empties its kind and the accounts' cache; forgetting empties their
    /// history too.
    pub fn storage(
        &mut self,
        kinds: &[(snob_engine::local::storage::Kind, u64)],
        each: u64,
    ) -> &mut Self {
        let size = |bytes: u64| snob_engine::local::disk::Size { bytes, files: 1 };
        let kept: u64 = kinds.iter().map(|(_, bytes)| bytes).sum();
        self.0.storage = Storage {
            disk: Some(snob_engine::local::disk::Volume {
                total: kept * 1000,
                free: kept * 500,
            }),
            kinds: kinds
                .iter()
                .map(|(kind, bytes)| (*kind, size(*bytes)))
                .collect(),
            accounts: self
                .0
                .accounts
                .iter()
                .map(|account| AccountStorage {
                    pk: account.named.pk,
                    username: account.named.username.clone(),
                    signed_in: true,
                    history: size(each),
                    cache: size(each),
                })
                .collect(),
        };
        self
    }

    /// An account no longer signed in whose files are still here.
    pub fn left_behind(&mut self, pk: u64, username: &str, each: u64) -> &mut Self {
        let size = |bytes: u64| snob_engine::local::disk::Size { bytes, files: 1 };
        self.0.storage.accounts.push(AccountStorage {
            pk: pk.into(),
            username: Some(username.to_string()),
            signed_in: false,
            history: size(each),
            cache: size(0),
        });
        self
    }

    /// Answers every forgetting as left alone, as while a job runs.
    pub fn busy(&mut self) -> &mut Self {
        self.0.busy = true;
        self
    }
}

impl StorageBackend for Scripted {
    fn storage(&self) -> Answer<Storage> {
        self.answer(Asked::Storage, |state| state.storage.clone())
    }

    fn clear_cache(&self, only: Option<Pk>) -> Answer<Cleared> {
        self.answer(Asked::ClearCache(only), move |state| {
            let mut freed = snob_engine::local::disk::Size::default();
            for account in &mut state.storage.accounts {
                if only.is_none_or(|pk| pk == account.pk) {
                    freed += std::mem::take(&mut account.cache);
                }
            }
            for (kind, size) in &mut state.storage.kinds {
                if kind.clearable() {
                    // All of it, the cache no account holds included.
                    if only.is_none() {
                        freed = std::mem::take(size);
                    } else {
                        size.bytes = size.bytes.saturating_sub(freed.bytes);
                    }
                }
            }
            Cleared { freed, whole: true }
        })
    }

    fn forget_history(&self, only: Option<Pk>) -> Answer<Forgotten> {
        self.answer(Asked::ForgetHistory(only), move |state| {
            let mut forgotten = Forgotten::default();
            for account in &mut state.storage.accounts {
                if only.is_some_and(|pk| pk != account.pk) {
                    continue;
                }
                if state.busy {
                    forgotten.busy += 1;
                    continue;
                }
                forgotten.freed += std::mem::take(&mut account.history);
                forgotten.freed += std::mem::take(&mut account.cache);
            }
            for (kind, size) in &mut state.storage.kinds {
                if matches!(
                    kind,
                    snob_engine::local::storage::Kind::Databases
                        | snob_engine::local::storage::Kind::Jobs
                        | snob_engine::local::storage::Kind::Cache
                ) {
                    size.bytes = size.bytes.saturating_sub(forgotten.freed.bytes);
                }
            }
            forgotten
        })
    }

    fn remember_window(&self, placement: Placement) {
        let mut state = self.state();
        state.asked.push(Asked::RememberWindow);
        state.placed = Some(placement);
    }

    fn remember_appearance(&self, appearance: Appearance) {
        self.state()
            .asked
            .push(Asked::RememberAppearance(appearance));
    }

    fn check_for_update(&self) -> Answer<Update> {
        {
            let mut state = self.state();
            if let Some(stalled) = &mut state.stalled {
                let (answer, answered) = oneshot::channel();
                stalled.push(answer);
                state.asked.push(Asked::CheckForUpdate);
                return answered;
            }
        }
        self.answer(Asked::CheckForUpdate, |state| state.update)
    }

    fn look_for_update(&self) -> Answer<Looked> {
        {
            let mut state = self.state();
            if state.stalled.is_some() {
                let (answer, answered) = oneshot::channel();
                state.stalled_looks.push(answer);
                state.asked.push(Asked::LookForUpdate);
                return answered;
            }
        }
        self.answer(Asked::LookForUpdate, |state| {
            state.looked.unwrap_or(match state.update {
                Update::Unknown => Looked::Unreached,
                Update::None => Looked::Current,
                Update::Ready | Update::OnAsk => Looked::Ready,
                Update::ByItsManager => Looked::ByItsManager,
            })
        })
    }

    fn version(&self) -> String {
        "1.4.2".to_string()
    }

    fn fetch_update(&self, progress: watch::Sender<Option<u8>>) -> Answer<bool> {
        self.answer(Asked::FetchUpdate, move |state| {
            for percent in &state.fetch.0 {
                let _ = progress.send(*percent);
            }
            state.fetch.1
        })
    }

    fn detailed_until(&self) -> Option<Epoch> {
        self.state().detailed_until
    }

    fn set_detailed(&self, on: bool) {
        let mut state = self.state();
        state.asked.push(Asked::SetDetailed(on));
        state.detailed_until = on.then(|| Epoch::new(snob_core::clock::now().get() + 24 * 60 * 60));
    }

    fn logs_dir(&self) -> PathBuf {
        PathBuf::from("logs")
    }

    fn diagnostic_report(&self) -> Answer<String> {
        self.answer(Asked::DiagnosticReport, |_| {
            "snob desktop: diagnostic report\n(a scripted one)\n".to_string()
        })
    }

    fn crash_shown(&self) {
        let mut state = self.state();
        state.asked.push(Asked::CrashShown);
        state.crash = None;
    }

    fn save_before_shutdown(&self, placement: Option<Placement>) -> Answer<()> {
        if placement.is_some() {
            self.state().placed = placement;
        }
        self.answer(
            Asked::SaveBeforeShutdown {
                window: placement.is_some(),
            },
            |_| (),
        )
    }

    fn prepare_shutdown(&self) -> Answer<()> {
        self.answer(Asked::PrepareShutdown, |_| ())
    }
}

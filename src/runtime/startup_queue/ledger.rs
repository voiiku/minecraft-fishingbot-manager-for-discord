//! Startup-result ledger: the starter records results and wakes the caller after completion.

use std::collections::HashSet;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use super::{LaunchEntries, StartIssue};
use crate::runtime::bot_dirs::BotDirEntry;

/// Internal ledger state.
#[derive(Debug, Default)]
struct LedgerState {
    /// Bot names awaiting results.
    pending_bot_names: HashSet<String>,
    /// Recorded results in completion order.
    results: LaunchEntries,
}

/// Result ledger for one startup request.
#[derive(Debug)]
pub struct StartLedger {
    /// Bots in this request.
    bots: Vec<BotDirEntry>,
    state: Mutex<LedgerState>,
    /// Wakes the caller when all results are complete.
    done: Condvar,
}

impl StartLedger {
    /// Creates a startup ledger for the specified bots.
    pub(crate) fn new(bots: &[BotDirEntry]) -> Arc<Self> {
        let pending_bot_names = bots.iter().map(|bot| bot.bot_name.clone()).collect();

        Arc::new(Self {
            bots: bots.to_vec(),
            state: Mutex::new(LedgerState {
                pending_bot_names,
                results: Vec::new(),
            }),
            done: Condvar::new(),
        })
    }

    /// Returns the bots in this request.
    pub(super) fn bots(&self) -> &[BotDirEntry] {
        &self.bots
    }

    /// Records one result and wakes the caller after the final result.
    pub(super) fn record(&self, bot_dir_entry: BotDirEntry, outcome: Result<(), StartIssue>) {
        let mut state = self.state_mut();
        // Settled timeout or cancellation entries no longer accept late results.
        if !state.pending_bot_names.remove(&bot_dir_entry.bot_name) {
            return;
        }
        state.results.push((bot_dir_entry, outcome));
        let is_done = state.pending_bot_names.is_empty();
        drop(state);

        if is_done {
            self.done.notify_all();
        }
    }

    /// Records cancellation for a bot that has not started.
    pub(super) fn record_cancelled(&self, bot_dir_entry: &BotDirEntry) {
        self.record(bot_dir_entry.clone(), Err(StartIssue::Cancelled));
    }

    /// Checks whether every result has been recorded.
    #[cfg(test)]
    pub(super) fn is_done(&self) -> bool {
        self.state_mut().pending_bot_names.is_empty()
    }

    /// Waits for every result, marking incomplete bots as unconfirmed after timeout.
    pub(super) fn wait_for_results(&self, timeout: Duration) -> LaunchEntries {
        let deadline = Instant::now() + timeout;
        let mut state = self.state_mut();

        while !state.pending_bot_names.is_empty() {
            let remaining = deadline.saturating_duration_since(Instant::now());
            let (next_state, wait_result) = self
                .done
                .wait_timeout(state, remaining)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            state = next_state;

            if wait_result.timed_out() && !state.pending_bot_names.is_empty() {
                self.record_pending_start_timeouts(&mut state, timeout);
            }
        }
        std::mem::take(&mut state.results)
    }

    /// Records timeout results for incomplete bots.
    fn record_pending_start_timeouts(&self, state: &mut LedgerState, timeout: Duration) {
        for bot_dir_entry in &self.bots {
            if !state.pending_bot_names.remove(&bot_dir_entry.bot_name) {
                continue;
            }
            state.results.push((
                bot_dir_entry.clone(),
                Err(StartIssue::Failure(crate::text!(
                    "start_result_timeout",
                    bot_dir_entry.bot_name,
                    crate::runtime::format_seconds(timeout)
                ))),
            ));
        }
    }

    /// Gets the ledger state, retaining its data if the lock is poisoned.
    fn state_mut(&self) -> MutexGuard<'_, LedgerState> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use crate::runtime::bot_dirs::BotTokenStatus;

    use super::*;

    /// Build a test entry without loading configuration.
    fn bot(bot_name: &str) -> BotDirEntry {
        BotDirEntry {
            owner_id: 1,
            bot_name: bot_name.to_string(),
            bot_dir_path: PathBuf::from("/nonexistent"),
            bot_token_status: BotTokenStatus::Missing,
        }
    }

    /// Return bot names in recording order.
    fn names(results: &LaunchEntries) -> Vec<&str> {
        results
            .iter()
            .map(|(bot_dir_entry, _)| bot_dir_entry.bot_name.as_str())
            .collect()
    }

    /// Complete after every bot records, then consume results in recording order.
    #[test]
    fn a_ledger_is_done_only_after_every_bot_is_recorded() {
        let ledger = StartLedger::new(&[bot("duck"), bot("goose")]);

        ledger.record(bot("duck"), Ok(()));
        assert!(!ledger.is_done(), "goose has not recorded yet");

        ledger.record(bot("goose"), Err(StartIssue::AlreadyRunning));
        assert!(ledger.is_done());

        let results = ledger.wait_for_results(Duration::ZERO);
        assert_eq!(names(&results), ["duck", "goose"]);

        assert!(
            ledger.wait_for_results(Duration::ZERO).is_empty(),
            "results must be empty after consumption"
        );
    }

    /// Ledgers remain isolated and receive only their registered bots' results.
    #[test]
    fn two_ledgers_keep_their_own_results() {
        let startall = StartLedger::new(&[bot("duck"), bot("goose")]);
        let start = StartLedger::new(&[bot("crane")]);

        start.record(bot("crane"), Ok(()));
        startall.record(bot("goose"), Ok(()));
        assert!(!startall.is_done(), "duck has not recorded yet");
        startall.record(bot("duck"), Err(StartIssue::AlreadyRunning));

        assert_eq!(names(&start.wait_for_results(Duration::ZERO)), ["crane"]);
        assert_eq!(
            names(&startall.wait_for_results(Duration::ZERO)),
            ["goose", "duck"]
        );
    }

    /// Cancellations are neither failures nor already-running results and are counted separately.
    #[test]
    fn recorded_cancellations_are_counted_separately() {
        let ledger = StartLedger::new(&[bot("duck")]);

        ledger.record_cancelled(&bot("duck"));

        assert!(
            ledger.is_done(),
            "cancellation must complete the ledger so waiters do not block"
        );
        let results = ledger.wait_for_results(Duration::ZERO);
        assert_eq!(results[0].1, Err(StartIssue::Cancelled));
    }

    /// After a timeout, missing entries become failures so waiters do not block forever.
    #[test]
    fn waiting_gives_up_after_the_timeout_and_records_the_rest() {
        crate::runtime::config::load_test_config();
        let ledger = StartLedger::new(&[bot("duck"), bot("goose")]);
        ledger.record(bot("duck"), Ok(()));

        let results = ledger.wait_for_results(Duration::from_millis(20));

        assert!(ledger.is_done(), "the ledger must finish after a timeout");
        assert_eq!(
            names(&results),
            ["duck", "goose"],
            "the missing bot must still have a result"
        );
        assert_eq!(
            results[1].1,
            Err(StartIssue::Failure(crate::text!(
                "start_result_timeout",
                "goose",
                crate::runtime::format_seconds(Duration::from_millis(20))
            )))
        );
        ledger.record(bot("goose"), Ok(()));
        assert!(
            ledger.wait_for_results(Duration::ZERO).is_empty(),
            "late results must not be settled twice"
        );
    }
}

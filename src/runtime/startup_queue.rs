//! Batches queued bot startups and verifies results through a ledger; restarts the starter on exit.

mod launch;
mod ledger;
mod starter;

pub(crate) use launch::create_logs_and_launch_bot_session;
use ledger::StartLedger;

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::runtime::bot_dirs::BotDirEntry;
use crate::runtime::bot_status::BotStatus;
use crate::runtime::config;

static STARTUP_QUEUE: OnceLock<StartupQueue> = OnceLock::new();

type LaunchEntries = Vec<(BotDirEntry, Result<(), StartIssue>)>;
pub(crate) type VerifiedStarts = Vec<(String, Result<BotStatus, StartIssue>)>;

pub(crate) fn start_result_line(name: &str, status: BotStatus) -> String {
    if status.joined {
        crate::text!("start_join_confirmed", name)
    } else {
        crate::text!("start_not_joined", name)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum StartIssue {
    AlreadyRunning,
    Cancelled,
    Failure(String),
}

/// Process-wide shared startup queue.
pub struct StartupQueue {
    /// `[startup_queue] max_batch_size`: maximum bots per batch.
    max_batch_size: usize,
    /// `[startup_queue] bot_login_interval`: interval within a batch.
    bot_login_interval: Duration,
    /// `[startup_queue] batch_login_interval`: interval between batches.
    batch_login_interval: Duration,
    /// `[startup_queue] max_pending_requests`: queue capacity.
    max_pending_requests: usize,
    /// `timing.check_grace`: session liveness grace period after startup.
    check_grace: Duration,
    /// Timeout margin multiplier for a full queue.
    result_timeout_factor: u64,
    /// Pending bots, processed in first-in-first-out order.
    waiting_bots: Mutex<VecDeque<QueuedBot>>,
    /// Last batch dequeue time, used as the starting point for the inter-batch interval.
    last_batch_dequeued_at: Mutex<Instant>,
    /// Wakes the starter thread when the queue changes.
    added: Condvar,
    /// Startup stop request; cleared when consumed so it cannot affect later batches.
    stop_requested: AtomicBool,
    /// Starter-thread creation result; later calls return an error if creation failed.
    starter: OnceLock<Result<(), String>>,
}

/// Queued item and ledger; [`Drop`] records cancellation if no result was recorded.
#[derive(Debug)]
pub(super) struct QueuedBot {
    bot_dir_entry: BotDirEntry,
    ledger: Arc<StartLedger>,
    /// Whether a result was recorded; [`Drop`] records cancellation otherwise.
    written: bool,
}

impl QueuedBot {
    pub(super) fn new(bot_dir_entry: BotDirEntry, ledger: Arc<StartLedger>) -> Self {
        Self {
            bot_dir_entry,
            ledger,
            written: false,
        }
    }

    pub(super) fn bot(&self) -> &BotDirEntry {
        &self.bot_dir_entry
    }

    /// Records a startup result and prevents duplicate accounting by [`Drop`].
    pub(super) fn record(&mut self, outcome: Result<(), StartIssue>) {
        self.ledger.record(self.bot_dir_entry.clone(), outcome);
        self.written = true;
    }
}

impl Drop for QueuedBot {
    fn drop(&mut self) {
        if !self.written {
            self.ledger.record_cancelled(&self.bot_dir_entry);
        }
    }
}

impl StartupQueue {
    /// Gets the process-wide queue and starts its worker on first use.
    pub fn get_or_init() -> Result<&'static Self, String> {
        let queue = STARTUP_QUEUE.get_or_init(|| {
            let settings = config::ManagerConfig::get_or_init();
            let queue = &settings.startup_queue;

            Self {
                max_batch_size: queue.max_batch_size,
                bot_login_interval: Duration::from_millis(queue.bot_login_interval_ms),
                batch_login_interval: Duration::from_millis(queue.batch_login_interval_ms),
                max_pending_requests: queue.max_pending_requests,
                check_grace: Duration::from_millis(settings.timing.check_grace_ms),
                result_timeout_factor: settings.constants.startup_result_timeout_factor,
                // Measure the first inter-batch delay from queue initialization.
                waiting_bots: Mutex::new(VecDeque::new()),
                last_batch_dequeued_at: Mutex::new(Instant::now()),
                added: Condvar::new(),
                stop_requested: AtomicBool::new(false),
                starter: OnceLock::new(),
            }
        });

        queue
            .starter
            .get_or_init(|| {
                thread::Builder::new()
                    .name("bot-starter".to_string())
                    .spawn(|| starter::run_starter_forever(queue))
                    .map(|_worker: JoinHandle<()>| ())
                    .map_err(|error| error.to_string())
            })
            .clone()?;

        Ok(queue)
    }
    /// Enqueues bots from a ledger, recording failures when startup or capacity is unavailable.
    fn add_bots_to_queue(&self, ledger: &Arc<StartLedger>) {
        let entries: Vec<QueuedBot> = ledger
            .bots()
            .iter()
            .map(|bot_dir_entry| QueuedBot::new(bot_dir_entry.clone(), Arc::clone(ledger)))
            .collect();

        if let Err(rejected) = self.add_waiting_bots(entries) {
            for mut queued_bot in rejected {
                let failure_line = crate::text!(
                    "start_launch_failed",
                    queued_bot.bot().bot_name,
                    crate::text!("start_queue_full_reason")
                );
                queued_bot.record(Err(StartIssue::Failure(failure_line)));
            }
        }
    }

    /// Creates a ledger, enqueues requests, waits, and verifies results; callers report them.
    pub(crate) fn start_bots(&self, bots: &[BotDirEntry]) -> VerifiedStarts {
        let ledger = StartLedger::new(bots);
        self.add_bots_to_queue(&ledger);
        let launches = ledger.wait_for_results(self.result_timeout());
        starter::verify_start_results(launches, self.check_grace())
    }

    // Queue inspection and cancellation

    /// Current queue length, used to estimate wait time.
    pub(crate) fn pending_bot_count(&self) -> usize {
        self.waiting_bots_mut().len()
    }

    /// Checks whether a bot is in the startup queue.
    pub(crate) fn bot_in_queue(&self, bot: &BotDirEntry) -> bool {
        self.waiting_bots_mut()
            .iter()
            .any(|queued_bot| queued_bot.bot().bot_name == bot.bot_name)
    }

    /// Checks queue membership for each bot while preserving input order.
    pub(crate) fn bots_in_queue(&self, bots: &[BotDirEntry]) -> Vec<(BotDirEntry, bool)> {
        let waiting_bots = self.waiting_bots_mut();

        bots.iter()
            .map(|bot| {
                let in_queue = waiting_bots
                    .iter()
                    .any(|queued_bot| queued_bot.bot().bot_name == bot.bot_name);

                (bot.clone(), in_queue)
            })
            .collect()
    }

    /// Removes bots from the queue and reports each removal; departed items return `false`.
    pub(crate) fn remove_bots_from_queue(&self, bots: &[BotDirEntry]) -> Vec<(BotDirEntry, bool)> {
        let mut waiting_bots = self.waiting_bots_mut();

        bots.iter()
            .map(|bot| {
                let position = waiting_bots
                    .iter()
                    .position(|queued_bot| queued_bot.bot().bot_name == bot.bot_name);
                let removed =
                    position.is_some_and(|position| waiting_bots.remove(position).is_some());

                (bot.clone(), removed)
            })
            .collect()
    }

    /// Clears the pending startup queue.
    pub(crate) fn remove_all_bots_from_queue(&self) {
        self.waiting_bots_mut().clear();
    }

    /// Requests starter shutdown while holding the queue lock to avoid a lost wakeup.
    pub(crate) fn request_stop(&self) {
        let _waiting_bots = self.waiting_bots_mut();
        self.stop_requested.store(true, Ordering::SeqCst);
        self.added.notify_all();
    }

    /// Takes and clears the stop request.
    pub(super) fn take_stop_request(&self) -> bool {
        self.stop_requested.swap(false, Ordering::SeqCst)
    }

    /// Checks for a pending stop request.
    pub(super) fn has_stop_request(&self) -> bool {
        self.stop_requested.load(Ordering::SeqCst)
    }

    // Values reported to the command layer

    /// Maximum bots started per batch.
    pub(crate) fn max_batch_size(&self) -> usize {
        self.max_batch_size
    }

    /// Login interval between adjacent bots within a batch.
    pub(crate) fn bot_login_interval(&self) -> Duration {
        self.bot_login_interval
    }

    /// Calculates the result timeout from a full queue's worst-case duration and margin.
    pub(crate) fn result_timeout(&self) -> Duration {
        self.slowest_start_duration(self.max_pending_requests)
            .saturating_mul(u32::try_from(self.result_timeout_factor).unwrap_or(u32::MAX))
    }

    /// Worst-case startup duration for `bot_count` queued bots, used for estimates and timeouts.
    ///
    /// `⌈bot_count / max_batch_size⌉ × max(batch_login_interval, (max_batch_size - 1) × bot_login_interval)
    ///  + check_grace`
    pub(crate) fn slowest_start_duration(&self, bot_count: usize) -> Duration {
        let batch_count = bot_count.div_ceil(self.max_batch_size);
        let stagger = u32::try_from(self.max_batch_size.saturating_sub(1)).unwrap_or(u32::MAX);
        let slowest_batch = self
            .batch_login_interval
            .max(self.bot_login_interval.saturating_mul(stagger));
        slowest_batch
            .saturating_mul(u32::try_from(batch_count).unwrap_or(u32::MAX))
            .saturating_add(self.check_grace)
    }

    pub(super) fn add_waiting_bots(&self, entries: Vec<QueuedBot>) -> Result<(), Vec<QueuedBot>> {
        let rejected = {
            let mut waiting = self.waiting_bots_mut();
            let free_slots = self.max_pending_requests.saturating_sub(waiting.len());
            let mut accepted = entries;
            let rejected = accepted.split_off(free_slots.min(accepted.len()));
            waiting.extend(accepted);
            (!rejected.is_empty()).then_some(rejected)
        };
        self.added.notify_all();
        rejected.map_or(Ok(()), Err)
    }

    pub(super) fn wait_until_work(&self) {
        let mut waiting = self.waiting_bots_mut();
        while waiting.is_empty() && !self.has_stop_request() {
            waiting = self
                .added
                .wait(waiting)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
    }

    pub(super) fn pop_bots_from_head(&self, bot_count: usize) -> Vec<QueuedBot> {
        let popped: Vec<QueuedBot> = {
            let mut waiting = self.waiting_bots_mut();
            let take_count = bot_count.min(waiting.len());
            waiting.drain(..take_count).collect()
        };
        if !popped.is_empty() {
            *self.last_batch_dequeued_at_mut() = Instant::now();
        }
        popped
    }

    pub(super) fn last_batch_dequeued_at(&self) -> Instant {
        *self.last_batch_dequeued_at_mut()
    }

    pub(super) fn waiting_bots_mut(&self) -> MutexGuard<'_, VecDeque<QueuedBot>> {
        self.waiting_bots
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn last_batch_dequeued_at_mut(&self) -> MutexGuard<'_, Instant> {
        self.last_batch_dequeued_at
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Inter-batch interval reported by `/startall`.
    pub(crate) fn batch_login_interval(&self) -> Duration {
        self.batch_login_interval
    }

    /// Test constructor with explicit values and the same runtime state as [`Self::get_or_init`].
    #[cfg(test)]
    pub(super) fn new_for_test(
        max_batch_size: usize,
        bot_login_interval: Duration,
        batch_login_interval: Duration,
        check_grace: Duration,
        max_pending_requests: usize,
    ) -> Self {
        Self {
            max_batch_size,
            bot_login_interval,
            batch_login_interval,
            max_pending_requests,
            check_grace,
            result_timeout_factor: 2,
            waiting_bots: Mutex::new(VecDeque::new()),
            last_batch_dequeued_at: Mutex::new(Instant::now()),
            added: Condvar::new(),
            stop_requested: AtomicBool::new(false),
            starter: OnceLock::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::thread;

    /// Reported queue pacing must match the configured batch size and intervals.
    #[test]
    fn the_queue_reports_the_configured_values() {
        let queue = StartupQueue::new_for_test(
            4,
            Duration::from_secs(15),
            Duration::from_secs(45),
            Duration::from_millis(300),
            32,
        );

        assert_eq!(queue.max_batch_size(), 4);
        assert_eq!(queue.bot_login_interval(), Duration::from_secs(15));
        assert_eq!(queue.batch_login_interval(), Duration::from_secs(45));
    }

    /// The result timeout is twice the slowest full-queue start and is not configured separately.
    #[test]
    fn the_result_timeout_covers_a_full_queue_with_margin() {
        // 11 batches; each takes at most 40s plus the 300ms check grace.
        let queue = StartupQueue::new_for_test(
            3,
            Duration::from_secs(20),
            Duration::from_secs(20),
            Duration::from_millis(300),
            32,
        );
        let slowest_start_ms = 11 * 40_000 + 300;
        assert_eq!(
            queue.result_timeout(),
            Duration::from_millis(slowest_start_ms * 2)
        );

        // With one bot per batch, only the inter-batch wait and check grace apply.
        let single_bot_batch = StartupQueue::new_for_test(
            1,
            Duration::from_secs(20),
            Duration::from_secs(20),
            Duration::from_millis(300),
            3,
        );
        assert_eq!(
            single_bot_batch.result_timeout(),
            Duration::from_millis((3 * 20_000 + 300) * 2)
        );
    }

    /// Build a test entry without loading configuration.
    fn bot(bot_name: &str) -> BotDirEntry {
        BotDirEntry {
            owner_id: 1,
            bot_name: bot_name.to_string(),
            bot_dir_path: PathBuf::from("/nonexistent"),
            bot_token_status: crate::runtime::bot_dirs::BotTokenStatus::Missing,
        }
    }

    fn queued(bot_name: &str) -> QueuedBot {
        let bot = bot(bot_name);
        QueuedBot::new(bot.clone(), StartLedger::new(std::slice::from_ref(&bot)))
    }

    fn set_waiting_bots(queue: &StartupQueue, names: &[&str]) {
        *queue.waiting_bots_mut() = names.iter().map(|name| queued(name)).collect();
    }

    fn waiting_names(queue: &StartupQueue) -> Vec<String> {
        queue
            .waiting_bots_mut()
            .iter()
            .map(|entry| entry.bot().bot_name.clone())
            .collect()
    }

    #[test]
    fn queue_full_uses_localized_failure_reason() {
        crate::runtime::config::load_test_config();
        let queue = StartupQueue::new_for_test(
            1,
            Duration::from_millis(1000),
            Duration::from_millis(1000),
            Duration::from_millis(100),
            1,
        );
        let ledger = StartLedger::new(&[bot("duck"), bot("goose")]);
        queue.add_bots_to_queue(&ledger);
        let mut entries = queue.pop_bots_from_head(1);
        entries[0].record(Ok(()));
        let results = ledger.wait_for_results(Duration::ZERO);
        assert_eq!(results[0].0.bot_name, "goose");
        assert_eq!(
            results[0].1,
            Err(StartIssue::Failure(crate::text!(
                "start_launch_failed",
                "goose",
                crate::text!("start_queue_full_reason")
            )))
        );
        assert_eq!(results[1].1, Ok(()));
    }

    /// Complete the ledger when entries drop, preserving recorded results and cancelling the rest.
    #[test]
    fn dropping_an_entry_fills_the_ledger_exactly_once() {
        let recorded_ledger = StartLedger::new(&[bot("duck")]);
        let mut recorded_entry = QueuedBot::new(bot("duck"), Arc::clone(&recorded_ledger));
        recorded_entry.record(Ok(()));
        drop(recorded_entry);

        assert!(
            recorded_ledger.is_done(),
            "ledger must finish after recording"
        );
        let recorded_results = recorded_ledger.wait_for_results(Duration::ZERO);
        assert_eq!(recorded_results.len(), 1);
        assert_eq!(
            recorded_results[0].1,
            Ok(()),
            "recorded results must not be replaced with cancellation"
        );

        let dropped_ledger = StartLedger::new(&[bot("goose")]);
        drop(QueuedBot::new(bot("goose"), Arc::clone(&dropped_ledger)));

        assert!(
            dropped_ledger.is_done(),
            "dropping an entry must also complete the ledger"
        );
        assert_eq!(
            dropped_ledger.wait_for_results(Duration::ZERO)[0].1,
            Err(StartIssue::Cancelled)
        );
    }

    #[test]
    fn queue_capacity_rejects_only_overflow() {
        let queue = StartupQueue::new_for_test(
            1,
            Duration::from_millis(1),
            Duration::from_millis(1),
            Duration::from_millis(1),
            2,
        );
        set_waiting_bots(&queue, &["duck"]);
        let rejected = queue
            .add_waiting_bots(vec![queued("goose"), queued("crane")])
            .unwrap_err();
        assert_eq!(waiting_names(&queue), ["duck", "goose"]);
        assert_eq!(
            rejected
                .iter()
                .map(|entry| entry.bot().bot_name.as_str())
                .collect::<Vec<_>>(),
            ["crane"]
        );
    }

    #[test]
    fn popping_preserves_fifo_order_and_timestamp_rules() {
        let queue = StartupQueue::new_for_test(
            3,
            Duration::from_millis(1),
            Duration::from_millis(1),
            Duration::from_millis(1),
            8,
        );
        let loaded_at = queue.last_batch_dequeued_at();
        assert!(queue.pop_bots_from_head(2).is_empty());
        assert_eq!(queue.last_batch_dequeued_at(), loaded_at);

        set_waiting_bots(&queue, &["duck", "goose", "crane"]);
        let popped = queue.pop_bots_from_head(2);
        assert_eq!(
            popped
                .iter()
                .map(|entry| entry.bot().bot_name.as_str())
                .collect::<Vec<_>>(),
            ["duck", "goose"]
        );
        assert_eq!(waiting_names(&queue), ["crane"]);
        assert!(queue.last_batch_dequeued_at() >= loaded_at);
    }

    #[test]
    fn queue_queries_and_removals_preserve_input_order() {
        let queue = StartupQueue::new_for_test(
            3,
            Duration::from_millis(1),
            Duration::from_millis(1),
            Duration::from_millis(1),
            8,
        );
        set_waiting_bots(&queue, &["duck", "goose"]);
        let answers = queue.bots_in_queue(&[bot("duck"), bot("crane"), bot("goose")]);
        assert_eq!(
            answers
                .into_iter()
                .map(|(_, queued)| queued)
                .collect::<Vec<_>>(),
            [true, false, true]
        );
        let removed = queue.remove_bots_from_queue(&[bot("duck"), bot("crane")]);
        assert_eq!(
            removed
                .into_iter()
                .map(|(_, removed)| removed)
                .collect::<Vec<_>>(),
            [true, false]
        );
        assert_eq!(waiting_names(&queue), ["goose"]);
        queue.remove_all_bots_from_queue();
        assert!(waiting_names(&queue).is_empty());
    }

    #[test]
    fn stop_request_wakes_waiter_once() {
        let queue = Arc::new(StartupQueue::new_for_test(
            1,
            Duration::from_millis(1),
            Duration::from_millis(1),
            Duration::from_millis(1),
            1,
        ));
        let waiting = Arc::clone(&queue);
        let waiter = thread::spawn(move || {
            waiting.wait_until_work();
            waiting.take_stop_request()
        });
        queue.request_stop();
        assert!(waiter.join().unwrap());
        assert!(!queue.take_stop_request());
    }
}

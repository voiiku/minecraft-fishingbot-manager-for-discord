//! Starts queued bots in batches and records results; `/bot login` reuses startup without queuing.

use std::panic::{self, AssertUnwindSafe};
use std::thread;
use std::time::{Duration, Instant};

use crate::runtime::bot_dirs::BotDirEntry;
use crate::runtime::config;
use crate::runtime::screen::{is_bot_screen_running, session_name};

use super::launch::create_logs_and_launch_bot_session;
use super::{LaunchEntries, VerifiedStarts};
use super::{QueuedBot, StartIssue, StartupQueue};
use crate::runtime::bot_status::query_bot_statuses;
use crate::runtime::screen::screen_session_snapshot;

/// Persistent starter-thread entry point; catches panics and restarts after backoff.
pub(super) fn run_starter_forever(queue: &'static StartupQueue) -> ! {
    loop {
        if let Err(panic) = panic::catch_unwind(AssertUnwindSafe(|| queue.run_starter())) {
            let reason = panic_reason(&panic);
            log::error!("{}", crate::text!("starter_restarting", reason));
            thread::sleep(
                config::ManagerConfig::get_or_init()
                    .constants
                    .starter_restart_backoff,
            );
        }
    }
}

/// Extracts a reason from a panic payload.
fn panic_reason(panic: &Box<dyn std::any::Any + Send>) -> String {
    if let Some(message) = panic.downcast_ref::<&str>() {
        return (*message).to_string();
    }
    if let Some(message) = panic.downcast_ref::<String>() {
        return message.clone();
    }

    "unknown panic payload".to_string()
}

impl StartupQueue {
    /// Waits for the queue and intervals, starts bots, and records results for caller verification.
    pub(super) fn run_starter(&self) {
        loop {
            self.wait_until_work();

            // Consume the stop request so it cannot affect later batches.
            if self.take_stop_request() {
                continue;
            }

            thread::sleep(remaining_batch_wait(
                self.batch_login_interval,
                self.last_batch_dequeued_at(),
                Instant::now(),
            ));

            // A stop request may arrive during the inter-batch delay.
            if self.take_stop_request() {
                continue;
            }

            let bots = self.pop_bots_from_head(self.max_batch_size());
            if bots.is_empty() {
                continue;
            }

            self.start_single_batch(bots);
        }
    }

    /// Session liveness grace period for startup requests.
    pub(super) fn check_grace(&self) -> Duration {
        self.check_grace
    }

    /// Starts bots at the within-batch interval and records each result in its ledger.
    fn start_single_batch(&self, mut entries: Vec<QueuedBot>) {
        for index in 0..entries.len() {
            // `Drop` records cancellation for remaining items when they are released.
            if self.take_stop_request() {
                return;
            }

            // Record a panic as a result so the caller does not wait indefinitely.
            let outcome = {
                let bot_dir_entry = entries[index].bot();
                panic::catch_unwind(AssertUnwindSafe(|| Self::launch_one_bot(bot_dir_entry)))
                    .unwrap_or_else(|panic| {
                        let reason = panic_reason(&panic);
                        log::error!(
                            "{}",
                            crate::text!("start_launch_panicked", bot_dir_entry.bot_name, reason)
                        );
                        Err(StartIssue::Failure(crate::text!(
                            "start_launch_failed_with_start_internal_error_reason",
                            bot_dir_entry.bot_name
                        )))
                    })
            };
            entries[index].record(outcome);

            let is_last_bot = index + 1 == entries.len();
            if !is_last_bot {
                thread::sleep(self.bot_login_interval);
            }
        }
    }

    /// Checks the session and starts a bot; callers perform prerequisite credential validation.
    fn launch_one_bot(bot_dir_entry: &BotDirEntry) -> Result<(), StartIssue> {
        let bot_name = &bot_dir_entry.bot_name;
        let bot_dir_path = &bot_dir_entry.bot_dir_path;

        match is_bot_screen_running(bot_name) {
            Ok(true) => return Err(StartIssue::AlreadyRunning),
            Ok(false) => {}
            Err(error) => {
                return Err(StartIssue::Failure(crate::text!(
                    "start_launch_failed",
                    bot_name,
                    error
                )));
            }
        }

        create_logs_and_launch_bot_session(bot_name, bot_dir_path)
            .map(|_| ())
            .map_err(StartIssue::Failure)
    }
}

/// Calculates the remaining delay since the last batch was dequeued.
fn remaining_batch_wait(
    interval: Duration,
    last_batch_dequeued_at: Instant,
    now: Instant,
) -> Duration {
    interval.saturating_sub(now.saturating_duration_since(last_batch_dequeued_at))
}

pub(super) fn verify_start_results(
    mut launches: LaunchEntries,
    check_grace: Duration,
) -> VerifiedStarts {
    for delay in [Duration::ZERO, check_grace] {
        let pending: Vec<_> = launches
            .iter_mut()
            .filter(|(_, result)| result.is_ok())
            .collect();
        if pending.is_empty() {
            break;
        }
        if !delay.is_zero() {
            thread::sleep(delay);
        }
        verify_live_sessions(pending);
    }

    let bots_to_query = launches
        .iter()
        .filter_map(|(bot, launch)| launch.is_ok().then_some(bot))
        .collect::<Vec<_>>();
    let mut statuses = query_bot_statuses(&bots_to_query, None).into_iter();
    launches
        .into_iter()
        .map(|(bot, launch)| {
            let result = launch.and_then(|()| {
                statuses
                    .next()
                    .expect("every launched bot must have a status query result")
                    .and_then(|status| {
                        status.ok_or_else(|| {
                            crate::text!("bot_line_with_bot_status_unavailable", bot.bot_name)
                        })
                    })
                    .map_err(verification_failure)
            });
            log_verified_start(&bot.bot_name, &result);
            (bot.bot_name, result)
        })
        .collect()
}

fn log_verified_start(
    bot_name: &str,
    result: &Result<crate::runtime::bot_status::BotStatus, StartIssue>,
) {
    match result {
        Ok(status) => log::info!("{}", super::start_result_line(bot_name, *status)),
        Err(StartIssue::Failure(error)) => log::warn!("{error}"),
        Err(StartIssue::AlreadyRunning | StartIssue::Cancelled) => {}
    }
}

fn verify_live_sessions(pending: Vec<&mut (BotDirEntry, Result<(), StartIssue>)>) {
    let snapshot = screen_session_snapshot();
    for (bot, result) in pending {
        let name = &bot.bot_name;
        match &snapshot {
            Err(error) => {
                *result = Err(verification_failure(crate::text!("bot_line", name, error)));
            }
            Ok(sessions) => {
                let alive = session_name(name)
                    .ok()
                    .and_then(|key| sessions.get(&key))
                    .is_some_and(|session| !session.is_dead);
                if !alive {
                    *result = Err(verification_failure(crate::text!("start_failed", name)));
                }
            }
        }
    }
}

fn verification_failure(reason: String) -> StartIssue {
    StartIssue::Failure(reason)
}

#[cfg(test)]
mod tests {

    use super::*;

    /// Create a test queue with 3 bots per batch and 20s/30s/300ms timings.
    fn queue() -> StartupQueue {
        StartupQueue::new_for_test(
            3,
            Duration::from_secs(20),
            Duration::from_secs(30),
            Duration::from_millis(300),
            32,
        )
    }

    /// The check grace reflects a full batch and is independent of this call's size.
    #[test]
    fn verify_wait_covers_a_full_batch() {
        assert_eq!(queue().check_grace(), Duration::from_millis(300));
    }

    #[test]
    fn verified_start_log_lines_use_the_report_result() {
        crate::runtime::config::load_test_config();
        let joined = crate::runtime::bot_status::BotStatus {
            joined: true,
            paused: false,
            no_rod_available: false,
            has_bobber: false,
            last_fish: 0,
        };

        assert_eq!(
            super::super::start_result_line("duck", joined),
            crate::text!("start_join_confirmed", "duck")
        );
        assert_eq!(
            super::super::start_result_line(
                "goose",
                crate::runtime::bot_status::BotStatus {
                    joined: false,
                    ..joined
                }
            ),
            crate::text!("start_not_joined", "goose")
        );
    }

    /// Batch waiting starts at the previous dequeue and skips elapsed intervals.
    #[test]
    fn the_wait_between_batches_counts_from_the_last_pop() {
        let interval = Duration::from_secs(20);
        let now = Instant::now();

        assert_eq!(
            remaining_batch_wait(interval, now - Duration::from_secs(60), now),
            Duration::ZERO,
            "must not wait after the interval has elapsed"
        );
        assert_eq!(
            remaining_batch_wait(interval, now - Duration::from_secs(3), now),
            Duration::from_secs(17),
            "must wait only for the remaining interval"
        );
        assert_eq!(
            remaining_batch_wait(interval, now - Duration::from_secs(20), now),
            Duration::ZERO,
            "wait must be zero when the interval ends exactly now"
        );
    }
}

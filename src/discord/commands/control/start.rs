//! Starts bots through the shared `/start` and `/startall` batch entry point.

use super::super::permissions::require_admin;
use super::PreparedControl;
use super::resolve_named_bots;
#[cfg(test)]
use crate::runtime::bot_status::BotStatus;
use crate::runtime::config::ManagerConfig;
use crate::runtime::{
    bot_dirs::{BotDirEntry, BotTokenStatus, all_bot_dir_entries},
    concurrency::screen_operation_concurrency,
    screen::split_bot_entries_by_is_running,
    startup_queue::{StartIssue, StartupQueue, VerifiedStarts, start_result_line},
};
use crate::text::report::Report;
use std::num::NonZeroUsize;
use std::time::Duration;

/// Starts specified bots; `None` targets all bots for admins.
pub fn start_bots(names: Option<&[&str]>, caller_id: u64) -> Result<String, String> {
    plan_start_bots(names, caller_id)?.execute()
}

pub(crate) fn plan_start_bots(
    names: Option<&[&str]>,
    caller_id: u64,
) -> Result<PreparedControl, String> {
    let entries = match names {
        Some(names) => resolve_named_bots(names, caller_id)?,
        None => {
            require_admin(caller_id)?;
            all_bot_dir_entries()?
        }
    };
    let candidates = classify_start_candidates(entries)?;
    let notice = match names {
        Some([name]) => {
            let command_tag = format!("/start {name}");
            crate::text!("command_start_queued_notice", command_tag)
        }
        _ => start_all_notice(candidates.to_start.len())?,
    };
    Ok(PreparedControl::new(notice, move || execute(candidates)))
}

fn execute(candidates: StartCandidates) -> Result<String, String> {
    let StartCandidates {
        mut to_start,
        already_running,
        mut missing_token,
    } = candidates;

    let estimated_count = to_start.len();
    to_start.retain(|bot| {
        bot.bot_dir_path.is_dir() && BotTokenStatus::from_dir(&bot.bot_dir_path).is_ready()
    });
    missing_token += estimated_count - to_start.len();

    let mut already_running = already_running;
    if !to_start.is_empty() {
        let (running, not_running) = split_bot_entries_by_is_running(&to_start)?;
        already_running += running.len();
        to_start = not_running;
    }

    let token_ready_bot_count = to_start.len() + already_running;
    if token_ready_bot_count == 0 {
        return Ok(if missing_token == 0 {
            crate::text!("startall_no_valid_accounts").to_string()
        } else {
            crate::text!("startall_no_valid_accounts_with_missing", missing_token)
        });
    }
    if to_start.is_empty() {
        return Ok(crate::text!("startall_all_running").to_string());
    }

    let queue = StartupQueue::get_or_init()?;
    let results = queue.start_bots(&to_start);
    let mut report = start_report(results, already_running, missing_token);
    report.basics.push(crate::text!(
        "command_start_queue_summary",
        queue.max_batch_size(),
        crate::runtime::format_seconds(queue.bot_login_interval()),
        crate::runtime::format_seconds(queue.batch_login_interval())
    ));
    Ok(report.render())
}

fn start_report(
    results: VerifiedStarts,
    mut already_running: usize,
    missing_token: usize,
) -> Report {
    let token_ready_bot_count = already_running + results.len();
    let mut report = Report::new(ManagerConfig::get_or_init().constants.max_reply_chars);
    report.set_title(crate::text!("start_title"));
    let mut cancelled = 0;
    for (name, result) in results {
        match result {
            Ok(status) => report.succeeded.push(start_result_line(&name, status)),
            Err(StartIssue::AlreadyRunning) => already_running += 1,
            Err(StartIssue::Cancelled) => cancelled += 1,
            Err(StartIssue::Failure(error)) => report.failed.push(error),
        }
    }
    report.set_counts(&[
        (crate::text!("count_valid_accounts"), token_ready_bot_count),
        (crate::text!("count_start_verified"), report.succeeded.len()),
        (crate::text!("count_skipped_running"), already_running),
        (crate::text!("count_skipped_missing_token"), missing_token),
        (crate::text!("count_start_cancelled"), cancelled),
        (crate::text!("count_start_failed"), report.failed.len()),
    ]);
    report
}

fn start_all_notice(bot_count: usize) -> Result<String, String> {
    let queue = StartupQueue::get_or_init()?;
    let queued_bot_count = queue.pending_bot_count();
    let estimated_minutes = estimate_start_minutes(
        queue.slowest_start_duration(queued_bot_count.saturating_add(bot_count)),
        bot_count,
        ManagerConfig::get_or_init().constants.status_timeout,
        screen_operation_concurrency(),
    );
    let timeout_minutes = ceil_minutes(queue.result_timeout());
    Ok(crate::text!(
        "command_startall_queued_notice",
        bot_count,
        queued_bot_count,
        estimated_minutes,
        timeout_minutes
    ))
}

fn estimate_start_minutes(
    queue_duration: Duration,
    bot_count: usize,
    status_timeout: Duration,
    concurrency: NonZeroUsize,
) -> u64 {
    let status_batches = bot_count.div_ceil(concurrency.get());
    let status_query_budget =
        status_timeout.saturating_mul(u32::try_from(status_batches).unwrap_or(u32::MAX));
    ceil_minutes(queue_duration.saturating_add(status_query_budget))
}

fn ceil_minutes(duration: Duration) -> u64 {
    let seconds = duration.as_secs();
    (seconds / 60 + u64::from(!seconds.is_multiple_of(60) || duration.subsec_nanos() != 0)).max(1)
}

struct StartCandidates {
    to_start: Vec<BotDirEntry>,
    already_running: usize,
    missing_token: usize,
}

fn classify_start_candidates(entries: Vec<BotDirEntry>) -> Result<StartCandidates, String> {
    let total = entries.len();
    let mut ready: Vec<BotDirEntry> = entries
        .into_iter()
        .filter(|bot| bot.bot_dir_path.is_dir())
        .collect();
    ready.retain(|bot| BotTokenStatus::from_dir(&bot.bot_dir_path).is_ready());
    let missing_token = total - ready.len();
    let (running, to_start) = split_bot_entries_by_is_running(&ready)?;
    Ok(StartCandidates {
        to_start,
        already_running: running.len(),
        missing_token,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batch_summary_counts_each_outcome_once_and_preserves_order() {
        crate::runtime::config::load_test_config();
        let status = BotStatus {
            joined: true,
            paused: false,
            no_rod_available: false,
            has_bobber: false,
            last_fish: 0,
        };
        let report = start_report(
            vec![
                ("goose".into(), Ok(status)),
                (
                    "duck".into(),
                    Ok(BotStatus {
                        joined: false,
                        ..status
                    }),
                ),
                ("raven".into(), Err(StartIssue::AlreadyRunning)),
                ("owl".into(), Err(StartIssue::Cancelled)),
                ("swan".into(), Err(StartIssue::Failure("test error".into()))),
            ],
            2,
            1,
        );
        assert_eq!(
            report.succeeded,
            [
                crate::text!("start_join_confirmed", "goose"),
                crate::text!("start_not_joined", "duck")
            ]
        );
        assert_eq!(report.failed, ["test error"]);
        assert_eq!(
            report.basics,
            [
                crate::text!("count_valid_accounts_with_count_line", 7),
                crate::text!("count_start_verified_with_count_line", 2),
                crate::text!("count_skipped_running_with_count_line", 3),
                crate::text!("count_skipped_missing_token_with_count_line", 1),
                crate::text!("count_start_cancelled_with_count_line", 1),
                crate::text!("count_start_failed_with_count_line", 1),
            ]
        );
    }

    #[test]
    fn minute_estimate_rounds_up_fractional_seconds() {
        assert_eq!(ceil_minutes(Duration::ZERO), 1);
        assert_eq!(ceil_minutes(Duration::from_secs(60)), 1);
        assert_eq!(ceil_minutes(Duration::from_millis(60_001)), 2);
        assert_eq!(ceil_minutes(Duration::from_secs(120)), 2);
        assert_eq!(ceil_minutes(Duration::from_nanos(1)), 1);
        assert_eq!(ceil_minutes(Duration::MAX), u64::MAX / 60 + 1);
    }

    #[test]
    fn start_estimate_accounts_for_parallel_status_queries() {
        let serial = NonZeroUsize::new(1).unwrap();
        let parallel = NonZeroUsize::new(2).unwrap();
        assert_eq!(
            estimate_start_minutes(Duration::from_secs(59), 0, Duration::from_secs(2), parallel),
            1
        );
        assert_eq!(
            estimate_start_minutes(Duration::from_secs(59), 1, Duration::from_secs(2), parallel),
            2
        );
        assert_eq!(
            estimate_start_minutes(Duration::from_secs(54), 5, Duration::from_secs(2), parallel),
            1
        );
        assert_eq!(
            estimate_start_minutes(Duration::from_secs(55), 5, Duration::from_secs(2), parallel),
            2
        );
        assert_eq!(
            estimate_start_minutes(Duration::from_secs(54), 5, Duration::from_secs(2), serial),
            2
        );
        assert_eq!(
            estimate_start_minutes(
                Duration::ZERO,
                2,
                Duration::from_secs(60),
                NonZeroUsize::new(3).unwrap()
            ),
            1
        );
        assert_eq!(
            estimate_start_minutes(Duration::MAX, usize::MAX, Duration::MAX, serial),
            ceil_minutes(Duration::MAX)
        );
    }
}

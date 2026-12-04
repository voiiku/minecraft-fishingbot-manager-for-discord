//! Restarts bots through the shared `/restart` and `/restartall` batch entry point.

use super::super::permissions::require_admin;
use super::PreparedControl;
use super::resolve_named_bots;
use crate::runtime::config::ManagerConfig;
use crate::runtime::{
    bot_dirs::{BotDirEntry, all_bot_dir_entries},
    bot_status::BotStatus,
    screen::split_bot_entries_by_is_running,
    shutdown::stop_bot_sessions,
    startup_queue::{StartIssue, StartupQueue, start_result_line},
};
use crate::text::report::Report;

#[derive(Debug, Default)]
struct RestartOutcome {
    verified: Vec<(String, BotStatus)>,
    cancelled: Vec<String>,
    failures: Vec<String>,
}

/// Restarts specified bots; `None` targets all running bots for admins.
pub fn restart_bots(names: Option<&[&str]>, caller_id: u64) -> Result<String, String> {
    plan_restart_bots(names, caller_id)?.execute()
}

pub(crate) fn plan_restart_bots(
    names: Option<&[&str]>,
    caller_id: u64,
) -> Result<PreparedControl, String> {
    let entries = match names {
        Some(names) => Some(resolve_named_bots(names, caller_id)?),
        None => {
            require_admin(caller_id)?;
            None
        }
    };
    let notice = match names {
        Some([name]) => {
            let command_tag = format!("/restart {name}");
            crate::text!("command_start_queued_notice", command_tag)
        }
        _ => crate::text!("command_start_queued_notice", "/restartall"),
    };
    Ok(PreparedControl::new(notice, move || execute(entries)))
}

fn execute(entries: Option<Vec<BotDirEntry>>) -> Result<String, String> {
    let (entries, named) = match entries {
        Some(entries) => (entries, true),
        None => (all_bot_dir_entries()?, false),
    };

    let (running_entries, stopped_entries) = split_bot_entries_by_is_running(&entries)?;
    let mut report = Report::new(ManagerConfig::get_or_init().constants.max_reply_chars);
    report.set_title(crate::text!("restart_title"));

    if running_entries.is_empty() {
        if !named {
            return Ok(crate::text!("restartall_nothing_running").to_string());
        }
    } else {
        let outcome = restart_bot_sessions(&running_entries)?;
        report.succeeded = outcome
            .verified
            .into_iter()
            .map(|(name, status)| start_result_line(&name, status))
            .collect();
        report.skipped = outcome
            .cancelled
            .into_iter()
            .map(|name| crate::text!("start_cancelled", name))
            .collect();
        report.failed.extend(outcome.failures);
    }

    if named {
        for bot in stopped_entries {
            if !bot.bot_dir_path.is_dir() {
                report
                    .failed
                    .push(crate::text!("bot_dir_not_found", bot.bot_name));
            } else if !bot.bot_token_status.is_ready() {
                report
                    .failed
                    .push(crate::text!("restart_skipped_missing_token", bot.bot_name));
            } else if StartupQueue::get_or_init()?.bot_in_queue(&bot) {
                report
                    .failed
                    .push(crate::text!("bot_start_already_queued", bot.bot_name));
            } else {
                report
                    .failed
                    .push(crate::text!("restart_not_running", bot.bot_name));
            }
        }
    }

    if running_entries.is_empty() && report.failed.is_empty() {
        return Ok(crate::text!("restartall_nothing_running").to_string());
    }

    let running_count = running_entries.len();
    report.set_counts(&[
        (crate::text!("count_running_accounts"), running_count),
        (
            crate::text!("count_restart_verified"),
            report.succeeded.len(),
        ),
        (crate::text!("count_restart_failed"), report.failed.len()),
    ]);
    Ok(report.render())
}

fn restart_bot_sessions(bots_to_restart: &[BotDirEntry]) -> Result<RestartOutcome, String> {
    let mut outcome = RestartOutcome::default();
    let mut restartable = Vec::new();
    for bot in bots_to_restart {
        if bot.bot_token_status.is_ready() {
            restartable.push(bot.clone());
        } else {
            outcome
                .failures
                .push(crate::text!("restart_skipped_missing_token", bot.bot_name));
        }
    }
    if restartable.is_empty() {
        return Ok(outcome);
    }

    let (running, _) = split_bot_entries_by_is_running(&restartable)?;
    let stop_outcome = stop_bot_sessions(&running)?;
    restartable.retain(|bot| !stop_outcome.still_running_bot_names.contains(&bot.bot_name));
    outcome.failures.extend(
        stop_outcome
            .still_running_bot_names
            .iter()
            .map(|name| crate::text!("restart_skipped_session_alive", name)),
    );
    outcome.failures.extend(stop_outcome.failure_lines);

    for (name, result) in StartupQueue::get_or_init()?.start_bots(&restartable) {
        match result {
            Ok(status) => outcome.verified.push((name, status)),
            Err(StartIssue::AlreadyRunning) => outcome
                .failures
                .push(crate::text!("startall_skipped_running", name)),
            Err(StartIssue::Cancelled) => outcome.cancelled.push(name),
            Err(StartIssue::Failure(error)) => outcome.failures.push(error),
        }
    }
    Ok(outcome)
}

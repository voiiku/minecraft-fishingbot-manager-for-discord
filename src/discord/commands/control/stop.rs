//! Stops bots through the shared `/stop` and `/stopall` batch entry point.

use super::super::permissions::require_admin;
use super::PreparedControl;
use super::resolve_named_bots;
use crate::runtime::config::ManagerConfig;
use crate::runtime::{
    bot_dirs::{BotDirEntry, all_bot_dir_entries},
    screen::split_bot_entries_by_is_running,
    shutdown::{stop_all_bot_sessions, stop_bot_sessions, stop_report},
    startup_queue::StartupQueue,
};

/// Stops specified bots; `None` targets all bots for admins.
pub fn stop_bots(names: Option<&[&str]>, caller_id: u64) -> Result<String, String> {
    plan_stop_bots(names, caller_id)?.execute()
}

pub(crate) fn plan_stop_bots(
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
            let command_tag = format!("/stop {name}");
            crate::text!("command_started_notice", command_tag)
        }
        _ => crate::text!("command_started_notice", "/stopall"),
    };
    Ok(PreparedControl::new(notice, move || execute(entries)))
}

fn execute(entries: Option<Vec<BotDirEntry>>) -> Result<String, String> {
    let Some(entries) = entries else {
        super::super::livechat::close_all_livechats();
        let queued_bots: Vec<BotDirEntry> = StartupQueue::get_or_init()?
            .bots_in_queue(&all_bot_dir_entries()?)
            .into_iter()
            .filter_map(|(bot, in_queue)| in_queue.then_some(bot))
            .collect();
        let outcome = stop_all_bot_sessions()?;
        let mut report = stop_report(outcome);
        report.set_title(crate::text!("stop_title"));
        report.skipped.extend(
            queued_bots
                .iter()
                .map(|bot| crate::text!("bot_stop_cancelled_queue", bot.bot_name)),
        );
        return Ok(report.render());
    };

    for bot in &entries {
        super::super::livechat::close_livechat(&bot.bot_name);
    }

    let mut missing = Vec::new();
    let mut targets = Vec::new();
    for bot in entries {
        if bot.bot_dir_path.is_dir() {
            targets.push(bot);
        } else {
            missing.push(crate::text!("bot_dir_not_found", bot.bot_name));
        }
    }

    let queue = StartupQueue::get_or_init()?;
    let queue_states = queue.remove_bots_from_queue(&targets);
    let mut cancelled = Vec::new();
    let mut running_targets = Vec::new();
    for (bot, removed) in queue_states {
        if removed {
            cancelled.push(crate::text!("bot_stop_cancelled_queue", bot.bot_name));
        } else {
            running_targets.push(bot);
        }
    }

    let mut report = if running_targets.is_empty() {
        crate::text::report::Report::new(ManagerConfig::get_or_init().constants.max_reply_chars)
    } else {
        let (running, not_running) = split_bot_entries_by_is_running(&running_targets)?;
        let outcome = stop_bot_sessions(&running)?;
        let mut report = stop_report(outcome);
        for bot in not_running {
            report
                .failed
                .push(crate::text!("bot_no_screen_session", bot.bot_name));
        }
        report
    };
    report.failed.extend(missing);
    report.set_title(crate::text!("stop_title"));
    report.skipped.extend(cancelled);
    Ok(report.render())
}

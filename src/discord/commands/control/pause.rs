//! Pauses bots through the shared `/pause` and `/pauseall` batch entry point.

use super::super::permissions::require_admin;
use super::PreparedControl;
use super::resolve_named_bots;
use crate::runtime::config::ManagerConfig;
use crate::runtime::{
    bot_dirs::{BotDirEntry, token_ready_bot_dir_entries},
    bot_status::query_bot_status,
    screen::split_bot_entries_by_is_running,
};
use crate::text::report::Report;

/// Pauses specified bots; `None` targets all running bots for admins.
pub fn pause_bots(names: Option<&[&str]>, caller_id: u64) -> Result<String, String> {
    plan_pause_bots(names, caller_id)?.execute()
}

pub(crate) fn plan_pause_bots(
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
            let command_tag = format!("/pause {name}");
            crate::text!("command_started_notice", command_tag)
        }
        _ => crate::text!("command_started_notice", "/pauseall"),
    };
    Ok(PreparedControl::new(notice, move || execute(entries)))
}

fn execute(entries: Option<Vec<BotDirEntry>>) -> Result<String, String> {
    execute_paused(entries, true)
}

pub(crate) fn execute_paused(
    entries: Option<Vec<BotDirEntry>>,
    paused: bool,
) -> Result<String, String> {
    let entries = match entries {
        Some(entries) => {
            let (running, not_running) = split_bot_entries_by_is_running(&entries)?;
            let mut report = Report::new(ManagerConfig::get_or_init().constants.max_reply_chars);
            report.set_title(if paused {
                crate::text!("pause_title")
            } else {
                crate::text!("unpause_title")
            });
            for bot in not_running {
                report.failed.push(if paused {
                    crate::text!("bot_pause_query_unavailable", bot.bot_name, "/pause")
                } else {
                    crate::text!("bot_pause_query_unavailable", bot.bot_name, "/unpause")
                });
            }
            for bot in &running {
                match set_fishing_pause(bot, paused) {
                    Ok(message) => report.succeeded.push(message),
                    Err(message) => report.failed.push(message),
                }
            }
            report.set_counts(&[
                (crate::text!("count_running_accounts"), running.len()),
                (
                    crate::text!("count_processed_successfully"),
                    report.succeeded.len(),
                ),
                (crate::text!("count_processing_failed"), report.failed.len()),
            ]);
            return Ok(report.render());
        }
        None => split_bot_entries_by_is_running(&token_ready_bot_dir_entries()?)?.0,
    };

    let mut report = Report::new(ManagerConfig::get_or_init().constants.max_reply_chars);
    report.set_title(if paused {
        crate::text!("pause_title")
    } else {
        crate::text!("unpause_title")
    });
    for bot in &entries {
        match set_fishing_pause(bot, paused) {
            Ok(message) => report.succeeded.push(message),
            Err(message) => report.failed.push(message),
        }
    }
    report.set_counts(&[
        (crate::text!("count_running_accounts"), entries.len()),
        (
            crate::text!("count_processed_successfully"),
            report.succeeded.len(),
        ),
        (crate::text!("count_processing_failed"), report.failed.len()),
    ]);
    Ok(report.render())
}

fn set_fishing_pause(bot: &BotDirEntry, paused: bool) -> Result<String, String> {
    let command = if paused { "/pause" } else { "/unpause" };
    let name = &bot.bot_name;
    let Some(status) = query_bot_status(bot, Some(command))? else {
        return Err(crate::text!("bot_pause_query_unavailable", name, command));
    };
    match (paused, status.paused) {
        (true, true) => Ok(crate::text!("bot_pause_confirmed", name)),
        (false, false) => Ok(crate::text!("bot_unpause_confirmed", name)),
        (_, paused) => {
            let current = if paused {
                crate::text!("bot_pause_paused")
            } else {
                crate::text!("bot_pause_unpaused")
            };
            let mismatch = crate::text!("bot_pause_status_mismatch", command, current);
            Err(crate::text!("bot_line", name, mismatch))
        }
    }
}

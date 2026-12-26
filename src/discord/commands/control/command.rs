//! Sends commands to bots through the shared `/command` and `/commandall` batch entry point.

use super::super::permissions::require_admin;
use super::PreparedControl;
use super::resolve_named_bots;
use crate::runtime::config::ManagerConfig;
use crate::runtime::{
    bot_dirs::{BotDirEntry, token_ready_bot_dir_entries},
    concurrency::{map_bounded, screen_operation_concurrency},
    screen::send_command_to_single_bot,
    screen::split_bot_entries_by_is_running,
};
use crate::text::report::Report;

fn clean_bot_command(raw: &[&str]) -> Option<String> {
    let command = raw.join(" ");
    (!command.is_empty()).then_some(command)
}

/// Sends a command to the specified bots; `None` targets all running bots for admins.
pub fn send_bots_command(
    names: Option<&[&str]>,
    raw_bot_command_args: &[&str],
    caller_id: u64,
) -> Result<String, String> {
    plan_send_bots_command(names, raw_bot_command_args, caller_id)?.execute()
}

pub(crate) fn plan_send_bots_command(
    names: Option<&[&str]>,
    raw_bot_command_args: &[&str],
    caller_id: u64,
) -> Result<PreparedControl, String> {
    let entries = match names {
        Some(names) => Some(resolve_named_bots(names, caller_id)?),
        None => {
            require_admin(caller_id)?;
            None
        }
    };
    let command = clean_bot_command(raw_bot_command_args);
    let notice = match names {
        Some([name]) => {
            let command_tag = format!("/command {name}");
            crate::text!("command_started_notice", command_tag)
        }
        _ => {
            let command_tag = format!("/commandall {}", raw_bot_command_args.join(" "));
            crate::text!("command_started_notice", command_tag)
        }
    };
    Ok(PreparedControl::new(notice, move || {
        execute(entries, command)
    }))
}

fn execute(entries: Option<Vec<BotDirEntry>>, command: Option<String>) -> Result<String, String> {
    let bot_command = command.ok_or_else(|| crate::text!("bot_command_empty").to_string())?;

    let mut report = Report::new(ManagerConfig::get_or_init().constants.max_reply_chars);
    report.set_title(crate::text!("command_title"));

    let bot_names = match entries {
        Some(entries) => {
            let (running, not_running) = split_bot_entries_by_is_running(&entries)?;
            for bot in not_running {
                report
                    .failed
                    .push(crate::text!("bot_command_not_running", bot.bot_name));
            }
            running
                .into_iter()
                .map(|bot| bot.bot_name)
                .collect::<Vec<_>>()
        }
        None => split_bot_entries_by_is_running(&token_ready_bot_dir_entries()?)?
            .0
            .into_iter()
            .map(|entry| entry.bot_name)
            .collect(),
    };

    let running_bot_count = bot_names.len();
    let mut succeeded_bot_count = 0usize;
    let results = map_bounded(&bot_names, screen_operation_concurrency(), |bot_name| {
        send_command_to_single_bot(bot_name, &bot_command)
    });
    for result in results {
        match result {
            Ok(_) => succeeded_bot_count += 1,
            Err(message) => report.failed.push(message),
        }
    }

    report.set_counts(&[
        (crate::text!("count_running_accounts"), running_bot_count),
        (crate::text!("count_sent_ok"), succeeded_bot_count),
        (crate::text!("count_send_failed"), report.failed.len()),
    ]);
    report
        .basics
        .insert(1, crate::text!("commandall_sending", bot_command));
    Ok(report.render())
}

#[cfg(test)]
mod tests {
    use super::clean_bot_command;

    #[test]
    fn bot_command_joins_fragments_without_changing_content() {
        assert_eq!(
            clean_bot_command(&["/home", "fishing"]),
            Some("/home fishing".to_string())
        );
        assert_eq!(
            clean_bot_command(&["/msg  two  spaces"]),
            Some("/msg  two  spaces".to_string())
        );
        assert!(clean_bot_command(&[]).is_none());
    }
}

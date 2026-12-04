use super::{format_uptime, process_elapsed_seconds};
use crate::runtime::{
    anti_afk::is_anti_afk_running,
    bot_dirs::{BotDirEntry, token_ready_bot_dir_entries},
    bot_status::query_bot_status,
    screen::{ScreenSession, screen_session_snapshot, session_name},
    startup_queue::StartupQueue,
};
use crate::{runtime::config, text::report::Report};

fn status_row(bot: &BotDirEntry, session: &ScreenSession) -> String {
    let separator = config::ManagerConfig::get_or_init()
        .constants
        .status_column_separator;
    let missing = |reason, field| [reason, field, field, field, field].join(separator);
    let fields = if session.is_dead {
        missing(
            crate::text!("bot_status_stopped"),
            crate::text!("bot_status_field_unavailable"),
        )
    } else {
        match query_bot_status(bot, None) {
            Ok(Some(status)) => {
                let joined = if status.joined {
                    crate::text!("bot_status_joined")
                } else {
                    crate::text!("bot_status_not_joined")
                };
                let paused = if status.paused {
                    crate::text!("bot_pause_paused")
                } else {
                    crate::text!("bot_pause_unpaused")
                };
                [
                    joined.to_string(),
                    paused.to_string(),
                    status.no_rod_available.to_string(),
                    status.has_bobber.to_string(),
                    status.last_fish.to_string(),
                ]
                .join(separator)
            }
            Ok(None) => missing(
                crate::text!("bot_status_unavailable"),
                crate::text!("bot_status_field_unavailable"),
            ),
            Err(reason) => missing(&reason, crate::text!("bot_status_field_unknown")),
        }
    };
    let uptime = format_uptime(process_elapsed_seconds(session.pid).unwrap_or(0));
    [bot.bot_name.as_str(), &fields, &uptime].join(separator)
}

/// Summarizes bot status (`/show status`).
pub fn show_status() -> Result<String, String> {
    let active_sessions = screen_session_snapshot()?;
    let token_ready_bot_entries = token_ready_bot_dir_entries()?;
    let status_rows: Vec<String> = token_ready_bot_entries
        .iter()
        .filter_map(|entry| {
            let session = active_sessions.get(&session_name(&entry.bot_name).ok()?)?;
            Some(status_row(entry, session))
        })
        .collect();
    let queued_bot_names: Vec<String> = StartupQueue::get_or_init()?
        .bots_in_queue(&token_ready_bot_entries)
        .into_iter()
        .filter_map(|(bot_dir_entry, in_queue)| in_queue.then_some(bot_dir_entry.bot_name))
        .collect();

    let mut report = Report::new(
        crate::runtime::config::ManagerConfig::get_or_init()
            .constants
            .max_reply_chars,
    );
    report.set_title(crate::text!("status_title"));
    report.basics.push(
        if is_anti_afk_running()? {
            crate::text!("anti_afk_status_running")
        } else {
            crate::text!("anti_afk_status_stopped")
        }
        .to_string(),
    );

    if status_rows.is_empty() && queued_bot_names.is_empty() {
        report
            .basics
            .push(crate::text!("status_no_running_bots").to_string());
        return Ok(report.render());
    }

    if !status_rows.is_empty() {
        report
            .basics
            .push(crate::text!("common_total_count", status_rows.len()));
        report.basics.push(
            [
                crate::text!("status_column_bot_name"),
                crate::text!("status_column_joined"),
                crate::text!("status_column_pause"),
                crate::text!("status_column_no_rod"),
                crate::text!("status_column_bobber"),
                crate::text!("status_column_last_fish"),
                crate::text!("status_column_uptime"),
            ]
            .join(
                config::ManagerConfig::get_or_init()
                    .constants
                    .status_column_separator,
            ),
        );
        report.basics.extend(status_rows);
    }

    report.queued.extend(queued_bot_names);

    Ok(report.render())
}

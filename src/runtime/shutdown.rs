//! Manager shutdown, bot stopping, and verification.

use crate::runtime::bot_dirs::{BotDirEntry, all_bot_dir_entries};
use crate::runtime::concurrency::{map_bounded, screen_operation_concurrency};
use crate::runtime::config::ManagerConfig;
use crate::runtime::screen::{
    force_quit_session, screen_session_snapshot, send_stop_signal_to_session, session_name,
    split_bot_entries_by_is_running,
};
use crate::runtime::startup_queue::StartupQueue;
use crate::text::report::Report;
use std::{thread, time::Duration};

#[derive(Debug, Default)]
pub(crate) struct StopOutcome {
    pub(crate) stopped_bot_names: Vec<String>,
    pub(crate) still_running_bot_names: Vec<String>,
    pub(crate) failure_lines: Vec<String>,
}

/// Reports a permanent error and exits with code 1; bot identity is unavailable before config loads.
pub fn shutdown_permanently(reason: &str) -> ! {
    report_permanent_error(reason);
    if ManagerConfig::is_loaded() {
        match shutdown_all_bots() {
            Ok(report) if log::log_enabled!(log::Level::Info) => log::info!("{report}"),
            Ok(report) => eprintln!("{report}"),
            Err(error) => report_permanent_error(&error),
        }
    }
    std::process::exit(1);
}

fn report_permanent_error(reason: &str) {
    if log::log_enabled!(log::Level::Error) {
        log::error!("{reason}");
    } else {
        eprintln!("{reason}");
    }
}

/// Stops bots and builds a shutdown report without notifying Discord or exiting the process.
pub fn shutdown_report() -> String {
    let report = match stop_all_bot_sessions() {
        Ok(outcome) => {
            let mut report = shutdown_stop_report(outcome);
            report.set_title(crate::text!("shutdown_signal_report_title"));
            report.render()
        }
        Err(message) => {
            log::warn!("{message}");
            message
        }
    };
    log::info!("{report}");
    report
}

pub fn shutdown_all_bots() -> Result<String, String> {
    let mut report = shutdown_stop_report(stop_all_bot_sessions()?);
    report.set_title(crate::text!("shutdown_report_title"));
    Ok(report.render())
}

fn shutdown_stop_report(outcome: StopOutcome) -> Report {
    let mut report = Report::new(ManagerConfig::get_or_init().constants.max_reply_chars);
    report.failed.extend(
        outcome
            .still_running_bot_names
            .iter()
            .map(|name| still_running_log_line(name)),
    );
    report.failed.extend(outcome.failure_lines);
    if report.failed.is_empty() {
        report
            .basics
            .push(crate::text!("shutdown_all_bots_stopped").to_string());
    }
    report
}

pub(crate) fn stop_single_bot_session(bot: &BotDirEntry) -> Result<(), String> {
    let outcome = stop_bot_sessions(std::slice::from_ref(bot))?;
    let errors: Vec<_> = outcome
        .still_running_bot_names
        .iter()
        .map(|name| still_running_log_line(name))
        .chain(outcome.failure_lines)
        .collect();
    if errors.is_empty() {
        Ok(())
    } else {
        Err(errors.join(" / "))
    }
}

pub(crate) fn stop_report(outcome: StopOutcome) -> Report {
    let mut report = Report::new(ManagerConfig::get_or_init().constants.max_reply_chars);
    report.set_counts(&[
        (
            crate::text!("count_stopped"),
            outcome.stopped_bot_names.len(),
        ),
        (
            crate::text!("count_stop_failed"),
            outcome.still_running_bot_names.len() + outcome.failure_lines.len(),
        ),
    ]);
    report.succeeded = outcome
        .stopped_bot_names
        .iter()
        .map(|name| stopped_log_line(name))
        .collect();
    report.failed.extend(
        outcome
            .still_running_bot_names
            .iter()
            .map(|name| still_running_log_line(name)),
    );
    report.failed.extend(outcome.failure_lines);
    report
}

pub(crate) fn stop_all_bot_sessions() -> Result<StopOutcome, String> {
    let queue = StartupQueue::get_or_init()?;
    queue.request_stop();
    queue.remove_all_bots_from_queue();

    let all_entries = all_bot_dir_entries()?;
    let (running, _) = split_bot_entries_by_is_running(&all_entries)?;
    let mut outcome = stop_bot_sessions(&running)?;
    let late = stop_bot_sessions(&late_running_entries(&all_entries, &running)?)?;
    outcome.stopped_bot_names.extend(late.stopped_bot_names);
    outcome
        .still_running_bot_names
        .extend(late.still_running_bot_names);
    outcome.failure_lines.extend(late.failure_lines);
    Ok(outcome)
}

fn late_running_entries(
    all: &[BotDirEntry],
    handled: &[BotDirEntry],
) -> Result<Vec<BotDirEntry>, String> {
    let (running, _) = split_bot_entries_by_is_running(all)?;
    Ok(running
        .into_iter()
        .filter(|bot| !handled.iter().any(|done| done.bot_name == bot.bot_name))
        .collect())
}

pub(crate) fn stop_bot_sessions(entries: &[BotDirEntry]) -> Result<StopOutcome, String> {
    let mut outcome = StopOutcome::default();
    if entries.is_empty() {
        return Ok(outcome);
    }
    let mut targets = Vec::with_capacity(entries.len());
    for bot in entries {
        let name = bot.bot_name.as_str();
        match session_name(name) {
            Ok(session) => targets.push((name, session)),
            Err(message) => outcome
                .failure_lines
                .push(crate::text!("bot_line", name, message)),
        }
    }

    let signal_results = map_bounded(&targets, screen_operation_concurrency(), |(_, session)| {
        send_stop_signal_to_session(session)
    });
    for result in signal_results {
        if let Err(message) = result {
            outcome.failure_lines.push(message);
        }
    }
    thread::sleep(Duration::from_millis(
        ManagerConfig::get_or_init().timing.stop_grace_ms,
    ));

    let alive = screen_session_snapshot()?;
    let alive_targets = targets
        .iter()
        .filter(|(_, session)| alive.contains_key(session))
        .collect::<Vec<_>>();
    let quit_results = map_bounded(
        &alive_targets,
        screen_operation_concurrency(),
        |(_, session)| force_quit_session(session),
    );
    for result in quit_results {
        if let Err(message) = result {
            outcome.failure_lines.push(message);
        }
    }
    thread::sleep(Duration::from_millis(
        ManagerConfig::get_or_init().timing.stop_settle_ms,
    ));

    let final_sessions = screen_session_snapshot().map_err(|message| {
        log::warn!("{message}");
        message
    })?;
    for (name, session) in &targets {
        if final_sessions.contains_key(session) {
            outcome.still_running_bot_names.push((*name).to_string());
            log::warn!("{}", still_running_log_line(name));
        } else {
            outcome.stopped_bot_names.push((*name).to_string());
            log::info!("{}", stopped_log_line(name));
        }
    }
    for failure in &outcome.failure_lines {
        log::warn!("{failure}");
    }
    Ok(outcome)
}

fn stopped_log_line(name: &str) -> String {
    crate::text!("stop_succeeded_line", name)
}

fn still_running_log_line(name: &str) -> String {
    crate::text!("stop_still_running", name)
}

#[cfg(test)]
mod tests {
    use super::{still_running_log_line, stopped_log_line};

    #[test]
    fn lifecycle_log_lines_match_stop_report_lines() {
        crate::runtime::config::load_test_config();

        assert_eq!(
            stopped_log_line("duck"),
            crate::text!("stop_succeeded_line", "duck")
        );
        assert_eq!(
            still_running_log_line("goose"),
            crate::text!("stop_still_running", "goose")
        );
    }
}

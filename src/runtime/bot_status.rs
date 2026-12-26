//! Queries complete state through FishingBot's `/status`.

use crate::runtime::bot_dirs::BotDirEntry;
use crate::runtime::concurrency::{map_bounded, screen_operation_concurrency};
use crate::runtime::config;
use crate::runtime::log::{latest_log_path, read_last_lines_after};
use crate::runtime::screen::{
    is_bot_screen_running, send_command_to_single_bot_unlocked, with_bot_command_lock,
};
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::thread;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct BotStatus {
    pub(crate) paused: bool,
    pub(crate) joined: bool,
    pub(crate) no_rod_available: bool,
    pub(crate) has_bobber: bool,
    pub(crate) last_fish: i64,
}

impl BotStatus {
    fn parse(message: &str) -> Option<Self> {
        let mut fields = message
            .strip_prefix(crate::text!("jar_status_marker"))?
            .split_whitespace();
        let status = Self {
            paused: fields.next()?.strip_prefix("paused=")?.parse().ok()?,
            joined: fields.next()?.strip_prefix("joined=")?.parse().ok()?,
            no_rod_available: fields
                .next()?
                .strip_prefix("no_rod_available=")?
                .parse()
                .ok()?,
            has_bobber: fields.next()?.strip_prefix("has_bobber=")?.parse().ok()?,
            last_fish: fields.next()?.strip_prefix("last_fish=")?.parse().ok()?,
        };
        fields.next().is_none().then_some(status)
    }
}

/// Queries a set of bots concurrently, preserving the input order in the results.
pub(crate) fn query_bot_statuses(
    bots: &[&BotDirEntry],
    preceding_command: Option<&str>,
) -> Vec<Result<Option<BotStatus>, String>> {
    map_bounded(bots, screen_operation_concurrency(), |bot| {
        query_bot_status(bot, preceding_command)
    })
}

/// Optionally sends a state-changing command, then queries status.
pub(crate) fn query_bot_status(
    bot: &BotDirEntry,
    preceding_command: Option<&str>,
) -> Result<Option<BotStatus>, String> {
    let name = &bot.bot_name;
    with_bot_command_lock(name, || {
        if preceding_command.is_some()
            && !is_bot_screen_running(name)
                .map_err(|error| crate::text!("bot_line", name, error))?
        {
            return Err(crate::text!("bot_command_not_running", name));
        }

        let log_path = latest_log_path(&bot.bot_dir_path)
            .ok_or_else(|| crate::text!("bot_status_log_not_found", name))?;
        if let Some(command) = preceding_command {
            fs::metadata(&log_path)
                .map_err(|error| crate::text!("bot_status_unreadable_log", name, error))?;
            send_command_to_single_bot_unlocked(name, command)?;
        }

        query_bot_status_unlocked(name, &log_path).map_err(|error| match preceding_command {
            Some(command) => crate::text!("bot_status_query_after_command_failed", command, error),
            None => error,
        })
    })
}

fn query_bot_status_unlocked(bot_name: &str, log_path: &Path) -> Result<Option<BotStatus>, String> {
    let previous = fs::metadata(log_path)
        .map_err(|error| crate::text!("bot_status_unreadable_log", bot_name, error))?;
    send_command_to_single_bot_unlocked(bot_name, "/status")?;
    wait_for_bot_status(
        bot_name,
        log_path,
        &previous,
        config::ManagerConfig::get_or_init()
            .constants
            .status_timeout,
    )
}

fn jar_log_message(line: &str) -> Option<&str> {
    let (_, after_timestamp) = line.strip_prefix('[')?.split_once(']')?;
    let (level_suffix, message) = after_timestamp.strip_prefix(" [INFO")?.split_once(']')?;
    level_suffix.trim().is_empty().then_some(message.trim())
}

fn wait_for_bot_status(
    bot_name: &str,
    log_path: &Path,
    previous: &fs::Metadata,
    timeout: Duration,
) -> Result<Option<BotStatus>, String> {
    let constants = &config::ManagerConfig::get_or_init().constants;
    let started = Instant::now();
    let mut last_scan_len = previous.len();
    loop {
        let current = fs::metadata(log_path)
            .map_err(|error| crate::text!("bot_status_unreadable_log", bot_name, error))?;
        if current.dev() != previous.dev()
            || current.ino() != previous.ino()
            || current.len() < last_scan_len
        {
            return Err(crate::text!("bot_status_log_changed", bot_name));
        }

        if current.len() > last_scan_len {
            last_scan_len = current.len();
            let lines =
                read_last_lines_after(log_path, previous.len(), constants.status_scan_lines)
                    .map_err(|message| crate::text!("bot_line", bot_name, message))?;
            for message in lines.iter().rev().filter_map(|line| jar_log_message(line)) {
                if message == crate::text!("jar_status_unavailable") {
                    return Ok(None);
                }
                if let Some(status) = BotStatus::parse(message) {
                    return Ok(Some(status));
                }
            }
        }

        let remaining = timeout.saturating_sub(started.elapsed());
        if remaining.is_zero() {
            return Err(crate::text!("bot_status_query_timeout", bot_name));
        }
        thread::sleep(remaining.min(constants.status_poll_interval));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn parses_every_status_field() {
        config::load_test_config();
        let prefix = crate::text!("jar_status_marker");
        let message = format!(
            "{prefix}paused=true joined=false no_rod_available=true has_bobber=false last_fish=1793615750570"
        );
        assert_eq!(
            BotStatus::parse(&message),
            Some(BotStatus {
                paused: true,
                joined: false,
                no_rod_available: true,
                has_bobber: false,
                last_fish: 1793615750570,
            })
        );
        let negative_timestamp = message.replace("last_fish=1793615750570", "last_fish=-1");
        assert_eq!(BotStatus::parse(&negative_timestamp).unwrap().last_fish, -1);
        assert_eq!(
            BotStatus::parse(crate::text!("jar_status_unavailable")),
            None
        );
        for invalid in [
            message.replace("paused=true", "paused=maybe"),
            message.replace("joined=false", "joined=unknown"),
            message.replace("no_rod_available=true", "no_rod_available=1"),
            message.replace("has_bobber=false", "has_bobber=invalid"),
            message.replace("last_fish=1793615750570", "last_fish=oops"),
            message.replace("last_fish=1793615750570", "last_fish=9223372036854775808"),
            format!("{message} extra=true"),
        ] {
            assert_eq!(BotStatus::parse(&invalid), None, "{invalid}");
        }
        assert_eq!(
            jar_log_message("[2026] [INFO   ] [CHAT] Fishing status: unavailable"),
            Some("[CHAT] Fishing status: unavailable")
        );
        assert_eq!(jar_log_message("[2026] [WARN] [CHAT] [INFO   ] fake"), None);
    }

    #[test]
    fn distinguishes_unavailable_from_timeout_and_rejects_replaced_logs() {
        config::load_test_config();
        let dir = crate::test_support::temp_test_dir("status-reply");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("bot.log");
        let old = format!(
            "[2026] [INFO   ] {}\n",
            crate::text!(
                "jar_status",
                "paused=true joined=true no_rod_available=false has_bobber=false last_fish=0"
            )
        );
        fs::write(&path, &old).unwrap();
        let baseline = fs::metadata(&path).unwrap();
        assert_eq!(
            wait_for_bot_status("duck", &path, &baseline, Duration::ZERO).unwrap_err(),
            crate::text!("bot_status_query_timeout", "duck")
        );
        let unavailable = format!(
            "[2026] [INFO   ] {}\n",
            crate::text!("jar_status_unavailable")
        );
        fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap()
            .write_all(unavailable.as_bytes())
            .unwrap();
        assert_eq!(
            wait_for_bot_status("duck", &path, &baseline, Duration::ZERO).unwrap(),
            None
        );
        fs::write(&path, "").unwrap();
        assert!(wait_for_bot_status("duck", &path, &baseline, Duration::ZERO).is_err());
        fs::rename(&path, dir.join("old.log")).unwrap();
        fs::write(&path, old.repeat(2)).unwrap();
        assert!(wait_for_bot_status("duck", &path, &baseline, Duration::ZERO).is_err());
        fs::remove_file(&path).unwrap();
        let error = fs::metadata(&path).unwrap_err();
        assert_eq!(
            wait_for_bot_status("duck", &path, &baseline, Duration::ZERO).unwrap_err(),
            crate::text!("bot_status_unreadable_log", "duck", error)
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn waits_for_the_rest_of_a_partially_written_response() {
        config::load_test_config();
        let dir = crate::test_support::temp_test_dir("status-delayed");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("bot.log");
        fs::write(&path, "old log\n").unwrap();
        let baseline = fs::metadata(&path).unwrap();
        let mut writer = fs::OpenOptions::new().append(true).open(&path).unwrap();
        write!(
            writer,
            "[2026] [INFO   ] {}",
            crate::text!("jar_status", "paused=false joined=false ")
        )
        .unwrap();
        thread::scope(|scope| {
            scope.spawn(|| {
                thread::sleep(Duration::from_millis(20));
                writeln!(writer, "no_rod_available=true has_bobber=false last_fish=0").unwrap();
            });
            assert_eq!(
                wait_for_bot_status("duck", &path, &baseline, Duration::from_secs(1)).unwrap(),
                Some(BotStatus {
                    paused: false,
                    joined: false,
                    no_rod_available: true,
                    has_bobber: false,
                    last_fish: 0,
                })
            );
        });
        fs::remove_dir_all(&dir).unwrap();
    }
}

//! GNU screen operations, session snapshots, and bot-session filtering.

use crate::runtime::bot_dirs::BotDirEntry;
use crate::runtime::bot_dirs::ToCleanBotName;
use crate::runtime::config;
use crate::runtime::startup_queue::StartupQueue;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io;
use std::process::{Command, Output};
use std::sync::{Mutex, OnceLock};

static SCREEN_COMMAND_LOCKS: OnceLock<Box<[Mutex<()>]>> = OnceLock::new();

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ScreenSession {
    pub pid: u32,
    pub is_dead: bool,
}

pub(crate) fn parse_screen_list(output: &str) -> HashMap<String, ScreenSession> {
    let mut sessions = HashMap::new();
    for line in output.lines() {
        let mut parts = line.split_whitespace();
        let Some(session_part) = parts.next() else {
            continue;
        };
        let Some(dot_pos) = session_part.find('.') else {
            continue;
        };
        let Ok(pid) = session_part[..dot_pos].parse::<u32>() else {
            continue;
        };
        let is_dead = parts
            .next()
            .is_some_and(|state| state.trim_start_matches('(').starts_with("Dead"));
        sessions.insert(
            session_part[dot_pos + 1..].to_string(),
            ScreenSession { pid, is_dead },
        );
    }
    sessions
}

fn run_screen_command(args: &[&str], failure: impl Fn(&str) -> String) -> Result<(), String> {
    let status = Command::new("screen")
        .args(args)
        .status()
        .map_err(|error| failure(&error.to_string()))?;
    if status.success() {
        Ok(())
    } else {
        Err(failure(""))
    }
}

/// Validates a bot name and prefixes it to build a screen session name.
pub(crate) fn session_name(raw_bot_name: &str) -> Result<String, String> {
    let clean_bot_name = raw_bot_name
        .to_clean_bot_name()
        .map_err(crate::runtime::bot_dirs::bot_name_error)?;

    Ok(format!(
        "{}{clean_bot_name}",
        config::ManagerConfig::get_or_init().runtime.screen_prefix
    ))
}

/// Checks whether a screen session exists, including dead sessions; errors on query failure.
pub(crate) fn is_bot_screen_running(raw_bot_name: &str) -> Result<bool, String> {
    let target_session_name = session_name(raw_bot_name)?;
    Ok(screen_session_snapshot()?.contains_key(&target_session_name))
}

/// Sends an in-game command to a screen session; the caller validates it and newline submits it.
pub(crate) fn send_command_to_single_bot(bot_name: &str, bot_command: &str) -> Result<(), String> {
    with_bot_command_lock(bot_name, || {
        send_command_to_single_bot_unlocked(bot_name, bot_command)
    })
}

/// Prevents command injection and status queries for the same bot from overlapping.
pub(crate) fn with_bot_command_lock<T>(bot_name: &str, action: impl FnOnce() -> T) -> T {
    let count = config::ManagerConfig::get_or_init()
        .constants
        .screen_command_lock_count
        .get();
    let locks = SCREEN_COMMAND_LOCKS.get_or_init(|| (0..count).map(|_| Mutex::new(())).collect());
    let mut hasher = DefaultHasher::new();
    bot_name.hash(&mut hasher);
    let _guard = locks[hasher.finish() as usize % locks.len()]
        .lock()
        .expect("bot command lock was poisoned");
    action()
}

pub(crate) fn send_command_to_single_bot_unlocked(
    bot_name: &str,
    bot_command: &str,
) -> Result<(), String> {
    let target_session_name = session_name(bot_name)?;
    let payload = format!("{bot_command}\n");
    let status = Command::new("screen")
        .args(["-S", &target_session_name, "-X", "stuff", &payload])
        .status()
        .map_err(|error| crate::text!("send_command_failed_with_reason", bot_name, error))?;

    if !status.success() {
        return Err(crate::text!("send_command_failed_without_reason", bot_name));
    }

    Ok(())
}

pub(crate) fn split_bot_entries_by_is_running(
    bot_entries: &[BotDirEntry],
) -> Result<(Vec<BotDirEntry>, Vec<BotDirEntry>), String> {
    let entries_with_sessions = bot_entries
        .iter()
        .map(|bot| session_name(&bot.bot_name).map(|session| (bot, session)))
        .collect::<Result<Vec<_>, _>>()?;
    let active_sessions = screen_session_snapshot()?;
    let mut running = Vec::with_capacity(bot_entries.len());
    let mut not_running = Vec::new();
    for (bot, session) in entries_with_sessions {
        if active_sessions.contains_key(&session) {
            running.push(bot.clone());
        } else {
            not_running.push(bot.clone());
        }
    }

    Ok((running, not_running))
}

pub(crate) fn refusal_if_not_stopped(entry: &BotDirEntry) -> Result<(), String> {
    if is_bot_screen_running(&entry.bot_name)? {
        return Err(crate::text!("refusal_bot_running", entry.bot_name));
    }
    if StartupQueue::get_or_init()?.bot_in_queue(entry) {
        return Err(crate::text!("refusal_bot_queued", entry.bot_name));
    }
    Ok(())
}

/// Sends Ctrl+C to a session (`screen` interprets `^C` as a control character without a newline).
pub(crate) fn send_stop_signal_to_session(session_name: &str) -> Result<(), String> {
    run_screen_command(&["-X", "-S", session_name, "stuff", "^C"], |error| {
        crate::text!("stop_signal_failed", error)
    })
}

/// Force-stops a session with `screen -X quit`, without waiting or verification.
pub(crate) fn force_quit_session(session_name: &str) -> Result<(), String> {
    run_screen_command(&["-X", "-S", session_name, "quit"], |error| {
        crate::text!("force_quit_failed", error)
    })
}

/// Reads a session snapshot including dead sessions; returns an empty map when none exist.
pub(crate) fn screen_session_snapshot() -> Result<HashMap<String, ScreenSession>, String> {
    screen_snapshot_from_output(
        Command::new("screen")
            .arg("-list")
            .env("LC_ALL", "C")
            .output(),
    )
}

fn screen_snapshot_from_output(
    output: io::Result<Output>,
) -> Result<HashMap<String, ScreenSession>, String> {
    let output = output.map_err(|error| crate::text!("screen_list_failed", error))?;
    if output.status.code() == Some(1)
        && output.stderr.is_empty()
        && output.stdout.starts_with(b"No Sockets found in ")
    {
        return Ok(HashMap::new());
    }

    if !output.status.success() {
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        let reason = format!(
            "{}; stdout: {}; stderr: {}",
            output.status,
            stdout.trim(),
            stderr.trim()
        );
        return Err(crate::text!("screen_list_failed", reason));
    }

    let sessions = parse_screen_list(&String::from_utf8_lossy(&output.stdout));
    if sessions.is_empty() {
        let output = String::from_utf8_lossy(&output.stdout);
        return Err(crate::text!(
            "screen_list_failed",
            crate::text!("screen_unrecognized_output", output.trim())
        ));
    }
    Ok(sessions)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::bot_dirs::BotTokenStatus;
    use std::os::unix::process::ExitStatusExt;

    use std::path::PathBuf;

    #[test]
    fn command_locks_serialize_the_same_bot() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        config::load_test_config();
        let active = AtomicUsize::new(0);
        std::thread::scope(|scope| {
            for _ in 0..8 {
                scope.spawn(|| {
                    for _ in 0..20 {
                        with_bot_command_lock("duck", || {
                            assert_eq!(active.fetch_add(1, Ordering::SeqCst), 0);
                            std::thread::yield_now();
                            assert_eq!(active.fetch_sub(1, Ordering::SeqCst), 1);
                        });
                    }
                });
            }
        });
    }

    #[test]
    fn splitting_entries_propagates_invalid_session_names() {
        config::load_test_config();
        let entry = BotDirEntry {
            owner_id: 1,
            bot_name: "not valid".to_string(),
            bot_dir_path: PathBuf::new(),
            bot_token_status: BotTokenStatus::Ready,
        };
        let error = split_bot_entries_by_is_running(std::slice::from_ref(&entry)).unwrap_err();
        assert_eq!(
            error,
            crate::text!("bot_name_illegal_char", "not valid", ' ')
        );
    }

    fn output(code: i32, stdout: &str, stderr: &str) -> io::Result<Output> {
        Ok(Output {
            status: std::process::ExitStatus::from_raw(code << 8),
            stdout: stdout.as_bytes().to_vec(),
            stderr: stderr.as_bytes().to_vec(),
        })
    }

    #[test]
    fn snapshot_distinguishes_empty_sessions_from_failures() {
        crate::runtime::config::load_test_config();
        assert!(
            screen_snapshot_from_output(output(1, "No Sockets found in /tmp/screen.\n", ""))
                .expect("GNU screen reports no sessions")
                .is_empty()
        );
        let sessions = screen_snapshot_from_output(output(
            0,
            "There is a screen on:\n\t123.fb_duck\t(Detached)\n",
            "",
        ))
        .expect("valid screen output");
        assert!(sessions.contains_key("fb_duck"));

        for result in [
            Err(io::Error::new(io::ErrorKind::NotFound, "screen missing")),
            output(1, "", "permission denied"),
            output(1, "No Sockets found in /tmp/screen.\n", "failure"),
            output(2, "", "screen failed"),
            output(0, "", ""),
        ] {
            assert!(screen_snapshot_from_output(result).is_err());
        }
        let error = screen_snapshot_from_output(output(0, "unexpected text", "")).unwrap_err();
        assert_eq!(
            error,
            crate::text!(
                "screen_list_failed",
                crate::text!("screen_unrecognized_output", "unexpected text")
            )
        );
    }

    /// Representative `screen -list` output with a header, three sessions, and a summary.
    /// Session names follow the first dot, PIDs precede it, and `(Dead ???)` marks a zombie.
    #[test]
    fn screen_list_output_is_parsed() {
        let output = concat!(
            "There are screens on:\n",
            "\t12345.fb_duck\t(Detached)\n",
            "\t23456.fb_goose\t(Attached)\n",
            "\t34567.fb_crane\t(Dead ???)\n",
            "3 Sockets in /run/screen/S-fish.\n",
        );

        let sessions = parse_screen_list(output);

        assert_eq!(sessions.len(), 3);
        assert_eq!(
            sessions["fb_duck"],
            ScreenSession {
                pid: 12345,
                is_dead: false
            }
        );
        assert_eq!(
            sessions["fb_goose"],
            ScreenSession {
                pid: 23456,
                is_dead: false
            }
        );
        assert_eq!(
            sessions["fb_crane"],
            ScreenSession {
                pid: 34567,
                is_dead: true
            }
        );
    }

    /// Skip unrecognized header, summary, blank, undelimited, and truncated lines.
    /// A half-line without a status is treated as alive because older screen versions omit it.
    #[test]
    fn unrecognized_screen_list_lines_are_skipped() {
        let output = concat!(
            "There is a screen on:\n",
            "\n",
            "session without a separator\n",
            "\t67890.fb_duck\n",
            "1 Socket in /run/screen/S-fish.\n",
        );

        let sessions = parse_screen_list(output);

        assert_eq!(sessions.len(), 1);
        assert_eq!(
            sessions["fb_duck"],
            ScreenSession {
                pid: 67890,
                is_dead: false
            }
        );
    }
}

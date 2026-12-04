//! `/bot login`: waits for the JAR to emit a device code and writes login credentials.
//! The first phase returns the device code; the second waits for authorization.

use crate::discord::commands::permissions::permitted_bot_dir_entry;
use std::fs;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use crate::runtime::bot_dirs::{BotDirEntry, token_file_path};
use crate::runtime::config;
use crate::runtime::log::read_last_lines;
use crate::runtime::screen::is_bot_screen_running;
use crate::runtime::shutdown::stop_single_bot_session;
use crate::runtime::startup_queue::{StartupQueue, create_logs_and_launch_bot_session};

/// Prompt and wait handle returned by the first login phase.
#[derive(Debug)]
pub struct BotLoginPrompt {
    /// Login URL and device code.
    pub message: String,
    /// Bot directory entry.
    bot_dir_entry: BotDirEntry,
    /// Log file for this login.
    log_path: PathBuf,
    /// Backup path for the previous credentials.
    replaced_token_path: Option<PathBuf>,
}

/// Checks permissions, starts the login session, and waits for a device code.
pub fn begin_bot_login(name: &str, caller_id: u64) -> Result<BotLoginPrompt, String> {
    let bot_dir_entry = permitted_bot_dir_entry(name, caller_id)?;
    let bot_name = &bot_dir_entry.bot_name;

    if is_bot_screen_running(bot_name)? {
        let refusal = if bot_dir_entry.bot_token_status.is_ready() {
            crate::text!("refusal_bot_running", bot_name)
        } else {
            crate::text!("bot_login_already_running", bot_name)
        };

        return Err(refusal);
    }

    // A queued startup request may create a session with the same name.
    if StartupQueue::get_or_init()?.bot_in_queue(&bot_dir_entry) {
        return Err(crate::text!("bot_start_already_queued", bot_name));
    }

    let replaced_token_path =
        move_existing_token_aside(bot_name, &token_file_path(&bot_dir_entry.bot_dir_path))?;

    // Share session startup logic with `/start`, without requiring existing credentials.
    let log_path = match create_logs_and_launch_bot_session(bot_name, &bot_dir_entry.bot_dir_path) {
        Ok(log_path) => log_path,
        Err(message) => {
            // Restore the previous credentials if session startup fails.
            restore_replaced_token(replaced_token_path.as_ref());
            return Err(message);
        }
    };

    let prompt = match wait_for_device_code(&bot_dir_entry, &log_path) {
        Ok(prompt) => prompt,
        Err(error) => {
            if stop_login_session(&bot_dir_entry) {
                restore_replaced_token(replaced_token_path.as_ref());
            }
            return Err(error);
        }
    };
    let Some((verification_url, user_code)) = prompt else {
        // If no device code arrives, distinguish startup failure from a missing code.
        let bot_name = &bot_dir_entry.bot_name;
        let message = match is_bot_screen_running(bot_name) {
            Ok(true) => crate::text!("bot_login_prompt_missing", bot_name),
            Ok(false) => crate::text!("start_failed", bot_name),
            Err(error) => error,
        };
        if stop_login_session(&bot_dir_entry) {
            restore_replaced_token(replaced_token_path.as_ref());
        }
        return Err(message);
    };

    Ok(BotLoginPrompt {
        message: crate::text!(
            "bot_login_prompt",
            bot_dir_entry.bot_name,
            verification_url,
            user_code,
            config::ManagerConfig::get_or_init()
                .constants
                .login_authorization_timeout_minutes
        ),
        bot_dir_entry,
        log_path,
        replaced_token_path,
    })
}

/// Waits for credentials or login failure, keeping the session on success.
pub fn finish_bot_login(prompt: BotLoginPrompt) -> String {
    let bot_dir_entry = prompt.bot_dir_entry;
    let log_path = prompt.log_path;
    let replaced_token_path = prompt.replaced_token_path;
    let bot_name = bot_dir_entry.bot_name.clone();
    let token_path = token_file_path(&bot_dir_entry.bot_dir_path);

    let constants = &config::ManagerConfig::get_or_init().constants;
    let deadline = Instant::now()
        + Duration::from_secs(
            constants
                .login_authorization_timeout_minutes
                .saturating_mul(60),
        );

    while Instant::now() < deadline {
        if token_path.exists() {
            return finish_login(&bot_dir_entry, replaced_token_path.as_ref());
        }

        let log_tail = read_log_tail(&log_path);

        if log_tail
            .iter()
            .any(|line| line.contains(constants.login_auth_failure_marker))
        {
            // Stop the session and restore the previous credentials.
            log::warn!(
                "{}",
                crate::text!("bot_login_rejected_log_message", bot_name)
            );
            if stop_login_session(&bot_dir_entry) {
                restore_replaced_token(replaced_token_path.as_ref());
            }
            return crate::text!("bot_login_rejected", bot_name);
        }

        match is_bot_screen_running(&bot_name) {
            Ok(true) => {}
            Ok(false) => {
                restore_replaced_token(replaced_token_path.as_ref());
                return crate::text!("start_failed", bot_name);
            }
            Err(error) => {
                if stop_login_session(&bot_dir_entry) {
                    restore_replaced_token(replaced_token_path.as_ref());
                }
                return error;
            }
        }

        thread::sleep(constants.login_poll_interval);
    }

    // Check once more after the timeout to avoid missing newly completed authorization.
    if token_path.exists() {
        return finish_login(&bot_dir_entry, replaced_token_path.as_ref());
    }

    let stopped = stop_login_session(&bot_dir_entry);

    // Check once more after stopping the session.
    if token_path.exists() {
        return finish_login(&bot_dir_entry, replaced_token_path.as_ref());
    }

    if stopped {
        restore_replaced_token(replaced_token_path.as_ref());
    }
    crate::text!(
        "bot_login_timed_out",
        bot_name,
        constants.login_authorization_timeout_minutes
    )
}

/// Removes the previous backup and restricts permissions on new credentials.
fn finish_login(bot_dir_entry: &BotDirEntry, replaced_token_path: Option<&PathBuf>) -> String {
    let bot_name = &bot_dir_entry.bot_name;
    let token_path = token_file_path(&bot_dir_entry.bot_dir_path);

    // Remove the previous credentials backup.
    if let Some(replaced_token_path) = replaced_token_path {
        remove_replaced_token(replaced_token_path);
    }

    tighten_token_permissions(&token_path);

    crate::text!("bot_login_succeeded", bot_name)
}

/// Sets credential permissions to `0600`, logging a warning on failure.
fn tighten_token_permissions(token_path: &Path) {
    use std::os::unix::fs::PermissionsExt;

    if let Err(e) = fs::set_permissions(
        token_path,
        fs::Permissions::from_mode(
            config::ManagerConfig::get_or_init()
                .constants
                .private_file_mode,
        ),
    ) {
        log::warn!(
            "{}",
            crate::text!("bot_login_chmod_failed", token_path.display(), e)
        );
    }
}

/// Moves existing credentials to the backup path and cleans up stale backups.
fn move_existing_token_aside(bot_name: &str, token_path: &Path) -> Result<Option<PathBuf>, String> {
    let replaced_token_path = replaced_token_path(token_path);

    if replaced_token_path.exists() {
        if token_path.exists() {
            remove_replaced_token(&replaced_token_path);
        } else {
            restore_token_in_place(&replaced_token_path, token_path);
        }
    }

    if !token_path.exists() {
        return Ok(None);
    }

    fs::rename(token_path, &replaced_token_path)
        .map_err(|e| crate::text!("bot_token_write_failed", bot_name, e))?;

    Ok(Some(replaced_token_path))
}

/// Restores previous credentials after login failure or timeout.
fn restore_replaced_token(replaced_token_path: Option<&PathBuf>) {
    let Some(replaced_token_path) = replaced_token_path else {
        return;
    };

    let Some(token_path) = restored_token_path(replaced_token_path) else {
        return;
    };

    // Remove the previous backup if new credentials already exist.
    if token_path.exists() {
        remove_replaced_token(replaced_token_path);
        return;
    }

    restore_token_in_place(replaced_token_path, &token_path);
}

/// Removes the previous credentials backup, logging failures.
fn remove_replaced_token(replaced_token_path: &Path) {
    if let Err(e) = fs::remove_file(replaced_token_path) {
        log::warn!(
            "{}",
            crate::text!(
                "bot_login_old_token_remove_failed",
                replaced_token_path.display(),
                e
            )
        );
    }
}

/// Restores previous credentials, logging failures.
fn restore_token_in_place(replaced_token_path: &Path, token_path: &Path) {
    if let Err(e) = fs::rename(replaced_token_path, token_path) {
        log::warn!(
            "{}",
            crate::text!(
                "bot_login_old_token_restore_failed",
                replaced_token_path.display(),
                e
            )
        );
    }
}

/// Builds the previous-credentials backup path.
fn replaced_token_path(token_path: &Path) -> PathBuf {
    let mut file_name = token_path.file_name().unwrap_or_default().to_os_string();
    file_name.push(format!(
        ".{}",
        config::ManagerConfig::get_or_init()
            .constants
            .token_backup_suffix
    ));

    token_path.with_file_name(file_name)
}

/// Restores the credential path from a backup path.
fn restored_token_path(replaced_token_path: &Path) -> Option<PathBuf> {
    let file_name = replaced_token_path.file_name()?.to_str()?;
    let original_file_name = file_name.strip_suffix(&format!(
        ".{}",
        config::ManagerConfig::get_or_init()
            .constants
            .token_backup_suffix
    ))?;

    Some(replaced_token_path.with_file_name(original_file_name))
}

/// Stops the login session while allowing the JAR time to write credentials.
fn stop_login_session(bot_dir_entry: &BotDirEntry) -> bool {
    if let Err(reason) = stop_single_bot_session(bot_dir_entry) {
        log::warn!(
            "{}",
            crate::text!("bot_login_stop_failed", bot_dir_entry.bot_name, reason)
        );
        return false;
    }
    true
}

/// Waits for the JAR device code and returns the verification URL and user code.
fn wait_for_device_code(
    bot_dir_entry: &BotDirEntry,
    log_path: &Path,
) -> Result<Option<(String, String)>, String> {
    let constants = &config::ManagerConfig::get_or_init().constants;
    let deadline = Instant::now() + constants.login_code_timeout;

    while Instant::now() < deadline {
        if let Some(prompt) = parse_device_code_prompt(&read_log_tail(log_path)) {
            return Ok(Some(prompt));
        }

        if !is_bot_screen_running(&bot_dir_entry.bot_name)? {
            return Ok(parse_device_code_prompt(&read_log_tail(log_path)));
        }

        thread::sleep(constants.login_poll_interval);
    }

    Ok(parse_device_code_prompt(&read_log_tail(log_path)))
}

/// Parses the verification URL and user code, stripping a trailing period from the URL.
fn parse_device_code_prompt(lines: &[String]) -> Option<(String, String)> {
    for line in lines {
        let Some(after_marker) = line
            .split(
                config::ManagerConfig::get_or_init()
                    .constants
                    .login_device_code_marker,
            )
            .nth(1)
        else {
            continue;
        };

        let mut parts = after_marker.split(" at ");
        let Some(user_code) = parts.next().map(str::trim) else {
            continue;
        };
        let Some(verification_url) = parts.next().map(str::trim) else {
            continue;
        };

        let verification_url = verification_url.trim_end_matches('.').trim();
        if user_code.is_empty() || verification_url.is_empty() {
            continue;
        }

        return Some((verification_url.to_string(), user_code.to_string()));
    }

    None
}

/// Reads the log tail, returning an empty list on failure so polling can continue.
fn read_log_tail(log_path: &Path) -> Vec<String> {
    read_last_lines(
        log_path,
        config::ManagerConfig::get_or_init()
            .constants
            .login_log_tail_lines,
    )
    .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Parse the device code and URL, removing the URL's trailing period.
    #[test]
    fn device_code_prompt_is_parsed() {
        config::load_test_config();
        let lines = vec![
            "[2026-10-07 02:04:46] [INFO   ] Trying to authenticate at Microsoft...".to_string(),
            "[2026-10-07 02:04:48] [WARNING] Please log in with your Microsoft account using the \
             following code AQHV33R4 at https://www.microsoft.com/link."
                .to_string(),
        ];

        assert_eq!(
            parse_device_code_prompt(&lines),
            Some((
                "https://www.microsoft.com/link".to_string(),
                "AQHV33R4".to_string()
            ))
        );
    }

    /// Return `None` when keywords, code, or URL are missing.
    #[test]
    fn unrecognized_prompt_lines_are_skipped() {
        config::load_test_config();
        let cases = vec![
            vec!["[INFO   ] Trying to authenticate at Microsoft...".to_string()],
            vec!["using the following code AQHV33R4".to_string()],
            vec!["using the following code  at https://www.microsoft.com/link.".to_string()],
            vec!["using the following code AQHV33R4 at ".to_string()],
            Vec::new(),
        ];

        for lines in cases {
            assert_eq!(parse_device_code_prompt(&lines), None, "{lines:?}");
        }
    }

    /// A backup path can be converted back to the credential path.
    #[test]
    fn replaced_token_path_round_trips() {
        config::load_test_config();
        let token_path = Path::new("/srv/bots/42/duck/refreshToken");
        let replaced = replaced_token_path(token_path);

        assert_eq!(
            replaced,
            Path::new("/srv/bots/42/duck/refreshToken.renewing")
        );
        assert_eq!(
            restored_token_path(&replaced),
            Some(token_path.to_path_buf())
        );
    }

    /// Delete or restore a backup based on available old and new credentials.
    #[test]
    fn login_preserves_the_newest_available_credential() {
        config::load_test_config();
        let dir = crate::test_support::temp_test_dir("login-backup");
        fs::create_dir_all(&dir).unwrap();
        let token = dir.join("refreshToken");
        let backup = replaced_token_path(&token);
        assert_eq!(move_existing_token_aside("duck", &token).unwrap(), None);
        fs::write(&token, b"first").unwrap();
        for expected in [b"first".as_slice(), b"first", b"newer"] {
            if expected == b"newer" {
                fs::write(&token, expected).unwrap();
            }
            assert_eq!(
                move_existing_token_aside("duck", &token).unwrap().as_ref(),
                Some(&backup)
            );
            assert!(!token.exists());
            assert_eq!(fs::read(&backup).unwrap(), expected);
        }
        fs::remove_dir_all(dir).unwrap();
    }
}

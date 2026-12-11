//! Built-in runtime parameters not supplied by the configuration file.

use std::num::NonZeroUsize;
use std::time::Duration;

// Startup file identifiers and resources.
pub(super) const CONFIG_FILE_NAME: &str = "manager.toml";
pub(super) const CONFIG_TEMPLATE: &str = include_str!("manager.example.toml");
pub const FISHINGBOT_CONFIG_FILE_NAME: &str = "fishingbot.json";
pub(super) const FISHINGBOT_CONFIG_TEMPLATE: &str = include_str!("fishingbot.example.json");

// Cross-module protocol identifiers.
pub(crate) const SYNC_COMMAND_NAME: &str = "sync-commands";

// Validation and private-file invariants.
pub(super) const PRIVATE_FILE_MODE: u32 = 0o600;
pub(super) const SHELL_UNSAFE: &[char] =
    &['\'', '"', '`', '$', ';', '&', '|', '<', '>', '\n', '\r'];
pub(super) const ANNOUNCE_TYPES: &[&str] = &[
    "ALL",
    "ALL_BUT_FISH",
    "ONLY_ENCHANTED",
    "ONLY_BOOKS",
    "NONE",
];

/// Built-in runtime parameters loaded alongside file configuration.
#[derive(Debug)]
pub struct Constants {
    /// Discord attachment size limit in bytes.
    pub max_attachment_bytes: usize,
    /// Discord protocol limit for autocomplete candidates.
    pub max_autocomplete_choices: usize,
    /// Target UTF-16 length for line-by-line report truncation.
    pub max_reply_chars: usize,
    /// Maximum number of bot status cards per Discord message.
    pub status_cards_per_page: usize,
    /// Closes a chat window after this much user inactivity.
    pub livechat_idle_timeout: Duration,
    /// Maximum lifetime of a private chat window.
    pub livechat_max_lifetime: Duration,
    /// Maximum number of chat lines retained in a window.
    pub livechat_lines: usize,
    /// Maximum UTF-16 length of a submitted chat message or command.
    pub livechat_input_length: u16,
    /// Maximum bytes read per chat-log update and buffered for an unfinished line.
    pub livechat_read_bytes: usize,
    /// Marker identifying chat messages in FishingBot logs.
    pub chat_log_marker: &'static str,
    /// UTF-16 length limit for Discord command descriptions.
    pub max_command_description_utf16: usize,
    /// Lines read by `/log` when no count is specified.
    pub default_log_lines: usize,
    /// Bot-name length limit in the token modal.
    pub bot_name_modal_max_length: u16,
    /// Credential length limit in the token modal.
    pub token_modal_max_length: u16,
    /// Time allowed for a login device code to arrive.
    pub login_code_timeout: Duration,
    /// Time in minutes allowed for login authorization.
    pub login_authorization_timeout_minutes: u64,
    /// Login-status polling interval.
    pub login_poll_interval: Duration,
    /// Log lines scanned per login-status poll.
    pub login_log_tail_lines: usize,
    /// Marker emitted by FishingBot for a device code.
    pub login_device_code_marker: &'static str,
    /// Marker emitted when FishingBot fails to create credentials.
    pub login_auth_failure_marker: &'static str,
    /// Backup suffix for previous credentials during login.
    pub token_backup_suffix: &'static str,
    /// Bot log directory name.
    pub bot_logs_dir: &'static str,
    /// FishingBot raw log directory name.
    pub raw_game_logs_dir_name: &'static str,
    /// FishingBot raw log filename.
    pub raw_game_logs_file_name: &'static str,
    /// Delay after each anti-AFK character or keypress, in seconds.
    pub anti_afk_input_delay_seconds: f64,
    /// Single status-query timeout, also used for batch-start estimates.
    pub status_timeout: Duration,
    /// Status-query polling interval.
    pub status_poll_interval: Duration,
    /// Log lines scanned per status-query poll.
    pub status_scan_lines: usize,
    /// Number of screen command locks sharded by bot name.
    pub screen_command_lock_count: NonZeroUsize,
    /// Block size in bytes for reverse log reads.
    pub log_read_block_bytes: NonZeroUsize,
    /// Log timestamp format, containing a parseable date and time.
    pub log_filename_time_format: &'static str,
    /// Unix permissions for configuration and credential files.
    pub private_file_mode: u32,
    /// Timeout margin multiplier for a fully loaded startup queue.
    pub startup_result_timeout_factor: u64,
    /// Backoff after the startup thread exits unexpectedly.
    pub starter_restart_backoff: Duration,
    /// Total time allowed to send the Discord shutdown report.
    pub shutdown_report_timeout: Duration,
    /// Interval between `/checkserver` CPU samples.
    pub cpu_sample_interval: Duration,
    /// Permission bits requested by the Discord invite link.
    pub discord_invite_permissions: u64,
    /// Process log directory name under the deployment directory.
    pub process_log_dir_name: &'static str,
    /// Timestamp format for process log records.
    pub process_log_timestamp_format: &'static str,
    /// User-facing format for system and disconnect times.
    pub display_timestamp_format: &'static str,
    /// Continuation indentation for multiline process log records.
    pub process_log_continuation_indent: &'static str,
}

pub(super) fn defaults() -> Constants {
    Constants {
        max_attachment_bytes: 8 * 1024 * 1024,
        max_autocomplete_choices: 25,
        max_reply_chars: 2000,
        status_cards_per_page: 10,
        livechat_idle_timeout: Duration::from_secs(60),
        livechat_max_lifetime: Duration::from_secs(600),
        livechat_lines: 20,
        livechat_input_length: 256,
        livechat_read_bytes: 64 * 1024,
        chat_log_marker: "[CHAT]",
        max_command_description_utf16: 100,
        default_log_lines: 50,
        bot_name_modal_max_length: 64,
        token_modal_max_length: 4000,
        login_code_timeout: Duration::from_secs(60),
        login_authorization_timeout_minutes: 10,
        login_poll_interval: Duration::from_millis(500),
        login_log_tail_lines: 200,
        login_device_code_marker: "using the following code",
        login_auth_failure_marker: "Error while creating refresh token",
        token_backup_suffix: "renewing",
        bot_logs_dir: "logs",
        raw_game_logs_dir_name: "raw",
        raw_game_logs_file_name: "log0.log",
        anti_afk_input_delay_seconds: 0.05,
        status_timeout: Duration::from_secs(2),
        status_poll_interval: Duration::from_millis(50),
        status_scan_lines: 100,
        screen_command_lock_count: NonZeroUsize::new(64)
            .expect("screen_command_lock_count must be nonzero"),
        log_read_block_bytes: NonZeroUsize::new(16 * 1024)
            .expect("log_read_block_bytes must be nonzero"),
        log_filename_time_format: "%Y-%m-%d-%H-%M-%S",
        private_file_mode: PRIVATE_FILE_MODE,
        startup_result_timeout_factor: 2,
        starter_restart_backoff: Duration::from_secs(1),
        shutdown_report_timeout: Duration::from_secs(30),
        cpu_sample_interval: Duration::from_millis(200),
        discord_invite_permissions: 60416,
        process_log_dir_name: "logs",
        process_log_timestamp_format: "%Y-%m-%d %H:%M:%S",
        display_timestamp_format: "%Y-%m-%d %H:%M:%S (UTC%:z)",
        process_log_continuation_indent: "  ",
    }
}

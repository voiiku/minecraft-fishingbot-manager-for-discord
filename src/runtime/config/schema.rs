//! Configuration structures map directly to TOML tables; see [`super::parse`] and
//! [`super::validate`].

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::Duration;

use crate::text::SupportedLanguage;
use serde::Deserialize;

/// Anti-AFK input and execution interval targeting `runtime.screen_prefix`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AntiAfkConfig {
    /// Input sent to screen using input-pulse syntax.
    pub command: String,
    /// Wait in seconds after each input round; must be greater than zero.
    #[serde(rename = "execution_interval")]
    pub execution_interval_seconds: u64,
    /// Maximum number of screen sessions receiving input concurrently.
    pub max_concurrent_targets: usize,
}

impl AntiAfkConfig {
    /// Builds and validates the runtime input-pulse configuration.
    pub(crate) fn input_pulse_config(
        &self,
        screen_prefix: &str,
        input_delay_seconds: f64,
    ) -> Result<input_pulse::InputPulseConfig, input_pulse::InputPulseError> {
        input_pulse::InputPulseConfig::new(
            input_pulse::TargetMode::ScreenSession,
            screen_prefix,
            &self.command,
            self.execution_interval_seconds,
            input_delay_seconds,
            self.max_concurrent_targets,
        )
    }
}

/// Default `/ping` target and timeout.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PingConfig {
    /// Default server address as a hostname or IP.
    pub default_ping_host: String,
    /// Default server port.
    pub default_ping_port: u16,
    /// Total `/ping` timeout in milliseconds, including connection and status handshake.
    #[serde(
        rename = "timeout",
        deserialize_with = "super::parse::seconds_to_millis"
    )]
    pub timeout_ms: u64,
}

/// Discord bot connection and identity settings.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiscordConfig {
    /// Required bot token.
    pub token: String,
    /// Target guild IDs; an empty list means global registration.
    #[serde(default, deserialize_with = "super::parse::deserialize_guild_ids")]
    pub guild_ids: Vec<u64>,
}

/// Process log level.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LogConfig {
    /// Whether DEBUG logging is enabled.
    pub debug: bool,
}

/// Program language for Discord replies and process logs, not FishingBot logs.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct I18nConfig {
    /// Language name, also written to `misc.language` in FishingBot configuration.
    #[serde(deserialize_with = "super::parse::deserialize_language")]
    pub language: SupportedLanguage,
}

/// Administrator map from Discord user ID to display name.
#[derive(Debug, Deserialize)]
#[serde(transparent)]
pub struct Admins(BTreeMap<String, String>);

impl Admins {
    /// Whether this Discord user ID is an administrator.
    pub fn is_admin(&self, user_id: u64) -> bool {
        self.0.contains_key(&user_id.to_string())
    }

    /// Iterates entries in stable user-ID order through `BTreeMap`.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.0
            .iter()
            .map(|(user_id, name)| (user_id.as_str(), name.as_str()))
    }

    /// Whether the list is empty.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// Bot log filtering configuration.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeywordsConfig {
    /// Regex passed to `grep -E` to filter noisy logs.
    pub filter_regex: String,
}

/// Expanded paths: the file's `[paths]` table becomes absolute paths from `base_dir` and names.
#[derive(Debug)]
pub struct Paths {
    /// Data root containing bot directories, the JAR, and game configuration.
    pub base_dir: PathBuf,
    /// Bot directory (`base_dir/bots`), grouped further by Discord user ID.
    pub bots_dir: PathBuf,
    /// FishingBot JAR path.
    pub jar: PathBuf,
}

/// Fields managed in FishingBot's configuration; other fields retain template values.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FishingBotConfig {
    /// Default server address.
    pub server_ip: String,
    /// Game server port.
    pub server_port: u16,
    /// Protocol version: `AUTOMATIC` or a version such as `1.20.4`.
    pub default_protocol: String,
    /// Automatically reconnect after disconnecting.
    #[serde(rename = "auto-reconnect")]
    pub auto_reconnect: bool,
    /// Seconds to wait before automatic reconnection.
    #[serde(rename = "auto-reconnect-time")]
    pub auto_reconnect_time: u64,
    /// Automatically disconnect at the player-count threshold.
    #[serde(rename = "auto-disconnect")]
    pub auto_disconnect: bool,
    /// Player-count threshold for automatic disconnection.
    #[serde(rename = "auto-disconnect-players-threshold")]
    pub auto_disconnect_players_threshold: u64,
    /// Discard target for FishingBot raw logs.
    pub raw_log_discard_path: String,
    /// Commands to run after joining; an empty map runs none.
    pub start_text: Vec<String>,
    /// Console announcement type for caught items.
    pub announce_type_console: String,
    /// In-game chat announcement type for caught items.
    pub announce_type_chat: String,
}

/// Bot runtime parameters.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RuntimeConfig {
    /// JVM startup arguments.
    pub java_opts: String,
    /// Screen session-name prefix.
    pub screen_prefix: String,
    /// Refresh-token filename; permissions are restricted to `0600`.
    pub token_file: String,
    /// Maximum lines returned by `/log`.
    pub max_reply_log_lines: usize,
    /// Maximum number of bot-target operations running concurrently per batch operation.
    pub screen_operation_concurrency: usize,
}

/// Startup queue batch and cooldown settings.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StartupQueueConfig {
    /// Maximum bots started per batch.
    pub max_batch_size: usize,
    /// Login interval within a batch, in internal milliseconds, to control outbound login rate.
    #[serde(
        rename = "bot_login_interval",
        deserialize_with = "super::parse::seconds_to_millis"
    )]
    pub bot_login_interval_ms: u64,
    /// Minimum interval between batch dequeue times in internal milliseconds, without waiting
    /// for verification.
    #[serde(
        rename = "batch_login_interval",
        deserialize_with = "super::parse::seconds_to_millis"
    )]
    pub batch_login_interval_ms: u64,
    /// Global queue capacity, also used to calculate the startup-result timeout.
    pub max_pending_requests: usize,
}

/// Startup, shutdown, and watchdog timings; configured in seconds and stored in milliseconds.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TimingConfig {
    /// Session liveness grace period after startup, in internal milliseconds; server entry is
    /// determined separately from logs.
    #[serde(
        rename = "check_grace",
        deserialize_with = "super::parse::seconds_to_millis"
    )]
    pub check_grace_ms: u64,
    /// Time to wait for graceful JVM exit before force-killing, in milliseconds.
    #[serde(
        rename = "stop_grace",
        deserialize_with = "super::parse::seconds_to_millis"
    )]
    pub stop_grace_ms: u64,
    /// Delay after forced exit before restarting, in milliseconds.
    #[serde(
        rename = "stop_settle",
        deserialize_with = "super::parse::seconds_to_millis"
    )]
    pub stop_settle_ms: u64,
    /// Watchdog detection window in internal milliseconds, from which probe, handshake, and
    /// reconnect timings are derived.
    #[serde(
        rename = "watchdog_window",
        deserialize_with = "super::parse::seconds_to_millis"
    )]
    pub watchdog_window_ms: u64,
}

impl TimingConfig {
    /// Detection window.
    pub fn watchdog_window(&self) -> Duration {
        Duration::from_millis(self.watchdog_window_ms)
    }

    /// REST probe interval: one third of the detection window, with a 1 ms minimum.
    pub fn probe_interval(&self) -> Duration {
        Duration::from_millis((self.watchdog_window_ms / 3).max(1))
    }

    /// Initial handshake timeout per connection: twice the detection window.
    pub fn first_handshake_timeout(&self) -> Duration {
        Duration::from_millis(self.watchdog_window_ms.saturating_mul(2))
    }
}

/// Customizable help text.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextConfig {
    /// `/help` text.
    pub help: String,
}

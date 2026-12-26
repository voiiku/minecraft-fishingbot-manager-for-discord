//! Startup configuration validation for required fields, ranges, and command-safe strings.
//!
//! Validation does not publish configuration; all startup validation errors are in English.

use std::fmt::Write;
use std::path::Path;
use std::time::Duration;

use super::constants::{ANNOUNCE_TYPES, SHELL_UNSAFE};
use super::schema::{
    Admins, AntiAfkConfig, DiscordConfig, FishingBotConfig, KeywordsConfig, Paths, PingConfig,
    RuntimeConfig, StartupQueueConfig, TextConfig, TimingConfig,
};
use super::{Constants, ManagerConfig};

#[derive(Debug, Clone, Copy)]
pub(crate) enum ConfigRequirement<'a> {
    NonEmpty,
    PlainName,
    PortRange,
    GreaterThanZero,
    NonNegativeDuration,
    InputPulseCommand { reason: &'a str },
    DiscordTokenEmpty,
    NoSingleQuote,
    ShellSafe,
    BaseDirIsDir,
    JarIsFile,
    AdminsKeyUserId { user_id: &'a str },
    AdminsNameEmpty { user_id: &'a str },
    AutocompleteChoicesInRange { max: usize },
    LogFilenameFormat,
    TimeFormat,
    WatchdogTimingPositive,
    OneOf(&'a [&'a str]),
    McVersionOrAutomatic,
}

fn requirement_text(requirement: ConfigRequirement<'_>) -> String {
    match requirement {
        ConfigRequirement::NonEmpty => "must not be empty".into(),
        ConfigRequirement::PlainName => {
            "must not contain whitespace or slashes, and must not be . or ..".into()
        }
        ConfigRequirement::PortRange => "must be a port number between 1 and 65535".into(),
        ConfigRequirement::GreaterThanZero => "must be greater than 0".into(),
        ConfigRequirement::NonNegativeDuration => {
            "must be a finite, non-negative number of seconds within the supported range".into()
        }
        ConfigRequirement::InputPulseCommand { reason } => {
            format!("must be input-pulse input supported in screen mode: {reason}")
        }
        ConfigRequirement::DiscordTokenEmpty => {
            "must not be empty (Developer Portal -> your app -> Bot -> Reset Token)".into()
        }
        ConfigRequirement::NoSingleQuote => "must not contain a single quote".into(),
        ConfigRequirement::ShellSafe => {
            "must not contain quotes, backticks, $, ;, &, |, <, > or newlines".into()
        }
        ConfigRequirement::BaseDirIsDir => "does not exist or is not a directory".into(),
        ConfigRequirement::JarIsFile => {
            "does not exist or is not a file (relative paths are resolved against base_dir)".into()
        }
        ConfigRequirement::AdminsKeyUserId { user_id } => format!(
            "the key {user_id:?} is not a Discord user ID: write it as plain digits, e.g. \"123456789012345678\" = \"name\""
        ),
        ConfigRequirement::AdminsNameEmpty { user_id } => {
            format!("the name of user {user_id} must not be empty")
        }
        ConfigRequirement::AutocompleteChoicesInRange { max } => {
            format!("must be between 1 and {max} (Discord's autocomplete limit)")
        }
        ConfigRequirement::LogFilenameFormat => {
            "must format a complete local date and time as one file name".into()
        }
        ConfigRequirement::TimeFormat => "must be a valid time format".into(),
        ConfigRequirement::WatchdogTimingPositive => "must be greater than 0".into(),
        ConfigRequirement::OneOf(allowed) => format!("must be one of: {}", allowed.join(", ")),
        ConfigRequirement::McVersionOrAutomatic => {
            "must be a version string like 1.20.4, or AUTOMATIC to detect it".into()
        }
    }
}

/// Validates the complete configuration.
pub(super) fn validate(config: &ManagerConfig) -> Result<(), String> {
    validate_constants(&config.constants)?;
    validate_discord(&config.discord)?;
    validate_paths(&config.paths)?;
    validate_fishingbot(&config.fishingbot)?;
    validate_admins(&config.admins)?;
    validate_keywords(&config.keywords)?;
    validate_runtime(&config.runtime)?;
    validate_anti_afk(
        &config.anti_afk,
        &config.runtime.screen_prefix,
        config.constants.anti_afk_input_delay_seconds,
    )?;
    validate_startup_queue(&config.startup_queue)?;
    validate_timing(&config.timing)?;
    validate_ping(&config.ping)?;
    validate_text(&config.text)?;
    Ok(())
}

fn validate_constants(constants: &Constants) -> Result<(), String> {
    for (field, is_zero) in [
        ("max_attachment_bytes", constants.max_attachment_bytes == 0),
        (
            "max_autocomplete_choices",
            constants.max_autocomplete_choices == 0,
        ),
        ("max_reply_chars", constants.max_reply_chars == 0),
        (
            "status_cards_per_page",
            constants.status_cards_per_page == 0 || constants.status_cards_per_page > 10,
        ),
        (
            "max_command_description_utf16",
            constants.max_command_description_utf16 == 0,
        ),
        ("default_log_lines", constants.default_log_lines == 0),
        (
            "livechat_idle_timeout",
            constants.livechat_idle_timeout.is_zero(),
        ),
        (
            "livechat_max_lifetime",
            constants.livechat_max_lifetime.is_zero(),
        ),
        ("livechat_lines", constants.livechat_lines == 0),
        ("livechat_read_bytes", constants.livechat_read_bytes == 0),
        (
            "livechat_input_length",
            constants.livechat_input_length == 0,
        ),
        (
            "bot_name_modal_max_length",
            constants.bot_name_modal_max_length == 0,
        ),
        (
            "token_modal_max_length",
            constants.token_modal_max_length == 0,
        ),
        ("login_code_timeout", constants.login_code_timeout.is_zero()),
        (
            "login_authorization_timeout_minutes",
            constants.login_authorization_timeout_minutes == 0,
        ),
        (
            "login_poll_interval",
            constants.login_poll_interval.is_zero(),
        ),
        ("login_log_tail_lines", constants.login_log_tail_lines == 0),
        ("status_timeout", constants.status_timeout.is_zero()),
        (
            "status_poll_interval",
            constants.status_poll_interval.is_zero(),
        ),
        ("status_scan_lines", constants.status_scan_lines == 0),
        (
            "startup_result_timeout_factor",
            constants.startup_result_timeout_factor == 0,
        ),
        (
            "starter_restart_backoff",
            constants.starter_restart_backoff.is_zero(),
        ),
        (
            "shutdown_report_timeout",
            constants.shutdown_report_timeout.is_zero(),
        ),
        (
            "cpu_sample_interval",
            constants.cpu_sample_interval.is_zero(),
        ),
    ] {
        if is_zero {
            return Err(invalid(
                format!("constants.{field}"),
                ConfigRequirement::GreaterThanZero,
            ));
        }
    }
    if constants.max_autocomplete_choices > 25 {
        return Err(invalid_value(
            "constants.max_autocomplete_choices",
            constants.max_autocomplete_choices,
            ConfigRequirement::AutocompleteChoicesInRange { max: 25 },
        ));
    }
    if Duration::try_from_secs_f64(constants.anti_afk_input_delay_seconds).is_err() {
        return Err(invalid(
            "constants.anti_afk_input_delay_seconds",
            ConfigRequirement::NonNegativeDuration,
        ));
    }
    require_non_empty("constants.chat_log_marker", constants.chat_log_marker)?;
    require_non_empty(
        "constants.login_device_code_marker",
        constants.login_device_code_marker,
    )?;
    require_non_empty(
        "constants.login_auth_failure_marker",
        constants.login_auth_failure_marker,
    )?;
    require_plain_name(
        "constants.token_backup_suffix",
        constants.token_backup_suffix,
    )?;
    require_plain_name(
        "constants.process_log_dir_name",
        constants.process_log_dir_name,
    )?;
    require_plain_name("constants.bot_logs_dir", constants.bot_logs_dir)?;
    require_plain_name(
        "constants.raw_game_logs_dir_name",
        constants.raw_game_logs_dir_name,
    )?;
    require_plain_name(
        "constants.raw_game_logs_file_name",
        constants.raw_game_logs_file_name,
    )?;
    for (field, format) in [
        (
            "constants.process_log_timestamp_format",
            constants.process_log_timestamp_format,
        ),
        (
            "constants.display_timestamp_format",
            constants.display_timestamp_format,
        ),
    ] {
        let mut timestamp = String::new();
        if write!(&mut timestamp, "{}", chrono::Local::now().format(format)).is_err() {
            return Err(invalid_value(field, format, ConfigRequirement::TimeFormat));
        }
    }

    let format = constants.log_filename_time_format;
    let invalid_format = || {
        invalid_value(
            "constants.log_filename_time_format",
            format,
            ConfigRequirement::LogFilenameFormat,
        )
    };
    let mut name = String::new();
    write!(&mut name, "{}", chrono::Local::now().format(format)).map_err(|_| invalid_format())?;
    if name.is_empty()
        || Path::new(&name)
            .file_name()
            .is_none_or(|part| part != name.as_str())
    {
        return Err(invalid_format());
    }
    let timestamp =
        chrono::NaiveDateTime::parse_from_str(&name, format).map_err(|_| invalid_format())?;
    let mut roundtrip = String::new();
    write!(&mut roundtrip, "{}", timestamp.format(format)).map_err(|_| invalid_format())?;
    if roundtrip != name {
        return Err(invalid_format());
    }
    Ok(())
}

fn validate_anti_afk(
    config: &AntiAfkConfig,
    screen_prefix: &str,
    input_delay: f64,
) -> Result<(), String> {
    require_non_empty("anti_afk.command", &config.command)?;
    if config.execution_interval_seconds == 0 {
        return Err(invalid(
            "anti_afk.execution_interval",
            ConfigRequirement::GreaterThanZero,
        ));
    }
    if config.max_concurrent_targets == 0 {
        return Err(invalid(
            "anti_afk.max_concurrent_targets",
            ConfigRequirement::GreaterThanZero,
        ));
    }
    config
        .input_pulse_config(screen_prefix, input_delay)
        .map_err(|error| {
            invalid(
                "anti_afk.command",
                ConfigRequirement::InputPulseCommand {
                    reason: &error.to_string(),
                },
            )
        })?;
    Ok(())
}

/// Builds a field-level error message.
fn invalid(field: impl std::fmt::Display, requirement: ConfigRequirement<'_>) -> String {
    format!("config item {field} {}", requirement_text(requirement))
}

/// Builds an error message containing the field value.
fn invalid_value(
    field: impl std::fmt::Display,
    value: impl std::fmt::Display,
    requirement: ConfigRequirement<'_>,
) -> String {
    format!(
        "config item {field} = {value} {}",
        requirement_text(requirement)
    )
}

/// Checks required strings after their whitespace has been trimmed in `parse.rs`.
fn require_non_empty(field: impl std::fmt::Display, value: &str) -> Result<(), String> {
    if value.is_empty() {
        return Err(invalid(field, ConfigRequirement::NonEmpty));
    }

    Ok(())
}

/// Validates single-name fields, rejecting whitespace, path separators, `.` and `..`.
fn require_plain_name(field: impl std::fmt::Display, value: &str) -> Result<(), String> {
    let has_whitespace = value.chars().any(char::is_whitespace);
    let has_separator = value.contains(['/', '\\']);
    let is_dot_name = matches!(value, "." | "..");

    if has_whitespace || has_separator || is_dot_name {
        return Err(invalid(field, ConfigRequirement::PlainName));
    }

    // Let the required-string check handle empty values.
    require_non_empty(field, value)
}

/// Default `/ping` target and probe timeout.
fn validate_ping(ping: &PingConfig) -> Result<(), String> {
    require_non_empty("ping.default_ping_host", &ping.default_ping_host)?;
    if ping.default_ping_port == 0 {
        return Err(invalid(
            "ping.default_ping_port",
            ConfigRequirement::PortRange,
        ));
    }
    if ping.timeout_ms == 0 {
        return Err(invalid("ping.timeout", ConfigRequirement::GreaterThanZero));
    }

    Ok(())
}

/// Validates the Discord token.
fn validate_discord(discord: &DiscordConfig) -> Result<(), String> {
    if discord.token.is_empty() {
        return Err(invalid(
            "discord.token",
            ConfigRequirement::DiscordTokenEmpty,
        ));
    }

    Ok(())
}

/// Validates administrator IDs and display names; the list may be empty.
fn validate_admins(admins: &Admins) -> Result<(), String> {
    for (user_id, name) in admins.iter() {
        if user_id.parse::<u64>().is_err() {
            return Err(invalid(
                "admins",
                ConfigRequirement::AdminsKeyUserId { user_id },
            ));
        }
        if name.is_empty() {
            return Err(invalid(
                "admins",
                ConfigRequirement::AdminsNameEmpty { user_id },
            ));
        }
    }

    Ok(())
}

/// Validates log keywords; the filter regex cannot contain single quotes.
fn validate_keywords(keywords: &KeywordsConfig) -> Result<(), String> {
    require_non_empty("keywords.filter_regex", &keywords.filter_regex)?;

    if keywords.filter_regex.contains('\'') {
        return Err(invalid(
            "keywords.filter_regex",
            ConfigRequirement::NoSingleQuote,
        ));
    }

    Ok(())
}

/// Validates data-directory, JAR, and shell-command paths.
fn validate_paths(paths: &Paths) -> Result<(), String> {
    if !paths.base_dir.is_dir() {
        return Err(invalid_value(
            "paths.base_dir",
            paths.base_dir.display(),
            ConfigRequirement::BaseDirIsDir,
        ));
    }

    if !paths.jar.is_file() {
        return Err(invalid_value(
            "paths.jar",
            paths.jar.display(),
            ConfigRequirement::JarIsFile,
        ));
    }

    // Paths are placed inside single-quoted shell arguments.
    if paths.jar.to_string_lossy().contains('\'') {
        return Err(invalid("paths.jar", ConfigRequirement::NoSingleQuote));
    }

    Ok(())
}

/// Validates JVM arguments, directory names, and log limits.
fn validate_runtime(runtime: &RuntimeConfig) -> Result<(), String> {
    if runtime.java_opts.contains(SHELL_UNSAFE) {
        return Err(invalid("runtime.java_opts", ConfigRequirement::ShellSafe));
    }

    for (field, value) in [
        ("screen_prefix", &runtime.screen_prefix),
        ("token_file", &runtime.token_file),
    ] {
        require_plain_name(format!("runtime.{field}"), value)?;
    }

    // These values become single-quoted `bash -c` arguments and cannot contain shell metacharacters.
    if runtime.token_file.contains(SHELL_UNSAFE) {
        return Err(invalid("runtime.token_file", ConfigRequirement::ShellSafe));
    }

    if runtime.max_reply_log_lines == 0 {
        return Err(invalid(
            "runtime.max_reply_log_lines",
            ConfigRequirement::GreaterThanZero,
        ));
    }
    if runtime.screen_operation_concurrency == 0 {
        return Err(invalid(
            "runtime.screen_operation_concurrency",
            ConfigRequirement::GreaterThanZero,
        ));
    }
    Ok(())
}

/// Validates startup queue batch settings.
fn validate_startup_queue(queue: &StartupQueueConfig) -> Result<(), String> {
    if queue.max_batch_size == 0 {
        return Err(invalid(
            "startup_queue.max_batch_size",
            ConfigRequirement::GreaterThanZero,
        ));
    }
    if queue.bot_login_interval_ms == 0 {
        return Err(invalid(
            "startup_queue.bot_login_interval",
            ConfigRequirement::GreaterThanZero,
        ));
    }
    if queue.batch_login_interval_ms == 0 {
        return Err(invalid(
            "startup_queue.batch_login_interval",
            ConfigRequirement::GreaterThanZero,
        ));
    }
    if queue.max_pending_requests == 0 {
        return Err(invalid(
            "startup_queue.max_pending_requests",
            ConfigRequirement::GreaterThanZero,
        ));
    }

    Ok(())
}

/// Validates delays and watchdog timings.
fn validate_timing(timing: &TimingConfig) -> Result<(), String> {
    if timing.check_grace_ms == 0 {
        return Err(invalid(
            "timing.check_grace",
            ConfigRequirement::GreaterThanZero,
        ));
    }

    // Probe and handshake timings derive from the detection window, which must be positive.
    if timing.watchdog_window_ms == 0 {
        return Err(invalid(
            "timing.watchdog_window",
            ConfigRequirement::WatchdogTimingPositive,
        ));
    }

    Ok(())
}

/// Help text.
fn validate_text(text: &TextConfig) -> Result<(), String> {
    require_non_empty("text.help", &text.help)
}

/// Validates fields written to FishingBot configuration.
fn validate_fishingbot(fishingbot: &FishingBotConfig) -> Result<(), String> {
    require_non_empty("fishingbot.server_ip", &fishingbot.server_ip)?;
    if fishingbot.server_port == 0 {
        return Err(invalid(
            "fishingbot.server_port",
            ConfigRequirement::PortRange,
        ));
    }
    if fishingbot.auto_disconnect_players_threshold == 0 {
        return Err(invalid(
            "fishingbot.auto-disconnect-players-threshold",
            ConfigRequirement::GreaterThanZero,
        ));
    }

    let protocol = &fishingbot.default_protocol;
    if protocol != "AUTOMATIC" && !is_mc_version_string(protocol) {
        return Err(invalid_value(
            "fishingbot.default_protocol",
            protocol,
            ConfigRequirement::McVersionOrAutomatic,
        ));
    }

    for (index, command) in fishingbot.start_text.iter().enumerate() {
        require_non_empty(format!("fishingbot.start_text[{index}]"), command.as_str())?;
    }

    for (field, value) in [
        (
            "fishingbot.announce_type_console",
            &fishingbot.announce_type_console,
        ),
        (
            "fishingbot.announce_type_chat",
            &fishingbot.announce_type_chat,
        ),
    ] {
        if !ANNOUNCE_TYPES.contains(&value.as_str()) {
            return Err(invalid_value(
                field,
                value,
                ConfigRequirement::OneOf(ANNOUNCE_TYPES),
            ));
        }
    }

    require_non_empty(
        "fishingbot.raw_log_discard_path",
        &fishingbot.raw_log_discard_path,
    )?;

    Ok(())
}

/// Validates version syntax such as `1.20` or `1.20.4`, without checking JAR support.
fn is_mc_version_string(value: &str) -> bool {
    let mut parts = value.split('.');
    let mut part_count = 0;

    for part in parts.by_ref() {
        part_count += 1;
        if part.is_empty() || !part.bytes().all(|byte| byte.is_ascii_digit()) {
            return false;
        }
    }

    (2..=3).contains(&part_count)
}

#[cfg(test)]
mod tests {
    use super::super::MANAGER_CONFIG;
    use super::*;

    use std::path::PathBuf;

    /// Example configuration; tests depend only on its structure.
    const EXAMPLE: &str = include_str!("manager.example.toml");

    /// Replace one unique field in the example configuration.
    fn set_field(text: &str, field: &str, value: &str) -> String {
        let prefix = format!("{field} =");
        let mut found = false;
        let modified = text
            .lines()
            .map(|line| {
                if line.trim_start().starts_with(&prefix) {
                    assert!(!found, "duplicate config field: {field}");
                    found = true;
                    format!("{field} = {value}")
                } else {
                    line.to_string()
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        assert!(found, "missing config field: {field}");
        modified
    }

    /// Stage the example's jar in a temporary directory and point `base_dir` there.
    ///
    /// The helper creates process-specific temporary directories and clears stale ones.
    fn staged_example(tag: &str) -> (PathBuf, String) {
        let dir = crate::test_support::temp_test_dir(&format!("validate-{tag}"));
        std::fs::create_dir_all(&dir).expect("create temporary directory");

        // Keep the placeholder JAR name aligned with the example.
        let jar_name = EXAMPLE
            .lines()
            .find_map(|line| line.trim_start().strip_prefix("jar = "))
            .map(|value| value.trim().trim_matches('"').to_string())
            .unwrap_or_else(|| "FishingBot.jar".to_string());
        std::fs::write(dir.join(jar_name), b"jar").expect("write test jar");

        // Paths cannot contain backslashes because TOML basic strings treat them as escapes.
        let base_dir = dir.to_string_lossy().replace('\\', "/");
        let text = set_field(EXAMPLE, "base_dir", &format!("\"{base_dir}\""));

        (dir, text)
    }

    /// Run the parse-and-validate pipeline.
    fn load_text(text: &str) -> Result<ManagerConfig, String> {
        let config = ManagerConfig::from_toml_text(text)?;
        validate(&config)?;
        Ok(config)
    }

    #[test]
    fn validation_does_not_publish_config() {
        const CHILD: &str = "FISHBOT_VALIDATE_LANGUAGE_ORDER_CHILD";
        if std::env::var_os(CHILD).is_some() {
            assert!(MANAGER_CONFIG.get().is_none());
            let (dir, text) = staged_example("language-order");
            let config = ManagerConfig::from_toml_text(&text).unwrap();
            assert_eq!(
                config.i18n.language,
                crate::text::SupportedLanguage::English
            );
            validate(&config).unwrap();
            assert!(MANAGER_CONFIG.get().is_none());

            let invalid_text = set_field(&text, "screen_prefix", "\"invalid prefix\"");
            let invalid_config = ManagerConfig::from_toml_text(&invalid_text).unwrap();
            assert!(validate(&invalid_config).is_err());
            assert!(MANAGER_CONFIG.get().is_none());
            std::fs::remove_dir_all(dir).unwrap();
            return;
        }

        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "runtime::config::validate::tests::validation_does_not_publish_config",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .output()
            .expect("run isolated language validation");
        assert!(
            output.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[test]
    fn log_filename_format_must_round_trip_as_one_complete_local_datetime() {
        let mut candidate = ManagerConfig::from_toml_text(EXAMPLE).unwrap();
        for format in ["%Y-%m-%d", "%Y/%m/%d-%H-%M-%S", "%Y-%m-%d-%H-%M-%S%z", "%Q"] {
            candidate.constants.log_filename_time_format = format;
            assert!(
                validate_constants(&candidate.constants).is_err(),
                "{format}"
            );
        }

        candidate.constants.log_filename_time_format = "%d-%m-%Y_%H-%M-%S";
        assert!(validate_constants(&candidate.constants).is_ok());
    }

    #[test]
    fn invalid_builtin_limits_and_log_formats_are_reported() {
        let mut candidate = ManagerConfig::from_toml_text(EXAMPLE).unwrap();
        candidate.constants.anti_afk_input_delay_seconds = -0.1;
        assert!(
            validate_constants(&candidate.constants)
                .unwrap_err()
                .contains("constants.anti_afk_input_delay_seconds")
        );
        candidate.constants.anti_afk_input_delay_seconds = 0.05;
        candidate.constants.login_poll_interval = Duration::ZERO;
        assert!(
            validate_constants(&candidate.constants)
                .unwrap_err()
                .contains("constants.login_poll_interval")
        );
        candidate.constants.login_poll_interval = Duration::from_millis(1);
        candidate.constants.chat_log_marker = "";
        assert!(
            validate_constants(&candidate.constants)
                .unwrap_err()
                .contains("constants.chat_log_marker")
        );
        candidate.constants.chat_log_marker = "[CHAT]";
        candidate.constants.process_log_timestamp_format = "%Q";
        assert!(
            validate_constants(&candidate.constants)
                .unwrap_err()
                .contains("constants.process_log_timestamp_format")
        );
        candidate.constants.process_log_timestamp_format = "%Y";
        candidate.constants.display_timestamp_format = "%Q";
        assert!(
            validate_constants(&candidate.constants)
                .unwrap_err()
                .contains("constants.display_timestamp_format")
        );
    }

    /// The example must validate when its paths are valid.
    #[test]
    fn example_config_passes_validation() {
        let (dir, text) = staged_example("ok");

        let config = load_text(&text).expect("example configuration should validate");
        assert_eq!(config.paths.base_dir, dir);
        assert!(config.paths.jar.is_file());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn anti_afk_parameters_are_validated_at_startup() {
        let (dir, text) = staged_example("anti-afk");
        for (field, value) in [
            ("command", "\"\""),
            ("command", "\"   \""),
            ("command", "\"!UNKNOWN!\""),
            ("command", "\"!SHIFT+A!\""),
            ("execution_interval", "0"),
            ("max_concurrent_targets", "0"),
        ] {
            let modified = set_field(&text, field, value);
            let error = load_text(&modified).expect_err("invalid anti-AFK value must fail");
            assert!(error.contains(&format!("anti_afk.{field}")), "{error}");
        }

        let modified = set_field(&text, "command", "\"status!ENTER!\"");
        let modified = set_field(&modified, "max_concurrent_targets", "3");
        let modified = set_field(&modified, "screen_operation_concurrency", "2");
        let config = load_text(&modified).expect("valid screen input must be accepted");
        let pulse = config
            .anti_afk
            .input_pulse_config(
                &config.runtime.screen_prefix,
                config.constants.anti_afk_input_delay_seconds,
            )
            .expect("validated config must construct the runtime input");
        assert_eq!(pulse.target_mode, input_pulse::TargetMode::ScreenSession);
        assert_eq!(pulse.target_match, config.runtime.screen_prefix);
        assert_eq!(pulse.command, "status!ENTER!");
        assert_eq!(pulse.execution_interval_seconds, 180);
        assert_eq!(pulse.input_delay_seconds, 0.05);
        assert_eq!(pulse.max_concurrent_targets, 3);
        assert_eq!(config.runtime.screen_operation_concurrency, 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn screen_operation_concurrency_must_be_positive() {
        let (dir, text) = staged_example("screen-operation-concurrency");
        let modified = set_field(&text, "screen_operation_concurrency", "0");
        let error = load_text(&modified).expect_err("zero concurrency must fail");
        assert!(
            error.contains("runtime.screen_operation_concurrency"),
            "{error}"
        );
        std::fs::remove_dir_all(dir).expect("remove test directory");
    }

    #[test]
    fn config_errors_are_reported_in_english() {
        let (dir, text) = staged_example("english-config-errors");
        let text = set_field(&text, "execution_interval", "0");

        let error = load_text(&text).expect_err("zero interval must fail");
        assert_eq!(
            error,
            "config item anti_afk.execution_interval must be greater than 0"
        );
        std::fs::remove_dir_all(dir).expect("remove test directory");
    }

    #[test]
    fn missing_base_dir_is_reported() {
        let (dir, text) = staged_example("missing-base");
        // Use an absolute path so the test checks directory existence, not path format.
        let missing = dir.join("not-there").to_string_lossy().replace('\\', "/");
        let text = set_field(&text, "base_dir", &format!("\"{missing}\""));

        let err = load_text(&text).expect_err("a missing directory should fail");

        assert!(
            err.contains("paths.base_dir"),
            "error should identify the field: {err}"
        );
        assert!(
            err.contains("does not exist or is not a directory"),
            "error should explain the reason: {err}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unsafe_java_opts_is_reported() {
        let (dir, text) = staged_example("java-opts");
        let text = set_field(&text, "java_opts", "\"-Xmx128m; rm -rf /\"");

        let err = load_text(&text).expect_err("dangerous characters should fail");

        assert!(
            err.contains("runtime.java_opts"),
            "error should identify the field: {err}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn shell_unsafe_runtime_names_are_reported() {
        let (field, value) = ("token_file", "\"refresh';$HOME;'\"");
        let (dir, text) = staged_example(&format!("shell-unsafe-{field}"));
        let text = set_field(&text, field, value);

        let err = load_text(&text).expect_err("shell metacharacters should fail");

        assert!(
            err.contains(&format!("runtime.{field}")),
            "error should identify field {field}: {err}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unsafe_screen_prefix_is_reported() {
        let (dir, text) = staged_example("screen-prefix");
        let text = set_field(&text, "screen_prefix", "\"fb _\"");

        let err = load_text(&text).expect_err("whitespace should fail");

        assert!(
            err.contains("runtime.screen_prefix"),
            "error should identify the field: {err}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn zero_runtime_and_timing_values_are_reported() {
        let (dir, text) = staged_example("zero-values");
        for (field, expected) in [
            ("max_reply_log_lines", "runtime.max_reply_log_lines"),
            ("timeout", "ping.timeout"),
            ("watchdog_window", "timing.watchdog_window"),
            ("check_grace", "timing.check_grace"),
        ] {
            let modified = set_field(&text, field, "0");
            let error = load_text(&modified).expect_err("zero value must fail");
            assert!(error.contains(expected), "{expected}: {error}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unknown_language_is_reported() {
        let (dir, text) = staged_example("unknown-language");
        // The jar supports German, but this project does not provide that localization.
        let text = set_field(&text, "language", "\"GERMAN\"");

        let err = load_text(&text).expect_err("an unknown language should fail");

        assert!(
            err.contains("i18n.language"),
            "error should identify the field: {err}"
        );
        assert!(
            err.contains("ENGLISH"),
            "error should list valid values: {err}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn zero_start_batch_timing_is_reported() {
        for (field, tag) in [
            ("max_batch_size", "zero-start-batch-size"),
            ("bot_login_interval", "zero-start-interval"),
            ("max_pending_requests", "zero-start-queue-capacity"),
        ] {
            let (dir, text) = staged_example(tag);
            let text = set_field(&text, field, "0");

            let err = load_text(&text).expect_err("zero startup queue values should fail");

            assert!(
                err.contains(&format!("queue.{field}")),
                "error should identify field {field}: {err}"
            );
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// Administrator keys must be Discord user IDs.
    #[test]
    fn admin_key_must_be_user_id() {
        let admins = admins_from("\"abc\" = \"name\"");

        let err = validate_admins(&admins).expect_err("a non-numeric key should fail");

        assert!(
            err.contains("is not a Discord user ID"),
            "error should require a Discord user ID key: {err}"
        );
    }

    /// Administrator names cannot be empty; parsing trims whitespace-only names.
    #[test]
    fn admin_name_must_not_be_empty() {
        let admins = admins_from("\"2878855255\" = \"\"");

        let err = validate_admins(&admins).expect_err("an empty name should fail");

        assert!(
            err.contains("must not be empty"),
            "error should explain that the name is empty: {err}"
        );
    }

    /// Valid lists pass and authorize their Discord user IDs.
    #[test]
    fn good_admins_pass() {
        let admins = admins_from("\"2878855255\" = \"SlanceLenk\"\n\"123456\" = \"alt\"");

        assert!(validate_admins(&admins).is_ok());
        assert!(admins.is_admin(2878855255));
        assert!(admins.is_admin(123456));
    }

    /// Build the private `Admins` type through the TOML loading path.
    fn admins_from(text: &str) -> Admins {
        toml::from_str(text).expect("test administrator list should parse")
    }
}

//! Loads and validates configuration next to the executable, reading it once at startup.

mod constants;
mod fishingbot;
mod parse;
mod schema;
mod validate;

use std::io::ErrorKind;
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;
use std::sync::OnceLock;

use serde::Deserialize;

static MANAGER_CONFIG: OnceLock<Result<ManagerConfig, String>> = OnceLock::new();

pub(crate) use constants::SYNC_COMMAND_NAME;
pub use constants::{Constants, FISHINGBOT_CONFIG_FILE_NAME};
use schema::LogConfig;
pub use schema::{
    Admins, AntiAfkConfig, DiscordConfig, FishingBotConfig, I18nConfig, KeywordsConfig, Paths,
    PingConfig, RuntimeConfig, StartupQueueConfig, TextConfig, TimingConfig,
};

use constants::CONFIG_FILE_NAME;

/// Parsed and validated manager configuration.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ManagerConfig {
    /// Built-in runtime parameters loaded alongside TOML configuration.
    #[serde(skip, default = "constants::defaults")]
    pub constants: Constants,
    /// Configuration path for this run, inferred from the executable location.
    #[serde(skip, default = "default_config_file_path")]
    pub config_file_path: PathBuf,
    /// Discord bot settings.
    pub discord: DiscordConfig,
    /// Disk paths, with filenames resolved relative to `base_dir`.
    pub paths: Paths,
    /// Initial managed game configuration, used only when no game configuration exists.
    pub fishingbot: FishingBotConfig,
    /// Administrator list.
    pub admins: Admins,
    /// Bot log filtering configuration.
    pub keywords: KeywordsConfig,
    /// Program language for Discord-facing text.
    pub i18n: I18nConfig,
    /// Bot runtime parameters.
    pub runtime: RuntimeConfig,
    /// Anti-AFK input and interval parameters.
    pub anti_afk: AntiAfkConfig,
    /// Startup queue batch and cooldown policy.
    pub startup_queue: StartupQueueConfig,
    /// Startup staggering, session checks, shutdown, and watchdog timings.
    pub timing: TimingConfig,
    /// Default `/ping` target.
    pub ping: PingConfig,
    /// Process log level switches.
    pub log: LogConfig,
    /// Customizable help text.
    pub text: TextConfig,
}

/// Derives `config_file_path` from the executable location; failure leaves it empty and loading
/// exits with an error.
fn default_config_file_path() -> PathBuf {
    ManagerConfig::install_dir().map_or_else(|_| PathBuf::new(), |dir| dir.join(CONFIG_FILE_NAME))
}

#[cfg(test)]
pub(crate) fn load_test_config() {
    MANAGER_CONFIG.get_or_init(|| {
        Ok(toml::from_str(include_str!("config/manager.example.toml"))
            .expect("test configuration must parse"))
    });
}

impl ManagerConfig {
    /// Gets the manager configuration, initializing and validating it on first use.
    pub fn get_or_init() -> &'static Self {
        match MANAGER_CONFIG.get_or_init(|| {
                let path = Self::install_dir()?.join(CONFIG_FILE_NAME);
                if Self::create_config_file_when_missing(&path)? {
                    println!(
                        "No configuration file was found. A template was created at {}.\nEdit the template and restart the program.",
                        path.display()
                    );
                    std::process::exit(0);
                }

                println!(
                    "Found the existing configuration file {}. Reading and validating it.",
                    path.display()
                );
                let config_text = std::fs::read_to_string(&path).map_err(|error| {
                    format!(
                        "Failed to read the configuration file {}: {error}",
                        path.display()
                    )
                })?;
                let config = Self::from_toml_text(&config_text)?;
                validate::validate(&config)?;
                Ok(config)
            }) {
            Ok(config) => config,
            Err(message) => crate::runtime::shutdown::shutdown_permanently(message),
        }
    }

    fn create_config_file_when_missing(path: &std::path::Path) -> Result<bool, String> {
        if let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty() && !parent.is_dir())
        {
            return Err(format!(
                "The directory for the configuration file {} does not exist, so the template cannot be created. Ensure that the executable's directory exists and is writable.",
                parent.display()
            ));
        }
        let mut file = match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(constants::PRIVATE_FILE_MODE)
            .open(path)
        {
            Ok(file) => file,
            Err(error) if error.kind() == ErrorKind::AlreadyExists => return Ok(false),
            Err(error) => {
                return Err(format!(
                    "Failed to create the configuration template {}: {error}",
                    path.display()
                ));
            }
        };
        use std::io::Write;
        file.write_all(constants::CONFIG_TEMPLATE.as_bytes())
            .map_err(|error| {
                format!(
                    "Failed to create the configuration template {}: {error}",
                    path.display()
                )
            })?;
        Ok(true)
    }

    pub(crate) fn is_loaded() -> bool {
        MANAGER_CONFIG.get().is_some_and(Result::is_ok)
    }

    /// Returns the executable directory, which also contains configuration and process logs.
    pub fn install_dir() -> Result<PathBuf, String> {
        let exe = std::env::current_exe().map_err(|error| {
            format!(
                "Could not determine the executable path, so the configuration and log directories cannot be located: {error}"
            )
        })?;

        exe.parent().map(PathBuf::from).ok_or_else(|| {
            format!(
                "The executable path {} has no parent directory, so the configuration and log directories cannot be located.",
                exe.display()
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{FixedOffset, TimeZone};

    /// The loaded configuration path is fixed next to the executable.
    #[test]
    fn config_file_path_is_next_to_executable() {
        let config = ManagerConfig::from_toml_text(include_str!("config/manager.example.toml"))
            .expect("example configuration should parse");

        assert_eq!(
            config
                .config_file_path
                .file_name()
                .and_then(|name| name.to_str()),
            Some("manager.toml")
        );
        assert_eq!(
            config.config_file_path.parent(),
            std::env::current_exe()
                .expect("get executable path")
                .parent()
        );
    }

    #[test]
    fn display_time_includes_timezone_and_utc_offset() {
        let config =
            ManagerConfig::from_toml_text(include_str!("config/manager.example.toml")).unwrap();
        let time = FixedOffset::east_opt(8 * 60 * 60)
            .unwrap()
            .with_ymd_and_hms(2026, 11, 25, 22, 16, 16)
            .unwrap();
        assert_eq!(
            time.format(config.constants.display_timestamp_format)
                .to_string(),
            "2026-11-25 22:16:16 (UTC+08:00)"
        );
    }

    #[test]
    fn config_template_is_created_once_and_private() {
        use std::os::unix::fs::PermissionsExt;
        let dir = crate::test_support::temp_test_dir("config-template");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(CONFIG_FILE_NAME);
        assert!(ManagerConfig::create_config_file_when_missing(&path).unwrap());
        assert!(!ManagerConfig::create_config_file_when_missing(&path).unwrap());
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            constants::CONFIG_TEMPLATE
        );
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn missing_config_parent_is_reported() {
        let path =
            crate::test_support::temp_test_dir("missing-config-parent").join(CONFIG_FILE_NAME);
        let error = ManagerConfig::create_config_file_when_missing(&path).unwrap_err();
        assert!(error.contains("does not exist"), "{error}");
    }
}

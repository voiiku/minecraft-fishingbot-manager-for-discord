//! Parses TOML into in-memory configuration, trims strings, and expands paths.
//! Value validation is handled by [`super::validate`].

use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Deserializer};

use crate::text::SupportedLanguage;

use super::schema::Paths;
use super::{CONFIG_FILE_NAME, ManagerConfig};

pub(super) fn deserialize_language<'de, D>(deserializer: D) -> Result<SupportedLanguage, D::Error>
where
    D: Deserializer<'de>,
{
    let name = String::deserialize(deserializer)?;
    SupportedLanguage::from_config_name(&name)
        .map_err(|error| serde::de::Error::custom(format!("config item i18n. {error}")))
}

/// Reads Discord guild IDs as strings, rejecting invalid and duplicate values.
pub(super) fn deserialize_guild_ids<'de, D>(deserializer: D) -> Result<Vec<u64>, D::Error>
where
    D: Deserializer<'de>,
{
    let values = Vec::<String>::deserialize(deserializer)?;
    let mut ids = Vec::with_capacity(values.len());
    let mut seen = std::collections::HashSet::with_capacity(values.len());
    for value in values {
        let id = value
            .parse::<u64>()
            .ok()
            .filter(|id| *id != 0 && value.bytes().all(|byte| byte.is_ascii_digit()))
            .ok_or_else(|| {
                serde::de::Error::custom(format!("invalid Discord guild ID: {value}"))
            })?;
        if !seen.insert(id) {
            return Err(serde::de::Error::custom(format!(
                "duplicate Discord guild ID: {value}"
            )));
        }
        ids.push(id);
    }
    Ok(ids)
}

/// Converts configured seconds to internal milliseconds, rejecting sub-millisecond precision.
pub(super) fn seconds_to_millis<'de, D>(deserializer: D) -> Result<u64, D::Error>
where
    D: Deserializer<'de>,
{
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Seconds {
        Whole(u64),
        Fraction(f64),
    }

    match Seconds::deserialize(deserializer)? {
        Seconds::Whole(seconds) => seconds
            .checked_mul(1000)
            .ok_or_else(|| serde::de::Error::custom("seconds exceed the supported range")),
        Seconds::Fraction(seconds) => {
            let duration = Duration::try_from_secs_f64(seconds).map_err(|_| {
                serde::de::Error::custom("seconds must be finite, non-negative and in range")
            })?;
            let milliseconds =
                duration.as_millis() + u128::from(duration.subsec_nanos() % 1_000_000 >= 500_000);
            if seconds != milliseconds as f64 / 1000.0 {
                return Err(serde::de::Error::custom(
                    "seconds must be an exact multiple of 0.001",
                ));
            }
            u64::try_from(milliseconds)
                .map_err(|_| serde::de::Error::custom("seconds exceed the supported range"))
        }
    }
}

impl ManagerConfig {
    /// Parses configuration and recursively trims string whitespace.
    pub(super) fn from_toml_text(text: &str) -> Result<Self, String> {
        let mut value: toml::Value =
            toml::from_str(text).map_err(|error| Self::parse_failed(&error.to_string()))?;
        trim_string_values(&mut value);

        value
            .try_into()
            .map_err(|error| Self::parse_failed(&error.to_string()))
    }

    /// Standard parse error: filename plus TOML/Serde's own table and field details.
    fn parse_failed(reason: &str) -> String {
        format!(
            "Failed to parse the configuration file {CONFIG_FILE_NAME}:\n{}",
            reason.trim_end(),
        )
    }
}

impl<'de> Deserialize<'de> for Paths {
    /// Parses `[paths]`: `base_dir` must be absolute and the other names relative.
    /// Expands them to runtime absolute paths; `bots_dir` is derived in code.
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        /// The file's `[paths]` table.
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Table {
            base_dir: PathBuf,
            jar: PathBuf,
        }

        let table = Table::deserialize(deserializer)?;

        if !table.base_dir.is_absolute() {
            return Err(serde::de::Error::custom(path_value_invalid(
                "paths.base_dir",
                &table.base_dir.display().to_string(),
                "must be an absolute path",
            )));
        }

        let base_dir = table.base_dir;
        let bots_dir = base_dir.join("bots");
        let jar =
            base_dir.join(require_relative("jar", table.jar).map_err(serde::de::Error::custom)?);

        Ok(Paths {
            base_dir,
            bots_dir,
            jar,
        })
    }
}

/// Ensures a path is a relative name under `base_dir`, not an absolute path.
fn require_relative(field: &str, path: PathBuf) -> Result<PathBuf, String> {
    if path.is_absolute() {
        return Err(path_value_invalid(
            &format!("paths.{field}"),
            &path.display().to_string(),
            "must be a relative path",
        ));
    }

    Ok(path)
}

fn path_value_invalid(field: &str, value: &str, requirement: &str) -> String {
    format!("Invalid config item {field}: `{value}`; {requirement}.")
}

/// Recursively trims all strings; TOML escapes have already been decoded.
fn trim_string_values(value: &mut toml::Value) {
    match value {
        toml::Value::String(raw) => *raw = raw.trim().to_string(),
        toml::Value::Array(items) => items.iter_mut().for_each(trim_string_values),
        toml::Value::Table(table) => table
            .iter_mut()
            .for_each(|(_, item)| trim_string_values(item)),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Deserialize)]
    struct TestTime {
        #[serde(deserialize_with = "seconds_to_millis")]
        value: u64,
    }

    #[test]
    fn seconds_to_millis_preserves_every_millisecond_in_ten_seconds() {
        for milliseconds in 0..10_000 {
            let seconds = format!("{}.{:03}", milliseconds / 1000, milliseconds % 1000);
            let input = format!("value = {seconds}");
            let config: TestTime = toml::from_str(&input).expect("exact milliseconds must parse");
            assert_eq!(config.value, milliseconds, "{input}");
        }
    }

    #[test]
    fn seconds_to_millis_checks_range_and_precision() {
        for (seconds, expected) in [
            ("0", 0),
            ("20", 20_000),
            ("0.001", 1),
            ("0.3", 300),
            ("8388608.001", 8_388_608_001),
            ("123456789012.001", 123_456_789_012_001),
            ("18446744073709551", 18_446_744_073_709_551_000),
        ] {
            let config: TestTime =
                toml::from_str(&format!("value = {seconds}")).expect("valid seconds");
            assert_eq!(config.value, expected, "{seconds}");
        }
        for seconds in [
            "-1",
            "-0.001",
            "inf",
            "nan",
            "0.0005",
            "0.0000000001",
            "1e100",
            "18446744073709552",
        ] {
            assert!(
                toml::from_str::<TestTime>(&format!("value = {seconds}")).is_err(),
                "{seconds} must be rejected"
            );
        }
    }

    /// The example parses, and path fields follow configuration expansion rules.
    #[test]
    fn example_config_parses() {
        let text = include_str!("manager.example.toml");
        let config =
            ManagerConfig::from_toml_text(text).expect("example configuration should parse");

        assert!(!config.ping.default_ping_host.trim().is_empty());
        assert!(config.ping.default_ping_port > 0);
        assert!(config.ping.timeout_ms > 0);
        assert!(!config.keywords.filter_regex.trim().is_empty());
        assert!(!config.text.help.trim().is_empty());
        assert!(config.discord.guild_ids.is_empty());

        // Paths should expand to runtime paths.
        assert_eq!(config.paths.bots_dir, config.paths.base_dir.join("bots"));
        assert!(!config.paths.jar.as_os_str().is_empty());
    }

    #[test]
    fn guild_ids_are_optional_and_validate_string_ids() {
        let example = include_str!("manager.example.toml");
        let without_ids = example.replace("guild_ids = []\n", "");
        assert!(
            ManagerConfig::from_toml_text(&without_ids)
                .unwrap()
                .discord
                .guild_ids
                .is_empty()
        );
        let valid = example.replace(
            "guild_ids = []",
            "guild_ids = [\"123456789012345678\", \"18446744073709551615\"]",
        );
        assert_eq!(
            ManagerConfig::from_toml_text(&valid)
                .unwrap()
                .discord
                .guild_ids,
            [123_456_789_012_345_678, u64::MAX]
        );
        for value in [
            "[\"0\"]",
            "[\"\"]",
            "[\"-1\"]",
            "[\"+1\"]",
            "[\"18446744073709551616\"]",
            "[\"1\", \"01\"]",
            "[123]",
        ] {
            let invalid = example.replace("guild_ids = []", &format!("guild_ids = {value}"));
            let error = ManagerConfig::from_toml_text(&invalid).unwrap_err();
            assert!(error.contains("guild_ids"), "{value}: {error}");
        }
    }

    /// Parse errors must include the configuration filename and invalid field.
    #[test]
    fn parse_error_mentions_field() {
        let text = "[ping]\nhost = \"example.com\"\nport = \"not a port\"\n";
        let err = ManagerConfig::from_toml_text(text).unwrap_err();

        assert!(
            err.contains("manager.toml"),
            "error should identify the filename: {err}"
        );
        assert!(
            err.contains("port"),
            "error should identify the field: {err}"
        );
    }

    /// Unknown fields must report the field and containing table.
    #[test]
    fn unknown_field_is_reported_with_its_table() {
        let text = include_str!("manager.example.toml")
            .replace("[discord]", "[discord]\nguild_id = \"0\"");

        let err = ManagerConfig::from_toml_text(&text).unwrap_err();

        assert!(err.contains("guild_id"), "{err}");
        assert!(
            err.contains("in `discord`"),
            "error should identify the table: {err}"
        );
        assert!(
            err.ends_with('`'),
            "error should not end with a blank line: {err:?}"
        );
    }

    /// Parsing recursively trims strings in tables, arrays, and tables within arrays.
    #[test]
    fn string_values_are_trimmed() {
        let mut value: toml::Value = toml::from_str(
            "top = \"  a  \"\nescaped = \"\\u0020e\\u0020\"\nlist = [\" b \", { deep = \"  c  \" }]\n[table]\nnested = \" d \"\n",
        )
        .expect("raw TOML value tree should parse");

        trim_string_values(&mut value);

        assert_eq!(value["top"].as_str(), Some("a"));
        assert_eq!(value["escaped"].as_str(), Some("e"));
        assert_eq!(value["list"][0].as_str(), Some("b"));
        assert_eq!(value["list"][1]["deep"].as_str(), Some("c"));
        assert_eq!(value["table"]["nested"].as_str(), Some("d"));
    }

    /// Configuration parsing also trims values, so callers need not call `trim()`.
    #[test]
    fn config_values_come_out_trimmed() {
        let example = include_str!("manager.example.toml");
        let text = example.replace(
            "token = \"Paste Your Discord Bot Token Here\"",
            "token = \"  Paste Your Discord Bot Token Here  \"",
        );
        assert_ne!(
            text, example,
            "the token line in the example changed; update this test"
        );

        let config =
            ManagerConfig::from_toml_text(&text).expect("example configuration should parse");

        assert_eq!(config.discord.token, "Paste Your Discord Bot Token Here");
    }
}

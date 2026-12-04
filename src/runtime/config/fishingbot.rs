//! Generates and inspects FishingBot configuration.
use crate::runtime::config::{self, FishingBotConfig};
use crate::text::SupportedLanguage;
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use super::constants::{FISHINGBOT_CONFIG_FILE_NAME, FISHINGBOT_CONFIG_TEMPLATE};

fn managed_values(fishingbot: &FishingBotConfig, language: &str) -> Vec<(&'static str, Value)> {
    let start_text = &fishingbot.start_text;
    vec![
        ("server.ip", json!(&fishingbot.server_ip)),
        ("server.port", json!(fishingbot.server_port)),
        (
            "server.default-protocol",
            json!(&fishingbot.default_protocol),
        ),
        ("auto.auto-reconnect", json!(fishingbot.auto_reconnect)),
        (
            "auto.auto-reconnect-time",
            json!(fishingbot.auto_reconnect_time),
        ),
        ("auto.auto-disconnect", json!(fishingbot.auto_disconnect)),
        (
            "auto.auto-disconnect-players-threshold",
            json!(fishingbot.auto_disconnect_players_threshold),
        ),
        (
            "announces.announce-type-chat",
            json!(&fishingbot.announce_type_chat),
        ),
        (
            "announces.announce-type-console",
            json!(&fishingbot.announce_type_console),
        ),
        ("start-text.enabled", json!(!start_text.is_empty())),
        ("start-text.text", json!(start_text)),
        ("misc.language", json!(language)),
    ]
}

fn set_config_json_path<'a>(root: &mut Value, path: &'a str, value: Value) -> Result<(), &'a str> {
    let (parent_path, key) = path.rsplit_once('.').ok_or(path)?;
    let mut cursor = root;
    for segment in parent_path.split('.') {
        cursor = cursor.get_mut(segment).ok_or(path)?;
    }
    cursor
        .as_object_mut()
        .ok_or(path)?
        .insert(key.to_string(), value);
    Ok(())
}

static FISHINGBOT_CONFIG: OnceLock<Result<PathBuf, String>> = OnceLock::new();

impl FishingBotConfig {
    /// Creates or validates the game-side configuration and returns its path.
    pub fn get_or_init() -> Result<&'static Path, String> {
        let settings = config::ManagerConfig::get_or_init();
        let result = FISHINGBOT_CONFIG.get_or_init(|| {
            let path = settings.paths.base_dir.join(FISHINGBOT_CONFIG_FILE_NAME);
            prepare_fishingbot_config_file(&path, &settings.fishingbot, settings.i18n.language)?;
            Ok(path)
        });
        result.as_deref().map_err(Clone::clone)
    }
}

fn prepare_fishingbot_config_file(
    path: &Path,
    fishingbot: &FishingBotConfig,
    language: SupportedLanguage,
) -> Result<(), String> {
    match fs::metadata(path) {
        Ok(metadata) if metadata.is_file() => verify_fishingbot_config(path, fishingbot, language),
        Ok(_) => Err(format!(
            "failed to write the game-side config {}: path is not a file",
            path.display()
        )),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            write_new_fishingbot_config(path, fishingbot, language)
        }
        Err(error) => Err(format!(
            "failed to write the game-side config {}: {error}",
            path.display()
        )),
    }
}

fn verify_fishingbot_config(
    path: &Path,
    fishingbot: &FishingBotConfig,
    language: SupportedLanguage,
) -> Result<(), String> {
    let contents = fs::read_to_string(path).map_err(|error| {
        format!(
            "failed to read the game-side config {}: {error}",
            path.display()
        )
    })?;
    let existing: Value = serde_json::from_str(&contents).map_err(|error| {
        format!(
            "the game-side config {} is invalid: {error}",
            path.display()
        )
    })?;
    for (field, expected) in managed_values(fishingbot, language.to_config_name()) {
        let actual = value_at(&existing, field);
        if actual != Some(&expected) {
            let message = if let Some(actual) = actual {
                format!(
                    "game-side config {} field {field} does not match the manager config: expected {expected}, found {actual}",
                    path.display()
                )
            } else {
                format!(
                    "game-side config {} is missing managed field {field}; expected {expected}",
                    path.display()
                )
            };
            return Err(message);
        }
    }
    Ok(())
}

/// Creates only missing game-side configuration files.
fn write_new_fishingbot_config(
    path: &Path,
    fishingbot: &FishingBotConfig,
    language: SupportedLanguage,
) -> Result<(), String> {
    let contents = fishingbot_config_json(fishingbot, language)?;
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    let mut file = options.open(path).map_err(|e| {
        format!(
            "failed to write the game-side config {}: {e}",
            path.display()
        )
    })?;
    std::io::Write::write_all(&mut file, contents.as_bytes()).map_err(|e| {
        format!(
            "failed to write the game-side config {}: {e}",
            path.display()
        )
    })?;

    log::info!("wrote the game-side config {}", path.display());

    Ok(())
}

/// Generates game-side configuration from the template, overriding only managed fields.
fn fishingbot_config_json(
    fishingbot: &FishingBotConfig,
    language: SupportedLanguage,
) -> Result<String, String> {
    let mut fishingbot_config: Value = serde_json::from_str(FISHINGBOT_CONFIG_TEMPLATE)
        .map_err(|error| format!("the bundled game-side config template is unusable: {error}"))?;
    for (path, value) in managed_values(fishingbot, language.to_config_name()) {
        set_json_path(&mut fishingbot_config, path, value)?;
    }
    serde_json::to_string_pretty(&fishingbot_config)
        .map_err(|error| format!("failed to serialize the game-side config: {error}"))
}

/// Replaces an existing dotted path in the template, returning an error if it is absent.
fn set_json_path(root: &mut Value, path: &str, value: Value) -> Result<(), String> {
    set_config_json_path(root, path, value).map_err(|path| {
        format!(
            "tried to find {path} in the game-side config template, but that path does not exist"
        )
    })
}

fn value_at<'a>(root: &'a Value, path: &str) -> Option<&'a Value> {
    let mut cursor = root;
    for segment in path.split('.') {
        cursor = cursor.get(segment)?;
    }
    Some(cursor)
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::test_support::temp_test_dir;

    /// Fixed test configuration independent of `[fishingbot]` parsing.
    fn sample_fishingbot_config() -> FishingBotConfig {
        FishingBotConfig {
            server_ip: "127.0.0.1".to_string(),
            server_port: 25565,
            default_protocol: "AUTOMATIC".to_string(),
            auto_reconnect: true,
            auto_reconnect_time: 30,
            auto_disconnect: true,
            auto_disconnect_players_threshold: 50,
            raw_log_discard_path: "/dev/null".to_string(),
            start_text: vec!["/home fishing".to_string()],
            announce_type_console: "NONE".to_string(),
            announce_type_chat: "NONE".to_string(),
        }
    }

    /// The template must be complete and contain every managed path.
    ///
    /// Upstream key changes fail this test; update the template with a newly generated default
    /// `config.json`, then update `managed_values` and generation code.
    #[test]
    fn template_holds_every_managed_path() {
        let template = template_value();

        for path in managed_paths() {
            assert!(
                value_at(&template, path).is_some(),
                "template is missing {path}; update it and the generation code for the upstream schema"
            );
        }
    }

    /// Generated data must equal the template plus managed keys.
    /// This guarantees a complete configuration without relying on the jar to fill gaps.
    #[test]
    fn generated_config_differs_from_template_only_in_managed_paths() {
        let template = template_value();
        let generated = serde_json::from_str(
            &fishingbot_config_json(&sample_fishingbot_config(), SupportedLanguage::English)
                .unwrap(),
        )
        .expect("generated JSON should be valid");

        for (path, template_value) in leaf_paths(&template) {
            if managed_paths().contains(&path.as_str()) {
                continue;
            }

            assert_eq!(
                value_at(&generated, &path),
                Some(&template_value),
                "{path} is unmanaged but differs from the template"
            );
        }

        // Managed fields use configuration values.
        assert_eq!(value_at(&generated, "server.ip").unwrap(), "127.0.0.1");
        assert_eq!(value_at(&generated, "server.port").unwrap(), 25565);
        assert_eq!(
            value_at(&generated, "server.default-protocol").unwrap(),
            "AUTOMATIC"
        );
        assert_eq!(value_at(&generated, "auto.auto-reconnect").unwrap(), true);
        assert_eq!(
            value_at(&generated, "auto.auto-reconnect-time").unwrap(),
            30
        );
        assert_eq!(value_at(&generated, "misc.language").unwrap(), "ENGLISH");
        assert_eq!(
            value_at(&generated, "start-text.text").unwrap(),
            &json!(["/home fishing"])
        );
        assert_eq!(value_at(&generated, "account.mail").unwrap(), "");
        assert_eq!(value_at(&generated, "logs.log-count").unwrap(), 1);
    }

    /// Verify generated managed fields and an empty startup command list.
    #[test]
    fn values_come_from_the_config_table() {
        let fishingbot = FishingBotConfig {
            server_ip: "play.example.com".to_string(),
            server_port: 25599,
            default_protocol: "1.20.4".to_string(),
            auto_reconnect: false,
            auto_reconnect_time: 7,
            auto_disconnect: false,
            auto_disconnect_players_threshold: 12,
            raw_log_discard_path: "/dev/null".to_string(),
            start_text: Vec::new(),
            announce_type_console: "ALL".to_string(),
            announce_type_chat: "ONLY_BOOKS".to_string(),
        };

        let generated = serde_json::from_str(
            &fishingbot_config_json(&fishingbot, SupportedLanguage::English).expect("serialize"),
        )
        .expect("generated JSON should be valid");

        assert_eq!(
            value_at(&generated, "server.ip").unwrap(),
            "play.example.com"
        );
        assert_eq!(value_at(&generated, "server.port").unwrap(), 25599);
        assert_eq!(
            value_at(&generated, "server.default-protocol").unwrap(),
            "1.20.4"
        );
        assert_eq!(value_at(&generated, "auto.auto-reconnect").unwrap(), false);
        assert_eq!(value_at(&generated, "auto.auto-reconnect-time").unwrap(), 7);
        assert_eq!(value_at(&generated, "auto.auto-disconnect").unwrap(), false);
        assert_eq!(
            value_at(&generated, "auto.auto-disconnect-players-threshold").unwrap(),
            12
        );
        assert_eq!(
            value_at(&generated, "announces.announce-type-console").unwrap(),
            "ALL"
        );
        assert_eq!(
            value_at(&generated, "announces.announce-type-chat").unwrap(),
            "ONLY_BOOKS"
        );
        assert_eq!(value_at(&generated, "start-text.enabled").unwrap(), false);
        assert_eq!(value_at(&generated, "start-text.text").unwrap(), &json!([]));
    }

    #[test]
    fn matching_fishingbot_config_is_preserved() {
        let dir = temp_test_dir("preserve-game-config");
        fs::create_dir_all(&dir).expect("create temporary directory");
        let path = dir.join("config.json");
        let generated =
            fishingbot_config_json(&sample_fishingbot_config(), SupportedLanguage::English)
                .unwrap();
        let mut custom: Value = serde_json::from_str(&generated).unwrap();
        custom["custom"] = json!({ "keep": true });
        fs::write(&path, serde_json::to_string_pretty(&custom).unwrap())
            .expect("write existing file");
        let old = fs::read_to_string(&path).unwrap();

        prepare_fishingbot_config_file(
            &path,
            &sample_fishingbot_config(),
            SupportedLanguage::English,
        )
        .expect("existing file must be retained");
        assert_eq!(fs::read_to_string(&path).unwrap(), old);

        fs::remove_dir_all(&dir).expect("remove temporary directory");
    }

    #[test]
    fn mismatched_fishingbot_config_is_rejected_without_modification() {
        let dir = temp_test_dir("mismatched-game-config");
        fs::create_dir_all(&dir).expect("create temporary directory");
        let path = dir.join("config.json");
        let mut existing: Value = serde_json::from_str(
            &fishingbot_config_json(&sample_fishingbot_config(), SupportedLanguage::English)
                .unwrap(),
        )
        .unwrap();
        existing["server"]["port"] = json!(25566);
        let original = serde_json::to_string_pretty(&existing).unwrap();
        fs::write(&path, &original).unwrap();

        let error = prepare_fishingbot_config_file(
            &path,
            &sample_fishingbot_config(),
            SupportedLanguage::English,
        )
        .expect_err("mismatch must fail");
        assert!(error.contains("server.port"), "{error}");
        assert_eq!(fs::read_to_string(&path).unwrap(), original);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn missing_managed_field_is_rejected() {
        let dir = temp_test_dir("missing-managed-game-field");
        fs::create_dir_all(&dir).expect("create temporary directory");
        let path = dir.join("config.json");
        let mut existing: Value = serde_json::from_str(
            &fishingbot_config_json(&sample_fishingbot_config(), SupportedLanguage::English)
                .unwrap(),
        )
        .unwrap();
        existing["auto"]
            .as_object_mut()
            .unwrap()
            .remove("auto-disconnect");
        fs::write(&path, serde_json::to_string_pretty(&existing).unwrap()).unwrap();

        let error = prepare_fishingbot_config_file(
            &path,
            &sample_fishingbot_config(),
            SupportedLanguage::English,
        )
        .expect_err("missing managed field must fail");
        assert!(error.contains("auto.auto-disconnect"), "{error}");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn invalid_existing_fishingbot_json_is_rejected() {
        let dir = temp_test_dir("invalid-game-config");
        fs::create_dir_all(&dir).expect("create temporary directory");
        let path = dir.join("config.json");
        fs::write(&path, "{").unwrap();

        let error = prepare_fishingbot_config_file(
            &path,
            &sample_fishingbot_config(),
            SupportedLanguage::English,
        )
        .expect_err("invalid JSON must fail");
        assert!(error.contains("is invalid"), "{error}");
        fs::remove_dir_all(dir).unwrap();
    }

    /// Generate a complete template configuration when the file is missing.
    #[test]
    fn missing_fishingbot_config_is_created_from_template() {
        let dir = temp_test_dir("write-game-config");
        fs::create_dir_all(&dir).expect("create temporary directory");
        let path = dir.join("config.json");

        write_new_fishingbot_config(
            &path,
            &sample_fishingbot_config(),
            SupportedLanguage::English,
        )
        .expect("write configuration");

        let written = fs::read_to_string(&path).expect("read generated configuration");
        assert_eq!(
            written,
            fishingbot_config_json(&sample_fishingbot_config(), SupportedLanguage::English,)
                .expect("generate")
        );

        let written: Value =
            serde_json::from_str(&written).expect("generated data should be valid JSON");
        assert_eq!(value_at(&written, "server.ip").unwrap(), "127.0.0.1");
        fs::remove_dir_all(&dir).expect("remove temporary directory");
    }

    /// Missing template paths must appear in errors that signal upstream key changes.
    #[test]
    fn missing_template_path_reports_the_path() {
        let mut template = json!({ "server": {} });

        let err = set_json_path(&mut template, "misc.language", json!("ENGLISH"))
            .expect_err("a template without the misc table should fail");

        assert!(
            err.contains("misc.language"),
            "error should identify the path: {err}"
        );
    }

    /// Parse the template into a value for path-based lookups independent of key order.
    fn template_value() -> Value {
        serde_json::from_str(FISHINGBOT_CONFIG_TEMPLATE).expect("template should be valid JSON")
    }

    /// Managed paths for tests come from the generation source to prevent drift.
    fn managed_paths() -> Vec<&'static str> {
        managed_values(
            &sample_fishingbot_config(),
            SupportedLanguage::English.to_config_name(),
        )
        .iter()
        .map(|(path, _)| *path)
        .collect()
    }

    /// Retrieve a value by dotted path for tests.
    /// Flatten leaves, treating arrays as one leaf, to compare unmanaged values.
    fn leaf_paths(root: &Value) -> Vec<(String, Value)> {
        let mut collected = Vec::new();
        collect_leaves(root, "", &mut collected);

        collected
    }

    fn collect_leaves(node: &Value, prefix: &str, collected: &mut Vec<(String, Value)>) {
        match node {
            Value::Object(object) => {
                for (key, child) in object {
                    let path = if prefix.is_empty() {
                        key.clone()
                    } else {
                        format!("{prefix}.{key}")
                    };
                    collect_leaves(child, &path, collected);
                }
            }
            // Treat arrays as one leaf; the managed `start-text.text` value is an array.
            leaf => collected.push((prefix.to_string(), leaf.clone())),
        }
    }
}

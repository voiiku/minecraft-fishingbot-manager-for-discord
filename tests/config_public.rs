//! Integration tests for configuration structure and path expansion.

mod common;

use minecraft_fishingbot_manager_for_discord::runtime::config::{Admins, ManagerConfig, Paths};
use std::path::PathBuf;

#[test]
fn manager_creates_config_next_to_executable() {
    let root = common::temp_dir("manager-config-name");
    let install_dir = root.join("install");
    std::fs::create_dir(&install_dir).unwrap();
    let executable = install_dir.join("manager");
    std::fs::copy(
        env!("CARGO_BIN_EXE_minecraft-fishingbot-manager-for-discord"),
        &executable,
    )
    .unwrap();
    let output = std::process::Command::new(&executable)
        .current_dir(&root)
        .output()
        .expect("run manager");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        std::fs::read_to_string(install_dir.join("manager.toml")).unwrap(),
        common::example_config()
    );
    common::remove_dir(&root);
}

#[test]
fn example_help_fits_and_includes_batch_commands() {
    let config: ManagerConfig = toml::from_str(common::example_config()).unwrap();
    assert!(config.text.help.contains("/anti-afk"));
    assert!(config.text.help.contains("/commandall"));
    assert!(config.text.help.contains("/pauseall"));
    assert!(config.text.help.contains("/unpauseall"));

    let catalog: toml::Table =
        toml::from_str(include_str!("../src/text/languages/en_us.toml")).unwrap();
    let reply = format!(
        "{}:\n=======================\n\n{}:\n{}",
        catalog["help_title"].as_str().unwrap(),
        catalog["report_content_label"].as_str().unwrap(),
        config.text.help
    );
    assert!(
        reply.encode_utf16().count() <= config.constants.max_reply_chars,
        "example help must fit without truncation"
    );
}

#[test]
fn timing_config_accepts_seconds_with_millisecond_precision() {
    let example: toml::Value = toml::from_str(common::example_config()).unwrap();
    type TimingField = (&'static str, &'static str, fn(&ManagerConfig) -> u64);
    let fields: [TimingField; 7] = [
        ("ping", "timeout", |config| config.ping.timeout_ms),
        ("startup_queue", "bot_login_interval", |config| {
            config.startup_queue.bot_login_interval_ms
        }),
        ("startup_queue", "batch_login_interval", |config| {
            config.startup_queue.batch_login_interval_ms
        }),
        ("timing", "check_grace", |config| {
            config.timing.check_grace_ms
        }),
        ("timing", "stop_grace", |config| config.timing.stop_grace_ms),
        ("timing", "stop_settle", |config| {
            config.timing.stop_settle_ms
        }),
        ("timing", "watchdog_window", |config| {
            config.timing.watchdog_window_ms
        }),
    ];

    for (table, field, get_value) in fields {
        for (value, expected) in [("0.001", 1), ("0.3", 300), ("1.001", 1001), ("20", 20000)] {
            let mut input = example.clone();
            let parsed: toml::Value = toml::from_str(&format!("value = {value}")).unwrap();
            input[table][field] = parsed["value"].clone();
            let config: ManagerConfig = input.try_into().expect("valid seconds must parse");
            assert_eq!(get_value(&config), expected, "{table}.{field} = {value}");
        }

        for value in [
            "-1",
            "-0.1",
            "nan",
            "inf",
            "0.0005",
            "0.0000000001",
            "1e100",
        ] {
            let mut input = example.clone();
            let parsed: toml::Value = toml::from_str(&format!("value = {value}")).unwrap();
            input[table][field] = parsed["value"].clone();
            let result: Result<ManagerConfig, _> = input.try_into();
            assert!(result.is_err(), "{table}.{field} = {value} must fail");
        }
    }
}

#[test]
fn anti_afk_table_and_all_fields_are_required() {
    let example: toml::Value = toml::from_str(common::example_config()).unwrap();
    let mut missing_table = example.clone();
    missing_table.as_table_mut().unwrap().remove("anti_afk");
    let result: Result<ManagerConfig, _> = missing_table.try_into();
    let error = result.unwrap_err();
    assert!(error.to_string().contains("anti_afk"), "{error}");

    for field in ["command", "execution_interval", "max_concurrent_targets"] {
        let mut missing_field = example.clone();
        missing_field["anti_afk"]
            .as_table_mut()
            .unwrap()
            .remove(field);
        let result: Result<ManagerConfig, _> = missing_field.try_into();
        let error = result.unwrap_err();
        assert!(error.to_string().contains(field), "{error}");
    }
}

#[test]
fn screen_operation_concurrency_is_required() {
    let mut example: toml::Value = toml::from_str(common::example_config()).unwrap();
    example["runtime"]
        .as_table_mut()
        .unwrap()
        .remove("screen_operation_concurrency");
    let result: Result<ManagerConfig, _> = example.try_into();
    let error = result.unwrap_err();
    assert!(error.to_string().contains("screen_operation_concurrency"));
}

/// ManagerConfig parsing fails when a required table is missing.
#[test]
fn missing_required_table_is_rejected() {
    let mut example: toml::Value = toml::from_str(common::example_config()).unwrap();
    example.as_table_mut().unwrap().remove("ping");
    let error = example.try_into::<ManagerConfig>().unwrap_err();
    assert!(error.to_string().contains("ping"), "{error}");
}

/// ManagerConfig parsing fails on unknown fields.
#[test]
fn unknown_field_is_rejected() {
    let example: toml::Value = toml::from_str(common::example_config()).unwrap();
    for table in [None, Some("runtime"), Some("paths"), Some("fishingbot")] {
        let mut input = example.clone();
        let target = match table {
            Some(table) => input[table].as_table_mut().unwrap(),
            None => input.as_table_mut().unwrap(),
        };
        target.insert("unknown_field".into(), toml::Value::Integer(1));
        let error = input.try_into::<ManagerConfig>().unwrap_err();
        assert!(error.to_string().contains("unknown_field"), "{error}");
    }
}

/// Every example config key must appear as inline code in the config docs.
#[test]
fn every_example_key_is_documented() {
    let docs = include_str!("../docs/config.md");
    let example: toml::Table = toml::from_str(common::example_config()).unwrap();
    for (table, values) in example {
        if table == "admins" {
            continue;
        }
        for key in values.as_table().expect("config table").keys() {
            assert!(
                docs.contains(&format!("`{key}`")),
                "configuration key {table}.{key} is missing from docs/config.md"
            );
        }
    }
}

/// Expands relative paths from `base_dir` and derives `bots_dir`.
#[test]
fn paths_expand_relative_to_base_dir() {
    let base_dir = absolute("srv/fishbot/data");
    let paths = read_paths(&base_dir.display().to_string(), "FishingBot.jar")
        .expect("valid paths must parse");

    assert_eq!(paths.base_dir, base_dir);
    assert_eq!(paths.bots_dir, base_dir.join("bots"));
    assert_eq!(paths.jar, base_dir.join("FishingBot.jar"));
}

/// The admin list supports Discord user ID lookup and retains display names.
#[test]
fn admins_lookup_by_user_id() {
    let admins: Admins =
        toml::from_str("\"2878855255\" = \"SlanceLenk\"").expect("parse administrator list");

    assert!(admins.is_admin(2878855255));
    assert!(!admins.is_admin(123456));
    assert!(!admins.is_empty());
    assert!(
        admins
            .iter()
            .any(|(user_id, name)| user_id == "2878855255" && name == "SlanceLenk")
    );
}

/// `base_dir` must be absolute.
#[test]
fn relative_base_dir_is_rejected() {
    let error = read_paths("fishingbots", "FishingBot.jar")
        .expect_err("relative base_dir must be rejected");
    assert!(error.contains("absolute path"), "{error}");
}

/// `jar` must be a relative path.
#[test]
fn absolute_jar_is_rejected() {
    let base_dir = absolute("srv/fishbot/data").display().to_string();

    let error = read_paths(
        &base_dir,
        &absolute("opt/FishingBot.jar").display().to_string(),
    )
    .expect_err("absolute jar must be rejected");
    assert!(error.contains("relative path"), "{error}");
}

/// Builds an absolute path for tests.
fn absolute(path: &str) -> PathBuf {
    PathBuf::from(format!("/{path}"))
}

/// Deserializes paths in the config file's `[paths]` table format.
fn read_paths(base_dir: &str, jar: &str) -> Result<Paths, String> {
    let text = format!("base_dir = {base_dir:?}\njar = {jar:?}\n");

    toml::from_str(&text).map_err(|error| error.to_string())
}

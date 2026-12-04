//! Shared unit test helpers, imported by lib.rs only during tests.

use std::path::PathBuf;

pub const TEST_CONFIG_FILE_NAME: &str = "manager.toml";

/// Returns a clean temporary test directory for the current process.
pub fn temp_test_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "minecraft-fishingbot-manager-for-discord-{name}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);

    dir
}

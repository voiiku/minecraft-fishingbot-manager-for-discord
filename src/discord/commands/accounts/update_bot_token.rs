//! `/token`: writes a bot's refresh-token file.
//!
//! The command layer collects the token through a modal and passes it unchanged.

use crate::discord::commands::permissions::permitted_bot_dir_entry;
use std::fs;
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;

use crate::runtime::bot_dirs::token_file_path;
use crate::runtime::config;
use crate::runtime::screen::refusal_if_not_stopped;

/// Checks permissions and writes the refresh token; active or queued bots must be stopped first.
pub fn update_bot_token(name: &str, raw_token: String, caller_id: u64) -> Result<String, String> {
    let bot_dir_entry = permitted_bot_dir_entry(name, caller_id)?;
    let bot_name: &str = &bot_dir_entry.bot_name;

    refusal_if_not_stopped(&bot_dir_entry)?;

    let token_file_path = token_file_path(&bot_dir_entry.bot_dir_path);

    write_token_file(
        &token_file_path,
        &raw_token,
        config::ManagerConfig::get_or_init()
            .constants
            .private_file_mode,
    )
    .map_err(|e| crate::text!("bot_token_write_failed", bot_name, e))?;

    let message = crate::text!("bot_token_updated", bot_name);
    log::info!("{message}");
    Ok(message)
}

/// Creates or replaces the refresh-token file with `0600` permissions.
fn write_token_file(path: &Path, raw_token: &str, mode: u32) -> std::io::Result<()> {
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create(true)
        // Restrict permissions before truncating to avoid modifying an overly permissive file.
        .truncate(false)
        .mode(mode)
        .open(path)?;

    file.set_permissions(fs::Permissions::from_mode(mode))?;
    file.set_len(0)?;
    file.write_all(raw_token.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// New and overwritten files are restricted to owner read/write.
    #[test]
    fn token_file_is_private_when_created_and_overwritten() {
        let dir = crate::test_support::temp_test_dir("manual-token-permissions");
        fs::create_dir_all(&dir).expect("create temporary directory");
        let path = dir.join("refreshToken");

        write_token_file(&path, "first token", 0o600).expect("create token file");
        let created_mode = fs::metadata(&path)
            .expect("read new token file metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(created_mode, 0o600);

        fs::set_permissions(&path, fs::Permissions::from_mode(0o644))
            .expect("relax test file permissions");
        write_token_file(&path, "new refresh token\n", 0o600).expect("securely write token");

        let permissions = fs::metadata(&path)
            .expect("read token file metadata")
            .permissions();
        assert_eq!(permissions.mode() & 0o777, 0o600);
        assert_eq!(
            fs::read_to_string(&path).expect("read token file"),
            "new refresh token\n"
        );

        let _ = fs::remove_dir_all(&dir);
    }
}

use crate::runtime::bot_dirs::create_bot_dir;

/// Adds a bot and creates its data directory (`/bot add`).
pub fn add_bot(raw_bot_name: &str, caller_id: u64) -> Result<String, String> {
    match create_bot_dir(raw_bot_name, caller_id) {
        // Use the actual sanitized directory name in replies and background logs.
        Ok(bot_dir_entry) => {
            log::info!("{}", crate::text!("bot_added", bot_dir_entry.bot_name));
            Ok(crate::text!("bot_add_succeeded", bot_dir_entry.bot_name))
        }
        Err(message) => {
            log::warn!(
                "{}",
                crate::text!("bot_add_failed_log_message", raw_bot_name, message)
            );
            Err(crate::text!("bot_add_failed", raw_bot_name, message))
        }
    }
}

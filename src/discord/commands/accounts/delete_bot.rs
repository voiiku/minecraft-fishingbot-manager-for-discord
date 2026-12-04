use crate::discord::commands::permissions::permitted_bot_dir_entry;
use crate::runtime::screen::refusal_if_not_stopped;

pub fn delete_bot(name: &str, caller_id: u64) -> Result<String, String> {
    let bot_dir_entry = permitted_bot_dir_entry(name, caller_id)?;
    let bot_name: &str = &bot_dir_entry.bot_name;

    // Queued startup requests may also access this directory.
    refusal_if_not_stopped(&bot_dir_entry)?;

    let remove_result = match std::fs::remove_dir_all(&bot_dir_entry.bot_dir_path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        result => result,
    };
    remove_result.map_err(|e| {
        log::warn!(
            "{}",
            crate::text!("bot_delete_failed_log_message", bot_name, e)
        );
        crate::text!("bot_delete_failed", bot_name, e)
    })?;

    log::info!("{}", crate::text!("bot_deleted", bot_name));
    Ok(crate::text!("bot_delete_succeeded", bot_name))
}

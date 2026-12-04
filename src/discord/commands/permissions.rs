//! Authorization and synchronization locks for Discord commands.

use crate::runtime::bot_dirs::BotDirEntry;
use crate::runtime::config::ManagerConfig;

static COMMAND_SYNC_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

pub(crate) fn require_admin(caller_id: u64) -> Result<(), String> {
    let config = ManagerConfig::get_or_init();
    if config.admins.is_admin(caller_id) {
        Ok(())
    } else {
        Err(crate::text!("admin_required", caller_id))
    }
}

pub(crate) fn permitted_bot_dir_entry(name: &str, caller_id: u64) -> Result<BotDirEntry, String> {
    let bot = BotDirEntry::find_by_name(name)?;
    let config = ManagerConfig::get_or_init();
    if caller_id == bot.owner_id || config.admins.is_admin(caller_id) {
        Ok(bot)
    } else {
        Err(crate::text!("bot_dir_not_found", bot.bot_name))
    }
}

pub fn begin_command_sync(caller_id: u64) -> Result<tokio::sync::MutexGuard<'static, ()>, String> {
    require_admin(caller_id)?;
    COMMAND_SYNC_LOCK
        .try_lock()
        .map_err(|_| crate::text!("command_sync_in_progress").to_string())
}

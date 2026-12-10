mod check_server;
mod help;
mod ping_server;
mod read_bot_log;
mod show_admins;
mod show_all_bots;
mod show_bot_config;
mod show_my_bots;
mod show_status;

pub use check_server::check_server;
pub use help::help;
pub use ping_server::ping_server;
pub use read_bot_log::{BotLogView, read_bot_log};
pub use show_admins::show_admins;
pub use show_all_bots::show_all_bots;
pub use show_bot_config::{FishingbotConfigView, show_bot_config};
pub use show_my_bots::show_my_bots;
pub use show_status::{StatusPage, show_status};

use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

pub(super) fn process_elapsed_seconds(pid: u32) -> Option<u64> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let after_comm = stat.rsplit(')').next()?;
    let starttime: u64 = after_comm.split_whitespace().nth(19)?.parse().ok()?;
    let start_epoch = system_boot_time()?.checked_add(starttime / 100)?;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs();
    Some(now.saturating_sub(start_epoch))
}

fn system_boot_time() -> Option<u64> {
    let stat = fs::read_to_string("/proc/stat").ok()?;
    stat.lines().find_map(|line| {
        line.strip_prefix("btime ")
            .and_then(|rest| rest.trim().parse().ok())
    })
}

pub(super) fn format_uptime(total_secs: u64) -> String {
    let days = total_secs / 86_400;
    let hours = (total_secs % 86_400) / 3_600;
    let minutes = (total_secs % 3_600) / 60;
    format!("{days}d-{hours}h-{minutes}m")
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn boot_time_is_readable() {
        assert!(system_boot_time().is_some());
    }

    #[test]
    fn uptime_uses_fixed_day_hour_minute_units() {
        assert_eq!(format_uptime(86_400 + 3_600 + 5 * 60), "1d-1h-5m");
        assert_eq!(format_uptime(59), "0d-0h-0m");
        assert_eq!(format_uptime(61), "0d-0h-1m");
    }

    #[test]
    fn current_process_uptime_is_readable() {
        assert!(process_elapsed_seconds(std::process::id()).is_some());
    }
}

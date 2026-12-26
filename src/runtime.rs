//! Runtime configuration, bot sessions, process management, and shared file operations.

pub(crate) mod anti_afk;
pub mod bot_dirs;
pub(crate) mod bot_status;
pub(crate) mod concurrency;
pub mod config;
pub mod log;
pub(crate) mod screen;
pub mod shutdown;
pub mod startup_queue;

pub(crate) fn format_seconds(duration: std::time::Duration) -> String {
    let seconds = duration.as_secs();
    let nanos = duration.subsec_nanos();
    if nanos == 0 {
        seconds.to_string()
    } else {
        format!("{seconds}.{:09}", nanos)
            .trim_end_matches('0')
            .to_string()
    }
}

/// Initializes runtime components in order and exits on permanent errors.
pub fn initialize() {
    config::ManagerConfig::get_or_init();
    let _ = log::ProcessLog::get_or_init();
    if let Err(message) = startup_queue::StartupQueue::get_or_init() {
        shutdown::shutdown_permanently(&message);
    }
    if let Err(message) = config::FishingBotConfig::get_or_init() {
        shutdown::shutdown_permanently(&message);
    }
}

#[cfg(test)]
mod tests {
    use super::format_seconds;
    use std::time::Duration;

    #[test]
    fn duration_formatting_preserves_precision() {
        assert_eq!(format_seconds(Duration::from_millis(1)), "0.001");
        assert_eq!(format_seconds(Duration::from_millis(1_250)), "1.25");
        assert_eq!(
            format_seconds(Duration::new(u64::MAX, 1)),
            "18446744073709551615.000000001"
        );
    }
}

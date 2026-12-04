//! Unified entry point for process logs, bot logs, and log-file operations.

mod file;
mod fishingbot;
mod process;

pub(crate) use file::read_last_lines_after;
pub use file::{create_timestamped_log_file, read_last_lines};
pub(crate) use fishingbot::{create_bot_log_file, latest_log_path, reset_fishingbot_raw_logs_dir};
pub use process::ProcessLog;

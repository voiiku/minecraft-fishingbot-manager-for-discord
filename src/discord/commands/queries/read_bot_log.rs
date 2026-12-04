use crate::discord::commands::permissions::permitted_bot_dir_entry;
use crate::runtime::config;
use crate::runtime::log::latest_log_path;
use crate::runtime::log::read_last_lines;

/// `/log` attachment data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BotLogView {
    /// Log filename (also used as the attachment filename).
    pub file_name: String,
    /// Last N lines, trimmed to the attachment size limit.
    pub lines: Vec<String>,
    /// Number of earliest lines removed.
    pub dropped_line_count: usize,
}

/// Checks permissions and reads the last N lines of the latest log.
pub fn read_bot_log(name: &str, lines: Option<i64>, caller_id: u64) -> Result<BotLogView, String> {
    let bot_dir_entry = permitted_bot_dir_entry(name, caller_id)?;
    let bot_name: &str = &bot_dir_entry.bot_name;

    let settings = config::ManagerConfig::get_or_init();
    let line_count = match lines {
        None => settings.constants.default_log_lines,
        Some(n) => usize::try_from(n)
            .ok()
            .filter(|&n| n > 0)
            .ok_or_else(|| crate::text!("command_log_lines_usage").to_string())?,
    };
    let target_line_count = line_count.min(settings.runtime.max_reply_log_lines);

    // Read only the latest log.
    let Some(target_log_path) = latest_log_path(&bot_dir_entry.bot_dir_path) else {
        return Err(crate::text!("bot_log_missing", bot_name));
    };

    // Keep only the last N lines.
    let log_lines = read_last_lines(&target_log_path, target_line_count)?;

    // Use the log filename for the attachment.
    let Some(file_name) = target_log_path.file_name() else {
        return Err(crate::text!("bot_log_missing", bot_name));
    };
    let file_name = file_name.to_string_lossy().into_owned();

    Ok(cap_attachment_size(
        file_name,
        log_lines,
        config::ManagerConfig::get_or_init()
            .constants
            .max_attachment_bytes,
    ))
}

/// Trims the oldest log lines to fit the attachment size limit.
fn cap_attachment_size(file_name: String, lines: Vec<String>, max_bytes: usize) -> BotLogView {
    let total_bytes: usize = lines.iter().map(|line| line.len() + 1).sum();
    if total_bytes <= max_bytes {
        return BotLogView {
            file_name,
            lines,
            dropped_line_count: 0,
        };
    }

    let mut kept_lines: Vec<String> = Vec::with_capacity(lines.len());
    let mut kept_bytes = 0usize;
    for line in lines.iter().rev() {
        let line_bytes = line.len() + 1;
        if kept_bytes + line_bytes > max_bytes {
            break;
        }
        kept_bytes += line_bytes;
        kept_lines.push(line.clone());
    }
    kept_lines.reverse();

    let dropped_line_count = lines.len() - kept_lines.len();
    BotLogView {
        file_name,
        lines: kept_lines,
        dropped_line_count,
    }
}

#[cfg(test)]
mod view_tests {
    use super::*;

    /// Keep every line when the log is below the limit.
    #[test]
    fn small_log_is_kept_as_is() {
        let lines = vec!["first line".to_string(), "second line".to_string()];

        let log_view =
            cap_attachment_size("2026-01-01-00-00-00.log".to_string(), lines.clone(), 1024);

        assert_eq!(log_view.file_name, "2026-01-01-00-00-00.log");
        assert_eq!(log_view.lines, lines);
        assert_eq!(log_view.dropped_line_count, 0);
    }

    /// Drop the oldest lines first when the log exceeds the limit.
    #[test]
    fn oversized_log_drops_the_oldest_lines() {
        let lines = vec!["1111".to_string(), "2222".to_string(), "3333".to_string()];

        let log_view = cap_attachment_size("big.log".to_string(), lines, 11);

        assert_eq!(log_view.lines, vec!["2222".to_string(), "3333".to_string()]);
        assert_eq!(log_view.dropped_line_count, 1);
    }

    /// Return no content and count all lines as dropped when none fits.
    #[test]
    fn nothing_fits_reports_every_line_as_dropped() {
        let lines = vec!["1111".to_string(), "2222".to_string()];

        let log_view = cap_attachment_size("big.log".to_string(), lines, 3);

        assert!(log_view.lines.is_empty());
        assert_eq!(log_view.dropped_line_count, 2);
    }
}

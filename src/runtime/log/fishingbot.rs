//! Creates and selects FishingBot logs and prepares raw-log directories.

use super::file::create_timestamped_log_file;
use crate::runtime::config;
use chrono::NaiveDateTime;
use std::fs;
use std::path::{Path, PathBuf};

fn bot_logs_dir(bot_dir: &Path) -> PathBuf {
    bot_dir.join(config::ManagerConfig::get_or_init().constants.bot_logs_dir)
}

fn bot_log_time(file_name: &str, format: &str) -> Option<NaiveDateTime> {
    let time_part = file_name.strip_suffix(".log")?;
    let timestamp = NaiveDateTime::parse_from_str(time_part, format).ok()?;
    (timestamp.format(format).to_string() == time_part).then_some(timestamp)
}

fn latest_log_file_name<'a>(candidate_file_names: &'a [String], format: &str) -> Option<&'a str> {
    candidate_file_names
        .iter()
        .filter_map(|file_name| {
            bot_log_time(file_name, format).map(|time| (time, file_name.as_str()))
        })
        .max_by_key(|(time, _)| *time)
        .map(|(_, file_name)| file_name)
}

pub(crate) fn create_bot_log_file(bot_dir: &Path) -> Result<PathBuf, String> {
    let first_line = crate::text!("bot_log_first_line");
    create_timestamped_log_file(&bot_logs_dir(bot_dir), first_line)
        .map(|(log_path, _file)| log_path)
}

pub(crate) fn latest_log_path(bot_dir: &Path) -> Option<PathBuf> {
    let logs_dir = bot_logs_dir(bot_dir);
    let candidate_file_names: Vec<String> = fs::read_dir(&logs_dir)
        .ok()?
        .flatten()
        .filter(|entry| entry.path().is_file())
        .filter_map(|entry| entry.file_name().to_str().map(str::to_string))
        .collect();
    let latest = latest_log_file_name(
        &candidate_file_names,
        config::ManagerConfig::get_or_init()
            .constants
            .log_filename_time_format,
    )?;
    Some(logs_dir.join(latest))
}

pub(crate) fn reset_fishingbot_raw_logs_dir(bot_dir: &Path) -> PathBuf {
    let fishingbot = &config::ManagerConfig::get_or_init().fishingbot;
    reset_raw_logs_dir(
        &bot_logs_dir(bot_dir).join(
            config::ManagerConfig::get_or_init()
                .constants
                .raw_game_logs_dir_name,
        ),
        config::ManagerConfig::get_or_init()
            .constants
            .raw_game_logs_file_name,
        &fishingbot.raw_log_discard_path,
    )
}

fn reset_raw_logs_dir(
    raw_logs_dir: &Path,
    game_log_file_name: &str,
    discard_path: &str,
) -> PathBuf {
    for file_name in unexpected_game_log_file_names(raw_logs_dir, discard_path) {
        log::warn!(
            "{}",
            crate::text!(
                "unexpected_game_log_file",
                file_name,
                raw_logs_dir.display()
            )
        );
    }
    if let Err(error) = fs::remove_dir_all(raw_logs_dir)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        log::warn!(
            "{}",
            crate::text!("game_logs_dir_remove_failed", raw_logs_dir.display(), error)
        );
    }
    if let Err(error) = fs::create_dir_all(raw_logs_dir) {
        log::warn!(
            "{}",
            crate::text!("game_logs_dir_create_failed", raw_logs_dir.display(), error)
        );
    }
    let game_log_file = raw_logs_dir.join(game_log_file_name);
    if let Err(error) = std::os::unix::fs::symlink(discard_path, &game_log_file) {
        log::warn!(
            "{}",
            crate::text!(
                "game_log_discard_failed",
                game_log_file.display(),
                discard_path,
                error
            )
        );
    }
    raw_logs_dir.to_path_buf()
}

fn unexpected_game_log_file_names(raw_logs_dir: &Path, discard_path: &str) -> Vec<String> {
    let Ok(dir_reader) = fs::read_dir(raw_logs_dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> = dir_reader
        .flatten()
        .filter_map(|entry| {
            let is_discard_link =
                fs::read_link(entry.path()).is_ok_and(|target| target == Path::new(discard_path));
            if is_discard_link {
                None
            } else {
                Some(entry.file_name().to_str()?.to_string())
            }
        })
        .collect();
    names.sort();
    names
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::temp_test_dir;

    #[test]
    fn only_timestamped_bot_log_names_are_recognized() {
        let format = "%Y-%m-%d-%H-%M-%S";
        assert!(bot_log_time("2026-09-28-01-47-01.log", format).is_some());
        for name in [
            "log0.log",
            "FishingBot.log",
            "2026-09-28-01-47-1.log",
            "2026-09-28-01-47-01.logs",
        ] {
            assert!(bot_log_time(name, format).is_none(), "{name}");
        }
    }

    #[test]
    fn latest_log_is_selected_by_configured_timestamp() {
        let names = vec![
            "2026-09-28-01-47-01.log".to_string(),
            "2027-01-01-00-00-00.log".to_string(),
        ];
        assert_eq!(
            latest_log_file_name(&names, "%Y-%m-%d-%H-%M-%S"),
            Some("2027-01-01-00-00-00.log")
        );
    }

    #[test]
    fn raw_log_directory_is_reset_to_the_discard_link() {
        let root = temp_test_dir("raw-log-reset");
        let raw = root.join("raw");
        reset_raw_logs_dir(&raw, "log0.log", "/dev/null");
        fs::write(raw.join("unexpected.log"), "leftover").unwrap();
        reset_raw_logs_dir(&raw, "log0.log", "/dev/null");
        assert!(!raw.join("unexpected.log").exists());
        assert_eq!(
            fs::read_link(raw.join("log0.log")).unwrap(),
            Path::new("/dev/null")
        );
        fs::remove_dir_all(root).unwrap();
    }
}

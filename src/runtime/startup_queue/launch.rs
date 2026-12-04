use std::path::{Path, PathBuf};
use std::process::Command;

use crate::runtime::config;
use crate::runtime::log::{create_bot_log_file, reset_fishingbot_raw_logs_dir};
use crate::runtime::screen::session_name;

pub(crate) fn create_logs_and_launch_bot_session(
    bot_name: &str,
    bot_dir_path: &Path,
) -> Result<PathBuf, String> {
    let log_path = create_bot_log_file(bot_dir_path).map_err(|message| {
        log::error!(
            "{}",
            crate::text!("start_log_file_failed_log_message", bot_name, message)
        );
        crate::text!("start_log_file_failed", bot_name)
    })?;
    let raw_logs_dir = reset_fishingbot_raw_logs_dir(bot_dir_path);
    launch_bot_session(bot_name, bot_dir_path, &log_path, &raw_logs_dir)?;
    Ok(log_path)
}

fn launch_bot_session(
    bot_name: &str,
    bot_dir_path: &Path,
    log_path: &Path,
    raw_logs_dir: &Path,
) -> Result<(), String> {
    let settings = config::ManagerConfig::get_or_init();
    let session = session_name(bot_name)?;
    let command = launch_command_line(
        log_path,
        raw_logs_dir,
        &settings.runtime.java_opts,
        &settings.runtime.token_file,
        &settings.keywords.filter_regex,
        &settings.paths.jar,
        &settings
            .paths
            .base_dir
            .join(config::FISHINGBOT_CONFIG_FILE_NAME),
    );
    let status = Command::new("screen")
        .current_dir(bot_dir_path)
        .args(["-dmS", &session, "bash", "-c", &command])
        .status()
        .map_err(|error| crate::text!("start_launch_failed", bot_name, error))?;
    validate_launch_status(bot_name, status)?;
    log::info!(
        "{}",
        crate::text!(
            "start_session_launched",
            bot_name,
            session,
            log_path.display()
        )
    );
    Ok(())
}

fn validate_launch_status(bot_name: &str, status: std::process::ExitStatus) -> Result<(), String> {
    if status.success() {
        Ok(())
    } else {
        Err(crate::text!("start_launch_failed", bot_name, status))
    }
}

fn launch_command_line(
    log_path: &Path,
    raw_logs_dir: &Path,
    java_opts: &str,
    token_file: &str,
    filter_regex: &str,
    jar: &Path,
    fishingbot_config: &Path,
) -> String {
    let jvm_opts = if java_opts.trim().is_empty() {
        String::new()
    } else {
        format!("{} ", java_opts.trim())
    };
    format!(
        concat!(
            "java {jvm_opts}-jar '{jar}' -nogui -config '{fishingbot_config}' ",
            "-refreshToken '{token_file}' -logsdir '{logsdir}' 2>&1 ",
            "| grep --line-buffered -v -E '{filter_regex}' | tee -a '{log_path}'"
        ),
        jvm_opts = jvm_opts,
        jar = jar.display(),
        fishingbot_config = fishingbot_config.display(),
        token_file = token_file,
        logsdir = raw_logs_dir.display(),
        filter_regex = filter_regex,
        log_path = log_path.display()
    )
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use std::os::unix::process::ExitStatusExt;

    use super::*;

    #[test]
    fn launch_command_is_built_as_expected() {
        let log_path = Path::new("/srv/bots/1/duck/logs/2026-09-28-01-47-01.log");
        let raw_logs_dir = Path::new("/srv/bots/1/duck/logs/raw");
        let jar = Path::new("/fishingbots/FishingBot.jar");
        let config = Path::new("/fishingbots/config.json");
        let command = launch_command_line(
            log_path,
            raw_logs_dir,
            "-Xms32m -Xmx128m",
            "refreshToken",
            "XP|coins",
            jar,
            config,
        );
        assert_eq!(
            command,
            format!(
                "java -Xms32m -Xmx128m -jar '{}' -nogui -config '{}' -refreshToken 'refreshToken' \
                 -logsdir '{}' 2>&1 | grep --line-buffered -v -E 'XP|coins' | tee -a '{}'",
                jar.display(),
                config.display(),
                raw_logs_dir.display(),
                log_path.display()
            )
        );
    }

    #[test]
    fn empty_java_opts_leaves_no_gap() {
        assert!(
            launch_command_line(
                Path::new("/tmp/1.log"),
                Path::new("/tmp/raw"),
                "   ",
                "refreshToken",
                "XP",
                Path::new("/tmp/FishingBot.jar"),
                Path::new("/tmp/config.json"),
            )
            .starts_with("java -jar ")
        );
    }

    #[cfg(unix)]
    #[test]
    fn non_successful_screen_status_is_rejected_with_exact_status() {
        crate::runtime::config::load_test_config();
        let status = std::process::ExitStatus::from_raw(2 << 8);

        assert_eq!(
            validate_launch_status("duck", status),
            Err(crate::text!("start_launch_failed", "duck", status))
        );
    }
}

//! Writes process and framework logs to the terminal and `<deployment>/logs/<timestamp>.log`.
//! Falls back to the terminal if the file is unavailable; `[log] debug` controls the level.

use std::fs::File;
use std::io::{self, Write};
use std::sync::{Mutex, OnceLock};

use chrono::Local;
use log::{Level, LevelFilter, Log, Metadata, Record};

use super::file::create_timestamped_log_file;
use crate::runtime::config;

static PROCESS_LOGGER: OnceLock<ProcessLog> = OnceLock::new();

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LogLevels {
    own: LevelFilter,
    dependencies: LevelFilter,
}

impl LogLevels {
    fn from_config() -> Self {
        Self::new(config::ManagerConfig::get_or_init().log.debug)
    }

    fn new(debug: bool) -> Self {
        if debug {
            Self {
                own: LevelFilter::Debug,
                dependencies: LevelFilter::Debug,
            }
        } else {
            Self {
                own: LevelFilter::Info,
                dependencies: LevelFilter::Warn,
            }
        }
    }

    fn ceiling_for(&self, target: &str) -> LevelFilter {
        if target.starts_with(env!("CARGO_CRATE_NAME")) {
            self.own
        } else {
            self.dependencies
        }
    }
}

fn timestamp() -> String {
    Local::now()
        .format(
            config::ManagerConfig::get_or_init()
                .constants
                .process_log_timestamp_format,
        )
        .to_string()
}

fn is_redundant_autocomplete_warning(target: &str, message: &str) -> bool {
    target.starts_with("poise") && message.starts_with("couldn't send autocomplete response:")
}

fn format_record(timestamp: &str, level: Level, message: &str, indent: &str) -> Option<String> {
    if message.is_empty() {
        return None;
    }

    let prefix = format!("[{timestamp}] [{level}] ");
    let mut rendered = String::new();
    for (index, chunk) in message.lines().enumerate() {
        if index == 0 {
            rendered.push_str(&prefix);
        } else {
            rendered.push('\n');
            rendered.push_str(indent);
        }
        rendered.push_str(chunk);
    }
    rendered.push('\n');
    Some(rendered)
}

/// Process logger that writes to stderr and a file and implements `log::Log`.
///
/// [`ProcessLog::get_or_init`] installs the process-wide instance on its first call.
pub struct ProcessLog {
    /// Maximum log level.
    levels: LogLevels,
    /// Log file handle, or `None` when falling back to terminal output.
    file: Option<Mutex<File>>,
}

impl ProcessLog {
    /// Installs the process logger after configuration loads, retaining terminal output on failure.
    pub fn get_or_init() -> &'static Self {
        if let Some(logger) = PROCESS_LOGGER.get() {
            println!("{}", crate::text!("process_log_already_installed"));
            return logger;
        }
        // File creation failure does not stop execution; report it after logger installation.
        let first_line = crate::text!("process_log_first_line");
        let mut file_warning: Option<String> = None;
        let (log_path, log_file) = match config::ManagerConfig::install_dir().and_then(|dir| {
            create_timestamped_log_file(
                &dir.join(
                    config::ManagerConfig::get_or_init()
                        .constants
                        .process_log_dir_name,
                ),
                first_line,
            )
        }) {
            Ok((log_path, log_file)) => (Some(log_path), Some(log_file)),
            Err(message) => {
                file_warning = Some(message);
                (None, None)
            }
        };

        let levels = LogLevels::from_config();
        let logger = PROCESS_LOGGER.get_or_init(|| Self {
            levels,
            file: log_file.map(Mutex::new),
        });

        match log::set_logger(logger) {
            Ok(()) => log::set_max_level(levels.own.max(levels.dependencies)),
            Err(e) => println!("{}", crate::text!("process_log_install_failed", e)),
        }

        if let Some(warning) = file_warning {
            log::warn!("{warning}");
        }
        if let Some(log_path) = log_path {
            log::info!("{}", crate::text!("process_log_path", log_path.display()));
        }
        log::info!(
            "{}",
            crate::text!(
                "config_loaded",
                config::ManagerConfig::get_or_init()
                    .config_file_path
                    .display()
            )
        );
        log::info!("{}", crate::text!("process_id", std::process::id()));

        logger
    }

    fn with_file(&self, action: impl FnOnce(&mut File)) {
        if let Some(file) = &self.file {
            match file.lock() {
                Ok(mut file) => action(&mut file),
                Err(error) => warn_output_failure("file", "lock", &error),
            }
        }
    }
}

fn warn_output_failure(destination: &str, operation: &str, error: &dyn std::fmt::Display) {
    let warning = crate::text!("process_log_output_failed", destination, operation, error);
    if let Err(stderr_error) = writeln!(io::stderr(), "{warning}")
        && let Err(stdout_error) = writeln!(io::stdout(), "{warning} (stderr: {stderr_error})")
    {
        panic!("cannot report process log failure: stderr: {stderr_error}; stdout: {stdout_error}");
    }
}

fn flush_output(output: &mut impl Write, destination: &str) {
    if let Err(error) = output.flush() {
        warn_output_failure(destination, "flush", &error);
    }
}

fn write_output(output: &mut impl Write, destination: &str, line: &[u8]) {
    if let Err(error) = output.write_all(line) {
        warn_output_failure(destination, "write", &error);
    }
    flush_output(output, destination);
}

impl Log for ProcessLog {
    fn enabled(&self, metadata: &Metadata) -> bool {
        metadata.level() <= self.levels.ceiling_for(metadata.target())
    }

    fn log(&self, record: &Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let message = record.args().to_string();
        if is_redundant_autocomplete_warning(record.target(), &message) {
            return;
        }
        // Format each record; discard empty messages without writing to either destination.
        let Some(line) = format_record(
            &timestamp(),
            record.level(),
            &message,
            config::ManagerConfig::get_or_init()
                .constants
                .process_log_continuation_indent,
        ) else {
            return;
        };

        // Write to both destinations independently so one failure does not affect the other.
        write_output(&mut io::stderr(), "stderr", line.as_bytes());
        self.with_file(|file| write_output(file, "file", line.as_bytes()));
    }

    fn flush(&self) {
        self.with_file(|file| flush_output(file, "file"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FailingOutput;

    #[test]
    fn poise_autocomplete_send_failures_are_owned_by_the_watchdog() {
        assert!(is_redundant_autocomplete_warning(
            "poise::dispatch::slash",
            "couldn't send autocomplete response: Error while sending HTTP request."
        ));
        assert!(!is_redundant_autocomplete_warning(
            "serenity::http",
            "couldn't send autocomplete response: Error"
        ));
        assert!(!is_redundant_autocomplete_warning(
            "poise::dispatch::slash",
            "unrelated warning"
        ));
    }

    impl Write for FailingOutput {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::Error::other("simulated write error"))
        }

        fn flush(&mut self) -> io::Result<()> {
            Err(io::Error::other("simulated flush error"))
        }
    }

    #[test]
    fn records_preserve_content_and_indent_continuations() {
        for (timestamp, level, message, expected) in [
            (
                "2026-09-30 15:30:12",
                Level::Info,
                "Configuration loaded",
                Some("[2026-09-30 15:30:12] [INFO] Configuration loaded\n"),
            ),
            (
                "T",
                Level::Warn,
                "Title:\n- First line\n- Second line",
                Some("[T] [WARN] Title:\n  - First line\n  - Second line\n"),
            ),
            ("T", Level::Error, "", None),
            ("T", Level::Info, "a\r\nb", Some("[T] [INFO] a\n  b\n")),
        ] {
            assert_eq!(
                format_record(timestamp, level, message, "  ").as_deref(),
                expected,
                "{message:?}"
            );
        }
    }

    #[test]
    fn levels_distinguish_application_and_dependencies() {
        let normal = LogLevels::new(false);
        assert_eq!(normal.own, LevelFilter::Info);
        assert_eq!(normal.dependencies, LevelFilter::Warn);
        assert_eq!(
            normal.ceiling_for("minecraft_fishingbot_manager_for_discord::runtime"),
            LevelFilter::Info
        );
        assert_eq!(
            normal.ceiling_for("serenity::gateway::shard"),
            LevelFilter::Warn
        );

        let debug = LogLevels::new(true);
        assert_eq!(debug.own, LevelFilter::Debug);
        assert_eq!(debug.dependencies, LevelFilter::Debug);
    }

    #[test]
    fn write_flush_and_poisoned_lock_failures_are_reported() {
        const CHILD: &str = "FISHBOT_PROCESS_LOG_FAILURE_CHILD";
        if std::env::var_os(CHILD).is_some() {
            config::load_test_config();
            write_output(&mut FailingOutput, "stderr", b"line");
            write_output(&mut FailingOutput, "file", b"line");

            let dir = crate::test_support::temp_test_dir("poisoned-process-log");
            std::fs::create_dir_all(&dir).unwrap();
            let file = Mutex::new(File::create(dir.join("log")).unwrap());
            std::thread::scope(|scope| {
                let thread = scope.spawn(|| {
                    let _guard = file.lock().unwrap();
                    panic!("poison test lock");
                });
                assert!(thread.join().is_err());
            });
            let logger = ProcessLog {
                levels: LogLevels::from_config(),
                file: Some(file),
            };
            logger.log(
                &Record::builder()
                    .level(log::Level::Info)
                    .target(env!("CARGO_CRATE_NAME"))
                    .args(format_args!("terminal remains available"))
                    .build(),
            );
            logger.flush();
            std::fs::remove_dir_all(dir).unwrap();
            return;
        }

        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "runtime::log::process::tests::write_flush_and_poisoned_lock_failures_are_reported",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .output()
            .expect("run isolated logger test");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "{stderr}");
        for expected in [
            "process log stderr write failed: simulated write error",
            "process log stderr flush failed: simulated flush error",
            "process log file write failed: simulated write error",
            "process log file flush failed: simulated flush error",
            "process log file lock failed:",
            "terminal remains available",
        ] {
            assert!(
                stderr.contains(expected),
                "missing {expected:?} in {stderr}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn warning_falls_back_to_stdout_when_stderr_fails() {
        const CHILD: &str = "FISHBOT_PROCESS_LOG_STDERR_FAILURE_CHILD";
        if std::env::var_os(CHILD).is_some() {
            config::load_test_config();
            write_output(&mut io::stderr(), "stderr", b"line");
            return;
        }

        let (stderr, peer) = std::os::unix::net::UnixStream::pair().unwrap();
        drop(peer);
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "runtime::log::process::tests::warning_falls_back_to_stdout_when_stderr_fails",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .stderr(std::process::Stdio::from(std::os::fd::OwnedFd::from(
                stderr,
            )))
            .output()
            .expect("run isolated stderr failure test");
        assert!(output.status.success());
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            stdout.contains("process log stderr write failed"),
            "{stdout}"
        );
    }
}

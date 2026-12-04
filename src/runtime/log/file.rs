//! Timestamped log creation, tail reads, and runtime text adaptation.

mod reader;
mod writer;

use std::fs::File;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};

use crate::runtime::config;
use reader::ReadLogError;
use writer::{CreateLogError, create_log_dir, create_timestamped_log_file as create_log_file};

/// Creates a timestamped log file and writes its first line.
pub fn create_timestamped_log_file(
    dir: &Path,
    first_line: &str,
) -> Result<(PathBuf, File), String> {
    create_log_dir(dir).map_err(localize_create_error)?;
    let format = config::ManagerConfig::get_or_init()
        .constants
        .log_filename_time_format;
    create_log_file(dir, first_line, format).map_err(localize_create_error)
}

/// Reads the requested number of lines from the end of a file.
pub fn read_last_lines(file_path: &Path, max_lines: usize) -> Result<Vec<String>, String> {
    read_last_lines_after(file_path, 0, max_lines)
}

/// Reads the tail after a specified byte offset.
pub(crate) fn read_last_lines_after(
    file_path: &Path,
    start: u64,
    max_lines: usize,
) -> Result<Vec<String>, String> {
    let max_lines = NonZeroUsize::new(max_lines)
        .ok_or_else(|| crate::text!("bot_log_zero_lines").to_string())?;
    let reader = reader::LogReader::open(file_path, start).map_err(localize_read_error)?;
    if reader.is_empty() {
        return Ok(Vec::new());
    }
    let block_bytes = config::ManagerConfig::get_or_init()
        .constants
        .log_read_block_bytes;
    reader
        .read_last_lines(max_lines, block_bytes)
        .map_err(localize_read_error)
}

fn localize_create_error(error: CreateLogError) -> String {
    match error {
        CreateLogError::CreateDir(path, error) => {
            crate::text!("create_log_dir_failed", path.display(), error)
        }
        CreateLogError::CreateFile(path, error) => {
            crate::text!("create_log_file_failed", path.display(), error)
        }
        CreateLogError::WriteFirstLine(path, error) => {
            crate::text!("write_log_first_line_failed", path.display(), error)
        }
    }
}

fn localize_read_error(error: ReadLogError) -> String {
    match error {
        ReadLogError::Open(error) => crate::text!("open_log_file_failed", error),
        ReadLogError::Metadata(error) => crate::text!("read_log_metadata_failed", error),
        ReadLogError::Truncated => {
            crate::text!(
                "read_log_content_failed",
                "log truncated before the requested offset"
            )
        }
        ReadLogError::Seek(error) => crate::text!("seek_log_file_failed", error),
        ReadLogError::Read(error) => crate::text!("read_log_content_failed", error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn file_errors_keep_their_localized_context() {
        crate::runtime::config::load_test_config();
        let dir = crate::test_support::temp_test_dir("log-file-errors");
        fs::create_dir_all(&dir).unwrap();
        let missing = dir.join("missing.log");
        let io_error = File::open(&missing).unwrap_err();
        assert_eq!(
            read_last_lines(&missing, 1).unwrap_err(),
            crate::text!("open_log_file_failed", io_error)
        );

        let file = dir.join("not-a-directory");
        fs::write(&file, "line\n").unwrap();
        assert_eq!(
            read_last_lines_after(&file, u64::MAX, 1).unwrap_err(),
            crate::text!(
                "read_log_content_failed",
                "log truncated before the requested offset"
            )
        );
        let io_error = fs::create_dir_all(&file).unwrap_err();
        assert_eq!(
            create_timestamped_log_file(&file, "first").unwrap_err(),
            crate::text!("create_log_dir_failed", file.display(), io_error)
        );
        fs::remove_dir_all(dir).unwrap();
    }
}

//! Creates log files without handling localized text.

use chrono::Local;
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

#[derive(Debug)]
pub(crate) enum CreateLogError {
    CreateDir(PathBuf, io::Error),
    CreateFile(PathBuf, io::Error),
    WriteFirstLine(PathBuf, io::Error),
}

pub(crate) fn create_log_dir(dir: &Path) -> Result<(), CreateLogError> {
    fs::create_dir_all(dir).map_err(|error| CreateLogError::CreateDir(dir.to_path_buf(), error))
}

pub(crate) fn create_timestamped_log_file(
    dir: &Path,
    first_line: &str,
    format: &str,
) -> Result<(PathBuf, File), CreateLogError> {
    let log_path = dir.join(format!("{}.log", Local::now().format(format)));
    let mut file =
        File::create(&log_path).map_err(|e| CreateLogError::CreateFile(log_path.clone(), e))?;
    writeln!(file, "{first_line}")
        .map_err(|e| CreateLogError::WriteFirstLine(log_path.clone(), e))?;
    Ok((log_path, file))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn configured_timestamp_names_the_created_file() {
        let dir = crate::test_support::temp_test_dir("create-log");
        create_log_dir(&dir).unwrap();
        let (path, _) = create_timestamped_log_file(&dir, "header", "%Y%m%d").unwrap();
        assert_eq!(path.file_stem().unwrap().to_str().unwrap().len(), 8);
        assert_eq!(fs::read_to_string(path).unwrap(), "header\n");
        fs::remove_dir_all(dir).unwrap();
    }
}

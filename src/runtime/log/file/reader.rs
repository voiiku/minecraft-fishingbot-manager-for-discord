//! Reads log-file tails without handling localized text.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::num::NonZeroUsize;
use std::path::Path;

#[derive(Debug)]
pub(crate) enum ReadLogError {
    Open(io::Error),
    Metadata(io::Error),
    Truncated,
    Seek(io::Error),
    Read(io::Error),
}

/// Holds an open log and its validated starting offset.
pub(crate) struct LogReader {
    file: File,
    start: u64,
    file_len: u64,
}

impl LogReader {
    pub(crate) fn open(file_path: &Path, start: u64) -> Result<Self, ReadLogError> {
        let file = File::open(file_path).map_err(ReadLogError::Open)?;
        let file_len = file.metadata().map_err(ReadLogError::Metadata)?.len();
        if start > file_len {
            return Err(ReadLogError::Truncated);
        }
        Ok(Self {
            file,
            start,
            file_len,
        })
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.file_len == self.start
    }

    pub(crate) fn read_last_lines(
        self,
        max_lines: NonZeroUsize,
        block_bytes: NonZeroUsize,
    ) -> Result<Vec<String>, ReadLogError> {
        let mut counted_lines = 0usize;
        self.read_lines_backwards(block_bytes, |_| {
            counted_lines += 1;
            counted_lines >= max_lines.get()
        })
    }

    fn read_lines_backwards(
        self,
        block_bytes: NonZeroUsize,
        mut when_to_stop: impl FnMut(&str) -> bool,
    ) -> Result<Vec<String>, ReadLogError> {
        let Self {
            mut file,
            start,
            file_len,
        } = self;
        let mut position = file_len;
        let mut scanned_lines: Vec<String> = Vec::new();
        let mut read_previous_chunk = |position: &mut u64| -> Result<Vec<u8>, ReadLogError> {
            let read_size = std::cmp::min(block_bytes.get() as u64, *position - start) as usize;
            *position -= read_size as u64;

            file.seek(SeekFrom::Start(*position))
                .map_err(ReadLogError::Seek)?;
            let mut chunk = vec![0u8; read_size];
            file.read_exact(&mut chunk).map_err(ReadLogError::Read)?;

            Ok(chunk)
        };

        // A line may span multiple byte blocks during reverse reads.
        let mut take_lines = {
            let mut reversed_line_bytes: Vec<u8> = Vec::new();

            move |chunk: &[u8], at_file_start: bool| -> (Vec<String>, bool) {
                let mut lines: Vec<String> = Vec::new();
                let mut take_line = |reversed_line_bytes: &mut Vec<u8>| -> bool {
                    reversed_line_bytes.reverse();
                    let mut line = String::from_utf8_lossy(reversed_line_bytes).into_owned();
                    reversed_line_bytes.clear();
                    if line.ends_with('\r') {
                        line.pop();
                    }

                    let should_stop = when_to_stop(&line);
                    lines.push(line);
                    should_stop
                };

                let mut should_stop = false;
                for &byte in chunk.iter().rev() {
                    if byte == b'\n' {
                        if take_line(&mut reversed_line_bytes) {
                            should_stop = true;
                            break;
                        }
                    } else {
                        reversed_line_bytes.push(byte);
                    }
                }

                if at_file_start && !should_stop {
                    take_line(&mut reversed_line_bytes);
                }

                (lines, should_stop)
            }
        };

        if file_len == start {
            return Ok(Vec::new());
        }

        // A trailing newline terminates the preceding line; it is not an extra blank line.
        let mut chunk = read_previous_chunk(&mut position)?;
        if chunk.last() == Some(&b'\n') {
            chunk.pop();
        }

        loop {
            let (lines, should_stop) = take_lines(&chunk, position == start);
            scanned_lines.extend(lines);

            if should_stop || position == start {
                break;
            }

            chunk = read_previous_chunk(&mut position)?;
        }

        scanned_lines.reverse();
        Ok(scanned_lines)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    fn temp_test_dir(name: &str) -> PathBuf {
        let timestamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock")
            .as_nanos();
        std::env::temp_dir().join(format!(
            "minecraft-fishingbot-log-{name}-{}-{timestamp}",
            std::process::id()
        ))
    }

    fn block_size() -> NonZeroUsize {
        NonZeroUsize::new(32).unwrap()
    }

    fn read_lines_backwards_from(
        file_path: &Path,
        start: u64,
        when_to_stop: impl FnMut(&str) -> bool,
    ) -> Result<Vec<String>, ReadLogError> {
        LogReader::open(file_path, start)?.read_lines_backwards(block_size(), when_to_stop)
    }

    fn read_last_lines_after(
        file_path: &Path,
        start: u64,
        max_lines: usize,
    ) -> Result<Vec<String>, ReadLogError> {
        LogReader::open(file_path, start)?
            .read_last_lines(NonZeroUsize::new(max_lines).unwrap(), block_size())
    }

    #[test]
    fn injected_read_sizes_preserve_multibyte_lines() {
        let dir = temp_test_dir("read-configurable-blocks");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("bot.log");
        fs::write(&path, "first\r\n€🐟\r\nlast\n").unwrap();

        for size in [1, 2, 7] {
            let lines = LogReader::open(&path, 0)
                .unwrap()
                .read_last_lines(
                    NonZeroUsize::new(2).unwrap(),
                    NonZeroUsize::new(size).unwrap(),
                )
                .unwrap();
            assert_eq!(lines, ["€🐟", "last"]);
        }
        fs::remove_dir_all(dir).unwrap();
    }

    /// Reverse reads return file order, and a trailing newline does not add a blank line.
    #[test]
    fn backward_reader_returns_lines_in_file_order() {
        let dir = temp_test_dir("read-backwards");
        fs::create_dir_all(&dir).expect("create temporary directory");
        let log_path = dir.join("2026-09-28-01-47-01.log");
        fs::write(&log_path, "one\ntwo\nthree\n").expect("write log");

        let all_lines = read_lines_backwards_from(&log_path, 0, |_| false).expect("read log");
        assert_eq!(all_lines, vec!["one", "two", "three"]);

        // Stop at a matching line without reading older data.
        let first_line =
            read_lines_backwards_from(&log_path, 0, |line| line == "three").expect("read log");
        assert_eq!(first_line, vec!["three"]);

        fs::remove_dir_all(&dir).expect("remove temporary directory");
    }

    /// Handle a missing trailing newline, an empty file, and a file containing one blank line.
    #[test]
    fn backward_reader_handles_missing_trailing_newline_and_empty_file() {
        let dir = temp_test_dir("read-backwards-edge");
        fs::create_dir_all(&dir).expect("create temporary directory");

        let without_newline = dir.join("no-newline.log");
        fs::write(&without_newline, "one line").expect("write log");
        assert_eq!(
            read_lines_backwards_from(&without_newline, 0, |_| false).expect("read log"),
            vec!["one line"]
        );

        let empty = dir.join("empty.log");
        fs::write(&empty, "").expect("write empty log");
        assert!(
            read_lines_backwards_from(&empty, 0, |_| false)
                .expect("read empty log")
                .is_empty()
        );

        let only_newline = dir.join("only-newline.log");
        fs::write(&only_newline, "\n").expect("write log");
        assert_eq!(
            read_lines_backwards_from(&only_newline, 0, |_| false).expect("read log"),
            vec![""]
        );

        fs::remove_dir_all(&dir).expect("remove temporary directory");
    }

    #[test]
    fn last_lines_after_offset_exclude_older_content() {
        let dir = temp_test_dir("read-after-offset");
        fs::create_dir_all(&dir).unwrap();
        let log_path = dir.join("bot.log");
        let old = "old output\n";
        fs::write(&log_path, old).unwrap();
        let offset = old.len() as u64;
        assert!(
            read_last_lines_after(&log_path, offset, 2)
                .unwrap()
                .is_empty()
        );

        fs::write(
            &log_path,
            format!("{old}first line\nsecond line\nthird line\n"),
        )
        .unwrap();
        assert_eq!(
            read_last_lines_after(&log_path, offset, 2).unwrap(),
            ["second line", "third line"]
        );
        assert!(read_last_lines_after(&log_path, u64::MAX, 2).is_err());
        fs::remove_dir_all(&dir).unwrap();
    }

    /// Match `str::lines()` blank-line behavior except for a trailing file newline.
    #[test]
    fn backward_reader_matches_str_lines_on_empty_lines() {
        let dir = temp_test_dir("read-backwards-empty-lines");
        fs::create_dir_all(&dir).expect("create temporary directory");

        let payloads = [
            "\n",
            "\n\n",
            "\none\n",
            "one\n\ntwo\n",
            "one\ntwo\n\n",
            "\n\none\n\n",
            "last line without newline",
        ];

        for (index, payload) in payloads.iter().enumerate() {
            let log_path = dir.join(format!("case-{index}.log"));
            fs::write(&log_path, payload).expect("write log");

            let read_lines = read_lines_backwards_from(&log_path, 0, |_| false).expect("read log");
            assert_eq!(
                read_lines,
                payload.lines().collect::<Vec<&str>>(),
                "{payload:?} lines should match `str::lines()`"
            );
        }

        fs::remove_dir_all(&dir).expect("remove temporary directory");
    }

    /// Handle CRLF, block boundaries, and multibyte characters while returning only the tail.
    #[test]
    fn backward_reader_handles_crlf_and_crosses_read_blocks() {
        let dir = temp_test_dir("read-backwards-blocks");
        fs::create_dir_all(&dir).expect("create temporary directory");
        let log_path = dir.join("big.log");

        // Exceed the test's individual read block by a wide margin.
        let mut content = String::new();
        for index in 0..2000 {
            content.push_str(&format!("line {index} - fishing €🐟\r\n"));
        }
        fs::write(&log_path, content).expect("write large log");

        let last_three_lines =
            read_last_lines_after(&log_path, 0, 3).expect("read final three lines");
        assert_eq!(
            last_three_lines,
            vec![
                "line 1997 - fishing €🐟",
                "line 1998 - fishing €🐟",
                "line 1999 - fishing €🐟"
            ]
        );

        // Read everything to verify block reconstruction neither loses nor duplicates lines.
        let all_lines = read_lines_backwards_from(&log_path, 0, |_| false).expect("read full log");
        assert_eq!(all_lines.len(), 2000);

        fs::remove_dir_all(&dir).expect("remove temporary directory");
    }
}

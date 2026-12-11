use crate::runtime::{config::ManagerConfig, log::latest_log_path};
use notify::{EventKind, Watcher};
use std::collections::VecDeque;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::os::unix::fs::MetadataExt;
use std::path::Path;

#[derive(Default)]
pub(super) struct ChatLog {
    identity: Option<(u64, u64)>,
    offset: u64,
    pending: Vec<u8>,
    pub(super) lines: VecDeque<String>,
}

impl ChatLog {
    pub(super) fn read(&mut self, bot_dir: &Path, bot_name: &str) -> Result<bool, String> {
        let constants = &ManagerConfig::get_or_init().constants;
        let path = latest_log_path(bot_dir)
            .ok_or_else(|| crate::text!("livechat_log_missing", bot_name))?;
        self.read_file(
            &path,
            constants.livechat_read_bytes,
            constants.livechat_lines,
        )
        .map_err(|error| crate::text!("bot_line", bot_name, error))
    }

    fn read_file(
        &mut self,
        path: &Path,
        max_bytes: usize,
        max_lines: usize,
    ) -> Result<bool, String> {
        let mut file =
            File::open(path).map_err(|error| crate::text!("open_log_file_failed", error))?;
        let metadata = file
            .metadata()
            .map_err(|error| crate::text!("read_log_metadata_failed", error))?;
        let identity = (metadata.dev(), metadata.ino());
        let reset = self.identity != Some(identity) || metadata.len() < self.offset;
        if reset {
            self.identity = Some(identity);
            self.offset = metadata.len().saturating_sub(max_bytes as u64);
            self.pending.clear();
            self.lines.clear();
        }
        file.seek(SeekFrom::Start(self.offset))
            .map_err(|error| crate::text!("seek_log_file_failed", error))?;
        let mut bytes = Vec::new();
        file.take(max_bytes as u64)
            .read_to_end(&mut bytes)
            .map_err(|error| crate::text!("read_log_content_failed", error))?;
        let more = self.offset + (bytes.len() as u64) < metadata.len();
        let skip_partial = reset && self.offset > 0;
        self.offset += bytes.len() as u64;
        if skip_partial {
            let start = bytes
                .iter()
                .position(|&byte| byte == b'\n')
                .map_or(bytes.len(), |index| index + 1);
            bytes.drain(..start);
        }
        self.pending.extend(bytes);
        if let Some(last_newline) = self.pending.iter().rposition(|&byte| byte == b'\n') {
            for line in self.pending[..last_newline].split(|&byte| byte == b'\n') {
                let line = std::str::from_utf8(line)
                    .map_err(|error| crate::text!("livechat_invalid_log_encoding", error))?;
                if let Some(chat) = chat_message(line.trim_end_matches('\r')) {
                    self.lines.push_back(chat);
                    while self.lines.len() > max_lines {
                        self.lines.pop_front();
                    }
                }
            }
            self.pending.drain(..=last_newline);
        }
        if self.pending.len() > max_bytes {
            return Err(crate::text!("livechat_log_line_too_long").to_string());
        }
        Ok(more)
    }
}

pub(super) fn watch_log_directory(
    path: &Path,
) -> Result<
    (
        notify::RecommendedWatcher,
        tokio::sync::watch::Receiver<Result<(), String>>,
    ),
    super::CommandError,
> {
    let (changes, changed) = tokio::sync::watch::channel(Ok::<(), String>(()));
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<notify::Event>| {
        if event
            .as_ref()
            .is_ok_and(|event| matches!(event.kind, EventKind::Access(_)))
        {
            return;
        }
        changes.send_modify(|state| {
            if state.is_ok() {
                *state = event
                    .map(|_| ())
                    .map_err(|error| crate::text!("livechat_watch_failed", error));
            }
        });
    })
    .map_err(|error| crate::text!("livechat_watch_failed", error))?;
    watcher
        .watch(path, notify::RecursiveMode::NonRecursive)
        .map_err(|error| crate::text!("livechat_watch_failed", error))?;
    Ok((watcher, changed))
}

fn chat_message(line: &str) -> Option<String> {
    let (prefix, message) =
        line.split_once(ManagerConfig::get_or_init().constants.chat_log_marker)?;
    let message = message.trim();
    if message.is_empty()
        || message.starts_with(crate::text!("jar_status_marker"))
        || message == crate::text!("jar_status_unavailable")
    {
        return None;
    }
    let timestamp = prefix
        .strip_prefix('[')
        .and_then(|prefix| prefix.split_once(']'))
        .map(|(timestamp, _)| timestamp)
        .filter(|timestamp| timestamp.starts_with(|c: char| c.is_ascii_digit()));
    Some(match timestamp {
        Some(timestamp) => format!("[{timestamp}] {message}"),
        None => message.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::io::Write;

    #[tokio::test]
    async fn file_append_wakes_the_directory_watcher() {
        let dir = crate::test_support::temp_test_dir("chat-watcher");
        fs::create_dir_all(&dir).unwrap();
        let (watcher, mut changed) = watch_log_directory(&dir).unwrap();
        fs::write(dir.join("chat.log"), "[2026] [INFO] [CHAT] hello\n").unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(5), changed.changed())
            .await
            .unwrap()
            .unwrap();
        assert!(changed.borrow_and_update().is_ok());
        drop(watcher);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn only_chat_is_retained_including_announcements_and_commands() {
        crate::runtime::config::load_test_config();
        assert_eq!(
            chat_message("[2026] [INFO   ] [CHAT] player > hello").unwrap(),
            "[2026] player > hello"
        );
        assert_eq!(
            chat_message("[2026] [WARNING] [CHAT] player > hello").unwrap(),
            "[2026] player > hello"
        );
        assert_eq!(chat_message("[CHAT] hello").unwrap(), "hello");
        assert_eq!(chat_message("other prefix [CHAT] hello").unwrap(), "hello");
        assert!(chat_message("[2026] [WARNING] no chat").is_none());
        assert!(chat_message("[CHAT] ").is_none());
        let status = format!(
            "[2026] [INFO   ] [CHAT] {}paused=false",
            crate::text!("jar_status_marker")
        );
        assert!(chat_message(&status).is_none());
    }

    #[test]
    fn partial_unicode_lines_are_read_once_and_rotation_resets_history() {
        let dir = crate::test_support::temp_test_dir("chat-log");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("chat.log");
        let line = "[2026] [INFO   ] [CHAT] hello \u{9c7c}\n";
        let split = line.len() - 3;
        fs::write(&path, &line.as_bytes()[..split]).unwrap();
        let mut log = ChatLog::default();
        assert!(!log.read_file(&path, 1024, 20).unwrap());
        assert!(log.lines.is_empty());
        fs::OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap()
            .write_all(&line.as_bytes()[split..])
            .unwrap();
        log.read_file(&path, 1024, 20).unwrap();
        assert_eq!(log.lines.len(), 1);
        log.read_file(&path, 1024, 20).unwrap();
        assert_eq!(log.lines.len(), 1);
        fs::rename(&path, dir.join("old.log")).unwrap();
        fs::write(&path, "[2026] [INFO] [CHAT] new\n").unwrap();
        log.read_file(&path, 1024, 20).unwrap();
        assert_eq!(log.lines, VecDeque::from(["[2026] new".to_string()]));
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn read_failures_keep_localized_context_and_original_cause() {
        crate::runtime::config::load_test_config();
        let dir = crate::test_support::temp_test_dir("chat-log-errors");
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("chat.log");
        let mut log = ChatLog::default();
        let error = File::open(&path).unwrap_err();
        assert_eq!(
            log.read_file(&path, 1024, 20).unwrap_err(),
            crate::text!("open_log_file_failed", error)
        );
        let invalid = b"[2026] [INFO] [CHAT] \xff\n";
        fs::write(&path, invalid).unwrap();
        let error = std::str::from_utf8(&invalid[..invalid.len() - 1]).unwrap_err();
        assert_eq!(
            log.read_file(&path, 1024, 20).unwrap_err(),
            crate::text!("livechat_invalid_log_encoding", error)
        );
        fs::remove_dir_all(&dir).unwrap();
    }
}

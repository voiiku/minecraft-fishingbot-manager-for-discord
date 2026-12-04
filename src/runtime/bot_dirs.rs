//! Bot directories, names, ownership, and credential status.

use crate::runtime::config;
use std::fmt::{self, Display, Formatter};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BotTokenStatus {
    Ready,
    Missing,
}

impl BotTokenStatus {
    pub fn is_ready(self) -> bool {
        matches!(self, Self::Ready)
    }

    pub fn from_dir(bot_dir: &Path) -> Self {
        if token_file_path(bot_dir).exists() {
            Self::Ready
        } else {
            Self::Missing
        }
    }
}

impl Display for BotTokenStatus {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Self::Ready => write!(f, "{}", crate::text!("token_status_ready")),
            Self::Missing => write!(f, "{}", crate::text!("token_status_missing")),
        }
    }
}

#[derive(Debug, Clone)]
pub struct BotDirEntry {
    pub owner_id: u64,
    pub bot_name: String,
    pub bot_dir_path: PathBuf,
    pub bot_token_status: BotTokenStatus,
}

#[derive(Debug, PartialEq, Eq)]
pub enum BotNameError<'a> {
    Empty,
    InvalidCharacter { name: &'a str, character: char },
}

pub trait ToCleanBotName {
    fn to_clean_bot_name(&self) -> Result<String, BotNameError<'_>>;
}

impl ToCleanBotName for str {
    fn to_clean_bot_name(&self) -> Result<String, BotNameError<'_>> {
        let name = self.trim();
        if name.is_empty() {
            return Err(BotNameError::Empty);
        }
        if let Some(character) = name.chars().find(|character| {
            !character.is_ascii_alphanumeric() && !matches!(*character, '_' | '-')
        }) {
            return Err(BotNameError::InvalidCharacter { name, character });
        }
        Ok(name.to_ascii_lowercase())
    }
}

pub(crate) fn bot_name_error(error: BotNameError<'_>) -> String {
    match error {
        BotNameError::Empty => crate::text!("bot_name_empty").to_string(),
        BotNameError::InvalidCharacter { name, character } => {
            crate::text!("bot_name_illegal_char", name, character)
        }
    }
}

pub fn token_file_path(bot_dir: &Path) -> PathBuf {
    bot_dir.join(&config::ManagerConfig::get_or_init().runtime.token_file)
}

impl BotDirEntry {
    fn from_clean_name(clean_bot_name: String, owner_id: u64) -> Self {
        let bot_dir_path = bot_dir_path(&clean_bot_name, owner_id);
        Self {
            owner_id,
            bot_name: clean_bot_name,
            bot_token_status: BotTokenStatus::from_dir(&bot_dir_path),
            bot_dir_path,
        }
    }

    pub fn new(raw_bot_name: &str, owner_id: u64) -> Result<Self, String> {
        let clean_bot_name = raw_bot_name.to_clean_bot_name().map_err(bot_name_error)?;
        Ok(Self::from_clean_name(clean_bot_name, owner_id))
    }

    pub fn find_by_name(raw_bot_name: &str) -> Result<Self, String> {
        let clean_bot_name = raw_bot_name.to_clean_bot_name().map_err(bot_name_error)?;
        all_bot_dir_entries()?
            .into_iter()
            .find(|entry| entry.bot_name == clean_bot_name)
            .ok_or_else(|| crate::text!("bot_dir_not_found", clean_bot_name))
    }
}

fn bot_dir_path(clean_bot_name: &str, owner_id: u64) -> PathBuf {
    config::ManagerConfig::get_or_init()
        .paths
        .bots_dir
        .join(owner_id.to_string())
        .join(clean_bot_name)
}

fn owner_id_from_dir_name(dir_name: &str) -> Option<u64> {
    if dir_name.starts_with('0') || !dir_name.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    dir_name.parse().ok()
}

fn list_subdirectory_names(dir: &Path) -> Result<Vec<String>, std::io::Error> {
    let mut names = Vec::new();
    for entry in fs::read_dir(dir)?.flatten() {
        if entry.path().is_dir()
            && let Some(name) = entry.file_name().to_str()
        {
            names.push(name.to_string());
        }
    }
    Ok(names)
}

fn bot_dir_entries_in_owner_dir(
    owner_id: u64,
    owner_dir: &Path,
) -> Result<Vec<BotDirEntry>, String> {
    let names = list_subdirectory_names(owner_dir)
        .map_err(|error| crate::text!("read_bot_list_failed", error))?;
    Ok(names
        .into_iter()
        .filter_map(|name| name.to_clean_bot_name().ok())
        .map(|name| BotDirEntry::from_clean_name(name, owner_id))
        .collect())
}

pub fn all_bot_dir_entries() -> Result<Vec<BotDirEntry>, String> {
    let bots_dir = &config::ManagerConfig::get_or_init().paths.bots_dir;
    let owner_names = match list_subdirectory_names(bots_dir) {
        Ok(names) => names,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => {
            return Err(crate::text!("read_bots_root_failed", error));
        }
    };

    let mut entries = Vec::new();
    for owner_name in owner_names {
        let Some(owner_id) = owner_id_from_dir_name(&owner_name) else {
            continue;
        };
        let owner_dir = bots_dir.join(&owner_name);
        if let Ok(owner_entries) = bot_dir_entries_in_owner_dir(owner_id, &owner_dir) {
            entries.extend(owner_entries);
        }
    }
    sort_by_bot_name(&mut entries);
    Ok(entries)
}

pub fn bot_dir_entries_of_owner(owner_id: u64) -> Result<Vec<BotDirEntry>, String> {
    let owner_dir = config::ManagerConfig::get_or_init()
        .paths
        .bots_dir
        .join(owner_id.to_string());
    if !owner_dir.is_dir() {
        return Ok(Vec::new());
    }
    let mut entries = bot_dir_entries_in_owner_dir(owner_id, &owner_dir)?;
    sort_by_bot_name(&mut entries);
    Ok(entries)
}

pub(crate) fn token_ready_bot_dir_entries() -> Result<Vec<BotDirEntry>, String> {
    let mut entries = all_bot_dir_entries()?;
    entries.retain(|entry| entry.bot_token_status.is_ready());
    Ok(entries)
}

pub fn is_bot_name_taken(clean_bot_name: &str) -> Result<bool, String> {
    bot_name_taken_in(
        &config::ManagerConfig::get_or_init().paths.bots_dir,
        clean_bot_name,
    )
}

fn bot_name_taken_in(bots_dir: &Path, clean_bot_name: &str) -> Result<bool, String> {
    let entries = match fs::read_dir(bots_dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => {
            return Err(crate::text!("read_bots_root_failed", error));
        }
    };

    for entry in entries {
        let entry = entry.map_err(|error| crate::text!("read_bots_root_failed", error))?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if owner_id_from_dir_name(name).is_none() {
            continue;
        }
        match fs::metadata(entry.path()) {
            Ok(metadata) if metadata.is_dir() => {}
            Ok(_) => continue,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(error) => {
                return Err(crate::text!("read_bots_root_failed", error));
            }
        }
        match fs::metadata(entry.path().join(clean_bot_name)) {
            Ok(metadata) if metadata.is_dir() => return Ok(true),
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(crate::text!("read_bot_list_failed", error));
            }
        }
    }
    Ok(false)
}

pub fn create_bot_dir(raw_bot_name: &str, caller_id: u64) -> Result<BotDirEntry, String> {
    let entry = BotDirEntry::new(raw_bot_name, caller_id)?;
    if is_bot_name_taken(&entry.bot_name)? {
        return Err(crate::text!("bot_add_name_taken", entry.bot_name));
    }
    fs::create_dir_all(&entry.bot_dir_path)
        .map_err(|error| crate::text!("create_bot_dir_failed", error))?;
    Ok(entry)
}

fn sort_by_bot_name(entries: &mut [BotDirEntry]) {
    entries.sort_unstable_by(|left, right| left.bot_name.cmp(&right.bot_name));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn name_check_distinguishes_absence_from_io_failure() {
        config::load_test_config();
        let dir = crate::test_support::temp_test_dir("name-lookup");
        fs::create_dir_all(dir.join("123")).unwrap();
        fs::write(dir.join("456"), b"not a directory").unwrap();
        assert!(!bot_name_taken_in(&dir.join("missing"), "duck").unwrap());
        assert!(!bot_name_taken_in(&dir, "duck").unwrap());

        fs::create_dir(dir.join("123").join("duck")).unwrap();
        assert!(bot_name_taken_in(&dir, "duck").unwrap());
        assert!(bot_name_taken_in(&dir.join("456"), "duck").is_err());

        std::os::unix::fs::symlink("goose", dir.join("123").join("goose")).unwrap();
        assert!(bot_name_taken_in(&dir, "goose").is_err());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn owner_dir_names_are_parsed_as_user_ids() {
        assert_eq!(owner_id_from_dir_name("12345"), Some(12345));
        assert_eq!(owner_id_from_dir_name("duck"), None);
        assert_eq!(owner_id_from_dir_name("abc"), None);
        assert_eq!(owner_id_from_dir_name(""), None);
        assert_eq!(owner_id_from_dir_name("+12345"), None);
        assert_eq!(owner_id_from_dir_name("007"), None);
    }
}

//! Discord autocomplete candidate sources, filtering, display, and limits.

use poise::serenity_prelude as serenity;

use super::Context;
use crate::runtime::config;
use crate::runtime::{
    bot_dirs::{all_bot_dir_entries, bot_dir_entries_of_owner},
    screen::split_bot_entries_by_is_running,
    startup_queue::StartupQueue,
};

type BotCandidate = (String, bool, bool);

#[derive(Clone, Copy)]
enum CandidateScope {
    Running,
    NotRunning,
    All,
}

impl CandidateScope {
    fn includes(self, is_running: bool, in_queue: bool) -> bool {
        match self {
            Self::Running => is_running,
            Self::NotRunning => !is_running && !in_queue,
            Self::All => true,
        }
    }

    fn show_state(self) -> bool {
        matches!(self, Self::All)
    }
}

fn sorted_unique_bot_names(names: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut names: Vec<String> = names.into_iter().collect();
    names.sort();
    names.dedup();
    names
}

fn ordered_bot_candidates(
    running: impl IntoIterator<Item = String>,
    queued: impl IntoIterator<Item = String>,
    not_running: impl IntoIterator<Item = String>,
) -> Vec<(String, bool, bool)> {
    sorted_unique_bot_names(running)
        .into_iter()
        .map(|name| (name, true, false))
        .chain(
            sorted_unique_bot_names(queued)
                .into_iter()
                .map(|name| (name, false, true)),
        )
        .chain(
            sorted_unique_bot_names(not_running)
                .into_iter()
                .map(|name| (name, false, false)),
        )
        .collect()
}

fn prefix_bot_candidates(
    candidates: &[(String, bool, bool)],
    scope: CandidateScope,
    partial: &str,
    max_choices: usize,
) -> Vec<(String, bool, bool)> {
    let partial = partial.trim().to_lowercase();
    candidates
        .iter()
        .filter(|(name, is_running, in_queue)| {
            scope.includes(*is_running, *in_queue)
                && name.to_lowercase().starts_with(partial.as_str())
        })
        .take(max_choices)
        .cloned()
        .collect()
}

/// Returns accessible bot states, ordered as running, queued, and not running.
pub(crate) fn list_bot_candidates(caller_id: u64) -> Result<Vec<(String, bool, bool)>, String> {
    let entries = if config::ManagerConfig::get_or_init()
        .admins
        .is_admin(caller_id)
    {
        all_bot_dir_entries()?
    } else {
        bot_dir_entries_of_owner(caller_id)?
    };
    let (running, not_running_entries) = split_bot_entries_by_is_running(&entries)?;
    let mut queued = Vec::new();
    let mut not_running = Vec::new();
    for (entry, in_queue) in StartupQueue::get_or_init()?.bots_in_queue(&not_running_entries) {
        if in_queue {
            queued.push(entry.bot_name);
        } else {
            not_running.push(entry.bot_name);
        }
    }
    let running_names: Vec<String> = running.into_iter().map(|entry| entry.bot_name).collect();
    Ok(ordered_bot_candidates(running_names, queued, not_running))
}

/// Returns accessible running-bot candidates.
pub(crate) async fn autocomplete_running_bot_names(
    ctx: Context<'_>,
    partial: &str,
) -> serenity::CreateAutocompleteResponse {
    bot_name_choices(ctx, partial, CandidateScope::Running).await
}

/// Returns accessible not-running bot candidates.
pub(crate) async fn autocomplete_not_running_bot_names(
    ctx: Context<'_>,
    partial: &str,
) -> serenity::CreateAutocompleteResponse {
    bot_name_choices(ctx, partial, CandidateScope::NotRunning).await
}

/// Returns all accessible bot candidates.
pub(crate) async fn autocomplete_any_bot_names(
    ctx: Context<'_>,
    partial: &str,
) -> serenity::CreateAutocompleteResponse {
    bot_name_choices(ctx, partial, CandidateScope::All).await
}

/// Queries candidates on the thread pool so synchronous directory and screen I/O do not block Tokio.
async fn bot_name_choices(
    ctx: Context<'_>,
    partial: &str,
    scope: CandidateScope,
) -> serenity::CreateAutocompleteResponse {
    let caller_id = ctx.author().id.get();
    let partial = partial.to_string();
    let choices = match tokio::task::spawn_blocking(move || list_bot_candidates(caller_id)).await {
        Ok(Ok(candidates)) => {
            let max_choices = config::ManagerConfig::get_or_init()
                .constants
                .max_autocomplete_choices;
            select_candidates(&candidates, &partial, scope, max_choices)
                .into_iter()
                .map(|(display_name, bot_name)| {
                    serenity::AutocompleteChoice::new(display_name, bot_name)
                })
                .collect()
        }
        Ok(Err(error)) => {
            ::log::warn!("{}", crate::text!("autocomplete_lookup_failed", error));
            Vec::new()
        }
        Err(error) => {
            ::log::warn!("{}", crate::text!("autocomplete_task_failed", error));
            Vec::new()
        }
    };

    serenity::CreateAutocompleteResponse::new().set_choices(choices)
}

/// Builds display names and option values from the state, prefix, and count limit.
fn select_candidates(
    candidates: &[BotCandidate],
    partial: &str,
    scope: CandidateScope,
    max_choices: usize,
) -> Vec<(String, String)> {
    prefix_bot_candidates(candidates, scope, partial, max_choices)
        .into_iter()
        .map(|(bot_name, is_running, in_queue)| {
            let display_name = match (scope.show_state(), is_running, in_queue) {
                (true, true, _) => {
                    format!("{bot_name}{}", crate::text!("bot_candidate_running_note"))
                }
                (true, false, true) => {
                    format!("{bot_name}{}", crate::text!("bot_candidate_queued_note"))
                }
                (true, false, false) => {
                    format!(
                        "{bot_name}{}",
                        crate::text!("bot_candidate_not_running_note")
                    )
                }
                _ => bot_name.clone(),
            };
            (display_name, bot_name.clone())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Load the example configuration explicitly when tests need text.
    fn load_test_config() {
        crate::runtime::config::load_test_config();
    }

    /// Candidate limit for tests (the real limit comes from `constants.max_autocomplete_choices`).
    const TEST_MAX_CHOICES: usize = 25;

    fn sample_candidates() -> Vec<(String, bool, bool)> {
        [
            // duck is running, red is queued, and cup and duck2 are neither.
            ("duck", true, false),
            ("red", false, true),
            ("cup", false, false),
            ("duck2", false, false),
        ]
        .into_iter()
        .map(|(name, is_running, in_queue)| (name.to_string(), is_running, in_queue))
        .collect()
    }

    fn values(
        candidates: &[(String, bool, bool)],
        partial: &str,
        scope: CandidateScope,
    ) -> Vec<String> {
        select_candidates(candidates, partial, scope, TEST_MAX_CHOICES)
            .into_iter()
            .map(|(_, value)| value)
            .collect()
    }

    #[test]
    fn scopes_filter_states_and_keep_running_candidates_first() {
        load_test_config();
        let candidates = sample_candidates();

        assert_eq!(
            values(&candidates, "", CandidateScope::Running),
            ["duck"].map(String::from)
        );
        // Queued bots are not "not running"; `/start` rejects them before enqueueing.
        assert_eq!(
            values(&candidates, "", CandidateScope::NotRunning),
            ["cup", "duck2"].map(String::from)
        );
        // Sort by running, queued, then neither running nor queued.
        assert_eq!(
            values(&candidates, "", CandidateScope::All),
            ["duck", "red", "cup", "duck2"].map(String::from)
        );
    }

    #[test]
    fn prefix_matching_is_case_insensitive_and_empty_prefix_matches_all() {
        load_test_config();
        let candidates = sample_candidates();
        assert_eq!(
            values(&candidates, "DU", CandidateScope::All),
            ["duck", "duck2"].map(String::from)
        );
        assert_eq!(values(&candidates, "", CandidateScope::All).len(), 4);
        assert!(values(&candidates, "zzz", CandidateScope::All).is_empty());
    }

    #[test]
    fn any_state_display_name_marks_state_but_value_stays_plain() {
        load_test_config();
        let pairs = select_candidates(
            &sample_candidates(),
            "",
            CandidateScope::All,
            TEST_MAX_CHOICES,
        );
        assert_eq!(
            pairs[0],
            (
                format!("duck{}", crate::text!("bot_candidate_running_note")),
                "duck".to_string()
            )
        );
        assert_eq!(
            pairs[1],
            (
                format!("red{}", crate::text!("bot_candidate_queued_note")),
                "red".to_string()
            )
        );
        assert_eq!(
            pairs[2],
            (
                format!("cup{}", crate::text!("bot_candidate_not_running_note")),
                "cup".to_string()
            )
        );
    }

    #[test]
    fn candidates_are_capped_at_the_platform_limit() {
        load_test_config();
        let many: Vec<(String, bool, bool)> = (0..TEST_MAX_CHOICES + 10)
            .map(|index| (format!("bot{index:02}"), index % 3 == 0, index % 3 == 1))
            .collect();
        assert_eq!(
            select_candidates(&many, "", CandidateScope::All, TEST_MAX_CHOICES).len(),
            TEST_MAX_CHOICES
        );
    }
}

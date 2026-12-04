//! Resumes bots through the shared `/unpause` and `/unpauseall` batch entry point.

use super::super::permissions::require_admin;
use super::PreparedControl;
use super::resolve_named_bots;

/// Resumes specified bots; `None` targets all running bots for admins.
pub fn unpause_bots(names: Option<&[&str]>, caller_id: u64) -> Result<String, String> {
    plan_unpause_bots(names, caller_id)?.execute()
}

pub(crate) fn plan_unpause_bots(
    names: Option<&[&str]>,
    caller_id: u64,
) -> Result<PreparedControl, String> {
    let entries = match names {
        Some(names) => Some(resolve_named_bots(names, caller_id)?),
        None => {
            require_admin(caller_id)?;
            None
        }
    };
    let notice = match names {
        Some([name]) => {
            let command_tag = format!("/unpause {name}");
            crate::text!("command_started_notice", command_tag)
        }
        _ => crate::text!("command_started_notice", "/unpauseall"),
    };
    Ok(PreparedControl::new(notice, move || {
        super::pause::execute_paused(entries, false)
    }))
}

use crate::runtime::bot_dirs::bot_dir_entries_of_owner;
use crate::text::report::Report;

/// Lists bots owned by the caller and their token status.
pub fn show_my_bots(caller_id: u64) -> Result<String, String> {
    let bot_dir_entries = bot_dir_entries_of_owner(caller_id)?;
    let mut report = Report::new(
        crate::runtime::config::ManagerConfig::get_or_init()
            .constants
            .max_reply_chars,
    );
    report.set_title(crate::text!("mybots_title", caller_id));

    if bot_dir_entries.is_empty() {
        report.basics.push(crate::text!("mybots_empty").to_string());
        return Ok(report.render());
    }

    // Directory entries provide token status.
    report
        .basics
        .push(crate::text!("common_total_count", bot_dir_entries.len()));
    report
        .basics
        .extend(bot_dir_entries.iter().map(|bot_dir_entry| {
            crate::text!(
                "mybots_row",
                bot_dir_entry.bot_name,
                bot_dir_entry.bot_token_status
            )
        }));

    Ok(report.render())
}

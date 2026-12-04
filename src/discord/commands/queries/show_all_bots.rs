use crate::runtime::bot_dirs::all_bot_dir_entries;
use crate::text::report::Report;

/// Lists all bots and their token status.
pub fn show_all_bots() -> Result<String, String> {
    // Read the bot directory.
    let bot_dir_entries = all_bot_dir_entries()?;

    let mut report = Report::new(
        crate::runtime::config::ManagerConfig::get_or_init()
            .constants
            .max_reply_chars,
    );
    report.set_title(crate::text!("allbots_title"));
    // Only this command reports the bot-directory scan count; other reports omit it.
    report.set_counts(&[(crate::text!("count_scanned_dirs"), bot_dir_entries.len())]);

    if bot_dir_entries.is_empty() {
        report
            .basics
            .push(crate::text!("allbots_empty").to_string());
        return Ok(report.render());
    }

    // Count token states while preserving directory order.
    let ready = bot_dir_entries
        .iter()
        .filter(|bot| bot.bot_token_status.is_ready())
        .count();

    report
        .basics
        .push(crate::text!("allbots_ready_token_count", ready));
    report.basics.push(crate::text!(
        "allbots_missing_token_count",
        bot_dir_entries.len() - ready
    ));
    report
        .basics
        .extend(bot_dir_entries.iter().map(|bot_dir_entry| {
            crate::text!(
                "allbots_row",
                bot_dir_entry.bot_name,
                bot_dir_entry.owner_id,
                bot_dir_entry.bot_token_status
            )
        }));

    Ok(report.render())
}

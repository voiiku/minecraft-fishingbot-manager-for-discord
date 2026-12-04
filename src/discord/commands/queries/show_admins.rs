use crate::runtime::config;
use crate::text::report::Report;

/// Returns administrators with names and Discord user IDs.
pub fn show_admins() -> String {
    let admins = &config::ManagerConfig::get_or_init().admins;
    let mut report = Report::new(
        crate::runtime::config::ManagerConfig::get_or_init()
            .constants
            .max_reply_chars,
    );
    report.set_title(crate::text!("admins_title"));
    if admins.is_empty() {
        report.basics.push(crate::text!("admins_empty").to_string());
        return report.render();
    }

    report
        .basics
        .push(crate::text!("common_total_count", admins.iter().count()));
    report.basics.extend(
        admins
            .iter()
            .map(|(user_id, name)| crate::text!("admins_row", name, user_id)),
    );

    report.render()
}

use crate::{runtime::config, text::report::Report};

/// Returns the `/help` text.
pub fn help() -> String {
    let config = config::ManagerConfig::get_or_init();
    let mut report = Report::new(config.constants.max_reply_chars);
    report.set_title(crate::text!("help_title"));
    report.content = Some(config.text.help.clone());
    report.render()
}

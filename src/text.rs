//! Compile-time localized message templates.

pub mod report;

include!(concat!(env!("OUT_DIR"), "/text_macro.rs"));
pub(crate) use __text as text;

#[cfg(test)]
mod tests {
    #[test]
    fn generated_macro_formats_static_and_dynamic_messages() {
        crate::runtime::config::load_test_config();
        assert_eq!(
            crate::text!("bot_rename_succeeded", "duck", "goose"),
            "Bot 'duck' renamed to 'goose' successfully"
        );
        assert_eq!(crate::text!("bot_name_empty"), "Bot name cannot be empty");
    }

    #[test]
    fn generated_macro_binds_each_argument_once() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        crate::runtime::config::load_test_config();
        let calls = AtomicUsize::new(0);
        let argument = || {
            calls.fetch_add(1, Ordering::Relaxed);
            "duck"
        };
        assert_eq!(
            crate::text!("bot_start_already_queued", argument()),
            "Error: bot 'duck' is already in the start queue; no need to start it again."
        );
        assert_eq!(calls.load(Ordering::Relaxed), 1);
    }
}

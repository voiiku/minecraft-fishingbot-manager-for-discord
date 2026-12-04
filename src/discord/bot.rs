//! Discord bot assembly entry point.

mod connection;
mod framework;
mod notifications;
mod run;
mod watchdog;

pub use run::run;
pub use watchdog::Watchdog;

//! Discord connection health checks and reconnect requests.
//! - This file: `Watchdog` construction and singleton access.
//! - `probe`: network-state detection and REST health probes.

use std::sync::atomic::AtomicBool;
use std::sync::{LockResult, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use crate::runtime::config;

static WATCHDOG: OnceLock<Watchdog> = OnceLock::new();

mod probe;

/// Acquires the watchdog mutex, logging diagnostics and terminating if it is poisoned.
///
/// Centralizes all watchdog lock access to avoid duplicating diagnostics at call sites.
fn lock_or_panic<'a, T>(
    lock_result: LockResult<MutexGuard<'a, T>>,
    message: &'static str,
) -> MutexGuard<'a, T> {
    lock_result.unwrap_or_else(|_| panic!("{message}"))
}

/// Tracks connection health and requests reconnects from the connection loop.
#[derive(Debug)]
pub struct Watchdog {
    /// Detection window: continuous probe failures for this duration count as a disconnect;
    /// reconnects also wait for this duration after a disconnect.
    window: Duration,
    /// REST probe interval.
    probe_interval: Duration,
    /// Initial handshake timeout; a connection is considered unready after this duration.
    first_handshake_timeout: Duration,
    /// Start time of the current connection attempt.
    started: Mutex<Instant>,
    /// Time of the last successful handshake; `None` means this attempt has not connected.
    last_handshake: Mutex<Option<Instant>>,
    /// Start time of the first probe failure; cleared after a successful probe.
    unhealthy_since: Mutex<Option<Instant>>,
    /// Whether any handshake has succeeded in this process, used to log readiness once.
    ever_handshaken: AtomicBool,
    /// Signal used to wake the process entry point after a disconnect.
    reconnect_signal: tokio::sync::Notify,
    /// Reconnect reason submitted by the detector to the process entry point.
    reconnect_reason: Mutex<Option<String>>,
}

impl Watchdog {
    /// Gets the process-wide watchdog, creating it from the loaded config on first use.
    /// Panics if configuration has not been loaded.
    pub fn get_or_init() -> &'static Self {
        WATCHDOG.get_or_init(|| {
            let timing = &config::ManagerConfig::get_or_init().timing;
            Self::new(
                Instant::now(),
                timing.watchdog_window(),
                timing.probe_interval(),
                timing.first_handshake_timeout(),
            )
        })
    }

    /// Creates a watchdog with explicit timings without reading configuration (test-only).
    pub fn new(
        started: Instant,
        window: Duration,
        probe_interval: Duration,
        first_handshake_timeout: Duration,
    ) -> Self {
        Self {
            window,
            probe_interval,
            first_handshake_timeout,
            started: Mutex::new(started),
            last_handshake: Mutex::new(None),
            unhealthy_since: Mutex::new(None),
            ever_handshaken: AtomicBool::new(false),
            reconnect_signal: tokio::sync::Notify::new(),
            reconnect_reason: Mutex::new(None),
        }
    }

    /// Detection window.
    pub fn window(&self) -> Duration {
        self.window
    }

    /// Probe interval.
    pub fn probe_interval(&self) -> Duration {
        self.probe_interval
    }

    /// Initial handshake timeout.
    pub fn first_handshake_timeout(&self) -> Duration {
        self.first_handshake_timeout
    }

    pub fn reconnect_signal(&self) -> &tokio::sync::Notify {
        &self.reconnect_signal
    }

    pub fn request_reconnect(&self, reason: String) {
        *lock_or_panic(
            self.reconnect_reason.lock(),
            crate::text!("watchdog_reconnect_reason_lock_record"),
        ) = Some(reason);
        self.reconnect_signal.notify_one();
    }

    pub fn take_pending_reconnect_reason(&self) -> Option<String> {
        lock_or_panic(
            self.reconnect_reason.lock(),
            crate::text!("watchdog_reconnect_reason_lock_read"),
        )
        .take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn singleton_is_initialized_once() {
        const CHILD: &str = "FISHBOT_WATCHDOG_SINGLETON_TEST_CHILD";
        if std::env::var_os(CHILD).is_some() {
            config::load_test_config();
            let watchdog = Watchdog::get_or_init();
            let timing = &config::ManagerConfig::get_or_init().timing;
            assert!(std::ptr::eq(watchdog, Watchdog::get_or_init()));
            assert_eq!(watchdog.window(), timing.watchdog_window());
            assert_eq!(watchdog.probe_interval(), timing.probe_interval());
            assert_eq!(
                watchdog.first_handshake_timeout(),
                timing.first_handshake_timeout()
            );
            return;
        }

        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "discord::bot::watchdog::tests::singleton_is_initialized_once",
                "--nocapture",
            ])
            .env(CHILD, "1")
            .output()
            .expect("run isolated watchdog singleton test");
        assert!(
            output.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

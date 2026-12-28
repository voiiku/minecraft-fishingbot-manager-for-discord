//! Watchdog network-state detection and REST health probes. `GatewayState` is internal;
//! other modules submit events through `record_*` and wait for reconnect signals.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use poise::serenity_prelude as serenity;

use super::{Watchdog, lock_or_panic};

/// The four network states.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GatewayState {
    /// Connected, with no continuous probe failures.
    Alive,
    /// No disconnect condition has been met; awaiting further events.
    Waiting,
    /// No READY / RESUMED event has arrived during this connection attempt.
    NeverReady,
    /// REST probes have failed continuously for the detection window.
    Unreachable,
}

impl GatewayState {
    /// Log text for the disconnect reason, or `None` while connected.
    fn lost_reason(self) -> Option<String> {
        match self {
            Self::NeverReady => Some(crate::text!("gateway_lost_never_ready").to_string()),
            Self::Unreachable => Some(crate::text!("gateway_lost_unreachable").to_string()),
            Self::Alive | Self::Waiting => None,
        }
    }
}

/// Network-state detection and probe task implementation.
impl Watchdog {
    /// Starts a new connection attempt and clears the previous attempt's state.
    pub fn begin_connection_attempt(&self, now: Instant) {
        *lock_or_panic(self.started.lock(), || {
            crate::text!("watchdog_started_lock_reset")
        }) = now;
        *lock_or_panic(self.last_handshake.lock(), || {
            crate::text!("watchdog_last_handshake_lock_clear")
        }) = None;
        *lock_or_panic(self.unhealthy_since.lock(), || {
            crate::text!("watchdog_unhealthy_since_lock_clear")
        }) = None;
    }

    /// Records a successful handshake and clears probe failures; reports whether it is the first.
    pub fn record_handshake_success(&self, now: Instant) -> bool {
        *lock_or_panic(self.last_handshake.lock(), || {
            crate::text!("watchdog_last_handshake_lock_record")
        }) = Some(now);
        self.clear_probe_failures();
        !self.ever_handshaken.swap(true, Ordering::Relaxed)
    }

    /// Clears the probe-failure start time, restoring the `Alive` condition.
    pub fn clear_probe_failures(&self) {
        *lock_or_panic(self.unhealthy_since.lock(), || {
            crate::text!("watchdog_unhealthy_since_lock_clear")
        }) = None;
    }

    /// Records the first probe failure; subsequent calls do not update it.
    pub fn record_probe_failure_start(&self, now: Instant) -> bool {
        let mut unhealthy_since = lock_or_panic(self.unhealthy_since.lock(), || {
            crate::text!("watchdog_unhealthy_since_lock_record")
        });
        if unhealthy_since.is_none() {
            *unhealthy_since = Some(now);
            true
        } else {
            false
        }
    }

    /// Determines network state from the current time and watchdog fields.
    fn state(&self, now: Instant) -> GatewayState {
        let handshaken = lock_or_panic(self.last_handshake.lock(), || {
            crate::text!("watchdog_last_handshake_lock_read")
        })
        .is_some();
        if !handshaken {
            let timeout = *lock_or_panic(self.started.lock(), || {
                crate::text!("watchdog_started_lock_read")
            }) + self.first_handshake_timeout;
            return if now >= timeout {
                GatewayState::NeverReady
            } else {
                GatewayState::Waiting
            };
        }
        let unhealthy_since = *lock_or_panic(self.unhealthy_since.lock(), || {
            crate::text!("watchdog_unhealthy_since_lock_read")
        });
        match unhealthy_since {
            Some(unhealthy_since) if now.duration_since(unhealthy_since) >= self.window => {
                GatewayState::Unreachable
            }
            _ => GatewayState::Alive,
        }
    }

    /// Starts REST probes at [`Watchdog::probe_interval`] and requests reconnects on disconnect.
    /// `stop` terminates this probe run.
    pub fn probe(&'static self, http: Arc<serenity::Http>, stop: Arc<AtomicBool>) {
        tokio::spawn(async move {
            let interval = self.probe_interval;

            loop {
                tokio::time::sleep(interval).await;
                if stop.load(Ordering::Relaxed) {
                    return;
                }

                let probed = http.get_current_user().await;
                // Discard the result if a stop request arrives during the probe.
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                // A successful request means the network is available; otherwise, start timing it.
                match probed {
                    Ok(_) => self.clear_probe_failures(),
                    Err(e) => {
                        if self.record_probe_failure_start(Instant::now()) {
                            log::warn!("{}", crate::text!("probe_failed", e));
                        }
                    }
                }
                // Request a reconnect and stop on disconnect; the main loop starts the next run.
                if let Some(reason) = self.state(Instant::now()).lost_reason() {
                    self.request_reconnect(reason);
                    return;
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    /// Timeout values used to calculate relative test times.
    const WINDOW: Duration = Duration::from_secs(30);
    const PROBE_INTERVAL: Duration = Duration::from_secs(10);
    const FIRST_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(60);

    /// Create a watchdog starting now for assertions against relative times.
    fn watchdog_at_start() -> (Watchdog, Instant) {
        let started = Instant::now();
        (
            Watchdog::new(started, WINDOW, PROBE_INTERVAL, FIRST_HANDSHAKE_TIMEOUT),
            started,
        )
    }

    #[test]
    #[should_panic(expected = "Watchdog.started mutex poisoned: reset failed")]
    fn poisoned_watchdog_lock_reports_diagnostic_instead_of_key() {
        crate::runtime::config::load_test_config();
        let (watchdog, started) = watchdog_at_start();
        let result = std::panic::catch_unwind(|| {
            let _guard = watchdog.started.lock().unwrap();
            panic!("poison startup lock");
        });
        assert!(result.is_err());
        watchdog.begin_connection_attempt(started);
    }

    /// A missing first handshake changes from Waiting to NeverReady at the deadline.
    #[test]
    fn missing_handshake_is_lost_after_timeout() {
        let (watchdog, started) = watchdog_at_start();

        assert_eq!(watchdog.state(started), GatewayState::Waiting);
        assert_eq!(
            watchdog.state(started + FIRST_HANDSHAKE_TIMEOUT - Duration::from_secs(1)),
            GatewayState::Waiting
        );
        assert_eq!(
            watchdog.state(started + FIRST_HANDSHAKE_TIMEOUT),
            GatewayState::NeverReady
        );
    }

    /// Ready is reported once per process, including across reconnects.
    #[test]
    fn only_the_first_handshake_reports_ready() {
        let (watchdog, started) = watchdog_at_start();

        assert!(watchdog.record_handshake_success(started));
        assert!(!watchdog.record_handshake_success(started));

        // Reconnection clears per-attempt state, but the process-level ready report is retained.
        watchdog.begin_connection_attempt(started);
        assert!(!watchdog.record_handshake_success(started));
    }

    /// A successful handshake with healthy probes produces Alive.
    #[test]
    fn handshake_and_probe_are_alive() {
        let (watchdog, started) = watchdog_at_start();
        watchdog.record_handshake_success(started);
        watchdog.clear_probe_failures();

        assert_eq!(watchdog.state(started), GatewayState::Alive);
        // Time passing does not affect the state while probes remain healthy.
        watchdog.clear_probe_failures();
        assert_eq!(watchdog.state(started + WINDOW * 10), GatewayState::Alive);
    }

    /// Continuous probe failures change Alive to Unreachable after the window.
    #[test]
    fn continuous_probe_failure_loses_after_window() {
        let (watchdog, started) = watchdog_at_start();
        watchdog.record_handshake_success(started);
        assert!(watchdog.record_probe_failure_start(started));

        assert_eq!(watchdog.state(started), GatewayState::Alive);
        assert_eq!(
            watchdog.state(started + WINDOW - Duration::from_secs(1)),
            GatewayState::Alive
        );
        assert_eq!(watchdog.state(started + WINDOW), GatewayState::Unreachable);
    }

    /// Record the failure start only once so retries cannot extend the deadline.
    #[test]
    fn repeated_failures_do_not_push_the_deadline() {
        let (watchdog, started) = watchdog_at_start();
        watchdog.record_handshake_success(started);
        assert!(watchdog.record_probe_failure_start(started));

        // Repeated failures do not change the original start time.
        for _ in 0..5 {
            assert!(!watchdog.record_probe_failure_start(started));
        }

        assert_eq!(watchdog.state(started + WINDOW), GatewayState::Unreachable);
    }

    /// Clearing probe failures immediately restores Alive.
    #[test]
    fn recovered_probe_revives_the_watchdog() {
        let (watchdog, started) = watchdog_at_start();
        watchdog.record_handshake_success(started);
        assert!(watchdog.record_probe_failure_start(started));
        assert_eq!(watchdog.state(started + WINDOW), GatewayState::Unreachable);

        watchdog.clear_probe_failures();

        assert_eq!(watchdog.state(started + WINDOW), GatewayState::Alive);
    }

    /// A renewed handshake restores health and clears probe failures.
    #[test]
    fn resumed_handshake_revives_the_watchdog() {
        let (watchdog, started) = watchdog_at_start();
        watchdog.record_handshake_success(started);
        assert!(watchdog.record_probe_failure_start(started));

        let resumed_at = started + WINDOW;
        watchdog.record_handshake_success(resumed_at);

        assert_eq!(watchdog.state(resumed_at + WINDOW), GatewayState::Alive);
    }

    /// A new attempt restarts the initial-handshake timeout and clears the prior attempt.
    /// Without the reset, reconnection would reuse the process start and become `NeverReady`.
    #[test]
    fn beginning_a_new_attempt_restarts_the_timeout() {
        let (watchdog, started) = watchdog_at_start();
        assert_eq!(
            watchdog.state(started + FIRST_HANDSHAKE_TIMEOUT),
            GatewayState::NeverReady
        );

        let reconnected_at = started + WINDOW * 10;
        watchdog.begin_connection_attempt(reconnected_at);

        assert_eq!(
            watchdog.state(reconnected_at),
            GatewayState::Waiting,
            "reconnection must still be inside the handshake timeout"
        );
        assert_eq!(
            watchdog.state(reconnected_at + FIRST_HANDSHAKE_TIMEOUT),
            GatewayState::NeverReady,
            "the timeout must start at reconnection, not process startup"
        );

        // Clear the prior failure window so reconnection starts with a clean state.
        watchdog.record_handshake_success(reconnected_at);
        assert!(watchdog.record_probe_failure_start(reconnected_at));
        watchdog.begin_connection_attempt(reconnected_at + WINDOW);
        assert_eq!(
            watchdog.state(reconnected_at + WINDOW),
            GatewayState::Waiting
        );
    }
}

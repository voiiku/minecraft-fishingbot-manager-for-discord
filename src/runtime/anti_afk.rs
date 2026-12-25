//! Continuously sends anti-AFK input to screen sessions matching the configured prefix.

use input_pulse::InputPulse;

use std::sync::Mutex;

use crate::runtime::config::ManagerConfig;

pub(super) static ANTI_AFK: Mutex<Option<InputPulse>> = Mutex::new(None);

fn with_worker<T>(
    action: impl FnOnce(&mut Option<InputPulse>) -> Result<T, String>,
) -> Result<T, String> {
    let mut worker = ANTI_AFK
        .lock()
        .map_err(|error| crate::text!("anti_afk_lock_failed", error))?;
    action(&mut worker)
}

/// Starts anti-AFK and reports whether it was newly started; thread startup does not guarantee
/// that a matching session exists or input was delivered.
pub(crate) async fn start_anti_afk() -> Result<bool, String> {
    tokio::task::spawn_blocking(move || {
        with_worker(|worker| {
            if worker.as_ref().is_some_and(InputPulse::is_running) {
                return Ok(false);
            }
            if let Some(mut pulse) = worker.take() {
                pulse
                    .wait()
                    .map_err(|error| crate::text!("anti_afk_worker_failed", error))?;
            }

            let config = ManagerConfig::get_or_init();
            let mut pulse = config
                .anti_afk
                .input_pulse_config(
                    &config.runtime.screen_prefix,
                    config.constants.anti_afk_input_delay_seconds,
                )
                .and_then(InputPulse::new)
                .map_err(|error| crate::text!("anti_afk_config_failed", error))?;
            pulse
                .start(|_| {})
                .map_err(|error| crate::text!("anti_afk_start_failed", error))?;
            *worker = Some(pulse);
            Ok(true)
        })
    })
    .await
    .map_err(|error| crate::text!("anti_afk_start_failed", error))?
}

/// Requests shutdown and waits for the thread; returns an error if it is not running.
/// Shutdown may wait for the current input or system call and has no fixed time limit.
pub(crate) async fn stop_anti_afk() -> Result<(), String> {
    tokio::task::spawn_blocking(move || {
        with_worker(|worker| {
            let Some(mut pulse) = worker.take() else {
                return Err(crate::text!("anti_afk_stop_not_running").to_string());
            };
            let running = pulse.is_running();
            pulse
                .stop()
                .map_err(|error| crate::text!("anti_afk_worker_failed", error))?;
            if !running {
                return Err(crate::text!("anti_afk_stop_not_running").to_string());
            }
            Ok(())
        })
    })
    .await
    .map_err(|error| crate::text!("anti_afk_stop_failed", error))?
}

pub(crate) fn is_anti_afk_running() -> Result<bool, String> {
    with_worker(|worker| Ok(worker.as_ref().is_some_and(InputPulse::is_running)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use input_pulse::{InputPulseConfig, TargetMode};

    static TEST_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

    #[tokio::test]
    async fn stopping_an_inactive_task_returns_error() {
        crate::runtime::config::load_test_config();
        let _guard = TEST_LOCK.lock().await;
        assert!(!is_anti_afk_running().expect("query inactive task"));
        assert_eq!(
            stop_anti_afk().await.unwrap_err(),
            crate::text!("anti_afk_stop_not_running")
        );
        let config =
            InputPulseConfig::new(TargetMode::ScreenSession, "fb_", "!ENTER!", 180, 0.03, 1)
                .unwrap();
        *ANTI_AFK.lock().unwrap() = Some(InputPulse::new(config).unwrap());
        assert!(!is_anti_afk_running().expect("query inactive worker"));
        assert!(ANTI_AFK.lock().unwrap().is_some(), "query must not collect");

        assert_eq!(
            stop_anti_afk().await.unwrap_err(),
            crate::text!("anti_afk_stop_not_running")
        );
        assert!(ANTI_AFK.lock().unwrap().is_none());
        assert_eq!(
            stop_anti_afk().await.unwrap_err(),
            crate::text!("anti_afk_stop_not_running")
        );
        assert!(!is_anti_afk_running().expect("query stopped task"));
    }

    #[tokio::test]
    #[ignore = "requires GNU screen"]
    async fn running_worker_is_reported_and_stopped() {
        crate::runtime::config::load_test_config();
        let _guard = TEST_LOCK.lock().await;
        let prefix = format!(
            "__anti_afk_test_{}_{:?}__",
            std::process::id(),
            std::time::SystemTime::now()
        );
        let config = InputPulseConfig::new(
            TargetMode::ScreenSession,
            prefix,
            "!/!!/!!ENTER!",
            180,
            0.03,
            1,
        )
        .unwrap();
        for _ in 0..2 {
            let mut pulse = InputPulse::new(config.clone()).unwrap();
            pulse.start(|_| {}).expect("start worker");
            *ANTI_AFK.lock().unwrap() = Some(pulse);

            let running = is_anti_afk_running();
            let duplicate = start_anti_afk().await;
            let stopped = stop_anti_afk().await;

            assert!(running.expect("query running worker"));
            assert!(!duplicate.expect("duplicate start"));
            stopped.expect("stop and join worker");
            assert!(!is_anti_afk_running().expect("query stopped worker"));
            assert_eq!(
                stop_anti_afk().await.unwrap_err(),
                crate::text!("anti_afk_stop_not_running")
            );
        }
    }

    #[tokio::test]
    #[ignore = "requires GNU screen"]
    async fn stopped_worker_error_is_not_hidden() {
        crate::runtime::config::load_test_config();
        let _guard = TEST_LOCK.lock().await;
        let config = InputPulseConfig::new(
            TargetMode::ScreenSession,
            "test-anti-afk",
            "!ENTER!",
            180,
            0.03,
            1,
        )
        .unwrap();
        let mut pulse = InputPulse::new(config).unwrap();
        let (sender, receiver) = tokio::sync::oneshot::channel();
        let mut sender = Some(sender);
        pulse
            .start(move |event| {
                if matches!(event, input_pulse::RunEvent::Started) {
                    if let Some(sender) = sender.take() {
                        let _ = sender.send(());
                    }
                    panic!("test worker failure");
                }
            })
            .expect("start worker");
        *ANTI_AFK.lock().unwrap() = Some(pulse);
        receiver.await.expect("worker initialized");
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            while is_anti_afk_running().expect("query worker") {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("worker exits");

        let error = stop_anti_afk()
            .await
            .expect_err("worker failure must be returned");
        assert!(error.contains("test worker failure"), "{error}");
        assert!(ANTI_AFK.lock().unwrap().is_none());
    }
}

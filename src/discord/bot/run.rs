//! Discord connection retry loop.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use poise::serenity_prelude as serenity;

use super::connection::{ConnectionState, connection};
use super::framework::{build_framework, classify_setup_failure};
use super::watchdog::Watchdog;
use crate::runtime::config;

enum AttemptEnd {
    BuildFailed(String),
    ConnectedEnd(String),
    Shutdown,
}

/// Runs the Discord bridge; permanent errors terminate the process through the shutdown policy.
pub async fn run() -> Result<(), Box<dyn std::error::Error>> {
    let connection = connection();
    let settings = config::ManagerConfig::get_or_init();
    let probe_http = Arc::new(serenity::Http::new(&settings.discord.token));
    let watchdog = Watchdog::get_or_init();
    let mut attempt_count = 0u32;

    loop {
        attempt_count += 1;
        let end = run_attempt(
            &settings.discord.token,
            serenity::GatewayIntents::GUILDS,
            Arc::clone(&probe_http),
            watchdog,
        )
        .await;

        match end {
            AttemptEnd::BuildFailed(reason) => {
                log::warn!(
                    "{}",
                    crate::text!(
                        "reconnect_failed",
                        attempt_count,
                        reason,
                        crate::runtime::format_seconds(watchdog.window())
                    )
                );
            }
            AttemptEnd::ConnectedEnd(reason) => {
                handle_disconnect(connection, &reason);
                log::warn!(
                    "{}",
                    crate::text!(
                        "reconnect_scheduled",
                        attempt_count + 1,
                        crate::runtime::format_seconds(watchdog.window())
                    )
                );
            }
            AttemptEnd::Shutdown => shutdown(connection).await,
        }

        if wait_for_retry(watchdog.window()).await {
            shutdown(connection).await;
        }
    }
}

async fn run_attempt(
    token: &str,
    intents: serenity::GatewayIntents,
    probe_http: Arc<serenity::Http>,
    watchdog: &'static Watchdog,
) -> AttemptEnd {
    watchdog.begin_connection_attempt(Instant::now());
    let framework = build_framework()
        .unwrap_or_else(|message| crate::runtime::shutdown::shutdown_permanently(&message));
    let stop_probe = Arc::new(AtomicBool::new(false));
    watchdog.probe(probe_http, Arc::clone(&stop_probe));

    let mut client = match serenity::ClientBuilder::new(token, intents)
        .framework(framework)
        .await
    {
        Ok(client) => client,
        Err(error) => {
            stop_probe.store(true, Ordering::Relaxed);
            let (reason, permanent) = classify_setup_failure(&error.to_string());
            if permanent {
                crate::runtime::shutdown::shutdown_permanently(&reason);
            }
            return AttemptEnd::BuildFailed(reason);
        }
    };

    let end = tokio::select! {
        result = client.start() => AttemptEnd::ConnectedEnd(client_end_reason(result)),
        _ = watchdog.reconnect_signal().notified() => AttemptEnd::ConnectedEnd(
            watchdog.take_pending_reconnect_reason()
                .expect("watchdog reconnect signal must include a reason")
        ),
        _ = wait_for_shutdown_signal() => AttemptEnd::Shutdown,
    };

    stop_probe.store(true, Ordering::Relaxed);
    client.shard_manager.shutdown_all().await;
    end
}

fn client_end_reason(result: Result<(), serenity::Error>) -> String {
    match result {
        Ok(()) => crate::text!("discord_client_ended").to_string(),
        Err(error) => crate::text!("discord_client_error", error),
    }
}

async fn wait_for_retry(delay: Duration) -> bool {
    tokio::select! {
        _ = tokio::time::sleep(delay) => false,
        _ = wait_for_shutdown_signal() => true,
    }
}

fn handle_disconnect(connection: &ConnectionState, reason: &str) {
    connection.record_disconnect();
    log::warn!("{reason}");
    match crate::runtime::shutdown::shutdown_all_bots() {
        Ok(report) => log::info!("{report}"),
        Err(error) => log::error!("{error}"),
    }
}

async fn shutdown(connection: &ConnectionState) -> ! {
    log::info!("{}", crate::text!("shutdown_signal"));
    let report = crate::runtime::shutdown::shutdown_report();
    super::notifications::send_shutdown_report(connection, &report).await;
    std::process::exit(0);
}

async fn wait_for_shutdown_signal() {
    let mut terminate_signal =
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(signal) => signal,
            Err(error) => {
                log::warn!("{}", crate::text!("sigterm_register_failed", error));
                let _ = tokio::signal::ctrl_c().await;
                return;
            }
        };

    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = terminate_signal.recv() => {}
    }
}

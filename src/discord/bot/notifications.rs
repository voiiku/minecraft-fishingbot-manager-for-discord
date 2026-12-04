use poise::serenity_prelude as serenity;

use super::connection::ConnectionState;
use crate::runtime::config;

pub(crate) async fn notify_reconnect_success(
    connection: &ConnectionState,
    ctx: &serenity::Context,
) {
    let Some(offline_since) = connection.take_offline_since() else {
        return;
    };
    let offline_since_text = chrono::DateTime::<chrono::Local>::from(offline_since)
        .format(
            config::ManagerConfig::get_or_init()
                .constants
                .display_timestamp_format,
        )
        .to_string();
    let offline_secs = offline_since
        .elapsed()
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0);
    let notice = crate::text!("reconnect_notice_body", offline_since_text, offline_secs);
    let (notified, failed) = notify_guilds(ctx, &notice).await;
    log::info!(
        "{}",
        crate::text!("reconnected_after_offline", offline_secs, notified, failed)
    );
}

pub(crate) async fn send_shutdown_report(connection: &ConnectionState, report: &str) {
    let Some(ctx) = connection.notice_context() else {
        log::warn!("{}", crate::text!("shutdown_report_no_context"));
        return;
    };
    let timeout = config::ManagerConfig::get_or_init()
        .constants
        .shutdown_report_timeout;
    match tokio::time::timeout(timeout, notify_guilds(&ctx, report)).await {
        Ok((notified, failed)) => {
            log::info!(
                "{}",
                crate::text!("shutdown_report_notified", notified, failed)
            );
        }
        Err(_) => log::warn!(
            "{}",
            crate::text!("shutdown_report_timeout", timeout.as_secs())
        ),
    }
}

async fn notify_guilds(ctx: &serenity::Context, message: &str) -> (usize, usize) {
    let mut notified = 0;
    let mut failed = 0;
    for id in ctx.cache.guilds() {
        let (guild_name, channel) = ctx.cache.guild(id).map_or_else(
            || (id.to_string(), None),
            |guild| {
                let channel = guild.system_channel_id.or_else(|| {
                    guild
                        .channels
                        .values()
                        .filter(|channel| channel.kind == serenity::ChannelType::Text)
                        .map(|channel| channel.id)
                        .min()
                });
                (guild.name.clone(), channel)
            },
        );
        let Some(channel) = channel else {
            failed += 1;
            log::warn!("{}", crate::text!("reconnect_notice_no_channel"));
            continue;
        };
        match channel.say(&ctx.http, message).await {
            Ok(_) => notified += 1,
            Err(error) => {
                failed += 1;
                log::warn!(
                    "{}",
                    crate::text!("reconnect_notice_failed", guild_name, error)
                );
            }
        }
    }
    (notified, failed)
}

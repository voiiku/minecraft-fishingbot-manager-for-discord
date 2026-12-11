//! Poise framework setup, events, and error handling.

use std::time::Instant;

use poise::serenity_prelude as serenity;

use super::watchdog::Watchdog;
use crate::discord::commands::{CommandError, try_register_missing_sync_commands};
use crate::runtime::config;

pub(crate) fn build_framework() -> Result<poise::Framework<(), CommandError>, String> {
    Ok(poise::Framework::builder()
        .options(poise::FrameworkOptions {
            commands: crate::discord::commands::all_commands()?,
            event_handler: |framework_ctx, event| Box::pin(on_event(framework_ctx, event)),
            on_error: |error| Box::pin(on_error(error)),
            ..Default::default()
        })
        .setup(move |ctx, ready, framework| {
            Box::pin(async move {
                let application_id = ready.user.id;
                log::info!(
                    "{}",
                    crate::text!("discord_connected", application_id.get())
                );
                log::info!(
                    "{}",
                    crate::text!(
                        "invite_url",
                        invite_url(
                            application_id,
                            config::ManagerConfig::get_or_init()
                                .constants
                                .discord_invite_permissions
                        )
                    )
                );

                try_register_missing_sync_commands(
                    &ctx.http,
                    &framework.options().commands,
                    &config::ManagerConfig::get_or_init().discord.guild_ids,
                )
                .await?;

                Ok(())
            })
        })
        .build())
}

async fn on_event(
    framework_ctx: poise::FrameworkContext<'_, (), CommandError>,
    event: &serenity::FullEvent,
) -> Result<(), CommandError> {
    crate::discord::commands::reply_to_expired_livechat_interaction(
        framework_ctx.serenity_context,
        event,
    )
    .await?;
    if !matches!(
        event,
        serenity::FullEvent::Ready { .. } | serenity::FullEvent::Resume { .. }
    ) {
        return Ok(());
    }

    let watchdog = Watchdog::get_or_init();
    if watchdog.record_handshake_success(Instant::now()) {
        log::info!(
            "{}",
            crate::text!(
                "watchdog_ready",
                crate::runtime::format_seconds(watchdog.window()),
                crate::runtime::format_seconds(watchdog.probe_interval()),
                crate::runtime::format_seconds(watchdog.first_handshake_timeout())
            )
        );
    }
    let connection = super::connection::connection();
    connection.remember_notice_context(framework_ctx.serenity_context);
    super::notifications::notify_reconnect_success(connection, framework_ctx.serenity_context)
        .await;
    Ok(())
}

async fn on_error(error: poise::FrameworkError<'_, (), CommandError>) {
    match error {
        poise::FrameworkError::Setup { error, .. } => {
            let (message, permanent) = classify_setup_failure(&error.to_string());
            if permanent {
                crate::runtime::shutdown::shutdown_permanently(&message);
            }
            Watchdog::get_or_init().request_reconnect(message);
        }
        poise::FrameworkError::Command { error, ctx, .. } => {
            if error.downcast_ref::<serenity::Error>().is_none() {
                log::error!("{}", crate::text!("command_run_failed", error));
                crate::discord::commands::reply_command_failure(ctx).await;
            }
        }
        poise::FrameworkError::CommandPanic { payload, ctx, .. } => {
            log::error!(
                "{}",
                crate::text!(
                    "command_run_failed",
                    payload.as_deref().unwrap_or("command panicked")
                )
            );
            crate::discord::commands::reply_command_failure(ctx).await;
        }
        other => {
            log::warn!("{}", crate::text!("framework_error", other));
        }
    }
}

fn invite_url(application_id: serenity::UserId, permissions: u64) -> String {
    format!(
        "https://discord.com/oauth2/authorize?client_id={}&scope=bot+applications.commands&permissions={permissions}",
        application_id.get(),
    )
}

pub(crate) fn classify_setup_failure(error: &str) -> (String, bool) {
    if ["Missing Access", "Unknown Guild"]
        .iter()
        .any(|phrase| error.contains(phrase))
    {
        (crate::text!("discord_init_failed_not_invited", error), true)
    } else if ["Unauthorized", "Invalid Token", "401"]
        .iter()
        .any(|phrase| error.contains(phrase))
    {
        (crate::text!("discord_init_failed_bad_token", error), true)
    } else {
        (crate::text!("discord_init_failed", error), false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXPECTED_PERMISSIONS: u64 = 0x400 | 0x800 | 0x2000 | 0x4000 | 0x8000;
    const ADMINISTRATOR: u64 = 0x8;
    const MANAGE_GUILD: u64 = 0x20;
    const MENTION_EVERYONE: u64 = 0x1_0000;

    #[test]
    fn setup_failures_keep_their_category_and_retry_policy() {
        config::load_test_config();
        for error in ["Missing Access", "Unknown Guild", "Missing Access: 401"] {
            assert_eq!(
                classify_setup_failure(error),
                (crate::text!("discord_init_failed_not_invited", error), true)
            );
        }
        for error in ["Unauthorized", "Invalid Token", "HTTP 401"] {
            assert_eq!(
                classify_setup_failure(error),
                (crate::text!("discord_init_failed_bad_token", error), true)
            );
        }
        let error = "connection refused";
        assert_eq!(
            classify_setup_failure(error),
            (crate::text!("discord_init_failed", error), false)
        );
    }

    #[test]
    fn invite_url_carries_the_documented_scopes_and_permissions() {
        config::load_test_config();
        let url = invite_url(
            serenity::UserId::new(123),
            config::ManagerConfig::get_or_init()
                .constants
                .discord_invite_permissions,
        );
        let permissions = permissions_in(&url);
        assert_eq!(permissions, EXPECTED_PERMISSIONS);
        assert_eq!(permissions & ADMINISTRATOR, 0);
        assert_eq!(permissions & MANAGE_GUILD, 0);
        assert_eq!(permissions & MENTION_EVERYONE, 0);
        assert!(url.contains("scope=bot+applications.commands"), "{url}");
        assert_eq!(url.matches("permissions=").count(), 1, "{url}");
    }

    fn permissions_in(url: &str) -> u64 {
        let (_, after_permissions) = url
            .split_once("permissions=")
            .expect("invite URL must contain permissions");
        let raw_value = after_permissions
            .split('&')
            .next()
            .expect("permissions must have a value");
        raw_value.parse().expect("permissions must be decimal")
    }
}

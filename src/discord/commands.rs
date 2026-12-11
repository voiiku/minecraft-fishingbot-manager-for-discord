//! Discord command declarations, registry, and dispatch.

pub mod accounts;
mod autocomplete;
pub mod control;
mod livechat;
mod permissions;
pub mod queries;
mod registration;
mod reply;

use poise::Modal;
use poise::serenity_prelude as serenity;

use crate::runtime::config::ManagerConfig;
pub use control::set_anti_afk;
pub(crate) use livechat::reply_to_expired_livechat_interaction;
pub use permissions::begin_command_sync;
pub use registration::try_register_missing_sync_commands;
pub use reply::reply_command_failure;

use autocomplete::{
    autocomplete_any_bot_names, autocomplete_not_running_bot_names, autocomplete_running_bot_names,
};
use reply::{
    log_reply, run_async_and_reply, run_blocking_and_reply, run_control_with_notice, say_and_log,
    say_final_report,
};

pub type CommandError = Box<dyn std::error::Error + Send + Sync>;
pub type Context<'a> = poise::Context<'a, (), CommandError>;
pub(crate) type ApplicationContext<'a> = poise::ApplicationContext<'a, (), CommandError>;
pub type Command = poise::Command<(), CommandError>;

pub fn all_commands() -> Result<Vec<Command>, String> {
    let mut commands = declared_commands();
    registration::localize_commands(&mut commands)?;
    Ok(commands)
}

fn declared_commands() -> Vec<Command> {
    vec![
        help(),
        ping(),
        checkserver(),
        sync_commands(),
        show(),
        bot(),
        token(),
        log(),
        livechat(),
        start(),
        stop(),
        restart(),
        pause(),
        unpause(),
        command(),
        startall(),
        stopall(),
        restartall(),
        pauseall(),
        unpauseall(),
        commandall(),
        anti_afk(),
    ]
}

#[poise::command(slash_command)]
pub(crate) async fn help(ctx: Context<'_>) -> Result<(), CommandError> {
    say_and_log(ctx, queries::help()).await
}

#[poise::command(slash_command)]
pub(crate) async fn checkserver(ctx: Context<'_>) -> Result<(), CommandError> {
    run_async_and_reply(ctx, queries::check_server()).await
}

#[poise::command(slash_command)]
pub(crate) async fn ping(
    ctx: Context<'_>,
    host: Option<String>,
    port: Option<i64>,
) -> Result<(), CommandError> {
    let port = match port {
        Some(port) => match u16::try_from(port) {
            Ok(port) if port > 0 => Some(port),
            _ => {
                say_and_log(ctx, crate::text!("command_ping_port_usage")).await?;
                return Ok(());
            }
        },
        None => None,
    };
    run_async_and_reply(ctx, queries::ping_server(host.as_deref(), port)).await
}

#[poise::command(
    slash_command,
    subcommands("status", "botconfig", "mybots", "allbots", "admins")
)]
pub(crate) async fn show(_ctx: Context<'_>) -> Result<(), CommandError> {
    Ok(())
}

#[poise::command(slash_command)]
pub(crate) async fn status(ctx: Context<'_>) -> Result<(), CommandError> {
    ctx.defer().await?;
    let pages = match tokio::task::spawn_blocking(queries::show_status).await? {
        Ok(pages) => pages,
        Err(message) => return say_and_log(ctx, message).await,
    };
    let total = pages.len();
    for (index, page) in pages.into_iter().enumerate() {
        let (reply, log_text) = page.into_reply();
        let sent = match (index, ctx) {
            (0, poise::Context::Application(application)) => {
                let edit =
                    reply.to_slash_initial_response_edit(serenity::EditInteractionResponse::new());
                application
                    .interaction
                    .edit_response(application.serenity_context(), edit)
                    .await
                    .map(|_| ())
            }
            _ => ctx.send(reply).await.map(|_| ()),
        };
        if let Err(error) = sent {
            log::error!(
                "{}",
                crate::text!(
                    "status_embed_send_failed_log_message",
                    index + 1,
                    total,
                    error
                )
            );
            let notice = crate::text!("status_embed_send_failed", index, total);
            if let Err(notice_error) = say_and_log(ctx, notice).await {
                log::error!(
                    "{}",
                    crate::text!("status_embed_send_notice_failed_log_message", notice_error)
                );
            }
            return Err(Box::new(error));
        }
        log_reply(
            ctx.author().id.get(),
            &ctx.command().qualified_name,
            &log_text,
        );
    }
    Ok(())
}

#[poise::command(slash_command)]
pub(crate) async fn botconfig(ctx: Context<'_>) -> Result<(), CommandError> {
    let caller_id = ctx.author().id.get();
    ctx.defer().await?;
    let config_view = tokio::task::spawn_blocking(queries::show_bot_config).await?;
    let config_view = match config_view {
        Ok(config_view) => config_view,
        Err(message) => {
            say_and_log(ctx, message).await?;
            return Ok(());
        }
    };
    let body = crate::text!("command_botconfig_attachment_body", config_view.file_name);
    log_reply(caller_id, &ctx.command().qualified_name, &body);
    let attachment = serenity::CreateAttachment::bytes(
        config_view.content.into_bytes(),
        config_view.file_name.clone(),
    );
    ctx.send(
        poise::CreateReply::default()
            .content(body)
            .attachment(attachment),
    )
    .await?;
    Ok(())
}

#[poise::command(slash_command)]
pub(crate) async fn mybots(ctx: Context<'_>) -> Result<(), CommandError> {
    run_blocking_and_reply(ctx, queries::show_my_bots).await
}

#[poise::command(slash_command)]
pub(crate) async fn allbots(ctx: Context<'_>) -> Result<(), CommandError> {
    run_blocking_and_reply(ctx, |_| queries::show_all_bots()).await
}

#[poise::command(slash_command)]
pub(crate) async fn admins(ctx: Context<'_>) -> Result<(), CommandError> {
    run_blocking_and_reply(ctx, |_| Ok(queries::show_admins())).await
}

#[poise::command(slash_command, subcommands("add", "del", "rename", "login"))]
pub(crate) async fn bot(_ctx: Context<'_>) -> Result<(), CommandError> {
    Ok(())
}

#[poise::command(slash_command)]
pub(crate) async fn add(ctx: Context<'_>, name: String) -> Result<(), CommandError> {
    run_blocking_and_reply(ctx, move |caller_id| accounts::add_bot(&name, caller_id)).await
}

#[poise::command(slash_command)]
pub(crate) async fn del(
    ctx: Context<'_>,
    #[autocomplete = "autocomplete_not_running_bot_names"] name: String,
) -> Result<(), CommandError> {
    run_blocking_and_reply(ctx, move |caller_id| accounts::delete_bot(&name, caller_id)).await
}

#[poise::command(slash_command)]
pub(crate) async fn rename(
    ctx: Context<'_>,
    #[autocomplete = "autocomplete_not_running_bot_names"] old_name: String,
    new_name: String,
) -> Result<(), CommandError> {
    run_blocking_and_reply(ctx, move |caller_id| {
        accounts::rename_bot(&old_name, &new_name, caller_id)
    })
    .await
}

#[poise::command(slash_command)]
pub(crate) async fn login(
    ctx: Context<'_>,
    #[autocomplete = "autocomplete_not_running_bot_names"] name: String,
) -> Result<(), CommandError> {
    let caller_id = ctx.author().id.get();
    let command_path = ctx.command().qualified_name.clone();
    let log_bot_name = name.clone();
    ctx.defer_ephemeral().await?;
    let prompt =
        match tokio::task::spawn_blocking(move || accounts::begin_bot_login(&name, caller_id))
            .await?
        {
            Ok(prompt) => prompt,
            Err(message) => {
                log_reply(caller_id, &command_path, &message);
                ctx.send(
                    poise::CreateReply::default()
                        .content(message)
                        .ephemeral(true),
                )
                .await?;
                return Ok(());
            }
        };
    log_reply(
        caller_id,
        &command_path,
        &crate::text!("bot_login_prompt_logged", log_bot_name),
    );
    ctx.send(
        poise::CreateReply::default()
            .content(prompt.message.clone())
            .ephemeral(true),
    )
    .await?;
    let reply = tokio::task::spawn_blocking(move || accounts::finish_bot_login(prompt)).await?;
    log_reply(caller_id, &command_path, &reply);
    ctx.send(poise::CreateReply::default().content(reply).ephemeral(true))
        .await?;
    Ok(())
}

#[poise::command(slash_command)]
pub(crate) async fn log(
    ctx: Context<'_>,
    #[autocomplete = "autocomplete_any_bot_names"] name: String,
    lines: Option<i64>,
) -> Result<(), CommandError> {
    let caller_id = ctx.author().id.get();
    ctx.defer_ephemeral().await?;
    let query_bot_name = name.clone();
    let log_view = tokio::task::spawn_blocking(move || {
        queries::read_bot_log(&query_bot_name, lines, caller_id)
    })
    .await?;
    let log_view = match log_view {
        Ok(log_view) => log_view,
        Err(message) => {
            log_reply(caller_id, &ctx.command().qualified_name, &message);
            ctx.send(
                poise::CreateReply::default()
                    .content(message)
                    .ephemeral(true),
            )
            .await?;
            return Ok(());
        }
    };
    let mut body = crate::text!(
        "command_log_attachment_body",
        name,
        log_view.file_name,
        log_view.lines.len()
    );
    if log_view.dropped_line_count > 0 {
        body.push_str(&crate::text!(
            "command_log_dropped_note",
            log_view.dropped_line_count
        ));
    }
    let attachment = serenity::CreateAttachment::bytes(
        log_view.lines.join("\n").into_bytes(),
        log_view.file_name.clone(),
    );
    log_reply(caller_id, &ctx.command().qualified_name, &body);
    ctx.send(
        poise::CreateReply::default()
            .content(body)
            .attachment(attachment)
            .ephemeral(true),
    )
    .await?;
    Ok(())
}

#[poise::command(slash_command)]
pub(crate) async fn livechat(
    ctx: ApplicationContext<'_>,
    #[autocomplete = "autocomplete_running_bot_names"] name: String,
) -> Result<(), CommandError> {
    livechat::open(ctx, name).await
}

#[poise::command(slash_command)]
pub(crate) async fn token(ctx: ApplicationContext<'_>) -> Result<(), CommandError> {
    let Some(form) = accounts::TokenModal::execute(ctx).await? else {
        return Ok(());
    };
    let caller_id = ctx.author().id.get();
    let reply = tokio::task::spawn_blocking(move || {
        accounts::update_bot_token(&form.bot_name, form.token, caller_id)
    })
    .await?
    .unwrap_or_else(|message| message);
    log_reply(caller_id, &ctx.command().qualified_name, &reply);
    ctx.send(poise::CreateReply::default().content(reply).ephemeral(true))
        .await?;
    Ok(())
}

#[poise::command(slash_command, rename = "anti-afk")]
pub(crate) async fn anti_afk(
    ctx: Context<'_>,
    #[choices("on", "off")] command: &'static str,
) -> Result<(), CommandError> {
    run_async_and_reply(
        ctx,
        control::set_anti_afk(command == "on", ctx.author().id.get()),
    )
    .await
}

#[poise::command(slash_command, rename = "sync-commands")]
pub(crate) async fn sync_commands(ctx: Context<'_>) -> Result<(), CommandError> {
    let caller_id = ctx.author().id.get();
    let _guard = match begin_command_sync(caller_id) {
        Ok(guard) => guard,
        Err(message) => return say_and_log(ctx, message).await,
    };
    ctx.defer().await?;
    say_and_log(
        ctx,
        crate::text!("command_started_notice", "/sync-commands"),
    )
    .await?;
    let serenity_ctx = ctx.serenity_context();
    let mut joined_guild_ids = serenity_ctx.cache.guilds();
    joined_guild_ids.sort_unstable();
    joined_guild_ids.dedup();
    let joined_guilds = joined_guild_ids
        .into_iter()
        .map(|guild_id| {
            let guild_name = serenity_ctx
                .cache
                .guild(guild_id)
                .map(|guild| guild.name.clone())
                .unwrap_or_else(|| guild_id.to_string());
            (guild_id, guild_name)
        })
        .collect();
    let reply = match registration::sync_commands_and_clear_old_scopes(
        ctx.http(),
        &ctx.framework().options.commands,
        &ManagerConfig::get_or_init().discord.guild_ids,
        joined_guilds,
    )
    .await
    {
        Ok(report) => report.render(),
        Err(reason) => crate::text!("command_sync_failed", reason),
    };
    say_final_report(ctx, &reply).await
}

#[poise::command(slash_command)]
pub(crate) async fn start(
    ctx: Context<'_>,
    #[autocomplete = "autocomplete_not_running_bot_names"] name: String,
) -> Result<(), CommandError> {
    run_control_with_notice(ctx, move |caller_id| {
        let names = name.split_whitespace().collect::<Vec<_>>();
        control::plan_start_bots(Some(&names), caller_id)
    })
    .await
}

#[poise::command(slash_command)]
pub(crate) async fn startall(ctx: Context<'_>) -> Result<(), CommandError> {
    run_control_with_notice(ctx, move |caller_id| {
        control::plan_start_bots(None, caller_id)
    })
    .await
}

#[poise::command(slash_command)]
pub(crate) async fn stop(
    ctx: Context<'_>,
    #[autocomplete = "autocomplete_running_bot_names"] name: String,
) -> Result<(), CommandError> {
    run_control_with_notice(ctx, move |caller_id| {
        let names = name.split_whitespace().collect::<Vec<_>>();
        control::plan_stop_bots(Some(&names), caller_id)
    })
    .await
}

#[poise::command(slash_command)]
pub(crate) async fn stopall(ctx: Context<'_>) -> Result<(), CommandError> {
    run_control_with_notice(ctx, move |caller_id| {
        control::plan_stop_bots(None, caller_id)
    })
    .await
}

#[poise::command(slash_command)]
pub(crate) async fn restart(
    ctx: Context<'_>,
    #[autocomplete = "autocomplete_running_bot_names"] name: String,
) -> Result<(), CommandError> {
    run_control_with_notice(ctx, move |caller_id| {
        let names = name.split_whitespace().collect::<Vec<_>>();
        control::plan_restart_bots(Some(&names), caller_id)
    })
    .await
}

#[poise::command(slash_command)]
pub(crate) async fn restartall(ctx: Context<'_>) -> Result<(), CommandError> {
    run_control_with_notice(ctx, move |caller_id| {
        control::plan_restart_bots(None, caller_id)
    })
    .await
}

#[poise::command(slash_command)]
pub(crate) async fn pause(
    ctx: Context<'_>,
    #[autocomplete = "autocomplete_running_bot_names"] name: String,
) -> Result<(), CommandError> {
    run_control_with_notice(ctx, move |caller_id| {
        let names = name.split_whitespace().collect::<Vec<_>>();
        control::plan_pause_bots(Some(&names), caller_id)
    })
    .await
}

#[poise::command(slash_command)]
pub(crate) async fn pauseall(ctx: Context<'_>) -> Result<(), CommandError> {
    run_control_with_notice(ctx, move |caller_id| {
        control::plan_pause_bots(None, caller_id)
    })
    .await
}

#[poise::command(slash_command)]
pub(crate) async fn unpause(
    ctx: Context<'_>,
    #[autocomplete = "autocomplete_running_bot_names"] name: String,
) -> Result<(), CommandError> {
    run_control_with_notice(ctx, move |caller_id| {
        let names = name.split_whitespace().collect::<Vec<_>>();
        control::plan_unpause_bots(Some(&names), caller_id)
    })
    .await
}

#[poise::command(slash_command)]
pub(crate) async fn unpauseall(ctx: Context<'_>) -> Result<(), CommandError> {
    run_control_with_notice(ctx, move |caller_id| {
        control::plan_unpause_bots(None, caller_id)
    })
    .await
}

#[poise::command(slash_command)]
pub(crate) async fn command(
    ctx: Context<'_>,
    #[autocomplete = "autocomplete_running_bot_names"] name: String,
    command: String,
) -> Result<(), CommandError> {
    run_control_with_notice(ctx, move |caller_id| {
        let names = name.split_whitespace().collect::<Vec<_>>();
        control::plan_send_bots_command(Some(&names), &[command.as_str()], caller_id)
    })
    .await
}

#[poise::command(slash_command)]
pub(crate) async fn commandall(ctx: Context<'_>, command: String) -> Result<(), CommandError> {
    run_control_with_notice(ctx, move |caller_id| {
        control::plan_send_bots_command(None, &[command.as_str()], caller_id)
    })
    .await
}

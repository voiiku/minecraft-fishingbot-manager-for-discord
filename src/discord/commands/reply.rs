//! Discord command deferral, worker-pool execution, and reply delivery.

use std::future::Future;

use super::control::PreparedControl;
use super::{CommandError, Context};

pub(crate) async fn run_control_with_notice(
    ctx: Context<'_>,
    plan: impl FnOnce(u64) -> Result<PreparedControl, String> + Send + 'static,
) -> Result<(), CommandError> {
    let caller_id = ctx.author().id.get();
    ctx.defer().await?;
    let prepared = match tokio::task::spawn_blocking(move || plan(caller_id)).await? {
        Ok(prepared) => prepared,
        Err(message) => return say_and_log(ctx, message).await,
    };
    say_and_log(ctx, &prepared.notice).await?;
    let reply = tokio::task::spawn_blocking(prepared.execute)
        .await?
        .unwrap_or_else(|message| message);
    say_final_report(ctx, &reply).await
}

pub(crate) async fn run_blocking_and_reply(
    ctx: Context<'_>,
    operation: impl FnOnce(u64) -> Result<String, String> + Send + 'static,
) -> Result<(), CommandError> {
    let caller_id = ctx.author().id.get();
    ctx.defer().await?;
    let reply = tokio::task::spawn_blocking(move || operation(caller_id))
        .await?
        .unwrap_or_else(|message| message);
    say_and_log(ctx, reply).await
}

pub(crate) async fn run_async_and_reply(
    ctx: Context<'_>,
    run: impl Future<Output = Result<String, String>>,
) -> Result<(), CommandError> {
    ctx.defer().await?;
    say_and_log(ctx, run.await.unwrap_or_else(|message| message)).await?;
    Ok(())
}

pub(crate) async fn say_and_log(
    ctx: Context<'_>,
    reply: impl Into<String>,
) -> Result<(), CommandError> {
    let reply = reply.into();
    ctx.say(&reply).await?;
    log_reply(ctx.author().id.get(), &ctx.command().qualified_name, &reply);
    Ok(())
}

pub(crate) fn log_reply(caller_id: u64, command_path: &str, reply: &str) {
    ::log::info!("{}", reply_log_message(caller_id, command_path, reply));
}

fn reply_log_message(caller_id: u64, command_path: &str, reply: &str) -> String {
    crate::text!("command_replied", command_path, caller_id, reply)
}

pub async fn reply_command_failure(ctx: Context<'_>) {
    let caller_id = ctx.author().id.get();
    let command_path = ctx.command().qualified_name.clone();
    let reply = crate::text!("command_unexpected_failure");
    match ctx
        .send(poise::CreateReply::default().content(reply).ephemeral(true))
        .await
    {
        Ok(_) => log_reply(caller_id, &command_path, reply),
        Err(error) => ::log::warn!(
            "{}",
            crate::text!(
                "command_fallback_reply_failed",
                command_path,
                caller_id,
                error
            )
        ),
    }
}

pub(crate) async fn say_final_report(ctx: Context<'_>, report: &str) -> Result<(), CommandError> {
    let caller_id = ctx.author().id.get();
    let command_path = ctx.command().qualified_name.clone();
    if say_and_log(ctx, report).await.is_err() {
        ctx.channel_id().say(ctx.http(), report).await?;
        log_reply(caller_id, &command_path, report);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::reply_log_message;

    #[test]
    fn reply_log_starts_body_on_next_line_without_changing_it() {
        crate::runtime::config::load_test_config();
        let reply = "first line\n  indented second line\n";
        let metadata = crate::text!("command_replied_metadata", "show", 42);

        assert_eq!(
            reply_log_message(42, "show", reply),
            format!("{metadata}\n{reply}")
        );
    }
}

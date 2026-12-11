mod log;

use super::{ApplicationContext, CommandError, permissions::permitted_bot_dir_entry};
use crate::runtime::{
    bot_dirs::BotDirEntry,
    config::ManagerConfig,
    screen::{
        screen_session_snapshot, send_command_to_single_bot_unlocked, session_name,
        with_bot_command_lock,
    },
};
use log::{ChatLog, watch_log_directory};
use poise::{futures_util::StreamExt, serenity_prelude as serenity};
use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::time::Instant;

struct ActiveLiveChat {
    id: u64,
    close: tokio::sync::watch::Sender<()>,
}

static LIVE_CHAT_WINDOWS: OnceLock<Mutex<HashMap<String, ActiveLiveChat>>> = OnceLock::new();

fn lock_livechats() -> MutexGuard<'static, HashMap<String, ActiveLiveChat>> {
    LIVE_CHAT_WINDOWS
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|_| panic!("{}", crate::text!("livechat_lock_poisoned")))
}

struct LiveChatReservation {
    bot_name: String,
    id: u64,
}

impl LiveChatReservation {
    fn acquire(
        bot_name: &str,
        id: u64,
    ) -> Result<(Self, tokio::sync::watch::Receiver<()>), String> {
        let mut windows = lock_livechats();
        if windows.contains_key(bot_name) {
            return Err(crate::text!("livechat_busy", bot_name));
        }
        let (close, receiver) = tokio::sync::watch::channel(());
        windows.insert(bot_name.to_string(), ActiveLiveChat { id, close });
        Ok((
            Self {
                bot_name: bot_name.to_string(),
                id,
            },
            receiver,
        ))
    }
}

impl Drop for LiveChatReservation {
    fn drop(&mut self) {
        {
            let mut windows = lock_livechats();
            if windows
                .get(&self.bot_name)
                .is_some_and(|window| window.id == self.id)
            {
                windows.remove(&self.bot_name);
            }
        }
    }
}

pub(super) fn close_livechat(bot_name: &str) {
    let window = lock_livechats()
        .get(bot_name)
        .map(|window| window.close.clone());
    if let Some(close) = window {
        close.send_replace(());
    }
}

pub(super) fn close_all_livechats() {
    let windows: Vec<_> = lock_livechats()
        .values()
        .map(|window| window.close.clone())
        .collect();
    for close in windows {
        close.send_replace(());
    }
}

fn permitted_window_bot(bot: &BotDirEntry, caller_id: u64) -> Result<BotDirEntry, String> {
    let current = permitted_bot_dir_entry(&bot.bot_name, caller_id)?;
    if current.bot_dir_path != bot.bot_dir_path {
        return Err(crate::text!("bot_dir_not_found", bot.bot_name));
    }
    Ok(current)
}

fn require_running_bot(bot: &BotDirEntry) -> Result<(), String> {
    let sessions = screen_session_snapshot()?;
    if !sessions
        .get(&session_name(&bot.bot_name)?)
        .is_some_and(|session| !session.is_dead)
    {
        return Err(crate::text!("bot_command_not_running", bot.bot_name));
    }
    Ok(())
}

pub(super) async fn open(ctx: ApplicationContext<'_>, name: String) -> Result<(), CommandError> {
    ctx.defer_response(true).await?;
    let caller_id = ctx.author().id.get();
    let window_id = ctx.interaction.id.get();
    let prepared = tokio::task::spawn_blocking(move || {
        let bot = permitted_bot_dir_entry(&name, caller_id)?;
        require_running_bot(&bot)?;
        let (reservation, close) = LiveChatReservation::acquire(&bot.bot_name, window_id)?;
        Ok::<_, String>((bot, reservation, close))
    })
    .await?;
    let (bot, reservation, close) = match prepared {
        Ok(prepared) => prepared,
        Err(reason) => {
            ctx.interaction
                .edit_response(ctx.http(), edit(reason, Vec::new()))
                .await?;
            return Ok(());
        }
    };
    let opened = Instant::now();
    let (activity, last_activity) = tokio::sync::watch::channel(opened);
    let result = tokio::select! {
        biased;
        _ = wait_for_expiry(opened, last_activity) => Ok(crate::text!("livechat_expired")),
        result = run(ctx, &bot, opened, activity, close) => result,
    };
    drop(reservation);
    let content = match &result {
        Ok(reason) => reason.to_string(),
        Err(error) => {
            ::log::warn!(
                "{}",
                crate::text!("livechat_error_log", bot.bot_name, error)
            );
            limit_text(&crate::text!("livechat_failed", error), 2000)
        }
    };
    if let Err(error) = ctx
        .interaction
        .edit_response(ctx.http(), edit(content, Vec::new()))
        .await
    {
        ::log::warn!(
            "{}",
            crate::text!("livechat_error_log", bot.bot_name, error)
        );
        return Err(Box::new(error));
    }
    Ok(())
}

async fn run(
    ctx: ApplicationContext<'_>,
    bot: &BotDirEntry,
    opened: Instant,
    activity: tokio::sync::watch::Sender<Instant>,
    mut close: tokio::sync::watch::Receiver<()>,
) -> Result<&'static str, CommandError> {
    let constants = &ManagerConfig::get_or_init().constants;
    let expiry_timestamp = (SystemTime::now() + constants.livechat_max_lifetime)
        .duration_since(UNIX_EPOCH)?
        .as_secs();
    let prefix = format!("livechat:{}:", ctx.interaction.id);
    let send_id = format!("{prefix}send");
    let close_id = format!("{prefix}close");
    let mut components = Box::pin(
        serenity::ComponentInteractionCollector::new(ctx.serenity_context())
            .author_id(ctx.author().id)
            .custom_ids(vec![send_id.clone(), close_id.clone()])
            .stream(),
    );
    let modal_prefix = format!("{prefix}modal:");
    let filter_prefix = modal_prefix.clone();
    let mut modals = Box::pin(
        serenity::ModalInteractionCollector::new(ctx.serenity_context())
            .author_id(ctx.author().id)
            .filter(move |interaction| interaction.data.custom_id.starts_with(&filter_prefix))
            .stream(),
    );
    let (_watcher, mut changed) =
        watch_log_directory(&bot.bot_dir_path.join(constants.bot_logs_dir))?;
    let (mut chat, mut needs_read) =
        read_chat(ChatLog::default(), bot.clone(), ctx.author().id.get()).await?;
    let buttons = vec![serenity::CreateActionRow::Buttons(vec![
        serenity::CreateButton::new(&send_id)
            .label(crate::text!("livechat_send"))
            .style(serenity::ButtonStyle::Primary),
        serenity::CreateButton::new(&close_id)
            .label(crate::text!("livechat_close"))
            .style(serenity::ButtonStyle::Secondary),
    ])];
    let mut displayed = render_chat(&chat, &bot.bot_name, expiry_timestamp);
    ctx.interaction
        .edit_response(ctx.http(), edit(displayed.clone(), buttons.clone()))
        .await?;
    let mut pending_modal = None;
    loop {
        tokio::select! {
            biased;
            result = close.changed() => {
                result.map_err(|error| crate::text!("livechat_watch_failed", error))?;
                return Ok(crate::text!("livechat_closed"));
            }
            interaction = components.next() => {
                let interaction = interaction.ok_or(crate::text!("livechat_component_stream_ended"))?;
                if interaction.data.custom_id == close_id {
                    interaction.create_response(ctx.http(), serenity::CreateInteractionResponse::Acknowledge).await?;
                    return Ok(crate::text!("livechat_closed"));
                }
                activity.send_replace(Instant::now());
                pending_modal = Some(open_chat_modal(ctx, &interaction, &modal_prefix).await?);
            }
            interaction = modals.next() => {
                let interaction = interaction.ok_or(crate::text!("livechat_modal_stream_ended"))?;
                handle_chat_submission(ctx, bot, &interaction, &mut pending_modal, opened, &activity).await?;
            }
            _ = tokio::task::yield_now(), if needs_read => {
                (chat, needs_read) = read_chat(chat, bot.clone(), ctx.author().id.get()).await?;
                let content = render_chat(&chat, &bot.bot_name, expiry_timestamp);
                if content != displayed {
                    ctx.interaction.edit_response(ctx.http(), edit(content.clone(), buttons.clone())).await?;
                    displayed = content;
                }
            }
            result = changed.changed() => {
                result.map_err(|error| crate::text!("livechat_watch_failed", error))?;
                let state = changed.borrow_and_update().clone();
                state.map_err(std::io::Error::other)?;
                needs_read = true;
            }
        }
    }
}

async fn open_chat_modal(
    ctx: ApplicationContext<'_>,
    interaction: &serenity::ComponentInteraction,
    modal_prefix: &str,
) -> Result<String, CommandError> {
    let modal_id = format!("{modal_prefix}{}", interaction.id);
    let input = serenity::CreateInputText::new(
        serenity::InputTextStyle::Short,
        crate::text!("livechat_message"),
        "message",
    )
    .max_length(ManagerConfig::get_or_init().constants.livechat_input_length)
    .required(true);
    interaction
        .create_response(
            ctx.http(),
            serenity::CreateInteractionResponse::Modal(
                serenity::CreateModal::new(&modal_id, crate::text!("livechat_send"))
                    .components(vec![serenity::CreateActionRow::InputText(input)]),
            ),
        )
        .await?;
    Ok(modal_id)
}

async fn handle_chat_submission(
    ctx: ApplicationContext<'_>,
    bot: &BotDirEntry,
    interaction: &serenity::ModalInteraction,
    pending_modal: &mut Option<String>,
    opened: Instant,
    activity: &tokio::sync::watch::Sender<Instant>,
) -> Result<(), CommandError> {
    if pending_modal.as_deref() != Some(&interaction.data.custom_id) {
        return reply_modal_error(ctx, interaction, crate::text!("livechat_expired")).await;
    }
    *pending_modal = None;
    activity.send_replace(Instant::now());
    let max_length = ManagerConfig::get_or_init().constants.livechat_input_length;
    let mut data = interaction.data.clone();
    let input = poise::find_modal_text(&mut data, "message");
    let input = match input.filter(|input| valid_input(input, max_length)) {
        Some(input) => input,
        None => {
            return reply_modal_error(
                ctx,
                interaction,
                crate::text!("livechat_invalid_input", max_length),
            )
            .await;
        }
    };
    interaction
        .create_response(ctx.http(), serenity::CreateInteractionResponse::Acknowledge)
        .await?;
    let original = bot.clone();
    let caller_id = ctx.author().id.get();
    let send_deadline = window_deadline(opened, *activity.borrow());
    let result = tokio::task::spawn_blocking(move || {
        let current = permitted_window_bot(&original, caller_id)?;
        require_running_bot(&current)?;
        with_bot_command_lock(&current.bot_name, || {
            if Instant::now() >= send_deadline {
                return Err(crate::text!("livechat_expired").to_string());
            }
            send_command_to_single_bot_unlocked(&current.bot_name, &input)
        })
    })
    .await?;
    if let Err(reason) = result {
        ::log::warn!(
            "{}",
            crate::text!("livechat_error_log", bot.bot_name, reason)
        );
        interaction
            .create_followup(
                ctx.http(),
                serenity::CreateInteractionResponseFollowup::new()
                    .content(limit_text(&reason, 2000))
                    .ephemeral(true),
            )
            .await?;
    }
    Ok(())
}

async fn reply_modal_error(
    ctx: ApplicationContext<'_>,
    interaction: &serenity::ModalInteraction,
    message: impl Into<String>,
) -> Result<(), CommandError> {
    interaction
        .create_response(
            ctx.http(),
            serenity::CreateInteractionResponse::Message(
                serenity::CreateInteractionResponseMessage::new()
                    .content(message)
                    .ephemeral(true),
            ),
        )
        .await?;
    Ok(())
}

fn window_deadline(opened: Instant, last_activity: Instant) -> Instant {
    let constants = &ManagerConfig::get_or_init().constants;
    (opened + constants.livechat_max_lifetime).min(last_activity + constants.livechat_idle_timeout)
}

async fn wait_for_expiry(opened: Instant, mut activity: tokio::sync::watch::Receiver<Instant>) {
    loop {
        let deadline = window_deadline(opened, *activity.borrow_and_update());
        tokio::select! {
            biased;
            _ = tokio::time::sleep_until(deadline) => return,
            result = activity.changed() => {
                if result.is_err() {
                    return;
                }
            }
        }
    }
}

async fn read_chat(
    mut chat: ChatLog,
    bot: BotDirEntry,
    caller_id: u64,
) -> Result<(ChatLog, bool), CommandError> {
    tokio::task::spawn_blocking(move || {
        let current = permitted_window_bot(&bot, caller_id)?;
        let more = chat.read(&current.bot_dir_path, &current.bot_name)?;
        Ok((chat, more))
    })
    .await?
}

fn edit(
    content: String,
    components: Vec<serenity::CreateActionRow>,
) -> serenity::EditInteractionResponse {
    serenity::EditInteractionResponse::new()
        .content(content)
        .components(components)
        .flags(serenity::MessageFlags::SUPPRESS_EMBEDS)
        .allowed_mentions(serenity::CreateAllowedMentions::new())
}

fn valid_input(input: &str, max_utf16: u16) -> bool {
    !input.trim().is_empty()
        && !input.chars().any(char::is_control)
        && input.encode_utf16().count() <= usize::from(max_utf16)
}

fn limit_text(text: &str, max_utf16: usize) -> String {
    let mut remaining = max_utf16;
    text.chars()
        .take_while(|character| {
            if character.len_utf16() > remaining {
                return false;
            }
            remaining -= character.len_utf16();
            true
        })
        .collect()
}

fn text_tail(text: &str, max_utf16: usize) -> &str {
    let mut start = text.len();
    let mut remaining = max_utf16;
    for (index, character) in text.char_indices().rev() {
        if character.len_utf16() > remaining {
            break;
        }
        remaining -= character.len_utf16();
        start = index;
    }
    &text[start..]
}

fn render_chat(chat: &ChatLog, name: &str, expiry_timestamp: u64) -> String {
    let constants = &ManagerConfig::get_or_init().constants;
    let heading = format!(
        "{}\n{}\n",
        crate::text!("livechat_title", name),
        crate::text!(
            "livechat_lifetime",
            constants.livechat_idle_timeout.as_secs(),
            format!("<t:{expiry_timestamp}:R>")
        )
    );
    let mut content = String::new();
    for line in &chat.lines {
        if !content.is_empty() {
            content.push('\n');
        }
        for character in line.chars().filter(|character| !character.is_control()) {
            if "\\`*_~|>[]".contains(character) {
                content.push('\\');
            }
            content.push(character);
        }
    }
    if content.is_empty() {
        content.push_str(crate::text!("livechat_empty"));
    }
    let max = constants.max_reply_chars.min(2000);
    let available = max.saturating_sub(heading.encode_utf16().count());
    if content.encode_utf16().count() > available {
        let notice = format!("{}\n", crate::text!("livechat_omitted"));
        let budget = available.saturating_sub(notice.encode_utf16().count());
        content = format!("{notice}{}", text_tail(&content, budget));
    }
    limit_text(&format!("{heading}{content}"), max)
}

pub(crate) async fn reply_to_expired_livechat_interaction(
    ctx: &serenity::Context,
    event: &serenity::FullEvent,
) -> Result<(), CommandError> {
    let serenity::FullEvent::InteractionCreate { interaction } = event else {
        return Ok(());
    };
    let custom_id = match interaction {
        serenity::Interaction::Component(interaction) => &interaction.data.custom_id,
        serenity::Interaction::Modal(interaction) => &interaction.data.custom_id,
        _ => return Ok(()),
    };
    let Some(id) = custom_id
        .strip_prefix("livechat:")
        .and_then(|rest| rest.split(':').next())
        .and_then(|id| id.parse::<u64>().ok())
    else {
        return Ok(());
    };
    if lock_livechats().values().any(|active| active.id == id) {
        return Ok(());
    }
    let response = serenity::CreateInteractionResponse::Message(
        serenity::CreateInteractionResponseMessage::new()
            .content(crate::text!("livechat_expired"))
            .ephemeral(true),
    );
    match interaction {
        serenity::Interaction::Component(interaction) => {
            interaction.create_response(ctx, response).await?
        }
        serenity::Interaction::Modal(interaction) => {
            interaction.create_response(ctx, response).await?
        }
        _ => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chat_edits_suppress_link_previews_without_removing_urls() {
        let payload =
            serde_json::to_value(edit("https://example.com".to_string(), Vec::new())).unwrap();
        assert_eq!(payload["content"], "https://example.com");
        assert_eq!(
            payload["flags"],
            serenity::MessageFlags::SUPPRESS_EMBEDS.bits()
        );
    }

    #[test]
    fn reservations_are_unique_and_released_on_drop() {
        crate::runtime::config::load_test_config();
        let (window, _) = LiveChatReservation::acquire("chat-test", 1).unwrap();
        assert!(LiveChatReservation::acquire("chat-test", 2).is_err());
        drop(window);
        assert!(LiveChatReservation::acquire("chat-test", 3).is_ok());
    }

    #[test]
    fn stop_signal_closes_the_matching_window() {
        let (window, close) = LiveChatReservation::acquire("chat-stop-test", 1).unwrap();
        close_livechat("chat-stop-test");
        assert!(close.has_changed().unwrap());
        drop(window);
    }

    #[test]
    fn input_accepts_commands_but_rejects_control_characters_and_utf16_overflow() {
        assert!(valid_input("/msg player hello", 256));
        assert!(valid_input("hello", 256));
        for invalid in [" ", "hello\n/pause", "hello\r", "\0"] {
            assert!(!valid_input(invalid, 256));
        }
        assert!(valid_input(&"\u{1f41f}".repeat(128), 256));
        assert!(!valid_input(&"\u{1f41f}".repeat(129), 256));
    }

    #[test]
    fn panel_keeps_latest_content_within_discord_limit() {
        crate::runtime::config::load_test_config();
        let mut chat = ChatLog::default();
        chat.lines.push_back("old".repeat(1000));
        chat.lines
            .push_back(format!("{} latest", "\u{1f41f}".repeat(2000)));
        let content = render_chat(&chat, "duck", 123);
        assert!(content.encode_utf16().count() <= 2000);
        assert!(content.ends_with(" latest"));
        assert!(content.contains(crate::text!("livechat_omitted")));
        assert!(!content.contains("old"));
    }

    #[test]
    fn text_tail_respects_utf16_boundaries_and_zero_budget() {
        let text = "old\u{1f41f}ok";
        assert_eq!(text_tail(text, 4), "\u{1f41f}ok");
        assert_eq!(text_tail(text, 3), "ok");
        assert_eq!(text_tail(text, 0), "");
        assert_eq!(text_tail(text, 20), text);
    }

    #[test]
    fn user_activity_extends_idle_deadline_but_not_maximum_lifetime() {
        crate::runtime::config::load_test_config();
        let opened = Instant::now();
        assert_eq!(
            window_deadline(opened, opened),
            opened + std::time::Duration::from_secs(60)
        );
        assert_eq!(
            window_deadline(opened, opened + std::time::Duration::from_secs(30)),
            opened + std::time::Duration::from_secs(90)
        );
        assert_eq!(
            window_deadline(opened, opened + std::time::Duration::from_secs(590)),
            opened + std::time::Duration::from_secs(600)
        );
    }

    #[tokio::test]
    async fn expiry_timer_finishes_even_without_log_or_discord_activity() {
        crate::runtime::config::load_test_config();
        for (age, user_age) in [(60, 60), (600, 0)] {
            let now = Instant::now();
            let opened = now - std::time::Duration::from_secs(age);
            let (_activity, receiver) =
                tokio::sync::watch::channel(now - std::time::Duration::from_secs(user_age));
            tokio::time::timeout(
                std::time::Duration::from_secs(1),
                wait_for_expiry(opened, receiver),
            )
            .await
            .unwrap();
        }
    }
}

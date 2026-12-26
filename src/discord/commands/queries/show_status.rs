use super::{format_uptime, process_elapsed_seconds};
use crate::runtime::config;
use crate::runtime::{
    anti_afk::is_anti_afk_running,
    bot_dirs::{BotDirEntry, token_ready_bot_dir_entries},
    bot_status::{BotStatus, query_bot_statuses},
    screen::{ScreenSession, screen_session_snapshot, session_name},
    startup_queue::StartupQueue,
};

use poise::serenity_prelude::{CreateEmbed, Embed, EmbedField};

#[derive(Debug)]
pub struct StatusPage {
    pub content: String,
    pub cards: Vec<Embed>,
}

impl StatusPage {
    pub(crate) fn into_reply(self) -> (poise::CreateReply, String) {
        let mut reply = poise::CreateReply::default().content(&self.content);
        let mut log_text = self.content;
        for card in self.cards {
            if let Some(title) = &card.title {
                log_text.push_str(&format!("\n{title}"));
            }
            for field in &card.fields {
                log_text.push_str(&format!("\n  {}: {}", field.name, field.value));
            }
            reply = reply.embed(CreateEmbed::from(card));
        }
        (reply, log_text)
    }
}

fn build_bot_status_card(
    bot: &BotDirEntry,
    session: &ScreenSession,
    status_result: Option<Result<Option<BotStatus>, String>>,
) -> Embed {
    let missing_status_values = |reason: &str, field: &str| {
        let mut values: [String; 3] = std::array::from_fn(|_| field.to_string());
        values[0] = reason.to_string();
        values
    };
    let values = if session.is_dead {
        missing_status_values(
            crate::text!("bot_status_stopped"),
            crate::text!("bot_status_field_unavailable"),
        )
    } else {
        match status_result.expect("live session status must be queried") {
            Ok(Some(status)) => [
                if status.joined {
                    crate::text!("bot_status_joined")
                } else {
                    crate::text!("bot_status_not_joined")
                }
                .to_string(),
                if status.paused {
                    crate::text!("bot_pause_paused")
                } else {
                    crate::text!("status_pause_unpaused")
                }
                .to_string(),
                if status.no_rod_available {
                    crate::text!("status_rod_unavailable")
                } else {
                    crate::text!("status_rod_available")
                }
                .to_string(),
            ],
            Ok(None) => missing_status_values(
                crate::text!("bot_status_unavailable"),
                crate::text!("bot_status_field_unavailable"),
            ),
            Err(reason) => {
                log::warn!("{reason}");
                missing_status_values(
                    crate::text!("status_embed_query_failed"),
                    crate::text!("bot_status_field_unknown"),
                )
            }
        }
    };
    let labels = [
        crate::text!("status_column_joined"),
        crate::text!("status_column_pause"),
        crate::text!("status_column_rod"),
    ];
    let mut card = Embed::default();
    card.title = Some(bot.bot_name.clone());
    card.fields = labels
        .into_iter()
        .zip(values)
        .map(|(name, value)| EmbedField::new(name, value, true))
        .collect();
    card.fields.push(EmbedField::new(
        crate::text!("status_column_uptime"),
        format_uptime(process_elapsed_seconds(session.pid).unwrap_or(0)),
        true,
    ));
    card
}

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

fn validate_status_page(page: &StatusPage, max_content_utf16: usize) -> Result<(), String> {
    let mut total_embed_utf16 = 0;
    for card in &page.cards {
        let title_len = card.title.as_deref().map_or(0, utf16_len);
        if title_len == 0 || title_len > 256 {
            return Err(crate::text!("status_embed_response_too_long").to_string());
        }
        total_embed_utf16 += title_len;
        for field in &card.fields {
            let name_len = utf16_len(&field.name);
            let value_len = utf16_len(&field.value);
            if name_len == 0 || name_len > 256 || value_len == 0 || value_len > 1024 {
                return Err(crate::text!("status_embed_response_too_long").to_string());
            }
            total_embed_utf16 += name_len + value_len;
        }
    }
    if total_embed_utf16 > 6000 || utf16_len(&page.content) > max_content_utf16 {
        return Err(crate::text!("status_embed_response_too_long").to_string());
    }
    Ok(())
}

fn build_status_pages(
    cards: Vec<Embed>,
    queued_names: &[String],
    anti_afk_running: bool,
    running_bot_count: usize,
    cards_per_page: usize,
    max_content_utf16: usize,
) -> Result<Vec<StatusPage>, String> {
    let card_page_count = cards.len().div_ceil(cards_per_page).max(1);
    let has_no_cards = cards.is_empty();
    let anti_afk_status = if anti_afk_running {
        crate::text!("anti_afk_status_running")
    } else {
        crate::text!("anti_afk_status_stopped")
    };
    let mut pages = Vec::new();
    let mut cards = cards.into_iter();
    for index in 0..card_page_count {
        let mut content = format!(
            "{}\n{}\n{}",
            crate::text!("status_embed_page", index + 1, card_page_count),
            anti_afk_status,
            crate::text!("status_embed_running_count", running_bot_count)
        );
        if has_no_cards && queued_names.is_empty() {
            content.push('\n');
            content.push_str(crate::text!("status_no_running_bots"));
        }
        let page_cards = cards.by_ref().take(cards_per_page).collect();
        pages.push(StatusPage {
            content,
            cards: page_cards,
        });
    }

    pages.extend(build_queued_pages(queued_names, max_content_utf16)?);
    for page in &pages {
        validate_status_page(page, max_content_utf16)?;
    }
    Ok(pages)
}

fn build_queued_pages(
    queued_names: &[String],
    max_content_utf16: usize,
) -> Result<Vec<StatusPage>, String> {
    let mut name_groups = Vec::new();
    let mut page_names = Vec::new();
    let mut page_names_utf16 = 0;
    // Reserve room for the largest possible page numbers before grouping names.
    let heading = crate::text!("status_embed_queued_page", usize::MAX, usize::MAX);
    let reserved_heading_utf16 = utf16_len(&heading);
    for name in queued_names {
        let line_utf16 = utf16_len(name) + 3;
        if reserved_heading_utf16 + line_utf16 > max_content_utf16 {
            return Err(crate::text!("status_embed_response_too_long").to_string());
        }
        if reserved_heading_utf16 + page_names_utf16 + line_utf16 > max_content_utf16 {
            name_groups.push(std::mem::take(&mut page_names));
            page_names_utf16 = 0;
        }
        page_names.push(name.as_str());
        page_names_utf16 += line_utf16;
    }
    if !page_names.is_empty() {
        name_groups.push(page_names);
    }
    let queued_page_count = name_groups.len();
    let mut pages = Vec::new();
    for (index, names) in name_groups.into_iter().enumerate() {
        let mut content = crate::text!("status_embed_queued_page", index + 1, queued_page_count);
        for name in names {
            content.push_str("\n- ");
            content.push_str(name);
        }
        pages.push(StatusPage {
            content,
            cards: Vec::new(),
        });
    }
    Ok(pages)
}

/// Queries bot status and builds paginated Discord cards.
pub fn show_status() -> Result<Vec<StatusPage>, String> {
    let settings = &config::ManagerConfig::get_or_init().constants;
    let active_sessions = screen_session_snapshot()?;
    let token_ready = token_ready_bot_dir_entries()?;
    let mut running_bot_count = 0;
    let mut active_bots = Vec::new();
    let mut live_bots = Vec::new();
    for bot in &token_ready {
        let name = session_name(&bot.bot_name)?;
        if let Some(session) = active_sessions.get(&name) {
            if !session.is_dead {
                running_bot_count += 1;
                live_bots.push(bot);
            }
            active_bots.push((bot, session));
        }
    }
    let mut statuses = query_bot_statuses(&live_bots, None).into_iter();
    let cards = active_bots
        .into_iter()
        .map(|(bot, session)| {
            let status = (!session.is_dead).then(|| {
                statuses
                    .next()
                    .expect("every live bot must have a status query result")
            });
            build_bot_status_card(bot, session, status)
        })
        .collect();
    let queued_names = StartupQueue::get_or_init()?
        .bots_in_queue(&token_ready)
        .into_iter()
        .filter_map(|(bot, in_queue)| in_queue.then_some(bot.bot_name))
        .collect::<Vec<_>>();
    build_status_pages(
        cards,
        &queued_names,
        is_anti_afk_running()?,
        running_bot_count,
        settings.status_cards_per_page,
        settings.max_reply_chars,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(name: &str) -> Embed {
        let bot = BotDirEntry::new(name, 123).unwrap();
        let session = ScreenSession {
            pid: 0,
            is_dead: true,
        };
        build_bot_status_card(&bot, &session, None)
    }

    #[test]
    fn pages_keep_all_cards_and_running_count() {
        config::load_test_config();
        let mut cards: Vec<_> = (0..10).map(|index| card(&format!("bot{index}"))).collect();
        cards.push(card("dead"));
        let pages = build_status_pages(cards, &[], true, 0, 10, 2000).unwrap();
        assert_eq!(pages.len(), 2);
        assert_eq!(pages[0].cards.len(), 10);
        assert_eq!(pages[1].cards.len(), 1);
        assert!(pages[0].content.contains("status · 1/2"));
        assert!(pages[1].content.contains("status · 2/2"));
        assert!(pages[0].content.contains("Running bots: 0"));
        assert_eq!(pages[1].cards[0].title.as_deref(), Some("dead"));
        assert_eq!(
            pages[1].cards[0].fields[0].value,
            crate::text!("bot_status_stopped")
        );
    }

    #[test]
    fn empty_and_queued_statuses_are_complete() {
        config::load_test_config();
        let empty = build_status_pages(Vec::new(), &[], false, 0, 10, 2000).unwrap();
        assert_eq!(empty.len(), 1);
        assert!(
            empty[0]
                .content
                .contains(crate::text!("status_no_running_bots"))
        );
        let queued: Vec<_> = (0..50)
            .map(|i| format!("bot{i:02}{}", "x".repeat(60)))
            .collect();
        let pages = build_status_pages(Vec::new(), &queued, false, 0, 10, 2000).unwrap();
        assert!(pages.len() > 2);
        assert!(pages.iter().all(|page| utf16_len(&page.content) <= 2000));
        let queue_text = pages[1..]
            .iter()
            .map(|page| page.content.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        for name in &queued {
            assert_eq!(
                queue_text
                    .lines()
                    .filter(|line| *line == format!("- {name}"))
                    .count(),
                1
            );
        }
    }

    #[test]
    fn queue_pagination_accepts_exact_limit_and_rejects_an_oversized_name() {
        config::load_test_config();
        let heading = crate::text!("status_embed_queued_page", usize::MAX, usize::MAX);
        let limit = utf16_len(&heading) + 2 * (3 + 15);
        let mut queued = vec!["a".repeat(15), "b".repeat(15), "c".repeat(15)];
        let pages = build_status_pages(Vec::new(), &queued, false, 0, 10, limit).unwrap();
        assert_eq!(pages.len(), 3);
        assert!(pages[1].content.contains(&queued[0]));
        assert!(pages[1].content.contains(&queued[1]));
        assert!(pages[2].content.contains(&queued[2]));

        queued = vec!["x".repeat(limit - utf16_len(&heading) - 2)];
        assert!(build_status_pages(Vec::new(), &queued, false, 0, 10, limit).is_err());
    }

    #[test]
    fn ten_long_existing_names_fit_and_embed_limits_are_checked() {
        config::load_test_config();
        let cards = (0..10).map(|_| card(&"x".repeat(255))).collect();
        let pages = build_status_pages(cards, &[], false, 0, 10, 2000).unwrap();
        assert_eq!(pages.len(), 1);
        assert_eq!(pages[0].cards.len(), 10);

        let card = || {
            let mut embed = Embed::default();
            embed.title = Some("x".repeat(200));
            embed.fields = vec![EmbedField::new("x", "x".repeat(399), true)];
            embed
        };
        let mut page = StatusPage {
            content: "ok".to_string(),
            cards: (0..10).map(|_| card()).collect(),
        };
        assert!(validate_status_page(&page, 2000).is_ok());
        page.cards[0].fields[0].value.push('x');
        assert!(validate_status_page(&page, 2000).is_err());
        page.cards[0].title = Some("🐟".repeat(129));
        assert!(validate_status_page(&page, 2000).is_err());
    }

    #[test]
    fn status_page_serializes_as_embed_cards() {
        config::load_test_config();
        let page = build_status_pages(vec![card("duck")], &[], true, 0, 10, 2000)
            .unwrap()
            .remove(0);
        let (reply, log_text) = page.into_reply();
        let payload = serde_json::to_value(reply.clone().to_slash_followup_response(
            poise::serenity_prelude::CreateInteractionResponseFollowup::new(),
        ))
        .unwrap();
        assert!(
            payload["content"]
                .as_str()
                .unwrap()
                .contains("Running bots: 0")
        );
        assert_eq!(payload["embeds"].as_array().unwrap().len(), 1);
        assert_eq!(payload["embeds"][0]["title"], "duck");
        let field_names: Vec<_> = payload["embeds"][0]["fields"]
            .as_array()
            .unwrap()
            .iter()
            .map(|field| field["name"].as_str().unwrap())
            .collect();
        assert_eq!(
            field_names,
            ["join status", "pause status", "rod", "uptime"]
        );
        assert_eq!(payload["embeds"][0]["fields"][0]["value"], "process ended");
        assert_eq!(payload["embeds"][0]["fields"][0]["inline"], true);
        assert!(log_text.contains("join status: process ended"));
        let initial = serde_json::to_value(reply.to_slash_initial_response_edit(
            poise::serenity_prelude::EditInteractionResponse::new(),
        ))
        .unwrap();
        assert_eq!(initial["embeds"][0]["title"], "duck");
        assert_eq!(initial["content"], payload["content"]);
    }
}

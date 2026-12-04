//! `/token`: updates the refresh token through a private modal.

use poise::serenity_prelude as serenity;

use crate::runtime::config;

const BOT_NAME_INPUT_ID: &str = "bot_name";
const TOKEN_INPUT_ID: &str = "token";

/// Token modal form.
#[derive(Debug)]
pub(crate) struct TokenModal {
    /// Bot name.
    pub(crate) bot_name: String,
    /// Complete refresh-token file contents (multiline input).
    pub(crate) token: String,
}

impl poise::Modal for TokenModal {
    fn create(_defaults: Option<Self>, custom_id: String) -> serenity::CreateInteractionResponse {
        let bot_name_input = serenity::CreateInputText::new(
            serenity::InputTextStyle::Short,
            crate::text!("token_modal_bot_name_label"),
            BOT_NAME_INPUT_ID,
        )
        .placeholder(crate::text!("token_modal_bot_name_placeholder"))
        .required(true)
        .max_length(
            config::ManagerConfig::get_or_init()
                .constants
                .bot_name_modal_max_length,
        );

        let token_input = serenity::CreateInputText::new(
            serenity::InputTextStyle::Paragraph,
            crate::text!("token_modal_token_label"),
            TOKEN_INPUT_ID,
        )
        .placeholder(crate::text!("token_modal_token_placeholder"))
        .required(true)
        .max_length(
            config::ManagerConfig::get_or_init()
                .constants
                .token_modal_max_length,
        );

        serenity::CreateInteractionResponse::Modal(
            serenity::CreateModal::new(custom_id, crate::text!("token_modal_title")).components(
                vec![
                    serenity::CreateActionRow::InputText(bot_name_input),
                    serenity::CreateActionRow::InputText(token_input),
                ],
            ),
        )
    }

    /// Parses the modal fields.
    fn parse(mut data: serenity::ModalInteractionData) -> Result<Self, &'static str> {
        Ok(Self {
            bot_name: poise::find_modal_text(&mut data, BOT_NAME_INPUT_ID)
                .ok_or("missing bot_name")?,
            token: poise::find_modal_text(&mut data, TOKEN_INPUT_ID).ok_or("missing token")?,
        })
    }
}

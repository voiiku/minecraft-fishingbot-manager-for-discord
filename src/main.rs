//! Starts the runtime and Discord through the entry points provided by their modules.

use minecraft_fishingbot_manager_for_discord::{discord, runtime};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    runtime::initialize();
    discord::bot::run().await
}

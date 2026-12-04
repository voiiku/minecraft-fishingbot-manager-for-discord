use crate::{discord::commands::permissions::require_admin, runtime::anti_afk};

pub async fn set_anti_afk(enabled: bool, caller_id: u64) -> Result<String, String> {
    require_admin(caller_id)?;
    if enabled {
        anti_afk::start_anti_afk().await.map(|started| {
            if started {
                crate::text!("anti_afk_started")
            } else {
                crate::text!("anti_afk_already_running")
            }
            .to_string()
        })
    } else {
        anti_afk::stop_anti_afk()
            .await
            .map(|()| crate::text!("anti_afk_stopped").to_string())
    }
}

use std::sync::Mutex;
use std::time::SystemTime;

use poise::serenity_prelude as serenity;

pub(crate) struct ConnectionState {
    notice_ctx: Mutex<Option<serenity::Context>>,
    offline_since: Mutex<Option<SystemTime>>,
}

static CONNECTION: std::sync::OnceLock<ConnectionState> = std::sync::OnceLock::new();

pub(crate) fn connection() -> &'static ConnectionState {
    CONNECTION.get_or_init(ConnectionState::new)
}

impl ConnectionState {
    fn new() -> Self {
        Self {
            notice_ctx: Mutex::new(None),
            offline_since: Mutex::new(None),
        }
    }

    pub(crate) fn remember_notice_context(&self, ctx: &serenity::Context) {
        *self
            .notice_ctx
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(ctx.clone());
    }

    pub(crate) fn notice_context(&self) -> Option<serenity::Context> {
        self.notice_ctx
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    pub(crate) fn record_disconnect(&self) {
        *self
            .offline_since
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(SystemTime::now());
    }

    pub(crate) fn take_offline_since(&self) -> Option<SystemTime> {
        self.offline_since
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .take()
    }
}

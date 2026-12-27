mod command;
mod pause;
mod restart;
mod set_anti_afk;
mod start;
mod stop;
mod unpause;

use crate::runtime::bot_dirs::BotDirEntry;
use crate::runtime::bot_status::BotStatus;
use crate::runtime::startup_queue::start_result_line;
use crate::text::report::Report;

fn record_start_status(report: &mut Report, name: &str, status: BotStatus) {
    let lines = if status.joined {
        &mut report.succeeded
    } else {
        &mut report.failed
    };
    lines.push(start_result_line(name, status));
}

pub(crate) struct PreparedControl {
    pub(crate) notice: String,
    pub(crate) execute: Box<dyn FnOnce() -> Result<String, String> + Send>,
}

impl PreparedControl {
    fn new(
        notice: String,
        execute: impl FnOnce() -> Result<String, String> + Send + 'static,
    ) -> Self {
        Self {
            notice,
            execute: Box::new(execute),
        }
    }

    pub(crate) fn execute(self) -> Result<String, String> {
        (self.execute)()
    }
}

pub(crate) fn resolve_named_bots(
    names: &[&str],
    caller_id: u64,
) -> Result<Vec<BotDirEntry>, String> {
    let mut bots = Vec::with_capacity(names.len());
    for name in names {
        let bot = super::permissions::permitted_bot_dir_entry(name, caller_id)?;
        if !bots
            .iter()
            .any(|candidate: &BotDirEntry| candidate.bot_name == bot.bot_name)
        {
            bots.push(bot);
        }
    }
    Ok(bots)
}

pub use command::send_bots_command;
pub use pause::pause_bots;
pub use restart::restart_bots;
pub use set_anti_afk::set_anti_afk;
pub use start::start_bots;
pub use stop::stop_bots;
pub use unpause::unpause_bots;

pub(crate) use command::plan_send_bots_command;
pub(crate) use pause::plan_pause_bots;
pub(crate) use restart::plan_restart_bots;
pub(crate) use start::plan_start_bots;
pub(crate) use stop::plan_stop_bots;
pub(crate) use unpause::plan_unpause_bots;

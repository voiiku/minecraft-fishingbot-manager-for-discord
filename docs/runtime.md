# Runtime

The runtime owns configuration, bot directories, screen sessions, the startup queue, logs
and shutdown. Discord command permissions are checked in the command layer.

## 1. Initialization

`runtime::initialize()` loads `ManagerConfig`, installs `ProcessLog`, starts `StartupQueue`,
and creates or validates `FishingBotConfig`, in that order. Configuration and queue errors
are permanent. If the process log file cannot be created, logging falls back to the terminal.

## 2. Bot directories and sessions

Bot directories are `base_dir/bots/<Discord user ID>/<bot name>`. A nonempty token file marks
an account as ready to start; it does not prove that the credential is valid. Screen session
names combine `runtime.screen_prefix` with the normalized bot name. Batch operations use
session snapshots; root-directory and session errors are reported by their callers.
Unreadable owner directories are skipped.

## 3. Status

The manager queries FishingBot's `/status` rather than storing fishing state. The response
provides joined, paused, no-rod, bobber and last-fishing-action fields. A query timeout or
unavailable response is reported; "not paused" does not guarantee active fishing.
Status-based operations require a JAR supporting `/status`; pausing also requires `/pause`
and `/unpause`. The log filter must retain status responses. Responses have no request ID,
so a delayed or externally triggered response can be mistaken for the current query.

## 4. Startup queue and stopping

`/start`, `/startall`, `/restart` and `/restartall` share a FIFO queue. A worker dequeues up
to `max_batch_size` bots, spacing launches within a batch by `bot_login_interval` and batch
dequeues by `batch_login_interval`. The first dequeue also waits from queue initialization.
The queue has a bounded waiting capacity and is not persisted. `/bot login` bypasses it.

After launch, the manager checks session survival immediately and after `check_grace`, then
queries `/status`. Stopping sends an interrupt, waits `stop_grace`, force-kills remaining
sessions, waits `stop_settle` and checks again. Shutdown cancels pending starts and checks
for late sessions. Reports describe remaining sessions and errors rather than assuming success.

## 5. Reports

`Report` assembles titles, counts and nonempty detail sections. It truncates by whole lines
using a UTF-16 length target and appends an omitted-line note. An extremely small target may
still be exceeded by that note. `/log` and `/show botconfig` use attachments instead.

## 6. Configuration access

`ManagerConfig::get_or_init()` returns the cached configuration, initializing it on first
use. Missing manager configuration produces a template and exits; invalid configuration
causes a permanent shutdown. FishingBot configuration is validated separately at startup.
See [configuration](config.md).

## 7. Logs

The process logger writes to stderr and `<executable directory>/logs/<timestamp>.log`.
`[log] debug` controls levels; bootstrap messages can appear before the logger is installed.

Each launch creates a filtered log under the bot's `logs/` directory. FishingBot output is
filtered with `keywords.filter_regex`, then appended with `tee -a`; `/log` reads the latest
timestamped log. FishingBot's raw `logs/raw/log0.log` is a symlink to
`fishingbot.raw_log_discard_path` (`/dev/null` by default). The raw log directory is reset
before each launch, removing any other files it contains. An unreadable bot log directory
is treated as having no latest log.

## 8. Discord connection watchdog

The watchdog requests a reconnect if no initial READY or RESUMED arrives within twice
`timing.watchdog_window`, or authenticated Discord REST probes fail continuously for that
window. Probes run at one third of the window. The connection loop stops bots, waits one
window and rebuilds the client. Permanent setup failures exit instead.

On SIGTERM or Ctrl+C, the manager attempts cleanup and reports the result. With systemd
`KillMode=control-group`, child processes may receive the signal concurrently; the report
confirms whether sessions remain rather than relying on a stopped count.

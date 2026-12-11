# Runtime

The runtime manages configuration, FishingBot directories and screen sessions, the startup queue, logs and shutdown. Discord command authorization is handled by the command layer.

## 1. Initialization

At startup, `runtime::initialize()` performs these steps in order:

1. Load and validate `ManagerConfig`.
2. Install `ProcessLog`.
3. Start `StartupQueue`.
4. Create or validate `FishingBotConfig`.

Configuration and queue initialization errors are permanent. If the process log file cannot be created, logging continues in the terminal. After runtime initialization, the manager starts the Discord connection.

## 2. Bot directories and sessions

Each bot has a directory at `base_dir/bots/<Discord user ID>/<bot name>`. Bot names are normalized to lowercase. 
Screen session names combine `runtime.screen_prefix` with the normalized name.
The presence of the configured token file marks a bot as token-ready for listings and target selection; it does not prove that the file contains a valid credential. 
Batch operations use screen session snapshots. Errors reading the bot root or screen sessions are reported, while unreadable individual owner directories are skipped.

## 3. Status

The manager queries FishingBot's `/status` instead of caching fishing state. The response includes joined, paused, no-rod, bobber and last-fishing-action fields. A timeout or unavailable response is reported; "not paused" does not guarantee active fishing.

`/show status` displays sessions in cards, with up to 10 cards per message, and lists queued
bots separately. Cards show join status, pause status, rod availability and session uptime.

Status-based operations require a JAR that supports `/status`, and pause operations also
require `/pause` and `/unpause`. 
The log filter must retain status responses. Because responses have no request ID, a delayed or externally triggered response can be mistaken for the current query.

The `/livechat` panel watches the bot's log directory for file changes. It reads complete lines
containing `[CHAT]` and follows the latest log after rotation or restart. Player messages,
server notices and command replies are displayed; status responses and authentication logs are
excluded. Lines removed by `keywords.filter_regex` cannot appear in the panel. Only the opener
can use its controls.

Each panel's reservation and chat history exist only in memory. They are released when the panel
closes, expires or fails, and interactions from a finished panel cannot control a new one.
The chat marker, idle timeout, maximum lifetime, history size, input length and read-buffer limit
are built-in parameters in `src/runtime/config/constants.rs`, not `manager.toml` settings.
Log updates are event-driven, not polled. Each read processes up to 64 KiB; any remaining data is
read after the same file-change event.

## 4. Startup queue and stopping

`/start`, `/startall`, `/restart` and `/restartall` share an in-memory FIFO queue with bounded waiting capacity. `/bot login` bypasses the queue.

The worker dequeues up to `max_batch_size` bots at a time.
 `bot_login_interval` spaces launches within a batch; `batch_login_interval` spaces batch dequeues. 
 The first dequeue also waits until that interval has elapsed since queue initialization.

For queued starts, the manager checks session survival immediately and after `check_grace`,
then queries `/status`. A successful report is a point-in-time result, not a guarantee that
the bot will stay connected.

Stopping sends an interrupt, waits `stop_grace`, force-quits remaining screen sessions, then
waits `stop_settle` and checks again. Shutdown cancels pending starts and checks for sessions
that appeared during cleanup. Reports include remaining sessions and errors.

## 5. Reports

`Report` combines titles, counts and nonempty detail sections. It truncates at whole lines to fit a UTF-16 length target and adds an omitted-line note. An extremely small target may still be exceeded by the note. `/log` and `/show botconfig` use attachments instead.

## 6. Configuration access

`ManagerConfig::get_or_init()` loads the manager configuration on first use and returns the
cached value thereafter. If `manager.toml` is missing, the manager creates a template and exits. 
Invalid configuration causes a permanent shutdown. The shared FishingBot configuration is created or validated separately during initialization. See [configuration](config.md).

## 7. Logs

The process logger writes to stderr and `<executable directory>/logs/<timestamp>.log`.
`[log] debug` controls log levels. Bootstrap messages may appear before the logger is installed.

Each FishingBot launch creates a timestamped log in that bot's `logs/` directory. Lines
matching `keywords.filter_regex` are excluded from its output; the rest are appended with
`tee -a`. `/log` reads the latest timestamped log; an unreadable bot log directory is
treated as having no latest log.

Before each launch, the manager attempts to reset the bot's `logs/raw/` directory, removing
its contents, and link `logs/raw/log0.log` to `fishingbot.raw_log_discard_path` (`/dev/null`
by default). Failures are logged as warnings.

## 8. Discord connection watchdog

The watchdog requests a reconnect when either condition occurs:

* No initial READY or RESUMED event arrives within twice `timing.watchdog_window`
  (`NeverReady`).
* After a handshake, authenticated Discord REST probes fail continuously for the window
  (`Unreachable`).

Probes run approximately every third of the window. After a disconnect, the connection loop
attempts to stop bots, waits one window and rebuilds the client. Permanent setup failures
exit instead.

On SIGTERM or Ctrl+C, the manager attempts cleanup and reports the result. With systemd's
`KillMode=control-group`, child processes may receive the signal at the same time; the
report checks whether sessions remain rather than relying on a stopped count.

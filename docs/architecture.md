# Architecture

The manager controls local FishingBot processes through Discord slash commands and GNU screen.

## 1. Startup

`src/main.rs` initializes the runtime and starts Discord. `runtime::initialize()` loads and
validates the manager configuration, installs the process logger, starts the startup queue,
and creates or validates the FishingBot configuration. Permanent failures exit with code 1.

## 2. Directory structure

* `src/discord/bot/`: Discord framework, connection lifecycle, notifications and watchdog.
* `src/discord/commands.rs`: slash-command declarations and registry.
* `src/discord/commands/`: account, control and query operations, permissions, registration and replies.
* `src/discord/commands/livechat.rs` and `livechat/`: private chat interactions, window lifetime management and incremental chat-log reads.
* `src/runtime/config/`: configuration parsing, validation, constants and embedded templates.
* `src/runtime/bot_dirs.rs`, `bot_status.rs` and `screen.rs`: bot directories, status queries and sessions.
* `src/runtime/startup_queue/`: queued launches and verification.
* `src/runtime/shutdown.rs`: session cleanup and shutdown reports.
* `src/runtime/log/`: process and bot logs.
* `src/text/`: reports, language registry, catalogs and build-time text generation.

## 3. Command flow

Discord adapters defer long-running requests. The command layer resolves targets and checks
permissions; a prepared control operation runs only after its progress notice is delivered.
Blocking filesystem and screen operations run on Tokio's blocking pool. Runtime modules
provide process operations without making Discord authorization decisions.

Single-target and batch controls use the same operations. Bot directories are grouped by
Discord owner under `base_dir/bots`, and each bot uses a screen session named from its
configured prefix and bot name.

## 4. State and configuration

Configuration is loaded once through `ManagerConfig::get_or_init()`. Fishing state is not
cached: the manager queries FishingBot's `/status` and reports the response or an error.
Screen session state is used for process management. See [runtime](runtime.md) and
[configuration](config.md) for details.

## 5. Development

Keep functionality in its owning module and avoid duplicating permission checks or state.

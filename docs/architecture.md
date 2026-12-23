# Architecture

The manager exposes local FishingBot process management through Discord slash commands and GNU Screen.

## 1. Startup

`src/main.rs` initializes the runtime and starts the Discord client. `runtime::initialize()` loads and validates the manager configuration, installs the process logger, starts the startup queue, and creates or validates the FishingBot configuration. A permanent initialization failure exits the process with code `1`.

## 2. Directory structure

| Path | Responsibility |
| --- | --- |
| `src/discord/bot/` | Discord framework, connection lifecycle, notifications, and watchdog. |
| `src/discord/commands.rs` | Slash-command declarations and registry. |
| `src/discord/commands/` | Account, control, and query commands; permissions, registration, and replies. |
| `src/discord/commands/livechat.rs` and `livechat/` | Private chat interactions, panel lifetime management, and incremental chat-log reads. |
| `src/runtime/config/` | Configuration parsing and validation, constants, and embedded templates. |
| `src/runtime/bot_dirs.rs`, `bot_status.rs`, and `screen.rs` | Bot directories, status queries, and GNU Screen sessions. |
| `src/runtime/startup_queue/` | Queued launches and startup verification. |
| `src/runtime/shutdown.rs` | Session cleanup and shutdown reports. |
| `src/runtime/log/` | Process and FishingBot logs. |
| `src/text/` | Reports, language registry, translation catalogs, and build-time text generation. |

## 3. Command flow

Discord command adapters defer requests that may take time. The command layer resolves targets and checks permissions. A prepared control operation runs only after its progress notice has been delivered.

Filesystem and GNU Screen operations that may block run on Tokio's blocking pool. Runtime modules handle process operations; Discord authorization remains in the command layer.

Single-target and batch commands use the same runtime operations. Bot directories are grouped by Discord owner under `base_dir/bots`, and each bot runs in a GNU Screen session named from the configured prefix and bot name.

## 4. State and configuration

The manager configuration is loaded once through `ManagerConfig::get_or_init()`. Fishing state is not cached: the manager queries FishingBot's `/status` command and reports either the returned status or an error. GNU Screen session state is used separately for process management.

See [runtime](runtime.md) and [configuration](config.md) for details.

## 5. Development

Keep each responsibility in its owning module. Perform Discord permission checks in the command layer, and keep runtime modules focused on process operations. Avoid duplicating permission checks or state.

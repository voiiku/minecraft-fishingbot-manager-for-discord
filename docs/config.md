# Configuration

The manager reads `manager.toml` from the directory containing its executable, regardless of the working directory. If the file is missing, it writes an example configuration to that directory and exits successfully. Edit the file and restart the manager to apply the settings.

Configuration is loaded once at startup. All fields are required except `discord.guild_ids`. Missing or unknown fields, invalid values, and inaccessible paths cause startup to fail with exit code `1`.

## 1. Manager configuration

The following tables define the available settings:

- `[i18n]`: `language` controls manager messages and the `misc.language` value generated in `fishingbot.json`. The only currently supported value is `ENGLISH`.
- `[discord]`: `token` is the Discord bot token. `guild_ids` is an optional array of server ID strings. An empty array registers commands globally; otherwise, commands are registered in the listed servers. After changing this setting, restart the manager and run `/sync-commands`.
- `[paths]`: `base_dir` is an existing absolute directory for bot data and `fishingbot.json`. `jar` is a path relative to `base_dir` and must point to an existing FishingBot JAR.
- `[fishingbot]`: Controls the server, reconnect, disconnect, start-text, and announcement fields managed in `fishingbot.json`. `raw_log_discard_path` sets the symlink target for FishingBot's raw log.
- `[admins]`: Maps quoted Discord user IDs to display names. The table may be empty, but administrator-only commands will then have no authorized users.
- `[keywords]`: `filter_regex` is a nonempty expression passed to `grep -v -E`; matching log lines are discarded. It must not contain a single quote or filter out `/status` responses.
- `[runtime]`: `java_opts` sets JVM options; `screen_prefix` identifies GNU Screen sessions; `token_file` names each bot's credential file; and `max_reply_log_lines` limits the number of lines returned by `/log`.
- `[anti_afk]`: `command` uses Input Pulse syntax. `execution_interval` is the positive whole-number interval, in seconds, between completed input cycles. `max_concurrent_targets` is the positive maximum number of screen sessions receiving input at once; `1` sends sequentially.
- `[startup_queue]`: `max_batch_size` limits the number of bots per batch; `bot_login_interval` spaces launches within a batch; `batch_login_interval` spaces batch dequeues; and `max_pending_requests` limits the queue. All four values must be positive. See [rate-limit troubleshooting](troubleshooting.md#11-some-bots-fail-to-start-with-startall).
- `[timing]`: `check_grace` sets the startup survival-check window. `stop_grace` and `stop_settle` control shutdown waits. `watchdog_window` controls Discord health checks and reconnect timing. `check_grace` and `watchdog_window` must be positive; the two shutdown waits may be zero.
- `[ping]`: `default_ping_host` and `default_ping_port` provide defaults for omitted `/ping` arguments; `timeout` limits the probe duration. Explicit hosts must resolve only to public addresses, while the configured default host is trusted. These settings are independent of the FishingBot server address.
- `[log]`: When `debug` is `false`, application logs use `INFO` and dependency logs use `WARN`. When `true`, both use `DEBUG`.
- `[text]`: `help` defines the editable text returned by `/help`.

Durations are specified in seconds. Fractional values must be exact multiples of `0.001` seconds. Changing built-in limits or defaults in `src/runtime/config/constants.rs` requires rebuilding the program.

See the [example configuration](../src/runtime/config/manager.example.toml) for individual fields and values.

## 2. Shared FishingBot configuration

All bots use the same file: `base_dir/fishingbot.json`. If it does not exist, the manager generates it from the embedded `src/runtime/config/fishingbot.example.json` template, applying the managed values from `[fishingbot]` and the language from `[i18n]`.

If the file already exists, the manager does not overwrite it. Its manager-controlled fields must match `manager.toml`; otherwise, startup fails. To change a managed value, delete `base_dir/fishingbot.json`, update the corresponding setting in `manager.toml`, and restart the manager. Unmanaged JSON fields can be edited directly. Use `/show botconfig` to view the shared file.

The manager-controlled fields map to the following JSON paths:

| Manager setting                                        | FishingBot JSON path                                                                                     |
| ------------------------------------------------------ | -------------------------------------------------------------------------------------------------------- |
| `server_ip`, `server_port`, `default_protocol`         | `server.ip`, `server.port`, `server.default-protocol`                                                    |
| `auto-reconnect`, `auto-reconnect-time`                | `auto.auto-reconnect`, `auto.auto-reconnect-time`                                                        |
| `auto-disconnect`, `auto-disconnect-players-threshold` | `auto.auto-disconnect`, `auto.auto-disconnect-players-threshold`                                         |
| `announce_type_console`, `announce_type_chat`          | `announces.announce-type-console`, `announces.announce-type-chat`                                        |
| `start_text`                                           | `start-text.text`; `start-text.enabled` must be `true` for a nonempty list and `false` for an empty list |
| `[i18n] language`                                      | `misc.language`                                                                                          |

All settings in the table belong to `[fishingbot]`, except `[i18n] language`. For example, changing `server_port` to `25566` also requires setting `server.port` to `25566` in `fishingbot.json`.

## 3. Validation and maintenance

The manager trims surrounding whitespace from string values before validation. The resolved JAR path must not contain a single quote because it is passed to a shell command.

When the upstream FishingBot JSON schema changes, update the embedded template and managed-field mapping, then run the configuration tests.

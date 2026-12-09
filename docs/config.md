# Configuration

The manager reads `manager.toml` from the directory containing its executable, regardless of the working directory. If the file is missing, the manager writes an example there and exits successfully. Edit it and restart the manager. 

Configuration is loaded once per process. Changes take effect after restarting the
manager. 
All fields except `discord.guild_ids` are required. Missing or unknown fields,invalid values and inaccessible paths cause startup to fail with an error and exit code 1.

## 1. Configuration tables

* `[i18n]`: `language` controls manager text and FishingBot's `misc.language`. The supported
  value is currently `ENGLISH`.
* `[discord]`: `token` is the Discord bot token. `guild_ids` is an optional array of server ID strings. An empty array selects global commands; otherwise commands are registered in the listed servers. After changing it, restart and run `/sync-commands`.
* `[paths]`: `base_dir` is an existing absolute directory for bot data and `fishingbot.json`. `jar` is a path relative to `base_dir` and must point to an existing FishingBot JAR.
* `[fishingbot]`: server, reconnect, disconnect, start-text and announcement settings provide the managed fields in `fishingbot.json` described below.
  `raw_log_discard_path` instead sets the symlink target for FishingBot's raw log.
* `[admins]`: quoted Discord user IDs map to display names. The table may be empty, but
  administrator-only commands then have no authorized user.
* `[keywords]`: `filter_regex` is a nonempty `grep -v -E` expression; matching log lines
  are discarded. It must not contain a single quote or filter out `/status` responses.
* `[runtime]`: `java_opts` sets JVM options, `screen_prefix` identifies screen sessions,
  `token_file` names each bot's credential file, and `max_reply_log_lines` limits the
  number of lines requested by `/log`.
* `[anti_afk]`: `command` uses input-pulse syntax. `execution_interval` is the positive
  whole number of seconds between completed cycles.
* `[startup_queue]`: `max_batch_size` limits bots per batch; `bot_login_interval` spaces
  launches within a batch; `batch_login_interval` spaces batch dequeues; and
  `max_pending_requests` limits waiting bots. All must be positive. See
  [rate-limit troubleshooting](troubleshooting.md#11-some-bots-fail-to-start-with-startall).
* `[timing]`: `check_grace` is the startup survival window. `stop_grace` and `stop_settle`
  control shutdown waits. `watchdog_window` controls Discord health checks and reconnect
  delay. The startup and watchdog values must be positive; the stop waits may be zero.
* `[ping]`: `default_ping_host` and `default_ping_port` supply omitted `/ping` options;
  `timeout` limits the probe. Explicit hosts must resolve only to public addresses, whereas
  the configured default is trusted. These settings are separate from the FishingBot server.
* `[log]`: with `debug = false`, application logs use INFO and dependency logs use WARN.
  With `debug = true`, both use DEBUG.
* `[text]`: `help` is the editable text returned by `/help`.

Durations are in seconds; fractional values must be exact multiples of 0.001 seconds. Built-in limits and defaults in `src/runtime/config/constants.rs` require rebuilding to change. 
See the [example template](../src/runtime/config/manager.example.toml) for individual fields and examples.

## 2. Game-side configuration

All bots share `base_dir/fishingbot.json`. If it is missing, the manager creates it from the
embedded `src/runtime/config/fishingbot.example.json`, applying the managed `[fishingbot]`
values and `[i18n] language`.

If the JSON already exists, the manager does **not** overwrite it. Its managed fields must match `manager.toml`, or startup fails. To change a managed value, delete `base_dir/fishingbot.json` and edit `[fishingbot]`and `[i18n] language` in `manager.toml` before restarting. You may edit unmanaged JSON fields directly. Use `/show botconfig` to view the shared JSON.

The managed mappings are:

| Manager setting                                        | FishingBot JSON path                                                                                 |
| ------------------------------------------------------ | ---------------------------------------------------------------------------------------------------- |
| `server_ip`, `server_port`, `default_protocol`         | `server.ip`, `server.port`, `server.default-protocol`                                                |
| `auto-reconnect`, `auto-reconnect-time`                | `auto.auto-reconnect`, `auto.auto-reconnect-time`                                                    |
| `auto-disconnect`, `auto-disconnect-players-threshold` | `auto.auto-disconnect`, `auto.auto-disconnect-players-threshold`                                     |
| `announce_type_console`, `announce_type_chat`          | `announces.announce-type-console`, `announces.announce-type-chat`                                    |
| `start_text`                                           | `start-text.text`; `start-text.enabled` must be true for a nonempty list and false for an empty list |
| `[i18n] language`                                      | `misc.language`                                                                                      |

All settings except language in the table are under `[fishingbot]`. For example, changing
`server_port` to `25566` also requires `"port": 25566` in the JSON's `server` object.

## 3. Validation and maintenance

The manager trims surrounding whitespace from string values, then validates the config.
The resolved JAR path cannot contain a single quote because it is passed to a shell command.

When the upstream JSON schema changes, update the embedded template and managed field mapping,then run the configuration tests.

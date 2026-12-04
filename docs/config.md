# Configuration

The manager reads `manager.toml` beside its executable,
independent of the working directory. On first start it writes the embedded example and exits
with code 0. Edit the file and restart; protect it with `chmod 600` because it contains the
Discord token. Configuration is read once per process.

Missing required keys, unknown keys, invalid values and inaccessible paths fail startup.
`discord.guild_ids` is the only optional field. On a load failure the program reports the
error and exits with code 1; before configuration is loaded it cannot perform bot cleanup.
The example systemd service uses `KillMode=control-group` for remaining processes.

## 1. Configuration tables

* `[i18n]`: `language` currently supports `ENGLISH` and also controls FishingBot's
  `misc.language`. If upgrading from a removed language, change both this setting and the
  existing JSON field to `ENGLISH` before restarting.
* `[discord]`: `token` is the Discord bot token. `guild_ids` is an optional array of unique,
  nonzero server ID strings; an empty array selects global commands. Restart and run
  `/sync-commands` after changing the scope.
* `[paths]`: `base_dir` is an existing absolute directory; `jar` is a relative path to an
  existing FishingBot JAR. Bot directories and `fishingbot.json` are under `base_dir`.
* `[fishingbot]`: `server_ip`, `server_port`, `default_protocol`, `auto-reconnect`,
  `auto-reconnect-time`, `auto-disconnect`, `auto-disconnect-players-threshold`, `start_text`,
  `announce_type_console` and `announce_type_chat` are used to generate and validate managed
  JSON fields. `raw_log_discard_path` is the symlink target for the JAR's raw log.
* `[admins]`: quoted Discord user IDs map to display names. An empty table is allowed, but
  administrator-only commands require at least one configured administrator.
* `[keywords]`: `filter_regex` is a nonempty `grep -v -E` expression. It must not contain a
  single quote or filter out `/status` responses.
* `[runtime]`: `java_opts` sets JVM options, `screen_prefix` identifies sessions,
  `token_file` names each bot's credential file, and `max_reply_log_lines` caps `/log` lines.
* `[anti_afk]`: `command` uses input-pulse syntax; `execution_interval` is a positive whole
  number of seconds between cycles.
* `[startup_queue]`: `max_batch_size` limits batch size, `bot_login_interval` spaces launches
  within a batch, `batch_login_interval` spaces batch dequeues, and `max_pending_requests`
  limits waiting bots. All must be positive. See [rate-limit troubleshooting](troubleshooting.md).
* `[timing]`: `check_grace` is the startup survival window; `stop_grace` and `stop_settle`
  govern shutdown waits; `watchdog_window` controls Discord health checks and reconnect delay.
  `check_grace` and `watchdog_window` must be positive; the stop waits may be zero.
* `[ping]`: `default_ping_host`, `default_ping_port` and `timeout` set the default Minecraft
  server probe. Explicit hosts must resolve only to public addresses; the configured default is trusted.
* `[log]`: `debug` selects application INFO and dependency WARN when false, DEBUG for both when true.
* `[text]`: `help` is the editable `/help` message.

Times are expressed in seconds without unit suffixes. Fractional time values must be exact
multiples of 0.001 seconds. Built-in limits and defaults live in
`src/runtime/config/constants.rs` and require rebuilding to change.

## 2. Game-side configuration

The shared file is `base_dir/fishingbot.json`. If missing, the manager creates it from the
embedded `src/runtime/config/fishingbot.example.json`, overlaying managed `[fishingbot]`
values and `[i18n] language`. Existing files are not overwritten: all managed fields must be
present and match the manager configuration, otherwise startup fails. Unmanaged JSON fields
may be edited directly. To change a managed value after creation, update both files before
restarting. `/show botconfig` displays the JSON used by FishingBot.

The managed mappings are:

| Manager setting | FishingBot JSON path |
| --- | --- |
| `server_ip`, `server_port`, `default_protocol` | `server.ip`, `server.port`, `server.default-protocol` |
| `auto-reconnect`, `auto-reconnect-time` | `auto.auto-reconnect`, `auto.auto-reconnect-time` |
| `auto-disconnect`, `auto-disconnect-players-threshold` | `auto.auto-disconnect`, `auto.auto-disconnect-players-threshold` |
| `announce_type_console`, `announce_type_chat` | `announces.announce-type-console`, `announces.announce-type-chat` |
| `start_text` | `start-text.text`; `start-text.enabled` must be true unless the list is empty |
| `[i18n] language` | `misc.language` |

All settings except language in the table are under `[fishingbot]`. For example, changing
`server_port` to `25566` also requires `"port": 25566` in the JSON's `server` object.

### 2.1 Upgrading an existing configuration

When upgrading, rename `minecraft-fishingbot-manager-for-discord.conf.toml` to `manager.toml`
and remove `paths.fishingbot_config_file_name`: it is no longer accepted. To keep an existing
game-side configuration, copy or rename the previously configured JSON to `fishingbot.json`
before startup. Old files are not moved or deleted automatically; if a new path is missing, a
fresh file is generated. Check that the JSON's managed values match.

## 3. Validation and maintenance

The manager trims surrounding whitespace in string values, then parses and validates the
config. The resolved JAR path cannot contain a single quote because it is passed to a shell
command. Runtime names must be plain filenames. The template describes individual fields.

When the upstream JSON schema changes, update the embedded template and managed field mapping,
then run the configuration tests. See [localization](i18n.md) for language changes and
[runtime](runtime.md) for initialization and logs.

# Troubleshooting

## Contents

* [1. Logs](#1-where-are-the-logs)
* [2. Commands do not appear](#2-the-projects-commands-do-not-appear-after-typing--in-discord)
* [3. A command fails or does not respond](#3-a-command-fails-or-does-not-respond)
* [4. No framework logs](#4-the-program-log-contains-no-framework-serenity-poise-logs)
* [5. Discord initialization failed: Missing Access](#5-the-program-log-says-discord-initialization-failed-missing-access-and-the-process-exits-right-after-connecting)
* [6. A FishingBot fails to start or exits](#6-a-fishingbot-fails-to-start-or-exits-after-start)
* [7. NeverReady](#7-the-log-shows-neverready-the-handshake-never-completes-after-startup)
* [8. Unreachable](#8-the-log-shows-unreachable)
* [9. Little FishingBot log output](#9-the-fishing-bot-log-contains-very-little-output)
* [10. Reported state differs from the game](#10-the-reported-bot-state-does-not-match-what-is-happening-in-game)
* [11. Some bots fail to start with `/startall`](#11-some-bots-fail-to-start-with-startall)
* [12. A bot exits after a batch start](#12-a-bot-exits-after-a-batch-start)
* [13. Config changes and running bots](#13-will-changing-the-config-affect-bots-that-are-already-running)
* [14. Orphaned bot processes](#14-how-can-i-check-for-orphaned-bot-processes)
* [15. Config rejected after an upgrade](#15-startup-rejects-a-config-field-after-an-upgrade)
* [16. Multiple replies to a command](#16-the-same-command-receives-multiple-replies)
* [17. Related documents](#17-related-documents)

Common problems and how to diagnose them.

## 1. Where are the logs?

This program writes two kinds of logs:

* Program log: `<base_dir>/logs/year-month-day-hour-minute-second.log`. A new file is created at every startup.
* Fishing bot log (after filtering): `<base_dir>/bots/<user ID>/<bot name>/logs/year-month-day-hour-minute-second.log`. This is the command `/log` reads.

FishingBot.jar's own raw log is written to `/dev/null` and discarded by default, so only the filtered log remains on disk. Change `fishingbot.raw_log_discard_path` to change the symlink target.

## 2. The project's commands do not appear after typing `/` in Discord

1. The invite link is missing the `applications.commands` scope. Re-invite the bot with the link printed in the startup log.
2. Startup only creates a missing `/sync-commands` in the `guild_ids` scope; an administrator must run it to register the
   other commands. An empty array selects global registration, which can take up to an hour to propagate. For a nonempty
   array, ensure the bot belongs to each listed server and check the program log for registration failures.
3. The program is not running. Check `systemctl status minecraft-fishingbot-manager-for-discord` or the program log.

## 3. A command fails or does not respond

1. The bot exited unexpectedly. Check the newest program log under `<deployment directory>/logs/`.
2. The bot lacks the Send Messages permission in that channel.
3. A network interruption prevented Discord from receiving the acknowledgement within three seconds.

### The program log says ``[WARN] framework error: unknown interaction `whoami` ``

Discord still has an old `/whoami` command from before the upgrade. An administrator should run `/sync-commands` to remove stale commands.

### `/ping` refuses a local or private address

For an explicitly supplied host, the program uses the system resolver on the machine where it runs and requires every resolved address to be public; local, private and reserved ranges are rejected to prevent `/ping` from probing internal services. The configured default host is trusted because it is supplied by the administrator and is not subject to this check.

If a public domain is rejected, check the resolver on the machine (or container) running the program. Replace the example domain with the actual target:

```bash
getent ahosts play.example.com
getent hosts play.example.com
```

A proxy's Fake-IP DNS may return a virtual address in `198.18.0.0/15` instead of the game server's real address; the program rejects that reserved range. For proxies such as Clash/Mihomo, exclude the domain in the proxy DNS `fake-ip-filter` so that it returns real addresses. For example, when `fake-ip-filter-mode` is `blacklist`, **append** this entry to the existing list without replacing other rules:

```yaml
fake-ip-filter:
  - play.example.com
```

This is proxy YAML, not an option in this program's `[ping]` TOML table. Save and reload the proxy configuration as directed by the proxy tool, clear or wait for DNS caches to expire, then check the resolution and retry `/ping`. If the proxy's TUN mode intercepts DNS, changing the system DNS server alone may not help. If the real results still include local, private or reserved addresses, rejection is the intended protection; do not trust an unknown target merely to bypass it.

### `/ping` still uses `your.gameserver.address`

Without arguments, `/ping` uses `[ping] default_ping_host` and `default_ping_port`,
not `[fishingbot] server_ip` and `server_port`. Set the ping defaults in `manager.toml`
and restart the manager. A correct FishingBot address does not change these defaults.

## 4. The program log contains no framework (serenity, poise) logs

By default, framework logs are limited to `WARN` and `ERROR`: serenity and poise emit large amounts of repetitive `INFO` output on every heartbeat. Set `[log] debug` to `true` and restart the program to record them. The level is controlled only by this setting; no environment variable or temporary override exists.

## 5. The program log says `Discord initialization failed: Missing Access`, and the process exits right after connecting

The bot may not have been invited to any server, or the invite may have lacked the `applications.commands` scope, so Discord returns `50001 Missing Access` while registering slash commands. Re-invite the bot with the link printed in the startup log.

## 6. A FishingBot fails to start or exits after `/start`

Use `/log <bot name>` to view the bot's latest log. Common causes:

1. `refreshToken` is no longer valid.
2. `runtime.java_opts` does not match the JAR, or the process was killed because of insufficient memory.

### `Log could not be created`, followed by an invalid server address

In FishingBot 2.13.17, log initialization failure can prevent server initialization.
The later message `The given server seems to be not existing` can therefore be misleading,
even when the address is correct. Manager warnings about clearing `logs/raw` or creating
its `log0.log` symlink point to the earlier failure.

Check ownership and permissions of `<base_dir>/bots/<user ID>/<bot name>/logs/raw`.
Running the manager first as root and later as a regular user can leave root-owned files.
Java's logger needs to create lock files in this directory; pointing `log0.log` at
`/dev/null` is not enough.

Stop the manager and its FishingBot sessions before repairing ownership for the account
that will run them. Give that account directory read/write/search access and file
read/write access; do not use `chmod 777` or follow log symlinks when changing permissions.
The deployment script repairs its managed paths, but also overwrites configuration:
back up settings before reinstalling. 

## 7. The log shows `NeverReady` (the handshake never completes after startup)

* Test the HTTP API with `curl -sS -o /dev/null -w '%{http_code}\n' https://discord.com/api/v10/gateway`. A `200` confirms HTTP access to that endpoint, not WebSocket connectivity.
* Check that `[discord] token` is correct.
* If using a proxy, verify that it supports and is configured for WebSocket connections.

## 8. The log shows `Unreachable`

Possible causes include a network outage, an incorrect proxy node, or a reset token.

If network latency is high or unstable, increase `timing.watchdog_window`: the probe interval (one third of it) and the first-handshake timeout (twice it) follow it. See the [runtime watchdog](runtime.md#8-discord-connection-watchdog) for detection details.

## 9. The fishing bot log contains very little output

Lines matching `keywords.filter_regex` are discarded. Adjust the expression and restart the
process to see those lines in new sessions. The expression must remain nonempty and must
not discard `/status` responses.

## 10. The reported bot state does not match what is happening in game

Check the latest filtered log from `/log` against the `[keywords]` configuration:

* Ensure `keywords.filter_regex` does not discard FishingBot's `/status` response.
* Restart the program after changing the config. `/start` and `/startall` check the state once after `timing.check_grace`; if joining takes longer, use `/show status` later or increase the grace period to suit the actual join time.
* If status is not recognized, check that `[i18n] language` matches the JAR output and the JAR supports `/status`. See [i18n.md](i18n.md).

## 11. Some bots fail to start with `/startall`

* MicroSoft authentication are rate-limited. `/start`, `/startall`, `/restart` and
  `/restartall` share a queue. The default confugration uses one bot per batch and a 20-second interval between batch dequeues. Launch and network delays can change the actual sign-in gap.
  See section 12 for details.
* The transient memory peak of a batch start may exceed available memory. If the system terminates a process, the report may say "failed to start"; check the logs for the cause. Lower the heap limit in `runtime.java_opts`, or reduce `max_batch_size` or increase `bot_login_interval`. Increase `timing.check_grace` if verification needs to cover a longer startup phase.

## 12. A bot exits after a batch start

A successful start report is a point-in-time check, not a guarantee that the session will
remain running. If a bot later disappears from `/show status`, inspect its `/log` and the
program log first. Authentication errors, including HTTP 429 responses, can indicate rate
limiting; other failures, such as invalid credentials or insufficient memory, need different
remedies. Check system logs for an out-of-memory kill when appropriate.

The example queue starts one bot per batch with a 20-second interval between dequeues.
This is a starting point, not a guaranteed sign-in rate: launching and authentication can
take different amounts of time, and other sign-ins may also affect the service's limits.
For larger batches, `bot_login_interval` spaces launches within a batch, while
`batch_login_interval` spaces dequeues. See [configuration](config.md) for details.

## 13. Will changing the config affect bots that are already running?

No. The config is read once at startup and kept in memory. Editing or even deleting the config file while the program runs does not affect running processes; restart the program for changes to take effect.

## 14. How can I check for orphaned bot processes?

```bash
screen -ls | grep fb1_                # Adjust to the session prefix in your config
pgrep -af "java .*-refreshToken"      # Matches the FishingBot command-line option
```

If orphaned processes remain, use `/stopall` while the manager is running, or inspect and
stop the specific remaining sessions and JVMs. Do not assume a restart alone removes them.

## 15. Startup rejects a config field after an upgrade

At startup, this program validates the config and rejects unknown fields. Back up the old
configuration, then compare it with the new release's [example template](../src/runtime/config/manager.example.toml) and migrate the settings before restarting.

## 16. The same command receives multiple replies

Some commands cannot be confirmed immediately and send additional replies later. If an identical reply appears twice, multiple processes are usually using the same bot token; stop all of them and start only one instance.

* Running multiple instances on one machine is fine, but each instance should use its own working directory, config and bot token, with no clashes (especially the session prefix). They can then serve different game servers as independent services.

## 17. Related documents

* [tutorial.md](tutorial.md): step-by-step deployment from scratch (most of the conclusions here are explained in context there).
* [Configuration](config.md): generation and validation of `fishingbot.json`.
* [localization guide](i18n.md): how `[i18n] language` decides both the program language and the language FishingBot uses, and how keywords follow it.
* [Runtime watchdog](runtime.md#8-discord-connection-watchdog): how `NeverReady` and `Unreachable` are detected.

# Troubleshooting

Common problems and how to diagnose them.

## Contents

- [Troubleshooting](#troubleshooting)
  - [Contents](#contents)
  - [1. Where are the logs?](#1-where-are-the-logs)
  - [2. Commands do not appear in Discord](#2-commands-do-not-appear-in-discord)
  - [3. A command fails or does not respond](#3-a-command-fails-or-does-not-respond)
    - [The log reports an unknown `whoami` interaction](#the-log-reports-an-unknown-whoami-interaction)
    - [`/ping` rejects a local or private address](#ping-rejects-a-local-or-private-address)
    - [`/ping` still uses `your.gameserver.address`](#ping-still-uses-yourgameserveraddress)
  - [4. Framework logs are missing](#4-framework-logs-are-missing)
  - [5. Discord initialization fails with Missing Access](#5-discord-initialization-fails-with-missing-access)
  - [6. A FishingBot fails to start or exits after `/start`](#6-a-fishingbot-fails-to-start-or-exits-after-start)
    - [`Log could not be created` appears before an invalid-server-address error](#log-could-not-be-created-appears-before-an-invalid-server-address-error)
  - [7. The log shows `NeverReady`](#7-the-log-shows-neverready)
  - [8. The log shows `Unreachable`](#8-the-log-shows-unreachable)
  - [9. The FishingBot log contains very little output](#9-the-fishingbot-log-contains-very-little-output)
  - [10. The reported bot state does not match the game](#10-the-reported-bot-state-does-not-match-the-game)
  - [11. Some bots fail to start with `/startall`](#11-some-bots-fail-to-start-with-startall)
  - [12. A bot exits after a batch start](#12-a-bot-exits-after-a-batch-start)
  - [13. Do config changes affect running bots?](#13-do-config-changes-affect-running-bots)
  - [14. How to check for orphaned bot processes](#14-how-to-check-for-orphaned-bot-processes)
  - [15. Startup rejects a config field after an upgrade](#15-startup-rejects-a-config-field-after-an-upgrade)
  - [16. A command receives multiple replies](#16-a-command-receives-multiple-replies)
  - [17. No shutdown report appears](#17-no-shutdown-report-appears)

## 1. Where are the logs?

The manager writes two types of logs:

- **Program log:** `<base_dir>/logs/year-month-day-hour-minute-second.log`. A new file is created at each startup.
- **FishingBot log:** `<base_dir>/bots/<user ID>/<bot name>/logs/year-month-day-hour-minute-second.log`. This filtered log is shown by `/log`.

FishingBot's raw log is discarded by default: its output is redirected to `/dev/null`. Set `fishingbot.raw_log_discard_path` to change the symlink target.

## 2. Commands do not appear in Discord

1. **Check the invite scope.** The invite link must include `applications.commands`. Re-invite the bot using the link printed in the startup log.
2. **Register the commands.** At startup, the manager creates `/sync-commands` only if it is missing in the `guild_ids` scope. An administrator must run it to register the other commands. An empty `guild_ids` array selects global registration, which can take up to an hour to propagate. If the array is not empty, make sure the bot belongs to every listed server and check the program log for registration errors.
3. **Check that the manager is running.** For a systemd installation, run `systemctl status minecraft-fishingbot-manager-for-discord`; otherwise, check the program log.

## 3. A command fails or does not respond

Check these common causes:

1. The manager exited unexpectedly. Check the newest program log under `<deployment directory>/logs/`.
2. The bot lacks the **Send Messages** permission in the channel.
3. A network interruption prevented Discord from receiving the interaction acknowledgement within three seconds.

### The log reports an unknown `whoami` interaction

Discord still has the obsolete `/whoami` command registered. An administrator should run `/sync-commands` to remove stale commands.

### `/ping` rejects a local or private address

For an explicitly supplied host, the manager uses the system resolver on the machine where it runs and rejects the target if any resolved address is local, private, or reserved. This prevents `/ping` from probing internal services. The administrator-configured default host is trusted and is not checked this way.

If a public domain is rejected, inspect DNS resolution on the machine or container running the manager:

```bash
getent ahosts play.example.com
getent hosts play.example.com
```

Replace `play.example.com` with the actual target. A proxy using Fake-IP DNS may return an address in `198.18.0.0/15` instead of the server's real address; this reserved range is rejected. With proxies such as Clash or Mihomo, add the domain to the proxy's DNS `fake-ip-filter` so it resolves to the real address. For example, when `fake-ip-filter-mode` is `blacklist`, append the domain to the existing list:

```yaml
fake-ip-filter:
  - play.example.com
```

This is proxy configuration, not an option in the manager's `[ping]` TOML table. Reload the proxy configuration, clear or wait for DNS caches to expire, then check resolution again. If TUN mode intercepts DNS, changing the system DNS server alone may not help. If the resolved addresses are still local, private, or reserved, the rejection is intentional; do not bypass it for an untrusted target.

### `/ping` still uses `your.gameserver.address`

Without arguments, `/ping` uses `[ping] default_ping_host` and `default_ping_port`, not `[fishingbot] server_ip` and `server_port`. Set the defaults in `manager.toml` and restart the manager. Changing the FishingBot server address does not change the `/ping` defaults.

## 4. Framework logs are missing

By default, Serenity and Poise logs are limited to `WARN` and `ERROR` because their `INFO` output is repetitive, especially during heartbeats. To include framework logs, set `[log] debug` to `true` and restart the manager. This setting is the only way to change the level; environment variables and temporary overrides are not supported.

## 5. Discord initialization fails with Missing Access

If the program log reports `Discord initialization failed: Missing Access` and the process exits after connecting, the bot may not have been invited to a server or the invite may be missing the `applications.commands` scope. Discord returns `50001 Missing Access` when slash-command registration is not permitted. Re-invite the bot using the link printed in the startup log.

## 6. A FishingBot fails to start or exits after `/start`

Use `/log <bot name>` to inspect the latest FishingBot log. Common causes include:

- An expired or invalid `refreshToken`.
- `runtime.java_opts` that are incompatible with the JAR.
- The operating system terminating the process because of insufficient memory.

### `Log could not be created` appears before an invalid-server-address error

In FishingBot 2.13.17, a log initialization failure can prevent server initialization. The later message `The given server seems to be not existing` can therefore be misleading even when the address is correct. Manager warnings about clearing `logs/raw` or creating its `log0.log` symlink point to the earlier failure.

Check ownership and permissions on `<base_dir>/bots/<user ID>/<bot name>/logs/raw`. Running the manager as root and later as a regular user can leave root-owned files. Java's logger must be able to create lock files in this directory; pointing `log0.log` to `/dev/null` does not remove that requirement.

Stop the manager and its FishingBot sessions before repairing ownership. Give the account that runs the manager directory read/write/search permissions and file read/write permissions. Do not use `chmod 777` or follow log symlinks when changing permissions. The deployment script repairs managed paths but also overwrites configuration, so back up your settings before reinstalling.

## 7. The log shows `NeverReady`

`NeverReady` means the Discord gateway handshake did not complete. Check the following:

- Test HTTP access to the gateway endpoint:

  ```bash
  curl -sS -o /dev/null -w '%{http_code}\n' https://discord.com/api/v10/gateway
  ```

  A `200` confirms HTTP access to this endpoint, not WebSocket connectivity.
- Verify that `[discord] token` is correct.
- If you use a proxy, make sure it supports and allows WebSocket connections.

## 8. The log shows `Unreachable`

Possible causes include a network outage, an unsuitable proxy node, or a reset token.

If the network is slow or unstable, increase `timing.watchdog_window`. The probe interval is one third of this value, and the first-handshake timeout is twice the value. See the [runtime watchdog](runtime.md#8-discord-connection-watchdog) for details.

## 9. The FishingBot log contains very little output

Lines matching `keywords.filter_regex` are discarded. Adjust the expression and restart the manager; the change applies to new sessions. The expression must be nonempty and must not filter out `/status` responses.

## 10. The reported bot state does not match the game

Compare the latest filtered log from `/log` with the `[keywords]` configuration:

- Make sure `keywords.filter_regex` does not discard FishingBot's `/status` response.
- Restart the manager after changing the configuration. `/start` and `/startall` check the state once, after `timing.check_grace`. If joining takes longer, check `/show status` later or increase the grace period.
- If the status is not recognized, check that `[i18n] language` matches the JAR's output language and that the JAR supports `/status`. See [i18n.md](i18n.md).

## 11. Some bots fail to start with `/startall`

- **Authentication rate limits:** Microsoft may rate-limit authentication requests. `/start`, `/startall`, `/restart`, and `/restartall` share a queue. The default configuration starts one bot per batch, with a 20-second interval between batch dequeues. Launch and network delays affect the actual time between sign-ins. See [Section 12](#12-a-bot-exits-after-a-batch-start).
- **Memory pressure:** Starting a batch can cause a temporary memory peak that exceeds available RAM. If the operating system kills a process, the report may only say `failed to start`; check the logs for the cause. Reduce the heap limit in `runtime.java_opts`, reduce `max_batch_size`, or increase `bot_login_interval`. Increase `timing.check_grace` if startup verification needs more time.

## 12. A bot exits after a batch start

A successful start report reflects the bot's state at the time of the check; it does not guarantee that the session will keep running. If a bot later disappears from `/show status`, inspect its `/log` and the program log. Authentication errors, including HTTP `429` responses, may indicate rate limiting. Invalid credentials and insufficient memory require different remedies. Check system logs for an out-of-memory kill when appropriate.

The example queue starts one bot per batch and waits 20 seconds between batch dequeues. This is not a guaranteed sign-in interval: launching and authentication times vary, and other sign-ins may count toward the service's limits. `bot_login_interval` spaces launches within a batch; `batch_login_interval` spaces batch dequeues. See [configuration](config.md) for details.

## 13. Do config changes affect running bots?

No. The manager reads the configuration once at startup and keeps it in memory. Editing or deleting the file does not affect running processes; restart the manager for changes to take effect.

## 14. How to check for orphaned bot processes

Check for leftover Screen sessions and Java processes:

```bash
screen -ls | grep fb1_           # Replace fb1_ with the session prefix from your config
pgrep -af 'java .*-refreshToken' # Matches the FishingBot command-line option
```

If orphaned processes remain, run `/stopall` while the manager is running, or inspect and stop the specific sessions and JVMs. Restarting the manager alone does not guarantee their removal.

## 15. Startup rejects a config field after an upgrade

The manager validates its configuration at startup and rejects unknown fields. Back up the old configuration, compare it with the new release's [example template](../src/runtime/config/manager.example.toml), and migrate the settings before restarting.

## 16. A command receives multiple replies

Some commands cannot return an immediate result and send a follow-up reply later. If the same reply appears twice, multiple processes are usually running with the same bot token. Stop those processes and run only one instance for that token.

You can run multiple manager instances on one machine, but each must have its own working directory, configuration, and bot token. Use distinct Screen session prefixes to avoid conflicts. Separate instances can then manage different game servers independently.

## 17. No shutdown report appears

The manager writes its shutdown report to the program log before sending it to Discord. Check for `shutdown signal received, wrap-up` and any subsequent warnings.

A send timeout means the report was not fully delivered. The manager waits up to 30 seconds for server notifications and does not retry them at the next startup. A warning that no Discord context is available means the gateway handshake never completed.

If Discord access depends on a proxy, the proxy core or TUN interface may stop before the manager finishes shutting down. 
# Discord commands

The slash commands are declared in `src/discord/commands.rs`. Descriptions and option labels
come from the selected language catalog. See [deployment](tutorial.md) for initial setup.

## 1. Permissions and replies

Users may manage their own bots; administrators may manage any bot. Batch control,
`/anti-afk` and `/sync-commands` require an administrator configured in `[admins]`.
Autocomplete only suggests available targets; it does not grant access.

Control commands defer, send a progress notice, then send a final result. An operation is
not executed if authorization or notice delivery fails. If the final follow-up cannot be
sent, the manager attempts a channel message instead. `/log` and `/bot login` use private
replies; `/token` collects credentials in a private modal.

### 1.1 Registration

On startup the manager creates a missing `/sync-commands` in the configured scope without
replacing other commands. An administrator runs it to register the full command set.
An empty `discord.guild_ids` selects global commands, which may take time to propagate;
otherwise commands are registered in the listed servers.

Synchronization replaces this application's commands in the target scope and removes its
commands from old scopes, including manually added ones. In global mode, server commands are
cleared immediately, so commands may be unavailable while global changes propagate. If a
target server update fails, old scopes are retained; cleanup failures are reported for manual
retry. Other applications are unaffected.

### 1.2 Command text validation

Registration maps command and option paths to catalog keys and validates their descriptions,
including Discord's UTF-16 length limit. Update the mapping and language catalogs when
adding commands or options.

## 2. Account management

* `/bot add <name>` creates a bot directory for the caller.
* `/bot del <name>` and `/bot rename <old_name> <new_name>` operate on stopped bots.
* `/bot login <name>` starts FishingBot's Microsoft device-code flow and sends the prompt
  privately. An existing credential is backed up while logging in.
* `/token` opens a modal to supply a credential for a stopped bot. The credential is not
  validated online until FishingBot uses it.

### 2.1 Login

Login bypasses the startup queue. The manager starts a screen session, waits for the device
code, then waits for the credential file. On success the same session continues toward the
game server; on failure the manager attempts cleanup and restores the previous credential.
Concurrent logins can be rate-limited by Microsoft.

## 3. Bot control

`/start`, `/stop`, `/restart`, `/pause`, `/unpause` and `/command` accept a `name` option
containing one or more whitespace-separated bot names. `/command` also accepts the text to
send: a leading slash is a game command; otherwise it is chat.

`/startall`, `/stopall`, `/restartall`, `/pauseall`, `/unpauseall` and `/commandall` apply
the corresponding operation to eligible bots. `/stopall` also targets running bots whose
tokens are missing. Restarts require an existing session and a token; missing tokens are
reported before stopping. Start and restart use the shared queue. Pause and unpause query
`/status` after sending the command; a response confirms state at query time, not what caused it.

`/anti-afk <on|off>` starts or stops the input worker for screen sessions whose names contain
the configured prefix. It is not started automatically. A running worker does not prove that
input reached a session.

## 4. Queries

* `/help` shows the configured help text.
* `/ping [host] [port]` probes a Minecraft server; explicit hosts must resolve only to public addresses.
* `/checkserver` reports the host's resource usage.
* `/show status` queries running, token-ready bots and lists queued bots and anti-AFK status.
* `/show botconfig` attaches the shared `fishingbot.json`.
* `/show mybots`, `/show allbots` and `/show admins` list bot or administrator information.
* `/log <name> [lines]` privately attaches the latest filtered log, subject to line and attachment limits.

If the log exceeds the attachment limit, its oldest selected lines are omitted. An oversized
`fishingbot.json` is rejected rather than truncated. Bot logs can contain device codes.

Status results reflect the instant of the query. A missing or unavailable response is an
issue, not proof that the bot has stopped; "not paused" does not guarantee active fishing.
See [runtime](runtime.md) for queue, logging and shutdown details.

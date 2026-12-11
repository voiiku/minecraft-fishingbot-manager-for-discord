# Discord commands

This guide describes the manager's Discord slash commands.

## 1. Permissions and replies

Users can manage bots they added. Users listed in `[admins]` can manage any user's bots; batch control commands, `/anti-afk` and `/sync-commands` are administrator-only.
Autocomplete suggestions do not grant permission to operate on a bot.

Control commands first acknowledge the interaction and send a progress notice, then perform the operation and report the result. If authorization or the progress notice fails, the operation does not run. If the final follow-up fails, the manager attempts to send the result as a channel message.

`/bot login` and `/log` reply privately. `/token` collects the credential in a private form.

### 1.1 Registration

On startup, the manager adds `/sync-commands` if it is missing from the configured scope;
it does not replace other commands at this stage. An administrator must then run
`/sync-commands` to register the full set.

An empty `discord.guild_ids` selects global commands; otherwise, commands are registered in the listed servers. Global changes may take time to appear. Run `/sync-commands` again after changing the scope or upgrading the manager.

Synchronization replaces this application's commands in the target scope and removes its commands from old scopes. 
When switching to global commands, server commands are cleared immediately, so commands may be unavailable while the global update propagates. If a target server update fails, old scopes are retained.

### 1.2 Command text validation

Command descriptions and option labels come from the language catalog. Registration validates descriptions, including Discord's UTF-16 length limit.
When editing source code to add a command, update the registration mapping and language catalog.

## 2. Account management

* `/bot add <name>` creates a bot directory for you; a credential is still required.
* `/bot del <name>` deletes a stopped bot's directory.
* `/bot rename <old_name> <new_name>` renames a stopped bot.
* `/bot login <name>` starts Microsoft device-code login for a stopped bot and sends the
  link and code privately.
* `/token` opens a private form for a stopped bot's name and credential. The credential is
  not validated online until FishingBot uses it.

### 2.1 Login

`/bot login` bypasses the startup queue. The manager starts a screen session, waits for a
device code and then for the credential file. It backs up any existing credential during
login. On success, the same session continues connecting to the game server; on failure,
the manager attempts to clean up and restore the previous credential. Concurrent logins can
be rate-limited by Microsoft.

## 3. Bot control

`/start`, `/stop`, `/restart`, `/pause`, `/unpause` and `/command` accept one or more bot
names separated by spaces in the `name` option. For example, `/start` can target
`duck goose`. `/command` also accepts text to send: text beginning with `/` is a game
command; other text is chat.

The administrator-only commands `/startall`, `/stopall`, `/restartall`, `/pauseall`,
`/unpauseall` and `/commandall` apply the corresponding operation to eligible bots.
`/stopall` also targets running bots without tokens. Restart requires an existing session
and a token; missing tokens are reported before the session is stopped.

Start and restart requests use the shared queue. Pause and unpause send the command and
then query `/status`: the response describes the state at query time, not what caused it.

`/anti-afk <on|off>` starts or stops the input worker for screen sessions whose names contain
the configured prefix. It is not started automatically, and a running worker does not prove
that input reached a session.

## 4. Queries

* `/help` shows the configured help text.
* `/ping [host] [port]` probes a Minecraft server. Omitted options use the `[ping]` defaults;
  explicitly supplied hosts must resolve only to public addresses.
* `/checkserver` reports the host's resource usage.
* `/show status` shows running bot sessions as cards, up to 10 per message, with anti-AFK status and a separate queued-bot list.
* `/show botconfig` attaches the shared `fishingbot.json`.
* `/show mybots` lists your bots and their token presence; `/show allbots` lists all bots;
  `/show admins` lists administrators.
* `/log <name> [lines]` privately attaches the latest filtered log, subject to line and attachment limits.
* `/livechat <name>` opens a private chat panel for a running bot. The bot's owner or an
  administrator can open it; only one panel per bot can be active at a time. It displays up to 20 recent chat lines and updates when the local log changes.
  **Send** submits one chat message or game command. Failures are reported privately; successful
  submissions are not confirmed and appear only if echoed in the log.
  **Close** ends the panel. It also closes after 60 seconds without user activity or 10 minutes
  after opening. Chat traffic does not extend either timeout. Stop commands also close the
  affected panels.

If a selected log exceeds the attachment limit, its oldest selected lines are omitted.
An oversized `fishingbot.json` is rejected rather than truncated. 
Bot logs may contain device codes; treat them as sensitive.

Status results reflect the instant of the query. A missing or unavailable response does not
prove that the bot has stopped; "not paused" does not guarantee active fishing.
See [runtime](runtime.md) for queue, logging and shutdown details.

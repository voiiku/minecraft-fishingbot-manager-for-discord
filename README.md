# Minecraft FishingBot Manager for Discord

> **Third-party project notice**
>
> This independent third-party management tool is not officially endorsed by [FishingBot](https://github.com/MrKinau/FishingBot). Changes to FishingBot's behavior may prevent this project from working correctly with the latest version. Download the official JAR from [FishingBot releases](https://github.com/MrKinau/FishingBot/releases).

* **Offline-mode servers and single-player worlds are not yet supported.**
* **This project currently runs only on 64-bit Linux (x86_64 or aarch64/ARM64).**
* Status and pause features require a FishingBot build supporting `/status`, `/pause` and
  `/unpause`. These commands may not all be available in official releases yet; the author has tested the features with a local build. 

## 1. Project overview

This Discord bot manages multiple [FishingBot](https://github.com/MrKinau/FishingBot) instances for AFK fishing in Minecraft.

* It is intended for players who fish while AFK on a Minecraft server and want to manage
  several accounts in one place, not for single-player use.
* It reduces the need to run separate fishing bots on multiple machines.
* It supports common tasks such as pausing fishing, sending commands and chat messages, and reading logs.

## 2. Deployment

See the [deployment tutorial](docs/tutorial.md).

## 3. Command overview

Available to everyone:

* `/help`: show the help text configured in `text.help`.
* `/ping [host] [port]`: probe a game server; omitted options use the `[ping]` defaults.
* `/checkserver`: show the host's CPU, memory, disk usage and uptime.
* `/show status`: check the status of running bots.
* `/show botconfig`: view the shared FishingBot config as an attachment.
* `/show mybots`, `/show allbots`, `/show admins`: view your bots, all bots or the administrator list.
* `/bot add <name>`: add a bot; a token is still required before it can be used.

Available to a bot's owner or an administrator:

* `/bot del <name>`, `/bot rename <old name> <new name>`: delete or rename a stopped bot.
* `/bot login <name>`: sign in through Microsoft's device-code flow. The credential is saved
  on the host, and the same session continues after login.
* `/token`: enter an existing bot token in a private modal.
* `/log <name> [lines]`: view the latest bot log as a private attachment.
* `/start`, `/stop`, `/restart`: start, stop or restart named bots.
* `/pause`, `/unpause`: pause or resume fishing without disconnecting, if the JAR supports it.
* `/command <name> <command>`: send a Minecraft command or chat message through a running bot.
* `/livechat <name>`: open a live chat panel for a running bot; send messages or commands.

The `name` option for `/start`, `/stop`, `/restart`, `/pause`, `/unpause` and `/command`
accepts one or more bot names separated by spaces.

`/command` sends text beginning with `/` as a Minecraft command; other text is sent as chat.
Commands can come from the Minecraft server or from FishingBot itself, such as `/droprods`, `/stuck` and `/rightclick`.

Available only to administrators:

* `/sync-commands`: update commands in the configured scope and remove obsolete commands.
* `/startall`, `/stopall`, `/restartall`, `/commandall <command>`: control eligible bots in bulk.
* `/pauseall`, `/unpauseall`: attempt to pause or resume eligible running bots.
* `/anti-afk <on|off>`: start or stop anti-AFK; check its status with `/show status`.

See the [commands](docs/commands.md) for permissions, target selection and replies.
See the [FishingBot command reference](https://github.com/MrKinau/FishingBot/wiki/commands) for
commands provided by FishingBot.

## 4. Project status

* Maintained by one person and still in testing. Configuration fields and command replies may change; incompatible changes are described in the release notes.
* A future goal is a built-in fishing bot written in Rust, as an alternative to `FishingBot.jar`.

## 5. License

This project is licensed under the [MIT License](LICENSE).

Third-party licenses are listed in [THIRD-PARTY-NOTICES.html](THIRD-PARTY-NOTICES.html).

[FishingBot](https://github.com/MrKinau/FishingBot) is a separate program licensed under [GPL-3.0](https://github.com/MrKinau/FishingBot/blob/main/LICENSE).

## 6. Contributing

Contributions are welcome. To report a bug or suggest a feature,
[open an issue](https://github.com/voiiku/minecraft-fishingbot-manager-for-discord/issues).
Pull requests are welcome too.

## 7. Documentation

See the [documentation index](docs/index.md) for all documentation. The most frequently used guides are:

* [Deployment](docs/tutorial.md)
* [Troubleshooting](docs/troubleshooting.md)
* [Configuration](docs/config.md)

# Deployment Tutorial

This guide sets up the manager on Linux. The **Discord bot** receives commands; each
**FishingBot** connects a Minecraft account to the game server. The examples keep the
manager and its data in `/fishingbots`.
The release deployment script is the recommended installation method; manual installation
is described afterward.

## 1. Install the manager

You need a 64-bit Linux server (x86_64 or ARM64), a Discord account, The host must be able to reach Discord, Microsoft and the Minecraft server.

### 1.1. Script installation (recommended)

Install `curl` first if it is missing. Each [release](https://github.com/voiiku/minecraft-fishingbot-manager-for-discord/releases) lists its install command; copy it from the release page and run it as a regular user with sudo.
For a given `VERSION` without the leading `v`, it is:

```bash
sudo bash -c "$(curl -fsSL https://github.com/voiiku/minecraft-fishingbot-manager-for-discord/releases/download/vVERSION/deploy-VERSION.sh)"
```

The script:

* Asks for an installation directory, such as `/fishingbots`, prints its full path and
  creates it after confirmation. Relative paths are resolved against the current directory. Paths may only
  contain ASCII letters, digits, `.`, `_`, `-` and `/`; `~` is not expanded.
* Checks the active `java` and `screen` commands against `MIN_JAVA_VERSION=25` and
  `MIN_SCREEN_VERSION=5.0.0`. Missing, older or unrecognized versions produce warnings but
  do not stop deployment. The script does not install or upgrade system packages.
* Downloads the fixed manager release for the detected CPU architecture (x86_64 or
  aarch64) and a FishingBot version of your choice. Enter a version such as `2.13.17` or
  `v2.13.17`, or press Enter for the `[default : …]` version.
  `latest` and `latest-preview` are not supported. The upstream release must have a tag
  `vVERSION` and an asset named `FishingBot-VERSION.jar`; otherwise install the JAR manually.
  See the release notes for FishingBot compatibility.
* Replaces the manager, `FishingBot.jar` and `manager.toml`, fills in `base_dir` and `jar`,
  and replaces `fishingbot.json` (the manager regenerates it on startup). Stop running instances and back up your settings
  before confirming replacement.
* Assigns deployment files and existing `bots`/`logs` data to the invoking user (the original
  user when run through sudo). It repairs owner access without following symlinks and
  requests sudo if existing ownership prevents the repair.
* Optionally creates or replaces the systemd service and reloads systemd, then asks whether
  to enable it at boot (default: yes). It never starts or restarts the service.
* Ends with a reminder to edit `manager.toml` before starting or restarting the manager
  or rebooting, since an enabled service will start at boot.

Resolve any Java or screen warnings before starting the manager or FishingBot. Install a
JRE compatible with your selected FishingBot version; its requirements may exceed the
script's baseline. Check the active versions with `java -version` and `screen --version`.
Then continue with section 2 and edit the installed configuration in section 3.

### 1.2. Manual installation

Skip this subsection if you used the script. Prepare the example directory:

```bash
sudo mkdir -p /fishingbots && sudo chown "$USER" /fishingbots && cd /fishingbots
```

Install curl, GNU screen >= 5.0.0 and a Java runtime >= 25 compatible with your FishingBot
JAR. For example, on Debian or Ubuntu:

```bash
sudo apt install curl screen openjdk-25-jre-headless
```

Or on Fedora and RHEL-like distributions:

```bash
sudo dnf install curl screen java-25-openjdk-headless
```

Package availability and versions vary by distribution. If your repositories cannot provide
the required versions, upgrade the operating system or install them manually from a trusted
source. Verify `java -version` and `screen --version` before continuing.

Download a JAR from
[FishingBot releases](https://github.com/MrKinau/FishingBot/releases), or use your own
compatible build, and place it in `/fishingbots`. The configuration example uses
`FishingBot.jar`.

Download and start the manager. Replace both instances of `VERSION` with the version number
from the [release](https://github.com/voiiku/minecraft-fishingbot-manager-for-discord/releases),
without the leading `v`. Replace `ARCH` with `x86_64` or `aarch64`, matching `uname -m`
(`arm64` means `aarch64`):

```bash
curl -fL https://github.com/voiiku/minecraft-fishingbot-manager-for-discord/releases/download/vVERSION/minecraft-fishingbot-manager-for-discord-VERSION-linux-ARCH-musl -o /fishingbots/minecraft-fishingbot-manager-for-discord && chmod +x /fishingbots/minecraft-fishingbot-manager-for-discord && /fishingbots/minecraft-fishingbot-manager-for-discord
```

On its first run without a configuration, the manager creates `manager.toml` beside the
executable, prints its path, and exits.

## 2. Create and invite the Discord bot

Use an existing Discord server where you can add applications, or create one with the `+`
button in Discord's server list.

1. Enable **Developer Mode** in Discord under **User Settings → Advanced**. You will need it
   to copy your user ID and, if using server-specific commands, your server ID.
2. Open the [Discord Developer Portal](https://discord.com/developers/applications), select
   **New Application**, and create an application.
3. Open its **Bot** page, select **Reset Token**, and copy the Discord bot token for the
   manager configuration. Keep it secret; reset it if exposed. Privileged gateway intents
   are not required.
4. Open **OAuth2 → URL Generator**. Select the `bot` and `applications.commands` scopes,
   then the `View Channels`, `Send Messages`, `Embed Links`, `Attach Files` and
   `Read Message History` permissions.
5. Open the generated URL, select your Discord server, and authorize the invitation. The
   Discord bot appears offline until the manager starts.

## 3. Configure the manager

Open the generated or installed `manager.toml` in a text
editor and follow its comments. Set `base_dir` to `/fishingbots`, provide the actual JAR
filename, and enter the Discord bot token under `[discord]`. Add your Discord user ID under
`[admins]`. To copy your user ID, right-click your profile in Discord and select **Copy User ID**.

The manager creates `/fishingbots/fishingbot.json` if it is missing. If it already exists,
its managed fields must match `[fishingbot]` and `[i18n]` in the TOML file; update both
before restarting. See [configuration](config.md) for details.

## 4. Start the manager and register commands

Start the manager again:

```bash
cd /fishingbots
./minecraft-fishingbot-manager-for-discord
```

Check the terminal for a successful Discord connection. The Discord bot should appear online
in your server. If startup fails, check the reported error and
[troubleshooting](troubleshooting.md).

The manager creates `/sync-commands` if it is missing from the configured command scope.
Once it appears, run it in Discord using an account listed in `[admins]` to register the
remaining commands. Global commands can take up to an hour to appear; server-specific commands
usually appear sooner.

Synchronization replaces this application's commands in the configured scope and removes
its commands from old scopes, including manually added commands. Server cleanup covers
servers the Discord bot has joined. Global registration may leave a temporary gap while
commands propagate. After changing the scope or upgrading the manager, restart it and run
`/sync-commands` again. Check the response and retry if synchronization fails.

## 5. Add and start a FishingBot

In a Discord channel, use `/bot add` with a name such as `duck`. Then use `/bot login` with
that name. Open the Microsoft link in the private reply, enter the code and sign in with the
Minecraft account for this FishingBot. On success, the credential is saved and the same
FishingBot session continues connecting to the Minecraft server.

If login fails and you already have a compatible credential, use `/token` to enter the
FishingBot name and token in the private form. Then use `/start` with that name.

Use `/show status` to check running FishingBot sessions and `/log` with a FishingBot name
to inspect its latest log. For other commands, see `/help` or the [command guide](commands.md).

## 6. Run the manager as a systemd service (optional, recommended)

A systemd service starts the manager at boot and cleans up its FishingBot instances when stopped.
First stop the foreground manager with `Ctrl+C` and make sure its FishingBot sessions have
stopped.

If you did not create a service with the installer, create the service file:

```bash
sudo nano /etc/systemd/system/minecraft-fishingbot-manager-for-discord.service
```

Add the following unit. If you chose another directory, adjust `WorkingDirectory` and
`ExecStart`:

```ini
[Unit]
Description=Minecraft FishingBot Manager for Discord
After=network-online.target
Wants=network-online.target

[Service]
Type=simple
WorkingDirectory=/fishingbots
ExecStart=/fishingbots/minecraft-fishingbot-manager-for-discord
Restart=on-failure
RestartSec=10
RestartPreventExitStatus=1
KillMode=control-group
TimeoutStopSec=60

[Install]
WantedBy=multi-user.target
```

This system service runs as root by default; files it creates may be owned by root. The
manager must be able to read its configuration and write to the deployment and data
directories. Do not switch back to running as a regular user without repairing ownership;
see [troubleshooting](troubleshooting.md#6-a-fishingbot-fails-to-start-or-exits-after-start).

Enable and start the service:

```bash
sudo systemctl daemon-reload && sudo systemctl enable --now minecraft-fishingbot-manager-for-discord
```

Useful commands:

```bash
# Check the service status
systemctl status minecraft-fishingbot-manager-for-discord
# Follow the program log
journalctl -u minecraft-fishingbot-manager-for-discord -f
# Restart the manager
sudo systemctl restart minecraft-fishingbot-manager-for-discord
# Stop the manager
sudo systemctl stop minecraft-fishingbot-manager-for-discord
# Start the manager
sudo systemctl start minecraft-fishingbot-manager-for-discord
```

Restart the service after changing the configuration. For deployment problems, see
[troubleshooting](troubleshooting.md).

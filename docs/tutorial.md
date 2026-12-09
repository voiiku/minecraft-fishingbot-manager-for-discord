# Deployment Tutorial

## Contents

* [1. Install](#1-install)
  * [1.1. Script installation](#11-script-installation-recommended)
  * [1.2. Manual installation](#12-manual-installation)
* [2. Create and invite the Discord bot](#2-create-and-invite-the-discord-bot)
* [3. Configure the manager](#3-configure-the-manager)
* [4. Start the manager and register commands](#4-start-the-manager-and-register-commands)
* [5. Add and start a FishingBot](#5-add-and-start-a-fishingbot)
* [6. Run the manager as a systemd service](#6-run-the-manager-as-a-systemd-service-optional-recommended)

You need a 64-bit Linux server (x86_64 or ARM64), a Discord account, and network access to Discord, Microsoft and your Minecraft server.

If you encounter a problem, ask an AI assistant using a link to this page or [open an issue](https://github.com/voiiku/minecraft-fishingbot-manager-for-discord/issues/new).

## 1. Install

This tutorial uses `/fishingbots` as the example deployment directory. Replace it with your preferred directory.
You should stop running instances and back up your settings before upgrading.

### 1.1. Script installation (recommended)

Each [release](https://github.com/voiiku/minecraft-fishingbot-manager-for-discord/releases) provides an install command. Alternatively, replace `VERSION` below with the release version without the leading `v`. 

```bash
bash -c 'script=$(curl -fsSL "$1") && [[ -n "$script" ]] || { echo "Failed to download deployment script." >&2; exit 1; }; sudo bash -c "$script"' _ "https://github.com/voiiku/minecraft-fishingbot-manager-for-discord/releases/download/vVERSION/deploy-VERSION.sh"
```

The script:

* Checks Java (minimum 25) and GNU screen (minimum 5.0.0), and offers to install or upgrade them using apt or dnf. It continues if you decline, installation fails or the version is still insufficient.
* Asks for an installation directory. Paths may contain only ASCII letters, digits, `.`, `_`, `-` and `/`.
* Downloads the manager for your architecture and your chosen FishingBot version. Press Enter to use the default; check the release notes for compatibility.
* Replaces the manager, `FishingBot.jar` and `manager.toml`, deletes `fishingbot.json` and fills in `base_dir` and `jar` fileds in `manager.toml`. 
* Recursively assigns the directory and its contents to the invoking user (the original user under sudo), grants owner access and removes group and other write permissions. Symlink targets are not changed.
* Optionally creates or replaces a systemd service running as the invoking user and enables it at boot. It does not start the service immediately or disable an already-enabled service.
* Reminds you to edit `manager.toml` before starting the manager or rebooting.

Then skip section 1.2 and continue setup.

### 1.2. Manual installation

Skip this section if you used the script.

Check and optionally install Java 25 and GNU screen 5.0.0 or newer:

```bash
bash -c '
java_ok() {
    local output major
    output=$(LC_ALL=C java -version 2>&1) || return 1
    [[ $output =~ (openjdk|java)[[:space:]]+(version[[:space:]]+)?\"?([0-9]+)(\.([0-9]+))? ]] || return 1
    major=${BASH_REMATCH[3]}
    [[ $major != 1 ]] || major=${BASH_REMATCH[5]:-1}
    (( 10#$major >= 25 ))
}

screen_ok() {
    local output
    output=$(LC_ALL=C screen --version 2>&1) || return 1
    [[ $output =~ ^Screen\ version\ ([0-9]+)\.[0-9]+\.[0-9]+ ]] || return 1
    (( 10#${BASH_REMATCH[1]} >= 5 ))
}

packages=()
java_ok || packages+=(java)
screen_ok || packages+=(screen)
if ((${#packages[@]})); then
    printf "Missing or insufficient: %s\nInstall or upgrade using apt/dnf? [Y/n] " "${packages[*]}"
    IFS= read -r answer || { echo "Could not read answer." >&2; exit 1; }
    case $answer in
        "" | [yY] | [yY][eE][sS]) ;;
        [nN] | [nN][oO]) echo "Install the required dependencies before starting the manager." >&2; exit 1 ;;
        *) echo "Invalid answer." >&2; exit 1 ;;
    esac

    if command -v apt-get >/dev/null; then
        pm=apt-get
        java_package=openjdk-25-jre-headless
    elif command -v dnf >/dev/null; then
        pm=dnf
        java_package=java-25-openjdk-headless
    else
        echo "Neither apt-get nor dnf is available; install dependencies manually." >&2
        exit 1
    fi
    for i in "${!packages[@]}"; do
        [[ ${packages[i]} != java ]] || packages[i]=$java_package
    done
    if [[ $pm == apt-get ]]; then
        sudo apt-get update || { echo "Package index update failed." >&2; exit 1; }
    fi
    sudo "$pm" install -y "${packages[@]}" || { echo "Dependency installation failed." >&2; exit 1; }
    hash -r
fi

java_ok && screen_ok || { echo "Java or screen still does not meet the minimum version." >&2; exit 1; }
echo "Java and GNU screen meet the minimum versions."
'
```

Prepare the deploy directory:

```bash
sudo mkdir -p /fishingbots && sudo chown "$USER" /fishingbots && cd /fishingbots
```

Choose a version from [FishingBot releases](https://github.com/MrKinau/FishingBot/releases).
Replace `FISHINGBOT_VERSION` with its version number without the leading `v`:

```bash
curl -fL https://github.com/MrKinau/FishingBot/releases/download/vFISHINGBOT_VERSION/FishingBot-FISHINGBOT_VERSION.jar -o /fishingbots/FishingBot.jar && chmod 755 /fishingbots/FishingBot.jar
```

Download and start the manager. 
Replace both instances of `VERSION` with the version number
from the [release](https://github.com/voiiku/minecraft-fishingbot-manager-for-discord/releases),
without the leading `v`. 
Replace `ARCH` with `x86_64` or `aarch64`:

```bash
curl -fL https://github.com/voiiku/minecraft-fishingbot-manager-for-discord/releases/download/vVERSION/minecraft-fishingbot-manager-for-discord-VERSION-linux-ARCH-musl -o /fishingbots/minecraft-fishingbot-manager-for-discord && chmod +x /fishingbots/minecraft-fishingbot-manager-for-discord && /fishingbots/minecraft-fishingbot-manager-for-discord
```

On its first run without a configuration, the manager creates `manager.toml` beside the
executable, prints its path, and exits.

## 2. Create and invite the Discord Bot

Create a Discord server with the `+` button in Discord's server list.

1. Enable **Developer Mode** in Discord under **User Settings → Advanced**.
2. Open the [Discord Developer Portal](https://discord.com/developers/applications), select
   **New Application**, and create an application  (Discord Bot).
3. Open its **Bot** page, select **Reset Token**, and save it. Privileged gateway intents are not required.
4. Open **OAuth2 → URL Generator**. Select the `bot` and `applications.commands` scopes, then the `View Channels`, `Send Messages`, `Embed Links`, `Attach Files` and `Read Message History` permissions.
5. Open the generated URL, select your Discord server, and authorize the invitation. The Discord bot will appear in the member list as a member of the Discord server.

## 3. Configure the manager

Edit `manager.toml` and follow its comments. Set `base_dir` to `/fishingbots` (your deploy directory), provide the actual JAR filename, and enter the Discord bot token under `[discord]`. Add your Discord user ID under `[admins]` (To copy your user ID, right-click your profile in Discord and select **Copy User ID**). 
Most of the other fields are mandatory, but their default values generally do not require modification.

The manager creates `/fishingbots/fishingbot.json` if it is missing. If it already exists, its managed fields must match `[fishingbot]` and `[i18n]` in the TOML file; update both
before restarting. 
See [configuration](config.md) for details.

## 4. Start the manager and register commands

Start the manager again:

```bash
cd /fishingbots
./minecraft-fishingbot-manager-for-discord
```

Check the terminal for a successful Discord connection. The Discord bot should appear online
in your server. If startup fails, check the reported error and [troubleshooting](troubleshooting.md).

The manager creates `/sync-commands` if it is missing from the configured command scope.
Once it appears, run it in Discord using an account listed in `[admins]` to register the remaining commands. Global commands can take up to an hour to appear; server-specific commands
usually appear sooner.

Every time you change the scope or upgrading the manager, run `/sync-commands` again.

## 5. Add and start a FishingBot

Use `/bot add` with a name such as `duck`, then use `/bot login` with that name. Open the link in the private reply, enter the code and sign in with your Minecraft account. 
On success, the credential is saved and the same FishingBot session continues connecting to the Minecraft server.
If login fails, you can obtain a token by running `FishingBot.jar` manually and following the first-run login prompts. Copy the contents of the resulting `refreshToken` file. For a stopped bot,
use `/token` to enter its name and token in the private form, then use `/start` with that
name.

Use `/show status` to check running status and `/log` with a FishingBot name to inspect its latest log. 
For other commands, see `/help` or the [command guide](commands.md).

## 6. Run the manager as a systemd service (optional, recommended)

A systemd service can start the manager at boot. First, stop the foreground manager with
`Ctrl+C` and check that its FishingBot sessions have stopped.

If the installer did not create the service, create its unit file:

```bash
sudo nano /etc/systemd/system/minecraft-fishingbot-manager-for-discord.service
```

Add the following unit, replacing `YOUR_USERNAME` with your Linux username. If you used
another directory, adjust `WorkingDirectory` and `ExecStart`:

```ini
[Unit]
Description=Minecraft FishingBot Manager for Discord
After=network-online.target
Wants=network-online.target

[Service]
Type=simple
User=YOUR_USERNAME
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

The service runs as the specified user; the installer uses the user who invoked sudo.
That user must be able to access the installation directory and read and write its data.

Reload systemd and enable the service at boot:

```bash
sudo systemctl daemon-reload && sudo systemctl enable minecraft-fishingbot-manager-for-discord
```

Enabling does not start the service immediately. After editing `manager.toml`, start it
with the command below. Restart it after future configuration changes.

```bash
# Start the manager
sudo systemctl start minecraft-fishingbot-manager-for-discord
# Check the service status
systemctl status minecraft-fishingbot-manager-for-discord
# Follow the program log
journalctl -u minecraft-fishingbot-manager-for-discord -f
# Restart the manager
sudo systemctl restart minecraft-fishingbot-manager-for-discord
# Stop the manager
sudo systemctl stop minecraft-fishingbot-manager-for-discord
```

For deployment problems, see [troubleshooting](troubleshooting.md).

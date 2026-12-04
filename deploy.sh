#!/usr/bin/env bash
# Installs this manager release and a chosen FishingBot version on Linux.
set -euo pipefail

# ---------------------------------------------------------------------------
# Settings
# ---------------------------------------------------------------------------

# The release workflow checks this against Cargo.toml and the release tag.
MANAGER_VERSION="0.1.0-preview.1"
RECOMMENDED_FISHINGBOT_VERSION="v2.13.17"
MIN_JAVA_VERSION=25
MIN_SCREEN_VERSION="5.0.0"

MANAGER_NAME="minecraft-fishingbot-manager-for-discord"
MANAGER_CONFIG_NAME="manager.toml"
FISHINGBOT_CONFIG_NAME="fishingbot.json"
FISHINGBOT_JAR_NAME="FishingBot.jar"
SERVICE_NAME="minecraft-fishingbot-manager-for-discord.service"
MANAGER_REPO="voiiku/minecraft-fishingbot-manager-for-discord"
FISHINGBOT_REPO="MrKinau/FishingBot"

# ---------------------------------------------------------------------------
# Helpers
# ---------------------------------------------------------------------------

fail() {
    printf 'Error: %s\n' "$*" >&2
    exit 1
}

warn() {
    printf 'Warning: %s\n' "$*" >&2
}

# Asks a yes/no question; empty input means yes.
confirm() {
    local answer
    printf '%s [Y/n] ' "$1"
    IFS= read -r answer || fail "Could not read the answer."
    case "$answer" in
        "" | [yY] | [yY][eE][sS]) return 0 ;;
        [nN] | [nN][oO]) return 1 ;;
        *) fail "Invalid answer: $answer" ;;
    esac
}

# Restricting paths to these characters keeps TOML and systemd values free of escaping.
valid_path() {
    [[ "$1" =~ ^[A-Za-z0-9._/-]+$ ]]
}

# Prints $1 as an absolute path with ".", ".." and repeated slashes resolved.
absolute_path() {
    local path=$1 part
    local -a parts result=()
    [[ "$path" == /* ]] || path="$PWD/$path"
    IFS=/ read -r -a parts <<< "$path"
    for part in "${parts[@]}"; do
        case "$part" in
            "" | .) ;;
            ..) ((${#result[@]} == 0)) || unset 'result[${#result[@]}-1]' ;;
            *) result+=("$part") ;;
        esac
    done
    local IFS=/
    printf '/%s\n' "${result[*]}"
}

# Succeeds when dotted version $1 is at least $2.
version_at_least() {
    local -a actual required
    local i left right
    IFS=. read -r -a actual <<< "$1"
    IFS=. read -r -a required <<< "$2"
    for ((i = 0; i < ${#actual[@]} || i < ${#required[@]}; i += 1)); do
        left=${actual[i]:-0}
        right=${required[i]:-0}
        ((10#$left > 10#$right)) && return 0
        ((10#$left < 10#$right)) && return 1
    done
    return 0
}

# ---------------------------------------------------------------------------
# Steps
# ---------------------------------------------------------------------------

# Sets arch, owner, owner_uid and owner_gid.
check_system() {
    local command machine
    for command in curl mktemp; do
        command -v "$command" >/dev/null || fail "Required command not found: $command"
    done

    [[ "$(uname -s)" == Linux ]] || fail "Only Linux is supported."
    machine=$(uname -m)
    case "$machine" in
        x86_64 | amd64) arch=x86_64 ;;
        aarch64 | arm64) arch=aarch64 ;;
        *) fail "Unsupported CPU architecture: $machine. Supported: x86_64 and aarch64 (ARM64)." ;;
    esac

    # Under sudo, installed files belong to the user who ran sudo.
    owner=$(id -un)
    if [[ "$(id -u)" == 0 ]]; then
        owner=${SUDO_USER:-root}
    fi
    owner_uid=$(id -u -- "$owner")
    owner_gid=$(id -g -- "$owner")
    [[ "$owner_uid" != 0 ]] || fail "Run this script as a regular user, directly or through sudo."
}

# Sets directory to the absolute installation path and creates it after confirmation.
choose_directory() {
    local input
    printf 'Installation directory: '
    IFS= read -r input || fail "Could not read the installation directory."
    [[ -n "$input" ]] || fail "The installation directory cannot be empty."
    valid_path "$input" ||
        fail "Invalid installation path: $input. Use only ASCII letters, digits, '.', '_', '-' and '/'."

    directory=$(absolute_path "$input")
    valid_path "$directory" ||
        fail "Invalid installation path: $directory. Use only ASCII letters, digits, '.', '_', '-' and '/'."
    [[ "$directory" != / ]] || fail "Choose a dedicated installation directory, not /."
    printf 'Full path: %s\n\n' "$directory"

    printf 'These files in the directory will be replaced:\n'
    printf '  %s\n' "$MANAGER_NAME" "$FISHINGBOT_JAR_NAME" "$MANAGER_CONFIG_NAME" \
        "$FISHINGBOT_CONFIG_NAME (regenerated when the manager starts)"
    printf 'The directory and its bots/ and logs/ data will be owned by %s.\n' "$owner"
    printf 'Stop the manager and its FishingBot sessions first.\n'
    confirm 'Continue?' || exit 0

    mkdir -p -- "$directory"
}

check_java() {
    local output version
    local pattern='(^|[[:space:]])(openjdk|java)[[:space:]]+(version[[:space:]]+)?"?([0-9]+)(\.([0-9]+))?'
    local hint="install a JRE >= $MIN_JAVA_VERSION before starting FishingBot"

    if ! command -v java >/dev/null; then
        warn "Java is missing; $hint."
    elif ! output=$(LC_ALL=C java -version 2>&1); then
        warn "'java -version' failed; $hint."
    elif [[ "$output" =~ $pattern ]]; then
        version=${BASH_REMATCH[4]}
        # Java 8 and older report 1.x.
        [[ "$version" != 1 ]] || version=${BASH_REMATCH[6]:-1}
        version_at_least "$version" "$MIN_JAVA_VERSION" ||
            warn "Java $version is below $MIN_JAVA_VERSION; $hint."
    else
        warn "Could not determine the Java version; $hint."
    fi
}

check_screen() {
    local output version
    local pattern='^Screen version ([0-9]+\.[0-9]+\.[0-9]+)'
    local hint="install GNU screen >= $MIN_SCREEN_VERSION before starting the manager"

    if ! command -v screen >/dev/null; then
        warn "GNU screen is missing; $hint."
    elif ! output=$(LC_ALL=C screen --version 2>&1); then
        warn "'screen --version' failed; $hint."
    elif [[ "$output" =~ $pattern ]]; then
        version=${BASH_REMATCH[1]}
        version_at_least "$version" "$MIN_SCREEN_VERSION" ||
            warn "GNU screen $version is below $MIN_SCREEN_VERSION; $hint."
    else
        warn "Could not determine the GNU screen version; $hint."
    fi
}

# Sets fishingbot_version without the leading v.
choose_fishingbot_version() {
    local input
    if [[ -n "$RECOMMENDED_FISHINGBOT_VERSION" ]]; then
        printf 'FishingBot version [default : %s]: ' "$RECOMMENDED_FISHINGBOT_VERSION"
    else
        printf 'FishingBot version: '
    fi
    IFS= read -r input || fail "Could not read the FishingBot version."
    input=${input:-$RECOMMENDED_FISHINGBOT_VERSION}
    [[ -n "$input" ]] || fail "A FishingBot version is required when no default is specified."

    fishingbot_version=${input#v}
    [[ "$fishingbot_version" =~ ^[0-9]+(\.[0-9]+)*([._+-][A-Za-z0-9][A-Za-z0-9._+-]*)?$ ]] ||
        fail "Invalid FishingBot version: $input. Enter a version number, not latest or latest-preview."
}

# Downloads the manager, its configuration template and FishingBot into tmp_dir.
download_files() {
    local release="https://github.com/$MANAGER_REPO/releases/download/v$MANAGER_VERSION"
    local template="https://raw.githubusercontent.com/$MANAGER_REPO/v$MANAGER_VERSION/src/runtime/config/manager.example.toml"
    local jar="https://github.com/$FISHINGBOT_REPO/releases/download/v$fishingbot_version/FishingBot-$fishingbot_version.jar"

    printf '\nDownloading manager %s (%s) and FishingBot v%s...\n' \
        "$MANAGER_VERSION" "$arch" "$fishingbot_version"
    curl -fsSL "$release/$MANAGER_NAME-$MANAGER_VERSION-linux-$arch-musl" -o "$tmp_dir/manager"
    curl -fsSL "$template" -o "$tmp_dir/manager.toml"
    curl -fsSL "$jar" -o "$tmp_dir/FishingBot.jar" ||
        fail "Could not download FishingBot-$fishingbot_version.jar from release v$fishingbot_version. Check the version and release asset name, or install the JAR manually."
}

# Fills base_dir and jar in the downloaded configuration template.
configure_manager() {
    local line base_dir_count=0 jar_count=0
    while IFS= read -r line || [[ -n "$line" ]]; do
        if [[ "$line" =~ ^base_dir[[:space:]]*= ]]; then
            printf 'base_dir = "%s"\n' "$directory"
            ((base_dir_count += 1))
        elif [[ "$line" =~ ^jar[[:space:]]*= ]]; then
            printf 'jar = "%s"\n' "$FISHINGBOT_JAR_NAME"
            ((jar_count += 1))
        else
            printf '%s\n' "$line"
        fi
    done < "$tmp_dir/manager.toml" > "$tmp_dir/manager.toml.configured"

    [[ "$base_dir_count" == 1 ]] || fail "manager template must contain exactly one base_dir setting."
    [[ "$jar_count" == 1 ]] || fail "manager template must contain exactly one jar setting."
    mv -- "$tmp_dir/manager.toml.configured" "$tmp_dir/manager.toml"
}

# Refuses to replace symlinks or entries of the wrong type.
check_destinations() {
    local name path
    for name in "$MANAGER_NAME" "$MANAGER_CONFIG_NAME" "$FISHINGBOT_CONFIG_NAME" "$FISHINGBOT_JAR_NAME"; do
        path="$directory/$name"
        [[ ! -L "$path" && ( ! -e "$path" || -f "$path" ) ]] ||
            fail "Destination is not a regular file: $path"
    done
    for name in bots logs; do
        path="$directory/$name"
        [[ ! -L "$path" && ( ! -e "$path" || -d "$path" ) ]] ||
            fail "Destination is not a directory: $path"
    done
}

# Gives the owner access to the directory and its data without following symlinks.
# Arguments, such as sudo, prefix each command.
repair_permissions() {
    local name
    "$@" chown --no-dereference "$owner_uid:$owner_gid" -- "$directory" || return
    "$@" chmod u+rwx,go-w -- "$directory" || return
    for name in bots logs; do
        [[ -d "$directory/$name" ]] || continue
        "$@" chown -R -h -P "$owner_uid:$owner_gid" -- "$directory/$name" || return
        "$@" chmod -R u+rwX,go-w -- "$directory/$name" || return
    done
}

fix_ownership() {
    repair_permissions && return
    printf 'Permission repair failed as the current user; retrying with sudo.\n' >&2
    command -v sudo >/dev/null || fail "sudo is required to repair existing ownership and permissions."
    repair_permissions sudo || fail "Could not repair installation permissions."
}

# Stages the files beside their destinations, then moves them into place.
install_files() {
    local install_as=(install -o "$owner_uid" -g "$owner_gid")
    stage_dir=$(mktemp -d -- "$directory/.manager-deploy.XXXXXXXX")
    "${install_as[@]}" -m 755 "$tmp_dir/manager" "$stage_dir/manager"
    "${install_as[@]}" -m 600 "$tmp_dir/manager.toml" "$stage_dir/manager.toml"
    "${install_as[@]}" -m 755 "$tmp_dir/FishingBot.jar" "$stage_dir/FishingBot.jar"

    mv -fT -- "$stage_dir/manager" "$directory/$MANAGER_NAME"
    mv -fT -- "$stage_dir/manager.toml" "$directory/$MANAGER_CONFIG_NAME"
    mv -fT -- "$stage_dir/FishingBot.jar" "$directory/$FISHINGBOT_JAR_NAME"
    rm -f -- "$directory/$FISHINGBOT_CONFIG_NAME"

    printf 'Installed to %s.\n\n' "$directory"
}

# Creates or replaces the systemd unit and optionally enables it, without starting it.
install_service() {
    local service_file="/etc/systemd/system/$SERVICE_NAME"
    local replacing=false
    if [[ -e "$service_file" || -L "$service_file" ]]; then
        replacing=true
        confirm "Replace the existing systemd service $SERVICE_NAME?" || return 0
    else
        confirm "Create the systemd service $SERVICE_NAME?" || return 0
    fi
    command -v systemctl >/dev/null || fail "systemctl is required to create a service."
    command -v sudo >/dev/null || fail "sudo is required to create a system service."

    cat > "$tmp_dir/service" <<EOF
[Unit]
Description=Minecraft FishingBot Manager for Discord
After=network-online.target
Wants=network-online.target

[Service]
Type=simple
WorkingDirectory=$directory
ExecStart=$directory/$MANAGER_NAME
Restart=on-failure
RestartSec=10
RestartPreventExitStatus=1
KillMode=control-group
TimeoutStopSec=60

[Install]
WantedBy=multi-user.target
EOF
    # install replaces an existing file or symlink instead of writing through it.
    sudo install -m 644 "$tmp_dir/service" "$service_file"
    sudo systemctl daemon-reload

    if [[ "$replacing" == true ]]; then
        printf 'Service replaced: %s.\n' "$service_file"
    else
        printf 'Service created: %s.\n' "$service_file"
    fi
    if confirm 'Enable this service at boot (without starting it now)?'; then
        sudo systemctl enable "$SERVICE_NAME"
        printf 'Service enabled at boot; it has not been started by this script.\n'
    fi
}

cleanup() {
    rm -rf -- "$tmp_dir"
    [[ -z "$stage_dir" ]] || rm -rf -- "$stage_dir"
}

# ---------------------------------------------------------------------------
# Main
# ---------------------------------------------------------------------------

main() {
    printf 'Minecraft FishingBot Manager for Discord %s installer\n\n' "$MANAGER_VERSION"
    check_system
    choose_directory
    check_java
    check_screen
    choose_fishingbot_version

    tmp_dir=$(mktemp -d)
    stage_dir=""
    trap cleanup EXIT

    download_files
    configure_manager
    check_destinations
    fix_ownership
    install_files
    install_service
    printf '\nDeployment complete. Edit %s before starting or restarting the manager or rebooting.\n' \
        "$directory/$MANAGER_CONFIG_NAME"
}

main "$@"

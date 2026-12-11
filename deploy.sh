#!/usr/bin/env bash
# Installs this manager release and a chosen FishingBot version on Linux.
set -euo pipefail

# ---------------------------------------------------------------------------
# Settings
# ---------------------------------------------------------------------------

# The release workflow checks this against Cargo.toml and the release tag.
MANAGER_VERSION="0.1.0-preview.2"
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

run_privileged() {
    if (( EUID == 0 )); then
        "$@"
    elif command -v sudo >/dev/null; then
        sudo "$@"
    else
        warn "sudo is required to run: $1"
        return 1
    fi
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
    local input name component path=""
    local -a components
    local existing=false
    printf 'Installation directory: '
    IFS= read -r input || fail "Could not read the installation directory."
    [[ -n "$input" ]] || fail "The installation directory cannot be empty."
    valid_path "$input" ||
        fail "Invalid installation path: $input. Use only ASCII letters, digits, '.', '_', '-' and '/'."

    directory=$(absolute_path "$input")
    valid_path "$directory" ||
        fail "Invalid installation path: $directory. Use only ASCII letters, digits, '.', '_', '-' and '/'."
    [[ "$directory" != / ]] || fail "Choose a dedicated installation directory, not /."
    printf 'Deploy path: %s\n\n' "$directory"

    IFS=/ read -r -a components <<< "${directory#/}"
    for component in "${components[@]}"; do
        path+="/$component"
        [[ -d "$path" ]] || break
        [[ -x "$path" ]] || fail "Cannot inspect $directory; check access to $path or run this script with sudo."
    done
    check_destinations
    for name in "$MANAGER_NAME" "$FISHINGBOT_JAR_NAME" "$MANAGER_CONFIG_NAME"; do
        if [[ -f "$directory/$name" ]]; then
            printf 'Will replace: %s\n' "$name"
            existing=true
        fi
    done
    if [[ -f "$directory/$FISHINGBOT_CONFIG_NAME" ]]; then
        printf 'Will remove: %s (regenerated when the manager starts)\n' "$FISHINGBOT_CONFIG_NAME"
        existing=true
    fi
    [[ "$existing" == true ]] || printf 'No existing managed files will be replaced or removed.\n'
    printf 'Ownership and permissions of the directory and all its contents will be adjusted for %s; symlink targets are not changed.\n' "$owner"
    printf 'Stop the manager and FishingBot sessions and back up your settings before continuing.\n'
    confirm 'Continue with installation?' || exit 0

    if ! mkdir -p -- "$directory"; then
        (( EUID != 0 )) || fail "Could not create installation directory: $directory"
        printf 'Could not create the installation directory; retrying with elevated permissions.\n' >&2
        run_privileged mkdir -p -- "$directory" ||
            fail "Could not create installation directory: $directory"
    fi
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
        if version_at_least "$version" "$MIN_JAVA_VERSION"; then
            return 0
        fi
        warn "Java $version is below $MIN_JAVA_VERSION; $hint."
    else
        warn "Could not determine the Java version; $hint."
    fi
    return 1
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
        if version_at_least "$version" "$MIN_SCREEN_VERSION"; then
            return 0
        fi
        warn "GNU screen $version is below $MIN_SCREEN_VERSION; $hint."
    else
        warn "Could not determine the GNU screen version; $hint."
    fi
    return 1
}

install_runtime_dependencies() {
    local java_needed=false screen_needed=false package_manager
    local -a packages=()
    printf 'Checking Java and GNU screen requirements...\n'
    check_java || java_needed=true
    check_screen || screen_needed=true

    if [[ "$java_needed" == true ]] && confirm 'Install or upgrade Java using the system package manager?'; then
        packages+=(java)
    fi
    if [[ "$screen_needed" == true ]] && confirm 'Install or upgrade GNU screen using the system package manager?'; then
        packages+=(screen)
    fi
    ((${#packages[@]})) || return 0

    if command -v apt-get >/dev/null; then
        package_manager=apt-get
    elif command -v dnf >/dev/null; then
        package_manager=dnf
    else
        warn "Neither apt-get nor dnf is available; install the selected dependencies manually."
        return 0
    fi
    if [[ "$package_manager" == apt-get ]]; then
        run_privileged apt-get update || warn "apt-get update failed; trying the existing package index."
    fi

    local dependency package
    for dependency in "${packages[@]}"; do
        case "$package_manager:$dependency" in
            apt-get:java) package="openjdk-${MIN_JAVA_VERSION}-jre-headless" ;;
            dnf:java) package="java-${MIN_JAVA_VERSION}-openjdk-headless" ;;
            *:screen) package=screen ;;
        esac
        printf 'Installing %s with %s...\n' "$package" "$package_manager"
        run_privileged "$package_manager" install -y "$package" ||
            warn "Installation of $package failed; install it manually."
    done
    hash -r
    local check label
    for dependency in "${packages[@]}"; do
        if [[ "$dependency" == java ]]; then
            check=check_java
            label=Java
        else
            check=check_screen
            label="GNU screen"
        fi
        "$check" || warn "$label still does not meet the minimum requirement after installation."
    done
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

    printf '\nDownloading manager %s (%s)...\n' "$MANAGER_VERSION" "$arch"
    curl -fsSL "$release/$MANAGER_NAME-$MANAGER_VERSION-linux-$arch-musl" -o "$tmp_dir/manager"
    curl -fsSL "$template" -o "$tmp_dir/manager.toml"
    printf 'Downloading FishingBot v%s...\n' "$fishingbot_version"
    curl -fsSL "$jar" -o "$tmp_dir/FishingBot.jar" ||
        fail "Could not download FishingBot-$fishingbot_version.jar from release v$fishingbot_version. Check the version and release asset name before retrying."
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

# Gives the owner access without following symlinks.
repair_permissions() {
    "$@" chown -R -h -P "$owner_uid:$owner_gid" -- "$directory" || return
    "$@" chmod -R u+rwX,go-w -- "$directory" || return
}

prepare_directory_permissions() {
    "$@" chown --no-dereference "$owner_uid:$owner_gid" -- "$directory" || return
    "$@" chmod u+rwx,go-w -- "$directory" || return
}

fix_ownership() {
    local operation=$1
    "$operation" && return
    (( EUID != 0 )) || return 1
    printf 'Permission repair failed as the current user; retrying with sudo.\n' >&2
    "$operation" run_privileged || return 1
}

report_install_failure() {
    printf 'Error: %s failed; installation may be incomplete.\n' "$1" >&2
    if ((${#install_changes[@]})); then
        printf 'Completed changes:\n' >&2
        printf '  %s\n' "${install_changes[@]}" >&2
    else
        printf 'No managed files were successfully replaced or removed.\n' >&2
    fi
    printf 'The failed operation may also have changed its target; inspect the installation before retrying.\n' >&2
    exit 1
}

# Stages the files beside their destinations, then moves them into place.
install_files() {
    local install_as=(install -o "$owner_uid" -g "$owner_gid")
    stage_dir=$(mktemp -d -- "$directory/.manager-deploy.XXXXXXXX") ||
        report_install_failure "Creating the staging directory"
    "${install_as[@]}" -m 755 "$tmp_dir/manager" "$stage_dir/manager" ||
        report_install_failure "Staging $MANAGER_NAME"
    "${install_as[@]}" -m 600 "$tmp_dir/manager.toml" "$stage_dir/manager.toml" ||
        report_install_failure "Staging $MANAGER_CONFIG_NAME"
    "${install_as[@]}" -m 755 "$tmp_dir/FishingBot.jar" "$stage_dir/FishingBot.jar" ||
        report_install_failure "Staging $FISHINGBOT_JAR_NAME"

    mv -fT -- "$stage_dir/manager" "$directory/$MANAGER_NAME" ||
        report_install_failure "Replacing $MANAGER_NAME"
    install_changes+=("Replaced $MANAGER_NAME")
    mv -fT -- "$stage_dir/manager.toml" "$directory/$MANAGER_CONFIG_NAME" ||
        report_install_failure "Replacing $MANAGER_CONFIG_NAME"
    install_changes+=("Replaced $MANAGER_CONFIG_NAME")
    printf 'Manager %s installed in %s.\n' "$MANAGER_VERSION" "$directory"
    mv -fT -- "$stage_dir/FishingBot.jar" "$directory/$FISHINGBOT_JAR_NAME" ||
        report_install_failure "Replacing $FISHINGBOT_JAR_NAME"
    install_changes+=("Replaced $FISHINGBOT_JAR_NAME")
    printf 'FishingBot v%s installed in %s.\n' "$fishingbot_version" "$directory"
    rm -f -- "$directory/$FISHINGBOT_CONFIG_NAME" ||
        report_install_failure "Removing $FISHINGBOT_CONFIG_NAME"
    install_changes+=("Removed $FISHINGBOT_CONFIG_NAME if present")
}

# Creates or replaces the systemd unit and optionally enables it, without starting it.
install_service() {
    local service_file="/etc/systemd/system/$SERVICE_NAME"
    local replacing=false
    local state
    if command -v systemctl >/dev/null; then
        state=$(LC_ALL=C systemctl is-enabled "$SERVICE_NAME" 2>&1) || :
        case "$state" in
            enabled | enabled-runtime)
                printf 'This service is already enabled; declining replacement or enablement will not disable it.\n'
                ;;
            disabled | masked | masked-runtime | not-found) ;;
            *) warn "Could not determine whether the service is enabled: ${state:-no response from systemctl}" ;;
        esac
    else
        warn "Could not determine whether the service is enabled: systemctl is unavailable."
    fi
    if [[ -e "$service_file" || -L "$service_file" ]]; then
        replacing=true
        confirm "Replace the existing systemd service $SERVICE_NAME?" || return 0
    else
        confirm "Create the systemd service $SERVICE_NAME?" || return 0
    fi
    command -v systemctl >/dev/null || fail "systemctl is required to create a service."

    cat > "$tmp_dir/service" <<EOF
[Unit]
Description=Minecraft FishingBot Manager for Discord
After=network-online.target
Wants=network-online.target

[Service]
Type=simple
User=$owner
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
    run_privileged install -m 644 "$tmp_dir/service" "$service_file" ||
        fail "Could not install systemd service: $service_file"
    run_privileged systemctl daemon-reload || fail "Could not reload systemd."

    if [[ "$replacing" == true ]]; then
        printf 'Service replaced: %s.\n' "$service_file"
    else
        printf 'Service created: %s.\n' "$service_file"
    fi
    if confirm 'Enable this service at boot?'; then
        run_privileged systemctl enable "$SERVICE_NAME" || fail "Could not enable systemd service: $SERVICE_NAME"
        printf 'Service enabled at boot.\n'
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
    local -a install_changes=()
    printf 'Minecraft FishingBot Manager for Discord %s installer\n\n' "$MANAGER_VERSION"
    check_system
    install_runtime_dependencies
    choose_directory
    choose_fishingbot_version

    tmp_dir=$(mktemp -d)
    stage_dir=""
    trap cleanup EXIT

    download_files
    configure_manager
    check_destinations
    fix_ownership prepare_directory_permissions || fail "Could not repair installation permissions."
    [[ -w "$directory" && -x "$directory" ]] ||
        fail "Cannot access or write to the installation directory; check its parent directory permissions: $directory"
    printf 'Installing files and updating ownership and permissions...\n'
    install_files
    fix_ownership repair_permissions || report_install_failure "Repairing installation permissions"
    printf '\n'
    install_service
    printf '\nDeployment complete. Edit %s before starting the manager or rebooting.\n' \
        "$directory/$MANAGER_CONFIG_NAME"
}

main "$@"

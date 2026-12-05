#![cfg(target_os = "linux")]

mod common;

use std::fs;
use std::io::{ErrorKind, Write};
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const MANAGER_NAME: &str = "minecraft-fishingbot-manager-for-discord";
const DEPLOY_SCRIPT: &str = include_str!("../deploy.sh");
const RELEASE_WORKFLOW: &str = include_str!("../.github/workflows/ci.yml");
const TUTORIAL: &str = include_str!("../docs/tutorial.md");

const MOCK_CURL: &str = r#"#!/usr/bin/env bash
set -euo pipefail
url=""
output=""
while (($#)); do
    case "$1" in
        -o) output=$2; shift 2 ;;
        https://*) url=$1; shift ;;
        *) shift ;;
    esac
done
[[ -n "$url" ]]
printf '%s\n' "$url" >> "$TEST_REQUESTS"

if [[ "$url" == https://raw.githubusercontent.com/* ]]; then
    if [[ "${TEST_FAIL_DOWNLOAD:-}" == template ]]; then
        printf 'simulated download failure\n' >&2
        exit 22
    fi
    cp -- "$TEST_TEMPLATE" "$output"
elif [[ "$url" == https://github.com/MrKinau/FishingBot/releases/download/*.jar ]]; then
    if [[ "${TEST_FAIL_DOWNLOAD:-}" == jar ]]; then
        printf 'simulated missing release asset\n' >&2
        exit 22
    fi
    printf 'new jar' > "$output"
elif [[ "$url" == https://github.com/voiiku/minecraft-fishingbot-manager-for-discord/releases/download/* ]]; then
    printf '#!/bin/sh\nexit 0\n' > "$output"
else
    printf 'unexpected download URL: %s\n' "$url" >&2
    exit 1
fi
"#;

const MOCK_SUDO: &str = r#"#!/usr/bin/env bash
set -euo pipefail
printf '%s\n' "$*" >> "$TEST_SUDO_LOG"
case "${1:-}" in
    install) cp -- "$4" "$TEST_UNIT_CAPTURE"; rm -f -- "$5"; cp -- "$4" "$5" ;;
    systemctl)
        if [[ "${TEST_FAIL_SYSTEMCTL:-}" == "$2" ]]; then
            printf 'simulated systemctl failure\n' >&2
            exit 1
        fi
        [[ "$#" == 2 && "$2" == daemon-reload ]] ||
            [[ "$#" == 3 && "$2" == enable && "$3" == minecraft-fishingbot-manager-for-discord.service ]]
        ;;
    chown) shift; TEST_ELEVATED=1 exec chown "$@" ;;
    chmod) shift; TEST_ELEVATED=1 exec chmod "$@" ;;
    mkdir) shift; TEST_ELEVATED=1 exec mkdir "$@" ;;
    apt-get | dnf) exec "$@" ;;
    *) printf 'unexpected sudo command\n' >&2; exit 1 ;;
esac
"#;

const MOCK_SYSTEMCTL: &str = r#"#!/usr/bin/env bash
[[ "$#" == 2 && "$1" == is-enabled && "$2" == minecraft-fishingbot-manager-for-discord.service ]] || exit 1
case "${TEST_SERVICE_STATE:-disabled}" in
    enabled | enabled-runtime) printf '%s\n' "$TEST_SERVICE_STATE"; exit 0 ;;
    error) printf 'simulated systemctl failure\n' >&2; exit 1 ;;
    *) printf '%s\n' "${TEST_SERVICE_STATE:-disabled}"; exit 1 ;;
esac
"#;

const MOCK_PACKAGE_MANAGER: &str = r#"#!/usr/bin/env bash
set -euo pipefail
printf '%s %s\n' "${0##*/}" "$*" >> "$TEST_PACKAGE_LOG"
if [[ "${TEST_PACKAGE_FAILURE:-}" == "${1:-}" ]]; then
    printf 'simulated package failure\n' >&2
    exit 1
fi
if [[ "${1:-}" == install && "${TEST_PACKAGE_INSTALLS:-}" == 1 ]]; then
    case "$3" in
        openjdk-*-jre-headless | java-*-openjdk-headless)
            printf '#!/bin/bash\nprintf '\''openjdk version "25.0.1"\\n'\'' >&2\n' > "$TEST_BIN/java"
            chmod +x "$TEST_BIN/java" ;;
        screen)
            printf '#!/bin/bash\nprintf '\''Screen version 5.0.0 (GNU)\\n'\''\n' > "$TEST_BIN/screen"
            chmod +x "$TEST_BIN/screen" ;;
    esac
fi
"#;

const MOCK_FAILING_CHOWN: &str = r#"#!/usr/bin/env bash
if [[ "${TEST_ELEVATED:-}" == 1 && "${TEST_FAIL_REPAIR:-}" != 1 ]]; then
    exit 0
fi
printf 'simulated ownership failure\n' >&2
exit 1
"#;

const MOCK_MKDIR: &str = r#"#!/usr/bin/env bash
if [[ "${TEST_ELEVATED:-}" != 1 || "${TEST_FAIL_MKDIR:-}" == 1 ]]; then
    printf 'simulated directory creation failure\n' >&2
    exit 1
fi
exec "$TEST_REAL_MKDIR" "$@"
"#;

const MOCK_FILE_OPERATION: &str = r#"#!/usr/bin/env bash
if [[ "${*: -1}" == "${TEST_FAIL_TARGET:-}" ]]; then
    printf 'simulated file operation failure\n' >&2
    exit 1
fi
exec "$TEST_REAL_OPERATION" "$@"
"#;

const MOCK_RECURSIVE_CHOWN_FAILURE: &str = r#"#!/usr/bin/env bash
if [[ "${1:-}" == -R ]]; then
    printf 'simulated recursive ownership failure\n' >&2
    exit 1
fi
exec "$TEST_REAL_CHOWN" "$@"
"#;

const MOCK_UNAME: &str = r#"#!/usr/bin/env bash
case "$*" in
    -s) printf 'Linux\n' ;;
    -m) printf '%s\n' "${TEST_MACHINE:-x86_64}" ;;
    *) exit 1 ;;
esac
"#;

const MOCK_ROOT_ID: &str = r#"#!/usr/bin/env bash
case "$*" in
    -u) printf '0\n' ;;
    -un) printf 'root\n' ;;
    *) exec /usr/bin/id "$@" ;;
esac
"#;

struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        Self(common::temp_dir(name))
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.0) {
            eprintln!("Could not remove {}: {error}", self.0.display());
        }
    }
}

fn write_executable(path: &Path, contents: &str) {
    fs::write(path, contents).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

fn id(option: &str, user: Option<&str>) -> String {
    let mut command = Command::new("id");
    command.arg(option);
    if let Some(user) = user {
        command.args(["--", user]);
    }
    let output = command.output().unwrap();
    assert_success(&output);
    String::from_utf8(output.stdout).unwrap().trim().to_string()
}

fn assert_success(output: &Output) {
    assert!(
        output.status.success(),
        "status: {}\nstdout:\n{}\nstderr:\n{}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

struct Deployment {
    root: TempDir,
    bin: PathBuf,
    directory: PathBuf,
    systemd_dir: PathBuf,
    script: PathBuf,
    owner: String,
    uid: u32,
    gid: u32,
}

impl Deployment {
    fn new() -> Self {
        let root = TempDir::new("deploy");
        let bin = root.0.join("bin");
        let directory = root.0.join("install-dir_1.0");
        let systemd_dir = root.0.join("systemd");
        for path in [&bin, &directory, &systemd_dir, &root.0.join("tmp")] {
            fs::create_dir(path).unwrap();
        }
        for tool in [
            "bash", "id", "mkdir", "mktemp", "rm", "rmdir", "chown", "chmod", "install", "mv",
            "cat", "cp",
        ] {
            let source = std::env::split_paths(&std::env::var_os("PATH").unwrap())
                .map(|path| path.join(tool))
                .find(|path| path.is_file())
                .unwrap_or_else(|| panic!("Missing test prerequisite: {tool}"));
            symlink(source, bin.join(tool)).unwrap();
        }
        write_executable(&bin.join("uname"), MOCK_UNAME);
        write_executable(&bin.join("curl"), MOCK_CURL);
        write_executable(&bin.join("sudo"), MOCK_SUDO);
        write_executable(&bin.join("systemctl"), MOCK_SYSTEMCTL);
        write_executable(
            &bin.join("java"),
            "#!/bin/bash\n[[ \"$*\" == -version ]] || exit 1\nprintf 'openjdk version \"25.0.1\"\\n' >&2\n",
        );
        write_executable(
            &bin.join("screen"),
            "#!/bin/bash\n[[ \"$*\" == --version ]] || exit 1\nprintf 'Screen version 5.0.0 (GNU)\\n'\n",
        );

        let script = root.0.join("deploy.sh");
        fs::write(
            &script,
            DEPLOY_SCRIPT.replace(
                "/etc/systemd/system/$SERVICE_NAME",
                "${TEST_SYSTEMD_DIR:?}/$SERVICE_NAME",
            ),
        )
        .unwrap();
        let owner = if id("-u", None) == "0" {
            "nobody".to_string()
        } else {
            id("-un", None)
        };
        let uid = id("-u", Some(&owner)).parse().unwrap();
        let gid = id("-g", Some(&owner)).parse().unwrap();
        Self {
            root,
            bin,
            directory,
            systemd_dir,
            script,
            owner,
            uid,
            gid,
        }
    }

    fn run(&self, selection: &str, service: &str, confirm: &str, env: &[(&str, &str)]) -> Output {
        self.run_input(
            &format!(
                "{}\n{confirm}\n{selection}\n{service}\n\n",
                self.directory.display()
            ),
            env,
        )
    }

    fn run_input(&self, input: &str, env: &[(&str, &str)]) -> Output {
        let mut command = Command::new("bash");
        command
            .arg(&self.script)
            .env("PATH", &self.bin)
            .env("TMPDIR", self.root.0.join("tmp"))
            .env("SUDO_USER", &self.owner)
            .env("TEST_SYSTEMD_DIR", &self.systemd_dir)
            .env("TEST_REQUESTS", self.root.0.join("requests"))
            .env("TEST_SUDO_LOG", self.root.0.join("sudo.log"))
            .env("TEST_UNIT_CAPTURE", self.root.0.join("service"))
            .env("TEST_BIN", &self.bin)
            .env("TEST_PACKAGE_LOG", self.root.0.join("packages.log"))
            .env(
                "TEST_TEMPLATE",
                Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("src/runtime/config/manager.example.toml"),
            )
            .env_remove("TEST_FAIL_DOWNLOAD")
            .env_remove("TEST_FAIL_REPAIR")
            .env_remove("TEST_ELEVATED")
            .env_remove("TEST_MACHINE")
            .env_remove("TEST_FAIL_SYSTEMCTL")
            .env_remove("TEST_SERVICE_STATE")
            .env_remove("TEST_PACKAGE_FAILURE")
            .env_remove("TEST_PACKAGE_INSTALLS")
            .env_remove("TEST_FAIL_MKDIR")
            .env_remove("TEST_FAIL_TARGET")
            .envs(env.iter().copied())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = command.spawn().unwrap();
        if let Err(error) = child.stdin.take().unwrap().write_all(input.as_bytes()) {
            assert_eq!(error.kind(), ErrorKind::BrokenPipe, "{error}");
        }
        child.wait_with_output().unwrap()
    }

    fn existing_files(&self) {
        for name in [
            MANAGER_NAME,
            "manager.toml",
            "FishingBot.jar",
            "fishingbot.json",
        ] {
            fs::write(self.directory.join(name), "old").unwrap();
        }
    }
}

fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

fn default_fishingbot_version() -> &'static str {
    DEPLOY_SCRIPT
        .lines()
        .find_map(|line| {
            line.strip_prefix("RECOMMENDED_FISHINGBOT_VERSION=\"")
                .and_then(|value| value.strip_suffix('"'))
        })
        .filter(|value| !value.is_empty())
        .unwrap()
}

#[test]
fn installs_selected_versions_and_replaces_managed_files() {
    let deployment = Deployment::new();
    let legacy_config = deployment
        .directory
        .join(format!("{MANAGER_NAME}.conf.toml"));
    fs::write(&legacy_config, "old config").unwrap();
    let default_version = default_fishingbot_version();
    for (selection, expected_version) in [
        (
            "",
            default_version.strip_prefix('v').unwrap_or(default_version),
        ),
        ("2.0", "2.0"),
        ("v2.0", "2.0"),
        ("v2.0-preview.1", "2.0-preview.1"),
    ] {
        deployment.existing_files();
        fs::write(deployment.root.0.join("requests"), "").unwrap();
        let output = deployment.run(selection, "n", "y", &[]);
        assert_success(&output);
        assert!(!String::from_utf8_lossy(&output.stderr).contains("Warning:"));
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(stdout.contains(&format!("Deploy path: {}", deployment.directory.display())));
        assert!(stdout.contains("Will remove: fishingbot.json"));
        assert!(
            stdout.find("Checking Java and GNU screen").unwrap()
                < stdout.find("Installation directory:").unwrap()
        );
        let manager_download = stdout.find("Downloading manager ").unwrap();
        let bot_download = stdout.find("Downloading FishingBot ").unwrap();
        let manager_install = stdout
            .find(&format!(
                "Manager {} installed in",
                env!("CARGO_PKG_VERSION")
            ))
            .unwrap();
        let bot_install = stdout
            .find(&format!("FishingBot v{expected_version} installed in"))
            .unwrap();
        assert!(
            manager_download < bot_download
                && bot_download < manager_install
                && manager_install < bot_install
        );
        let requests = fs::read_to_string(deployment.root.0.join("requests")).unwrap();
        assert!(
            requests.lines().any(|url| url == format!(
                "https://github.com/MrKinau/FishingBot/releases/download/v{expected_version}/FishingBot-{expected_version}.jar"
            )),
            "{requests}"
        );
        assert!(
            requests.contains(&format!(
                "/releases/download/v{0}/{MANAGER_NAME}-{0}-linux-x86_64-musl",
                env!("CARGO_PKG_VERSION")
            )),
            "{requests}"
        );
        assert_eq!(
            fs::read(deployment.directory.join("FishingBot.jar")).unwrap(),
            b"new jar"
        );
        assert!(!deployment.directory.join("fishingbot.json").exists());
        let config: toml::Value =
            toml::from_str(&fs::read_to_string(deployment.directory.join("manager.toml")).unwrap())
                .unwrap();
        assert_eq!(
            config["paths"]["base_dir"].as_str(),
            deployment.directory.to_str()
        );
        assert_eq!(config["paths"]["jar"].as_str(), Some("FishingBot.jar"));
        assert_eq!(fs::read_to_string(&legacy_config).unwrap(), "old config");
        for (name, expected_mode) in [
            (MANAGER_NAME, 0o755),
            ("manager.toml", 0o600),
            ("FishingBot.jar", 0o755),
        ] {
            let path = deployment.directory.join(name);
            let metadata = fs::metadata(&path).unwrap();
            assert_eq!(mode(&path), expected_mode);
            assert_eq!(
                (metadata.uid(), metadata.gid()),
                (deployment.uid, deployment.gid)
            );
        }
        assert!(fs::read_dir(&deployment.directory).unwrap().all(|entry| {
            !entry
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(".manager-deploy.")
        }));
    }
}

#[test]
fn replacement_prompt_only_lists_existing_managed_files() {
    let deployment = Deployment::new();
    for (files, expected) in [
        (vec![], vec![]),
        (
            vec!["manager.toml", "fishingbot.json"],
            vec!["Will replace: manager.toml", "Will remove: fishingbot.json"],
        ),
    ] {
        for name in &files {
            fs::write(deployment.directory.join(name), "old").unwrap();
        }
        let output = deployment.run("", "n", "n", &[]);
        assert_success(&output);
        let stdout = String::from_utf8_lossy(&output.stdout);
        let changes: Vec<_> = stdout
            .lines()
            .filter(|line| line.starts_with("Will replace:") || line.starts_with("Will remove:"))
            .collect();
        assert_eq!(changes.len(), expected.len(), "{stdout}");
        for (line, prefix) in changes.iter().zip(expected) {
            assert!(line.starts_with(prefix), "{stdout}");
        }
        assert_eq!(
            stdout.contains("No existing managed files will be replaced or removed."),
            files.is_empty()
        );
        assert!(!deployment.root.0.join("requests").exists());
    }
}

#[test]
fn inaccessible_directory_is_not_mistaken_for_an_empty_installation() {
    let deployment = Deployment::new();
    deployment.existing_files();
    fs::set_permissions(&deployment.directory, fs::Permissions::from_mode(0o000)).unwrap();
    let output = deployment.run("", "n", "y", &[]);
    fs::set_permissions(&deployment.directory, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("Cannot inspect"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        !String::from_utf8_lossy(&output.stdout)
            .contains("No existing managed files will be replaced or removed.")
    );
    assert!(!deployment.root.0.join("requests").exists());
}

#[test]
fn downloads_the_manager_for_the_detected_architecture() {
    let deployment = Deployment::new();
    for (machine, arch) in [
        ("x86_64", "x86_64"),
        ("amd64", "x86_64"),
        ("aarch64", "aarch64"),
        ("arm64", "aarch64"),
    ] {
        fs::write(deployment.root.0.join("requests"), "").unwrap();
        let output = deployment.run("", "n", "y", &[("TEST_MACHINE", machine)]);
        assert_success(&output);
        let requests = fs::read_to_string(deployment.root.0.join("requests")).unwrap();
        assert!(
            requests.contains(&format!(
                "/releases/download/v{0}/{MANAGER_NAME}-{0}-linux-{arch}-musl",
                env!("CARGO_PKG_VERSION")
            )),
            "{machine}: {requests}"
        );
    }

    deployment.existing_files();
    fs::write(deployment.root.0.join("requests"), "").unwrap();
    let output = deployment.run("", "n", "y", &[("TEST_MACHINE", "armv7l")]);
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("Unsupported CPU architecture: armv7l")
    );
    assert_eq!(
        fs::read_to_string(deployment.root.0.join("requests")).unwrap(),
        ""
    );
    assert_eq!(
        fs::read_to_string(deployment.directory.join(MANAGER_NAME)).unwrap(),
        "old"
    );
}

#[test]
fn download_failures_preserve_existing_files() {
    for (failure, message) in [
        ("template", "simulated download failure"),
        ("jar", "Check the version and release asset name"),
    ] {
        let deployment = Deployment::new();
        deployment.existing_files();
        let output = deployment.run("", "n", "y", &[("TEST_FAIL_DOWNLOAD", failure)]);
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains(message));
        assert!(!String::from_utf8_lossy(&output.stdout).contains("installed in"));
        for name in [
            MANAGER_NAME,
            "manager.toml",
            "FishingBot.jar",
            "fishingbot.json",
        ] {
            assert_eq!(
                fs::read_to_string(deployment.directory.join(name)).unwrap(),
                "old"
            );
        }
    }
}

#[test]
fn directory_creation_retries_with_sudo_and_reports_failure() {
    for fail in [false, true] {
        let deployment = Deployment::new();
        fs::remove_dir(&deployment.directory).unwrap();
        let mkdir = deployment.bin.join("mkdir");
        let real_mkdir = fs::canonicalize(&mkdir).unwrap();
        fs::remove_file(&mkdir).unwrap();
        write_executable(&mkdir, MOCK_MKDIR);
        let output = deployment.run(
            "",
            "n",
            "y",
            &[
                ("TEST_REAL_MKDIR", real_mkdir.to_str().unwrap()),
                ("TEST_FAIL_MKDIR", if fail { "1" } else { "0" }),
            ],
        );
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("retrying with elevated permissions"),
            "{stderr}"
        );
        let log = fs::read_to_string(deployment.root.0.join("sudo.log")).unwrap();
        assert!(log.contains(&format!("mkdir -p -- {}", deployment.directory.display())));
        if fail {
            assert!(!output.status.success());
            assert!(
                stderr.contains("Could not create installation directory"),
                "{stderr}"
            );
            assert!(!deployment.root.0.join("requests").exists());
        } else {
            assert_success(&output);
            assert!(deployment.directory.join(MANAGER_NAME).is_file());
        }

        let deployment = Deployment::new();
        fs::remove_dir(&deployment.directory).unwrap();
        fs::remove_file(deployment.bin.join("mkdir")).unwrap();
        write_executable(&deployment.bin.join("mkdir"), MOCK_MKDIR);
        fs::remove_file(deployment.bin.join("sudo")).unwrap();
        let output = deployment.run("", "n", "y", &[]);
        assert!(!output.status.success());
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("sudo is required to run: mkdir"),
            "{stderr}"
        );
        assert!(
            stderr.contains("Could not create installation directory"),
            "{stderr}"
        );
        assert!(!deployment.root.0.join("requests").exists());
    }
}

#[test]
fn installation_failures_report_completed_changes() {
    for (tool, target, completed) in [
        ("mv", MANAGER_NAME, vec![]),
        ("mv", "manager.toml", vec![MANAGER_NAME]),
        ("mv", "FishingBot.jar", vec![MANAGER_NAME, "manager.toml"]),
        (
            "rm",
            "fishingbot.json",
            vec![MANAGER_NAME, "manager.toml", "FishingBot.jar"],
        ),
    ] {
        let deployment = Deployment::new();
        deployment.existing_files();
        let executable = deployment.bin.join(tool);
        let real = fs::canonicalize(&executable).unwrap();
        fs::remove_file(&executable).unwrap();
        write_executable(&executable, MOCK_FILE_OPERATION);
        let destination = deployment.directory.join(target);
        let output = deployment.run(
            "",
            "n",
            "y",
            &[
                ("TEST_REAL_OPERATION", real.to_str().unwrap()),
                ("TEST_FAIL_TARGET", destination.to_str().unwrap()),
            ],
        );
        assert!(!output.status.success());
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(error.contains("installation may be incomplete"), "{error}");
        assert!(
            error.contains(&format!(
                "{} {target}",
                if tool == "rm" {
                    "Removing"
                } else {
                    "Replacing"
                }
            )),
            "{error}"
        );
        assert!(
            error.contains("failed operation may also have changed its target"),
            "{error}"
        );
        if completed.is_empty() {
            assert!(
                error.contains("No managed files were successfully replaced or removed"),
                "{error}"
            );
        }
        for name in [MANAGER_NAME, "manager.toml", "FishingBot.jar"] {
            assert_eq!(
                error.contains(&format!("  Replaced {name}\n")),
                completed.contains(&name),
                "{error}"
            );
            assert_eq!(
                fs::read_to_string(deployment.directory.join(name)).unwrap() == "old",
                !completed.contains(&name)
            );
        }
        assert_eq!(
            fs::read_to_string(deployment.directory.join("fishingbot.json")).unwrap(),
            "old"
        );
    }
}

#[test]
fn permission_failure_after_replacement_reports_all_completed_changes() {
    let deployment = Deployment::new();
    deployment.existing_files();
    let chown = deployment.bin.join("chown");
    let real_chown = fs::canonicalize(&chown).unwrap();
    fs::remove_file(&chown).unwrap();
    write_executable(&chown, MOCK_RECURSIVE_CHOWN_FAILURE);
    let output = deployment.run(
        "",
        "n",
        "y",
        &[("TEST_REAL_CHOWN", real_chown.to_str().unwrap())],
    );
    assert!(!output.status.success());
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(
        error.contains("Repairing installation permissions failed"),
        "{error}"
    );
    for name in [MANAGER_NAME, "manager.toml", "FishingBot.jar"] {
        assert!(error.contains(&format!("  Replaced {name}\n")), "{error}");
    }
    assert!(
        error.contains("Removed fishingbot.json if present"),
        "{error}"
    );
    assert!(!deployment.directory.join("fishingbot.json").exists());
}

#[test]
fn runtime_version_checks_warn_below_the_minimum_and_allow_deployment() {
    for (tool, version_output, warning) in [
        ("java", "openjdk version \"24.0.2\"", true),
        ("java", "java version \"9.0.4\"", true),
        ("java", "java version \"1.8.0_452\"", true),
        ("java", "openjdk 25 2025-09-16", false),
        ("java", "java version \"26.0.1\"", false),
        ("screen", "Screen version 4.9.1 (GNU)", true),
        ("screen", "Screen version 5.0.0 (GNU)", false),
        ("screen", "Screen version 5.0.1 (GNU)", false),
        ("screen", "Screen version 5.10.0 (GNU)", false),
        ("screen", "Screen version 10.0.0 (GNU)", false),
    ] {
        let deployment = Deployment::new();
        write_executable(
            &deployment.bin.join(tool),
            &format!("#!/bin/bash\nprintf '%s\\n' '{version_output}' >&2\n"),
        );
        let output = if warning {
            deployment.run_input(
                &format!("n\n{}\ny\n\nn\n", deployment.directory.display()),
                &[],
            )
        } else {
            deployment.run("", "n", "y", &[])
        };
        assert_success(&output);
        let error = String::from_utf8_lossy(&output.stderr);
        assert_eq!(
            error.contains("Warning:"),
            warning,
            "{version_output}: {error}"
        );
        if warning {
            assert!(error.contains("is below"), "{error}");
        }
        assert!(deployment.directory.join(MANAGER_NAME).is_file());
        assert!(!deployment.root.0.join("sudo.log").exists());
    }
}

#[test]
fn missing_failed_or_unrecognized_runtime_commands_only_warn() {
    for tool in ["java", "screen"] {
        for (script, message) in [
            (None, "is missing"),
            (Some("#!/bin/bash\nexit 1\n"), "failed"),
            (
                Some("#!/bin/bash\nprintf 'unrecognized version output\\n'\n"),
                "Could not determine",
            ),
        ] {
            let deployment = Deployment::new();
            if let Some(script) = script {
                write_executable(&deployment.bin.join(tool), script);
            } else {
                fs::remove_file(deployment.bin.join(tool)).unwrap();
            }
            let output = deployment.run_input(
                &format!("n\n{}\ny\n\nn\n", deployment.directory.display()),
                &[],
            );
            assert_success(&output);
            let error = String::from_utf8_lossy(&output.stderr);
            assert!(
                error.contains("Warning:") && error.contains(message),
                "{error}"
            );
            assert!(error.contains(if tool == "java" { "25" } else { "5.0.0" }));
            assert!(deployment.directory.join(MANAGER_NAME).is_file());
            assert!(!deployment.root.0.join("sudo.log").exists());
        }
    }
}

#[test]
fn installs_selected_dependencies_and_rechecks_versions() {
    for (manager, java_package) in [
        ("apt-get", "openjdk-25-jre-headless"),
        ("dnf", "java-25-openjdk-headless"),
    ] {
        let deployment = Deployment::new();
        fs::remove_file(deployment.bin.join("java")).unwrap();
        fs::remove_file(deployment.bin.join("screen")).unwrap();
        write_executable(&deployment.bin.join(manager), MOCK_PACKAGE_MANAGER);
        let output = deployment.run_input(
            &format!("\n\n{}\ny\n\nn\n", deployment.directory.display()),
            &[("TEST_PACKAGE_INSTALLS", "1")],
        );
        assert_success(&output);
        let log = fs::read_to_string(deployment.root.0.join("packages.log")).unwrap();
        let expected = if manager == "apt-get" {
            format!(
                "apt-get update\napt-get install -y {java_package}\napt-get install -y screen\n"
            )
        } else {
            format!("dnf install -y {java_package}\ndnf install -y screen\n")
        };
        assert_eq!(log, expected);
        assert!(!String::from_utf8_lossy(&output.stderr).contains("still does not meet"));
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(
            stdout.find("Install or upgrade Java").unwrap()
                < stdout.find("Installation directory:").unwrap()
        );
        assert!(deployment.directory.join(MANAGER_NAME).is_file());
    }
}

#[test]
fn dependency_installation_failures_and_unavailable_managers_allow_deployment() {
    for (manager, failure) in [
        (None, ""),
        (Some("apt-get"), "update"),
        (Some("dnf"), "install"),
        (Some("dnf"), ""),
    ] {
        let deployment = Deployment::new();
        fs::remove_file(deployment.bin.join("java")).unwrap();
        if let Some(manager) = manager {
            write_executable(&deployment.bin.join(manager), MOCK_PACKAGE_MANAGER);
        }
        let output = deployment.run_input(
            &format!("y\n{}\ny\n\nn\n", deployment.directory.display()),
            &[("TEST_PACKAGE_FAILURE", failure)],
        );
        assert_success(&output);
        let stderr = String::from_utf8_lossy(&output.stderr);
        if manager.is_none() {
            assert!(stderr.contains("Neither apt-get nor dnf"));
        } else {
            assert!(stderr.contains("still does not meet"), "{stderr}");
            if !failure.is_empty() {
                assert!(stderr.contains("simulated package failure"), "{stderr}");
            }
        }
        assert!(deployment.directory.join(MANAGER_NAME).is_file());
    }
}

#[test]
fn declining_one_dependency_installs_only_the_other() {
    let deployment = Deployment::new();
    fs::remove_file(deployment.bin.join("java")).unwrap();
    fs::remove_file(deployment.bin.join("screen")).unwrap();
    write_executable(&deployment.bin.join("dnf"), MOCK_PACKAGE_MANAGER);
    let output = deployment.run_input(
        &format!("n\ny\n{}\ny\n\nn\n", deployment.directory.display()),
        &[("TEST_PACKAGE_INSTALLS", "1")],
    );
    assert_success(&output);
    assert_eq!(
        fs::read_to_string(deployment.root.0.join("packages.log")).unwrap(),
        "dnf install -y screen\n"
    );
    assert!(!deployment.bin.join("java").exists());
    assert!(deployment.directory.join(MANAGER_NAME).is_file());
}

#[test]
fn invalid_config_templates_do_not_replace_existing_files() {
    for template in [
        "jar = \"FishingBot.jar\"\n",
        "base_dir = \"old\"\n",
        "base_dir = \"old\"\nbase_dir = \"duplicate\"\njar = \"FishingBot.jar\"\n",
        "base_dir = \"old\"\njar = \"FishingBot.jar\"\njar = \"duplicate.jar\"\n",
    ] {
        let deployment = Deployment::new();
        deployment.existing_files();
        let path = deployment.root.0.join("template");
        fs::write(&path, template).unwrap();
        let output = deployment.run("", "n", "y", &[("TEST_TEMPLATE", path.to_str().unwrap())]);
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("must contain exactly one"));
        for name in [
            MANAGER_NAME,
            "manager.toml",
            "FishingBot.jar",
            "fishingbot.json",
        ] {
            assert_eq!(
                fs::read_to_string(deployment.directory.join(name)).unwrap(),
                "old"
            );
        }
    }
}

#[test]
fn cancelled_or_invalid_requests_do_not_download_or_replace_files() {
    let deployment = Deployment::new();
    deployment.existing_files();
    assert_success(&deployment.run("", "n", "n", &[]));

    for selection in ["invalid/version", "latest", "latest-preview", "v", "../2.0"] {
        let output = deployment.run(selection, "n", "y", &[]);
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("Invalid FishingBot version"));
    }

    let script = fs::read_to_string(&deployment.script).unwrap().replacen(
        &format!(
            "RECOMMENDED_FISHINGBOT_VERSION=\"{}\"",
            default_fishingbot_version()
        ),
        "RECOMMENDED_FISHINGBOT_VERSION=\"\"",
        1,
    );
    fs::write(&deployment.script, script).unwrap();
    let output = deployment.run("", "n", "y", &[]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("A FishingBot version is required"));
    assert!(!deployment.root.0.join("requests").exists());
    for name in [
        MANAGER_NAME,
        "manager.toml",
        "FishingBot.jar",
        "fishingbot.json",
    ] {
        assert_eq!(
            fs::read_to_string(deployment.directory.join(name)).unwrap(),
            "old"
        );
    }
}

#[test]
fn rejects_symlink_destinations_without_touching_targets() {
    for name in ["manager.toml", "bots", "logs"] {
        let deployment = Deployment::new();
        let target = deployment.root.0.join("outside");
        if name == "manager.toml" {
            fs::write(&target, "untouched").unwrap();
        } else {
            fs::create_dir(&target).unwrap();
        }
        symlink(&target, deployment.directory.join(name)).unwrap();
        let output = deployment.run("", "n", "y", &[]);
        assert!(!output.status.success());
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(error.contains("Destination is not a"), "{error}");
        if name == "manager.toml" {
            assert_eq!(fs::read_to_string(&target).unwrap(), "untouched");
        } else {
            assert_eq!(fs::read_dir(&target).unwrap().count(), 0);
        }
        assert!(!deployment.directory.join(MANAGER_NAME).exists());
    }
}

#[test]
fn repairs_all_permissions_without_following_symlinks() {
    let deployment = Deployment::new();
    let raw = deployment.directory.join("bots/123/duck/logs/raw");
    fs::create_dir_all(&raw).unwrap();
    let token = deployment.directory.join("bots/123/duck/refreshToken");
    fs::write(&token, "credential").unwrap();
    fs::set_permissions(&token, fs::Permissions::from_mode(0o400)).unwrap();
    fs::set_permissions(&raw, fs::Permissions::from_mode(0o777)).unwrap();
    fs::set_permissions(&deployment.directory, fs::Permissions::from_mode(0o777)).unwrap();
    let other = deployment.directory.join("other/data");
    fs::create_dir_all(other.parent().unwrap()).unwrap();
    fs::write(&other, "other file").unwrap();
    fs::set_permissions(&other, fs::Permissions::from_mode(0o466)).unwrap();
    let outside = deployment.root.0.join("outside");
    fs::create_dir(&outside).unwrap();
    let target = outside.join("log");
    fs::write(&target, "untouched").unwrap();
    fs::set_permissions(&target, fs::Permissions::from_mode(0o400)).unwrap();
    let before = fs::metadata(&target).unwrap();
    symlink(&target, raw.join("log0.log")).unwrap();
    symlink(&outside, raw.join("linked-directory")).unwrap();

    let output = deployment.run("", "n", "y", &[]);
    assert_success(&output);
    for path in [&deployment.directory, &raw] {
        let metadata = fs::metadata(path).unwrap();
        assert_eq!(mode(path), 0o755);
        assert_eq!(
            (metadata.uid(), metadata.gid()),
            (deployment.uid, deployment.gid)
        );
    }
    assert_eq!(mode(&token), 0o600);
    assert_eq!(mode(&other), 0o644);
    let metadata = fs::metadata(&other).unwrap();
    assert_eq!(
        (metadata.uid(), metadata.gid()),
        (deployment.uid, deployment.gid)
    );
    assert_eq!(fs::read_to_string(&token).unwrap(), "credential");
    let after = fs::metadata(&target).unwrap();
    assert_eq!(
        (after.uid(), after.gid(), after.mode()),
        (before.uid(), before.gid(), before.mode())
    );
    assert!(
        fs::symlink_metadata(raw.join("log0.log"))
            .unwrap()
            .is_symlink()
    );
    assert_eq!(fs::read_to_string(target).unwrap(), "untouched");
}

#[test]
fn permission_repair_retries_with_sudo_and_reports_failure() {
    let deployment = Deployment::new();
    fs::remove_file(deployment.bin.join("chown")).unwrap();
    write_executable(&deployment.bin.join("chown"), MOCK_FAILING_CHOWN);
    deployment.existing_files();
    let output = deployment.run("", "n", "y", &[("TEST_FAIL_REPAIR", "1")]);
    assert!(!output.status.success());
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(error.contains("retrying with sudo"), "{error}");
    assert!(
        error.contains("Could not repair installation permissions"),
        "{error}"
    );
    for name in [
        MANAGER_NAME,
        "manager.toml",
        "FishingBot.jar",
        "fishingbot.json",
    ] {
        assert_eq!(
            fs::read_to_string(deployment.directory.join(name)).unwrap(),
            "old"
        );
    }

    let output = deployment.run("", "n", "y", &[]);
    assert_success(&output);
    assert!(
        fs::read_to_string(deployment.root.0.join("sudo.log"))
            .unwrap()
            .lines()
            .any(|line| line.starts_with("chown "))
    );
}

#[test]
fn sudo_uses_the_original_user_and_direct_root_is_rejected() {
    let deployment = Deployment::new();
    fs::remove_file(deployment.bin.join("id")).unwrap();
    write_executable(&deployment.bin.join("id"), MOCK_ROOT_ID);
    let output = deployment.run("", "n", "y", &[("SUDO_USER", "")]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("Run this script as a regular user"));
    assert!(!deployment.root.0.join("requests").exists());

    let output = deployment.run("", "n", "y", &[]);
    assert_success(&output);
    for name in [MANAGER_NAME, "manager.toml", "FishingBot.jar"] {
        let metadata = fs::metadata(deployment.directory.join(name)).unwrap();
        assert_eq!(
            (metadata.uid(), metadata.gid()),
            (deployment.uid, deployment.gid)
        );
    }

    let output = deployment.run("", "", "y", &[]);
    assert_success(&output);
    let unit = fs::read_to_string(deployment.root.0.join("service")).unwrap();
    assert!(unit.contains(&format!("User={}\n", deployment.owner)));
}

#[test]
fn rejects_invalid_installation_paths() {
    let deployment = Deployment::new();
    for path in ["\u{3002}/", "with space", "~/bots", "a'b", "bots$x"] {
        let output = deployment.run_input(&format!("{path}\ny\n\nn\n"), &[]);
        assert!(!output.status.success(), "{path}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("Invalid installation path"),
            "{path}"
        );
    }
    assert!(!deployment.root.0.join("requests").exists());
}

#[test]
fn creates_or_replaces_and_enables_the_service_by_default_without_starting_it() {
    let deployment = Deployment::new();
    let output = deployment.run("", "", "", &[]);
    assert_success(&output);
    assert!(String::from_utf8_lossy(&output.stdout).contains("Service created"));
    let unit = fs::read_to_string(deployment.root.0.join("service")).unwrap();
    let directory = deployment.directory.to_str().unwrap();
    assert!(unit.contains(&format!("User={}\n", deployment.owner)));
    assert!(unit.contains(&format!("WorkingDirectory={directory}\n")));
    assert!(unit.contains(&format!("ExecStart={directory}/{MANAGER_NAME}\n")));
    let sudo_log = fs::read_to_string(deployment.root.0.join("sudo.log")).unwrap();
    let commands: Vec<_> = sudo_log.lines().collect();
    assert_eq!(commands.len(), 3);
    assert!(commands[0].starts_with("install -m 644 "));
    assert_eq!(commands[1], "systemctl daemon-reload");
    assert_eq!(
        commands[2],
        format!("systemctl enable {MANAGER_NAME}.service")
    );
    assert!(String::from_utf8_lossy(&output.stdout).ends_with(&format!(
        "Deployment complete. Edit {directory}/manager.toml before starting the manager or rebooting.\n"
    )));

    let service = deployment
        .systemd_dir
        .join(format!("{MANAGER_NAME}.service"));
    let target = deployment.root.0.join("outside.service");
    for existing_is_symlink in [false, true] {
        fs::remove_file(&service).unwrap();
        if existing_is_symlink {
            fs::write(&target, "untouched").unwrap();
            symlink(&target, &service).unwrap();
        } else {
            fs::write(&service, "existing service").unwrap();
        }
        let output = deployment.run("", "y", "y", &[]);
        assert_success(&output);
        assert!(String::from_utf8_lossy(&output.stdout).contains("Service replaced"));
        assert!(!fs::symlink_metadata(&service).unwrap().is_symlink());
        assert_eq!(fs::read_to_string(&service).unwrap(), unit);
    }
    let sudo_log = fs::read_to_string(deployment.root.0.join("sudo.log")).unwrap();
    let commands: Vec<_> = sudo_log.lines().collect();
    assert_eq!(commands.len(), 9);
    for commands in commands.as_chunks::<3>().0 {
        assert!(commands[0].starts_with("install -m 644 "));
        assert_eq!(commands[1], "systemctl daemon-reload");
        assert_eq!(
            commands[2],
            format!("systemctl enable {MANAGER_NAME}.service")
        );
    }
    assert_eq!(fs::read_to_string(target).unwrap(), "untouched");
}

#[test]
fn declining_service_setup_still_ends_with_the_configuration_reminder() {
    for create_service in [false, true] {
        let deployment = Deployment::new();
        let service = if create_service { "y" } else { "n" };
        let output = deployment.run_input(
            &format!("{}\ny\n\n{service}\nn\n", deployment.directory.display()),
            &[],
        );
        assert_success(&output);
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(stdout.ends_with(&format!(
            "Deployment complete. Edit {}/manager.toml before starting the manager or rebooting.\n",
            deployment.directory.display()
        )));
        let log = deployment.root.0.join("sudo.log");
        if create_service {
            let log = fs::read_to_string(log).unwrap();
            let commands: Vec<_> = log.lines().collect();
            assert_eq!(commands.len(), 2);
            assert_eq!(commands[1], "systemctl daemon-reload");
        } else {
            assert!(!log.exists());
            assert!(!stdout.contains("Enable this service at boot"));
        }
    }
}

#[test]
fn service_enablement_warning_depends_on_actual_state() {
    for (state, enabled, unknown) in [
        ("enabled", true, false),
        ("enabled-runtime", true, false),
        ("disabled", false, false),
        ("not-found", false, false),
        ("error", false, true),
        ("static", false, true),
    ] {
        for replace in ["n", "y"] {
            let deployment = Deployment::new();
            let service = deployment
                .systemd_dir
                .join(format!("{MANAGER_NAME}.service"));
            fs::write(&service, "existing service").unwrap();
            let output = deployment.run_input(
                &format!("{}\ny\n\n{replace}\nn\n", deployment.directory.display()),
                &[("TEST_SERVICE_STATE", state)],
            );
            assert_success(&output);
            let stdout = String::from_utf8_lossy(&output.stdout);
            let warning = stdout.find("This service is already enabled;");
            assert_eq!(warning.is_some(), enabled, "{state}: {stdout}");
            if let Some(warning) = warning {
                assert!(warning < stdout.find("Replace the existing systemd service").unwrap());
            }
            let stderr = String::from_utf8_lossy(&output.stderr);
            assert_eq!(
                stderr.contains("Could not determine whether the service is enabled"),
                unknown,
                "{state}: {stderr}"
            );
            assert!(stdout.contains("before starting the manager or rebooting."));
            if replace == "n" {
                assert_eq!(fs::read_to_string(service).unwrap(), "existing service");
                assert!(!deployment.root.0.join("sudo.log").exists());
            } else {
                let log = fs::read_to_string(deployment.root.0.join("sudo.log")).unwrap();
                assert_eq!(log.lines().count(), 2);
                assert!(log.contains("systemctl daemon-reload"));
                assert!(!log.contains("systemctl enable"));
                assert!(!log.contains("systemctl disable"));
            }
        }
    }
}

#[test]
fn published_install_commands_do_not_run_sudo_on_download_failure() {
    let tutorial_command = TUTORIAL
        .split("### 1.1. Script installation")
        .nth(1)
        .unwrap()
        .split("```bash\n")
        .nth(1)
        .unwrap()
        .split("\n```")
        .next()
        .unwrap()
        .replace("VERSION", "1.2.3");
    let release_command = RELEASE_WORKFLOW
        .lines()
        .find(|line| line.trim_start().starts_with("bash -c 'script=$(curl"))
        .unwrap()
        .trim()
        .replace("${{ github.repository }}", "owner/repo")
        .replace("${{ github.ref_name }}", "v1.2.3")
        .replace("${{ steps.version.outputs.version }}", "1.2.3");

    for command in [tutorial_command, release_command] {
        for download in ["success", "failure", "empty"] {
            let deployment = Deployment::new();
            write_executable(
                &deployment.bin.join("curl"),
                "#!/usr/bin/env bash\ncase $TEST_FETCH in failure) echo 'download failed' >&2; exit 22 ;; empty) exit 0 ;; esac\nprintf 'read -r answer; printf \"received:%%s\\\\n\" \"$answer\"\\n'\n",
            );
            write_executable(
                &deployment.bin.join("sudo"),
                "#!/usr/bin/env bash\nprintf 'sudo called\\n' >> \"$TEST_SUDO_LOG\"\nexec \"$@\"\n",
            );
            let mut child = Command::new("bash")
                .args(["-c", &command])
                .env("PATH", &deployment.bin)
                .env("TEST_SUDO_LOG", deployment.root.0.join("sudo.log"))
                .env("TEST_FETCH", download)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .unwrap();
            if let Err(error) = child.stdin.take().unwrap().write_all(b"input\n") {
                assert_eq!(error.kind(), ErrorKind::BrokenPipe, "{error}");
            }
            let output = child.wait_with_output().unwrap();
            if download != "success" {
                assert!(!output.status.success());
                assert!(
                    String::from_utf8_lossy(&output.stderr)
                        .contains("Failed to download deployment script.")
                );
                assert!(!deployment.root.0.join("sudo.log").exists());
            } else {
                assert_success(&output);
                assert!(String::from_utf8_lossy(&output.stdout).contains("received:input"));
                assert!(deployment.root.0.join("sudo.log").exists());
            }
        }
    }
}

#[test]
fn failed_service_setup_does_not_report_deployment_complete() {
    for command in ["daemon-reload", "enable"] {
        let deployment = Deployment::new();
        let output = deployment.run("", "", "", &[("TEST_FAIL_SYSTEMCTL", command)]);
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("simulated systemctl failure"));
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(!stdout.contains("Deployment complete"));
        assert!(!stdout.contains("Service enabled at boot"));
        let log = fs::read_to_string(deployment.root.0.join("sudo.log")).unwrap();
        assert!(log.ends_with(if command == "enable" {
            "systemctl enable minecraft-fishingbot-manager-for-discord.service\n"
        } else {
            "systemctl daemon-reload\n"
        }));
    }
}

fn workflow_step(name: &str) -> String {
    RELEASE_WORKFLOW
        .split_once(&format!("- name: {name}"))
        .unwrap()
        .1
        .split_once("\n      - name:")
        .unwrap()
        .0
        .split_once("        run: |\n")
        .unwrap()
        .1
        .lines()
        .take_while(|line| line.trim().is_empty() || line.starts_with("          "))
        .map(|line| {
            if line.trim().is_empty() {
                ""
            } else {
                line.strip_prefix("          ").unwrap()
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn run_release_step(root: &Path, tag: &str) -> Output {
    Command::new("bash")
        .args([
            "-c",
            &workflow_step("Validate release versions and prepare deployment script"),
        ])
        .current_dir(root)
        .env("RELEASE_TAG", tag)
        .env("GITHUB_OUTPUT", root.join("output"))
        .output()
        .unwrap()
}

#[test]
fn release_prepares_versioned_script_and_marks_previews() {
    assert!(RELEASE_WORKFLOW.contains("prerelease: ${{ steps.version.outputs.prerelease }}"));
    assert!(RELEASE_WORKFLOW.contains("make_latest: ${{ steps.version.outputs.make_latest }}"));
    assert!(
        RELEASE_WORKFLOW.contains("release-assets/deploy-${{ steps.version.outputs.version }}.sh")
    );
    for arch in ["x86_64", "aarch64"] {
        assert!(RELEASE_WORKFLOW.contains(&format!(
            "release-assets/{MANAGER_NAME}-${{{{ steps.version.outputs.version }}}}-linux-{arch}-musl"
        )));
    }
    let current = env!("CARGO_PKG_VERSION");
    let (current_prerelease, current_latest) = if current.contains("preview") {
        ("true", "false")
    } else {
        ("false", "true")
    };
    for (version, prerelease, make_latest) in [
        (current, current_prerelease, current_latest),
        ("9.8.7-feature.preview.1", "true", "false"),
        ("9.8.7", "false", "true"),
    ] {
        let root = TempDir::new("release");
        let manifest = include_str!("../Cargo.toml").replacen(
            &format!("version = \"{current}\""),
            &format!("version = \"{version}\""),
            1,
        );
        let script = DEPLOY_SCRIPT.replacen(
            &format!("MANAGER_VERSION=\"{current}\""),
            &format!("MANAGER_VERSION=\"{version}\""),
            1,
        );
        fs::write(root.0.join("Cargo.toml"), manifest).unwrap();
        fs::write(root.0.join("deploy.sh"), &script).unwrap();
        let output = run_release_step(&root.0, &format!("v{version}"));
        assert_success(&output);
        let asset = root.0.join(format!("release-assets/deploy-{version}.sh"));
        assert_eq!(fs::read_to_string(&asset).unwrap(), script);
        assert_eq!(mode(&asset), 0o755);
        assert_eq!(
            fs::read_to_string(root.0.join("output")).unwrap(),
            format!("version={version}\nprerelease={prerelease}\nmake_latest={make_latest}\n")
        );

        for arch in ["x86_64", "aarch64"] {
            let compiled = root.0.join(format!(
                "target/{arch}-unknown-linux-musl/release/{MANAGER_NAME}"
            ));
            fs::create_dir_all(compiled.parent().unwrap()).unwrap();
            fs::write(&compiled, arch).unwrap();
        }
        let output = Command::new("bash")
            .args(["-c", &workflow_step("Rename release binaries")])
            .current_dir(&root.0)
            .env("VERSION", version)
            .output()
            .unwrap();
        assert_success(&output);
        for arch in ["x86_64", "aarch64"] {
            let binary = root.0.join(format!(
                "release-assets/{MANAGER_NAME}-{version}-linux-{arch}-musl"
            ));
            assert_eq!(fs::read_to_string(&binary).unwrap(), arch);
            assert_eq!(mode(&binary), 0o755);
        }
    }
}

#[test]
fn release_rejects_mismatched_or_duplicate_versions() {
    let version = env!("CARGO_PKG_VERSION");
    let assignment = format!("MANAGER_VERSION=\"{version}\"");
    for (tag, script, expected) in [
        (
            "v9.9.9".to_string(),
            DEPLOY_SCRIPT.to_string(),
            "Tag version",
        ),
        (
            format!("v{version}"),
            DEPLOY_SCRIPT.replacen(&assignment, "MANAGER_VERSION=\"9.9.9\"", 1),
            "Deployment script version",
        ),
        (
            format!("v{version}"),
            format!("{DEPLOY_SCRIPT}\n{assignment}\n"),
            "exactly one MANAGER_VERSION assignment",
        ),
        (
            format!("v{version}"),
            DEPLOY_SCRIPT.replacen(&assignment, "# missing version", 1),
            "exactly one MANAGER_VERSION assignment",
        ),
    ] {
        let root = TempDir::new("release-invalid");
        fs::write(root.0.join("Cargo.toml"), include_str!("../Cargo.toml")).unwrap();
        fs::write(root.0.join("deploy.sh"), script).unwrap();
        let output = run_release_step(&root.0, &tag);
        assert!(!output.status.success());
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(error.contains(expected), "{error}");
        assert!(!root.0.join("release-assets").exists());
    }
}

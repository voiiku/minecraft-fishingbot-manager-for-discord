//! Regression tests for screen queries, login state, and anti-AFK behavior.

use minecraft_fishingbot_manager_for_discord::discord::commands;
mod common;

use minecraft_fishingbot_manager_for_discord::runtime::config::{self, FishingBotConfig};
use minecraft_fishingbot_manager_for_discord::runtime::shutdown;

fn status_card<'a>(
    pages: &'a [commands::queries::StatusPage],
    name: &str,
) -> &'a poise::serenity_prelude::Embed {
    pages
        .iter()
        .flat_map(|page| &page.cards)
        .find(|card| card.title.as_deref() == Some(name))
        .expect("bot status card not found")
}

#[test]
fn screen_queries_login_and_anti_afk() {
    const CHILD: &str = "FISHBOT_QUERY_FAILURE_TEST_CHILD";
    const ADMIN: u64 = 123_456_789_012_345_678;

    if let Some(mode) = std::env::var_os(CHILD) {
        config::ManagerConfig::get_or_init();
        match mode.to_str().unwrap() {
            "signal_without_context" => {
                minecraft_fishingbot_manager_for_discord::runtime::log::ProcessLog::get_or_init();
                tokio::runtime::Runtime::new().unwrap().block_on(async {
                    let report = shutdown::shutdown_report();
                    println!("{report}");
                    std::process::exit(0)
                });
            }
            "permanent_failure" | "permanent_failure_cleanup_error" => {
                shutdown::shutdown_permanently("test permanent failure");
            }
            "permanent_failure_logged" => {
                minecraft_fishingbot_manager_for_discord::runtime::log::ProcessLog::get_or_init();
                shutdown::shutdown_permanently("test permanent failure");
            }
            "permanent_failure_logger_disabled" => {
                minecraft_fishingbot_manager_for_discord::runtime::log::ProcessLog::get_or_init();
                log::set_max_level(log::LevelFilter::Off);
                shutdown::shutdown_permanently("test permanent failure");
            }
            "game_config" => {
                let base_dir = &config::ManagerConfig::get_or_init().paths.base_dir;
                let path = FishingBotConfig::get_or_init().expect("initialize game config");
                assert_eq!(path, base_dir.join("fishingbot.json"));

                let view = commands::queries::show_bot_config().expect("read game config");
                assert_eq!(view.file_name, "fishingbot.json");
                assert_eq!(
                    view.content,
                    std::fs::read_to_string(base_dir.join("fishingbot.json")).unwrap()
                );
                let parsed: serde_json::Value = serde_json::from_str(&view.content).unwrap();
                assert!(parsed["server"].is_object());
            }
            "checkserver" => {
                let runtime = tokio::runtime::Runtime::new().unwrap();
                let reply = runtime
                    .block_on(commands::queries::check_server())
                    .unwrap_or_else(|message| message);
                assert!(
                    reply.contains(minecraft_fishingbot_manager_for_discord::__text!(
                        "checkserver_title"
                    )),
                    "{reply}"
                );
                assert!(reply.contains("CPU usage:"), "{reply}");
                assert!(reply.contains("Memory used/total:"), "{reply}");
                assert!(reply.contains("Disk usage:"), "{reply}");
                assert!(reply.contains("Host uptime:"), "{reply}");
            }
            "status" => {
                let pages = commands::queries::show_status().expect("query status");
                status_card(&pages, "duck");
                status_card(&pages, "goose");
                assert!(
                    pages.iter().flat_map(|page| &page.cards).any(|card| {
                        card.fields[0].value
                            == minecraft_fishingbot_manager_for_discord::__text!(
                                "bot_status_stopped"
                            )
                    }),
                    "{pages:?}"
                );
                assert!(
                    pages.iter().all(|page| {
                        !page.content.contains("crane")
                            && page
                                .cards
                                .iter()
                                .all(|card| card.title.as_deref() != Some("crane"))
                    }),
                    "{pages:?}"
                );
                assert!(pages[0].content.contains("Running bots: 1"), "{pages:?}");
                let counter = std::env::var_os("FISHBOT_SCREEN_COUNTER").unwrap();
                assert_eq!(
                    std::fs::read_to_string(counter).unwrap(),
                    "x",
                    "status must use one screen snapshot"
                );
            }
            "startall_seconds" => {
                let reply =
                    commands::control::start_bots(None, ADMIN).unwrap_or_else(|message| message);
                assert!(
                    reply.contains(
                        "1 seconds between bots in a batch, 0.001 seconds between batches"
                    ),
                    "{reply}"
                );
            }
            "start_and_status_online" => {
                let reply = commands::control::start_bots(Some(&["duck"]), ADMIN)
                    .unwrap_or_else(|message| message);
                assert!(
                    reply.contains(&minecraft_fishingbot_manager_for_discord::__text!(
                        "start_join_confirmed",
                        "duck"
                    )),
                    "{reply}"
                );

                let status = commands::queries::show_status().expect("query status");
                assert_eq!(
                    status_card(&status, "duck").fields[0].value,
                    minecraft_fishingbot_manager_for_discord::__text!("bot_status_joined")
                );
            }
            "start_status_unavailable" | "start_status_timeout" => {
                let reply = commands::control::start_bots(Some(&["duck"]), ADMIN)
                    .unwrap_or_else(|message| message);
                let expected = if mode == "start_status_unavailable" {
                    minecraft_fishingbot_manager_for_discord::__text!("bot_status_unavailable")
                        .to_string()
                } else {
                    minecraft_fishingbot_manager_for_discord::__text!(
                        "bot_status_query_timeout",
                        "duck"
                    )
                };
                assert!(reply.contains(&expected), "{reply}");
                let counter = std::env::var("FISHBOT_SCREEN_COUNTER").unwrap();
                assert!(std::path::Path::new(&format!("{counter}.launched")).exists());
                assert!(!std::path::Path::new(&format!("{counter}.stopping")).exists());
            }
            "status_transitions" => {
                let logs_dir = config::ManagerConfig::get_or_init()
                    .paths
                    .bots_dir
                    .join(ADMIN.to_string())
                    .join("duck")
                    .join(config::ManagerConfig::get_or_init().constants.bot_logs_dir);
                std::fs::create_dir_all(&logs_dir).unwrap();
                let log_path = logs_dir.join("9999-12-31-23-59-59.log");
                let counter = std::env::var("FISHBOT_SCREEN_COUNTER").unwrap();
                for (fields, expected_connection, expected_pause, expected_rod) in [
                    (
                        "false true true false 123",
                        minecraft_fishingbot_manager_for_discord::__text!("bot_status_not_joined"),
                        "paused",
                        "unavailable",
                    ),
                    (
                        "true false false true 456",
                        minecraft_fishingbot_manager_for_discord::__text!("bot_status_joined"),
                        "unpaused",
                        "available",
                    ),
                ] {
                    std::fs::write(&log_path, "old log\n").unwrap();
                    std::fs::write(format!("{counter}.state"), fields).unwrap();
                    let status = commands::queries::show_status().expect("query status");
                    let card = status_card(&status, "duck");
                    assert_eq!(
                        card.fields[..3]
                            .iter()
                            .map(|field| field.value.as_str())
                            .collect::<Vec<_>>(),
                        [expected_connection, expected_pause, expected_rod]
                    );
                    assert_eq!(card.fields.len(), 4);
                }
                std::fs::write(format!("{counter}.state"), "unavailable").unwrap();
                let status = commands::queries::show_status().expect("query status");
                assert_eq!(
                    status_card(&status, "duck").fields[0].value,
                    minecraft_fishingbot_manager_for_discord::__text!("bot_status_unavailable")
                );
                std::fs::remove_file(log_path).unwrap();
            }
            "pauseall" => {
                let owner = config::ManagerConfig::get_or_init()
                    .paths
                    .bots_dir
                    .join(ADMIN.to_string());
                for (name, contents) in [
                    ("duck", "initial\n"),
                    (
                        "owl",
                        "[2026] [INFO   ] Fishing status: paused=true joined=true no_rod_available=false has_bobber=false last_fish=0\n",
                    ),
                    ("goose", "initial\n"),
                    ("raven", "initial\n"),
                    ("swan", "initial\n"),
                ] {
                    let bot = owner.join(name);
                    let logs =
                        bot.join(config::ManagerConfig::get_or_init().constants.bot_logs_dir);
                    std::fs::create_dir_all(&logs).unwrap();
                    std::fs::write(bot.join("refreshToken"), "test token").unwrap();
                    std::fs::write(logs.join("9999-12-31-23-59-59.log"), contents).unwrap();
                }
                let falcon = owner.join("falcon");
                std::fs::create_dir_all(&falcon).unwrap();
                std::fs::write(falcon.join("refreshToken"), "test token").unwrap();
                let counter = std::env::var_os("FISHBOT_SCREEN_COUNTER").unwrap();
                for reply in [
                    commands::control::pause_bots(None, 987_654_322)
                        .unwrap_or_else(|message| message),
                    commands::control::unpause_bots(None, 987_654_322)
                        .unwrap_or_else(|message| message),
                ] {
                    let expected = minecraft_fishingbot_manager_for_discord::__text!(
                        "admin_required",
                        987_654_322
                    );
                    assert_eq!(reply, expected);
                }
                assert!(!std::path::Path::new(&counter).exists());

                for (paused, command, title, confirmed, status_label, other_status) in [
                    (
                        true,
                        "/pause",
                        minecraft_fishingbot_manager_for_discord::__text!("pause_title"),
                        minecraft_fishingbot_manager_for_discord::__text!(
                            "bot_pause_confirmed",
                            "duck"
                        ),
                        "paused",
                        minecraft_fishingbot_manager_for_discord::__text!("bot_pause_unpaused"),
                    ),
                    (
                        false,
                        "/unpause",
                        minecraft_fishingbot_manager_for_discord::__text!("unpause_title"),
                        minecraft_fishingbot_manager_for_discord::__text!(
                            "bot_unpause_confirmed",
                            "duck"
                        ),
                        "unpaused",
                        minecraft_fishingbot_manager_for_discord::__text!("bot_pause_paused"),
                    ),
                ] {
                    let reply = if paused {
                        commands::control::pause_bots(None, ADMIN).unwrap_or_else(|message| message)
                    } else {
                        commands::control::unpause_bots(None, ADMIN)
                            .unwrap_or_else(|message| message)
                    };
                    let timeout = minecraft_fishingbot_manager_for_discord::__text!(
                        "bot_status_query_after_command_failed_with_bot_status_query_timeout",
                        command,
                        "owl"
                    );
                    let missing_log = minecraft_fishingbot_manager_for_discord::__text!(
                        "bot_status_log_not_found",
                        "falcon"
                    );
                    let send_failed = minecraft_fishingbot_manager_for_discord::__text!(
                        "send_command_failed_without_reason",
                        "goose"
                    );
                    let superseded = minecraft_fishingbot_manager_for_discord::__text!(
                        "bot_line_with_bot_pause_status_mismatch",
                        "raven",
                        command,
                        other_status
                    );
                    let running_count = minecraft_fishingbot_manager_for_discord::__text!(
                        "count_running_accounts_with_count_line",
                        5
                    );
                    let completed_count = minecraft_fishingbot_manager_for_discord::__text!(
                        "count_processed_successfully_with_count_line",
                        1
                    );
                    let failed_count = minecraft_fishingbot_manager_for_discord::__text!(
                        "count_processing_failed_with_count_line",
                        4
                    );
                    let expected_report = format!(
                        "{title}:\n=======================\n- {}\n- {}\n- {}\n\n{}:\n- {confirmed}\n\n{}:\n- {missing_log}\n- {send_failed}\n- {timeout}\n- {superseded}",
                        running_count,
                        completed_count,
                        failed_count,
                        minecraft_fishingbot_manager_for_discord::__text!("report_succeeded_label"),
                        minecraft_fishingbot_manager_for_discord::__text!("report_failed_label")
                    );
                    assert_eq!(reply, expected_report);

                    let status = commands::queries::show_status().expect("query status");
                    let duck = status_card(&status, "duck");
                    let owl = status_card(&status, "owl");
                    let raven = status_card(&status, "raven");
                    assert_eq!(duck.fields[1].value, status_label);
                    assert_eq!(owl.fields[0].value, "status query failed");
                    assert_eq!(
                        owl.fields[1].value,
                        minecraft_fishingbot_manager_for_discord::__text!(
                            "bot_status_field_unknown"
                        )
                    );
                    assert_eq!(
                        raven.fields[1].value,
                        if paused { "unpaused" } else { "paused" }
                    );
                }
                let sent = std::fs::read_to_string(&counter).unwrap();
                for command in ["/pause", "/unpause"] {
                    for name in ["duck", "goose", "owl", "raven"] {
                        assert!(
                            sent.contains(&format!("lookup_{name}:{command}\n")),
                            "{sent}"
                        );
                    }
                }
                std::fs::write(format!("{}.duck", counter.to_string_lossy()), "true\n").unwrap();
                std::fs::write(format!("{}.owl_unavailable", counter.to_string_lossy()), "")
                    .unwrap();
                let refreshed = commands::queries::show_status().expect("query status");
                let duck = status_card(&refreshed, "duck");
                let owl = status_card(&refreshed, "owl");
                assert_eq!(
                    duck.fields[1].value,
                    minecraft_fishingbot_manager_for_discord::__text!("bot_pause_paused")
                );
                assert_eq!(
                    owl.fields[1].value,
                    minecraft_fishingbot_manager_for_discord::__text!(
                        "bot_status_field_unavailable"
                    )
                );
                let paused = commands::control::pause_bots(Some(&["owl"]), ADMIN)
                    .unwrap_or_else(|message| message);
                assert!(
                    paused.contains(&minecraft_fishingbot_manager_for_discord::__text!(
                        "bot_pause_query_unavailable",
                        "owl",
                        "/pause"
                    )),
                    "{paused}"
                );
                let duck_log = owner
                    .join("duck")
                    .join("logs")
                    .join("9999-12-31-23-59-59.log");
                std::fs::write(&duck_log, "old log ".repeat(100)).unwrap();
                let counter = std::env::var("FISHBOT_SCREEN_COUNTER").unwrap();
                std::fs::write(format!("{counter}.rotate"), "").unwrap();
                let result = commands::control::pause_bots(Some(&["duck"]), ADMIN)
                    .unwrap_or_else(|message| message);
                assert!(
                    result.contains(&minecraft_fishingbot_manager_for_discord::__text!(
                        "bot_status_log_changed",
                        "duck"
                    )),
                    "{result}"
                );
                std::fs::remove_dir_all(owner.join("owl")).unwrap();
                std::fs::remove_dir_all(owner.join("raven")).unwrap();
                std::fs::remove_dir_all(owner.join("falcon")).unwrap();
                std::fs::remove_dir_all(owner.join("swan")).unwrap();
                std::fs::remove_dir_all(owner.join("goose").join("logs")).unwrap();
                std::fs::remove_file(duck_log).unwrap();
            }
            "pauseall_empty" => {
                for reply in [
                    commands::control::pause_bots(None, ADMIN).unwrap_or_else(|message| message),
                    commands::control::unpause_bots(None, ADMIN).unwrap_or_else(|message| message),
                ] {
                    assert!(
                        reply.contains(&minecraft_fishingbot_manager_for_discord::__text!(
                            "count_running_accounts_with_count_line",
                            0
                        )),
                        "{reply}"
                    );
                    assert!(
                        reply.contains(&minecraft_fishingbot_manager_for_discord::__text!(
                            "count_processing_failed_with_count_line",
                            0
                        )),
                        "{reply}"
                    );
                }
            }
            "pauseall_recheck_error" => {
                let reply =
                    commands::control::pause_bots(None, ADMIN).unwrap_or_else(|message| message);
                assert!(
                    reply.contains(&minecraft_fishingbot_manager_for_discord::__text!(
                        "count_running_accounts_with_count_line",
                        1
                    )),
                    "{reply}"
                );
                let line = reply
                    .lines()
                    .find(|line| line.contains("simulated recheck error"))
                    .expect("recheck error must be reported");
                assert!(line.starts_with("- Bot duck:"), "{line}");
            }
            "pauseall_recheck_stopped" => {
                let log_path = config::ManagerConfig::get_or_init()
                    .paths
                    .bots_dir
                    .join(ADMIN.to_string())
                    .join("duck/logs/9999-12-31-23-59-59.log");
                std::fs::create_dir_all(log_path.parent().unwrap()).unwrap();
                std::fs::write(&log_path, "initial\n").unwrap();
                let reply =
                    commands::control::pause_bots(None, ADMIN).unwrap_or_else(|message| message);
                assert!(
                    reply.contains(&minecraft_fishingbot_manager_for_discord::__text!(
                        "bot_command_not_running",
                        "duck"
                    )),
                    "{reply}"
                );
                let counter = std::env::var("FISHBOT_SCREEN_COUNTER").unwrap();
                assert!(!std::path::Path::new(&format!("{counter}.sent")).exists());
                std::fs::remove_file(log_path).unwrap();
            }
            "failure" => {
                let expected = "simulated screen query error";
                let replies = [
                    commands::queries::show_status().unwrap_err(),
                    commands::control::start_bots(Some(&["duck"]), ADMIN)
                        .unwrap_or_else(|message| message),
                    commands::control::stop_bots(Some(&["duck"]), ADMIN)
                        .unwrap_or_else(|message| message),
                    commands::control::restart_bots(Some(&["duck"]), ADMIN)
                        .unwrap_or_else(|message| message),
                    commands::control::send_bots_command(Some(&["duck"]), &["/help"], ADMIN)
                        .unwrap_or_else(|message| message),
                    commands::accounts::delete_bot("duck", ADMIN).unwrap_or_else(|message| message),
                    commands::control::start_bots(None, ADMIN).unwrap_or_else(|message| message),
                    commands::control::stop_bots(None, ADMIN).unwrap_or_else(|message| message),
                    commands::control::restart_bots(None, ADMIN).unwrap_or_else(|message| message),
                    commands::control::pause_bots(None, ADMIN).unwrap_or_else(|message| message),
                    commands::control::unpause_bots(None, ADMIN).unwrap_or_else(|message| message),
                    commands::control::send_bots_command(None, &["/help"], ADMIN)
                        .unwrap_or_else(|message| message),
                    commands::accounts::begin_bot_login("duck", ADMIN).unwrap_err(),
                ];
                for reply in replies {
                    assert!(reply.contains(expected), "{reply}");
                }
            }
            "empty" => {
                commands::queries::show_status().expect("no sessions is not an error");
            }
            "missing" => {
                let error =
                    commands::queries::show_status().expect_err("missing screen must be reported");
                assert!(error.contains("screen"), "{error}");
            }
            "anti_afk_timestamp" => {
                let runtime = tokio::runtime::Runtime::new().unwrap();
                runtime.block_on(async {
                    assert_eq!(
                        commands::set_anti_afk(true, ADMIN)
                            .await
                            .unwrap_or_else(|message| message),
                        minecraft_fishingbot_manager_for_discord::__text!("anti_afk_started")
                    );
                    let counter = std::env::var_os("FISHBOT_SCREEN_COUNTER").unwrap();
                    tokio::time::timeout(std::time::Duration::from_secs(5), async {
                        loop {
                            if std::fs::read_to_string(&counter).is_ok_and(|value| value.len() >= 3)
                            {
                                break;
                            }
                            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                        }
                    })
                    .await
                    .expect("all input steps must use the correct session ID");
                    assert_eq!(std::fs::read_to_string(counter).unwrap(), "//\r");
                    assert_eq!(
                        commands::set_anti_afk(false, ADMIN)
                            .await
                            .unwrap_or_else(|message| message),
                        minecraft_fishingbot_manager_for_discord::__text!("anti_afk_stopped")
                    );
                });
            }
            "race" => {
                assert_eq!(
                    commands::accounts::begin_bot_login("duck", ADMIN).unwrap_err(),
                    minecraft_fishingbot_manager_for_discord::__text!(
                        "refusal_bot_running",
                        "duck"
                    )
                );
                let counter = std::env::var_os("FISHBOT_SCREEN_COUNTER").unwrap();
                assert_eq!(std::fs::read_to_string(counter).unwrap(), "x");
            }
            "verify_failure" => {
                let reply = commands::control::start_bots(Some(&["duck"]), ADMIN)
                    .unwrap_or_else(|message| message);
                assert!(reply.contains("verification screen error"), "{reply}");
            }
            "stop_failure" => {
                let reply = commands::control::stop_bots(Some(&["duck"]), ADMIN)
                    .unwrap_or_else(|message| message);
                assert!(reply.contains("stop screen error"), "{reply}");
            }
            "stop_parallel_stages" => {
                let reply = commands::control::stop_bots(Some(&["duck", "goose", "crane"]), ADMIN)
                    .unwrap_or_else(|message| message);
                assert!(
                    reply.contains(&minecraft_fishingbot_manager_for_discord::__text!(
                        "count_line",
                        minecraft_fishingbot_manager_for_discord::__text!("count_stopped"),
                        3
                    )),
                    "{reply}"
                );
                let counter = std::env::var("FISHBOT_SCREEN_COUNTER").unwrap();
                for name in ["duck", "goose"] {
                    assert!(std::path::Path::new(&format!("{counter}.quit_{name}_done")).exists());
                }
                assert!(!std::path::Path::new(&format!("{counter}.unexpected_quit")).exists());
            }
            "restart_failure" => {
                let reply = commands::control::restart_bots(Some(&["duck"]), ADMIN)
                    .unwrap_or_else(|message| message);
                assert!(reply.contains("stop screen error"), "{reply}");
                let counter = std::env::var("FISHBOT_SCREEN_COUNTER").unwrap();
                assert!(
                    !std::path::Path::new(&format!("{counter}.launched")).exists(),
                    "restart must not start a bot after the stop cannot be verified"
                );
            }
            "restart_no_token" => {
                let reply = commands::control::restart_bots(Some(&["crane"]), ADMIN)
                    .unwrap_or_else(|message| message);
                assert!(
                    reply.contains(&minecraft_fishingbot_manager_for_discord::__text!(
                        "restart_skipped_missing_token",
                        "crane"
                    )),
                    "{reply}"
                );
                let counter = std::env::var("FISHBOT_SCREEN_COUNTER").unwrap();
                assert!(!std::path::Path::new(&format!("{counter}.unexpected")).exists());
            }
            "restartall_already_running" => {
                let reply =
                    commands::control::restart_bots(None, ADMIN).unwrap_or_else(|message| message);
                assert!(
                    reply.contains(&minecraft_fishingbot_manager_for_discord::__text!(
                        "count_restart_verified_with_count_line",
                        0
                    )),
                    "{reply}"
                );
                assert!(
                    reply.contains(&minecraft_fishingbot_manager_for_discord::__text!(
                        "count_restart_failed_with_count_line",
                        1
                    )),
                    "{reply}"
                );
                assert!(
                    reply.contains(&minecraft_fishingbot_manager_for_discord::__text!(
                        "startall_skipped_running",
                        "duck"
                    )),
                    "{reply}"
                );
            }
            "restart_success"
            | "restart_unconfirmed"
            | "restartall_success"
            | "restartall_unconfirmed" => {
                let is_batch = mode == "restartall_success" || mode == "restartall_unconfirmed";
                let confirmed = mode == "restart_success" || mode == "restartall_success";
                let reply = if is_batch {
                    commands::control::restart_bots(None, ADMIN).unwrap_or_else(|message| message)
                } else {
                    commands::control::restart_bots(Some(&["duck"]), ADMIN)
                        .unwrap_or_else(|message| message)
                };
                let expected = if confirmed {
                    minecraft_fishingbot_manager_for_discord::__text!(
                        "start_join_confirmed",
                        "duck"
                    )
                } else {
                    minecraft_fishingbot_manager_for_discord::__text!("start_not_joined", "duck")
                };
                assert!(reply.contains(&expected), "{reply}");
                let counter = std::env::var("FISHBOT_SCREEN_COUNTER").unwrap();
                assert!(std::path::Path::new(&format!("{counter}.stopping")).exists());
                assert!(std::path::Path::new(&format!("{counter}.launched")).exists());
            }
            "restart_start_failed" | "start_dead" | "restart_dead" | "restartall_dead" => {
                let reply = match mode.to_str().unwrap() {
                    "start_dead" => commands::control::start_bots(Some(&["duck"]), ADMIN)
                        .unwrap_or_else(|message| message),
                    "restartall_dead" => commands::control::restart_bots(None, ADMIN)
                        .unwrap_or_else(|message| message),
                    _ => commands::control::restart_bots(Some(&["duck"]), ADMIN)
                        .unwrap_or_else(|message| message),
                };
                assert!(
                    reply.contains(&minecraft_fishingbot_manager_for_discord::__text!(
                        "start_failed",
                        "duck"
                    )),
                    "{reply}"
                );
                if mode == "restartall_dead" {
                    assert!(
                        reply.contains(minecraft_fishingbot_manager_for_discord::__text!(
                            "restart_title"
                        )),
                        "{reply}"
                    );
                    assert!(
                        reply.contains(&minecraft_fishingbot_manager_for_discord::__text!(
                            "count_restart_failed_with_count_line",
                            1
                        )),
                        "{reply}"
                    );
                }
                let counter = std::env::var("FISHBOT_SCREEN_COUNTER").unwrap();
                assert!(std::path::Path::new(&format!("{counter}.launched")).exists());
                if mode != "start_dead" {
                    assert!(std::path::Path::new(&format!("{counter}.stopping")).exists());
                }
            }
            "routing_permissions" => {
                const OWNER: u64 = 987_654_321;
                const OTHER: u64 = 987_654_322;
                let sync = commands::begin_command_sync(ADMIN).expect("admin may synchronize");
                assert_eq!(
                    commands::begin_command_sync(OTHER).unwrap_err(),
                    minecraft_fishingbot_manager_for_discord::__text!("admin_required", OTHER)
                );
                assert_eq!(
                    commands::begin_command_sync(ADMIN).unwrap_err(),
                    minecraft_fishingbot_manager_for_discord::__text!("command_sync_in_progress")
                );
                drop(sync);
                let bot = config::ManagerConfig::get_or_init()
                    .paths
                    .bots_dir
                    .join(OWNER.to_string())
                    .join("owl");
                std::fs::create_dir_all(&bot).unwrap();
                let counter = std::env::var_os("FISHBOT_SCREEN_COUNTER").unwrap();

                for reply in [
                    commands::control::start_bots(None, OTHER).unwrap_or_else(|message| message),
                    commands::control::stop_bots(None, OTHER).unwrap_or_else(|message| message),
                    commands::control::restart_bots(None, OTHER).unwrap_or_else(|message| message),
                    commands::control::pause_bots(None, OTHER).unwrap_or_else(|message| message),
                    commands::control::unpause_bots(None, OTHER).unwrap_or_else(|message| message),
                    commands::control::send_bots_command(None, &["/help"], OTHER)
                        .unwrap_or_else(|message| message),
                ] {
                    assert_eq!(
                        reply,
                        minecraft_fishingbot_manager_for_discord::__text!("admin_required", OTHER)
                    );
                }
                let runtime = tokio::runtime::Runtime::new().unwrap();
                runtime.block_on(async {
                    for enabled in [true, false] {
                        assert_eq!(
                            commands::set_anti_afk(enabled, OTHER)
                                .await
                                .unwrap_or_else(|message| message),
                            minecraft_fishingbot_manager_for_discord::__text!(
                                "admin_required",
                                OTHER
                            )
                        );
                    }
                });
                assert!(
                    !std::path::Path::new(&counter).exists(),
                    "unauthorized actions must not query screen"
                );

                let not_found =
                    minecraft_fishingbot_manager_for_discord::__text!("bot_dir_not_found", "owl");
                for reply in [
                    commands::control::start_bots(Some(&["owl"]), OTHER)
                        .unwrap_or_else(|message| message),
                    commands::control::stop_bots(Some(&["owl"]), OTHER)
                        .unwrap_or_else(|message| message),
                    commands::control::restart_bots(Some(&["owl"]), OTHER)
                        .unwrap_or_else(|message| message),
                    commands::control::pause_bots(Some(&["owl"]), OTHER)
                        .unwrap_or_else(|message| message),
                    commands::control::unpause_bots(Some(&["owl"]), OTHER)
                        .unwrap_or_else(|message| message),
                ] {
                    assert_eq!(reply, not_found);
                }
                assert_eq!(
                    commands::control::send_bots_command(Some(&["owl"]), &["/help"], OTHER)
                        .unwrap_or_else(|message| message),
                    not_found
                );
                assert_eq!(
                    commands::accounts::delete_bot("owl", OTHER).unwrap_or_else(|message| message),
                    not_found
                );
                assert_eq!(
                    commands::queries::read_bot_log("owl", Some(-1), OTHER).unwrap_err(),
                    not_found
                );
                assert_eq!(
                    commands::accounts::begin_bot_login("owl", OTHER).unwrap_err(),
                    not_found
                );
                assert_eq!(
                    commands::accounts::rename_bot("owl", "other", OTHER)
                        .unwrap_or_else(|message| message),
                    not_found
                );
                assert_eq!(
                    commands::accounts::update_bot_token("owl", "test".into(), OTHER)
                        .unwrap_or_else(|message| message),
                    not_found
                );
                assert!(!std::path::Path::new(&counter).exists());
                assert!(bot.exists(), "unauthorized delete must not remove the bot");

                for caller in [OWNER, ADMIN] {
                    let reply = commands::control::start_bots(Some(&["owl"]), caller)
                        .unwrap_or_else(|message| message);
                    assert!(
                        reply.contains(&minecraft_fishingbot_manager_for_discord::__text!(
                            "startall_no_valid_accounts_with_missing",
                            1
                        )),
                        "{reply}"
                    );
                    assert_eq!(
                        commands::accounts::delete_bot("owl", caller)
                            .unwrap_or_else(|message| message),
                        minecraft_fishingbot_manager_for_discord::__text!(
                            "refusal_bot_running",
                            "owl"
                        )
                    );
                    assert_eq!(
                        commands::queries::read_bot_log("owl", Some(1), caller).unwrap_err(),
                        minecraft_fishingbot_manager_for_discord::__text!("bot_log_missing", "owl")
                    );
                    assert_eq!(
                        commands::accounts::begin_bot_login("owl", caller).unwrap_err(),
                        minecraft_fishingbot_manager_for_discord::__text!(
                            "bot_login_already_running",
                            "owl"
                        )
                    );
                }
            }
            "login_failure" | "login_await_failure" | "login_recover" => {
                let result = commands::accounts::begin_bot_login("duck", ADMIN);
                let reply = if mode == "login_await_failure" {
                    commands::accounts::finish_bot_login(
                        result.expect("device code should be found"),
                    )
                } else {
                    result.unwrap_err()
                };
                assert!(reply.contains("login screen error"), "{reply}");
                let bot = &config::ManagerConfig::get_or_init()
                    .paths
                    .bots_dir
                    .join(ADMIN.to_string())
                    .join("duck");
                let token = if mode == "login_recover" {
                    assert!(!bot.join("refreshToken.renewing").exists());
                    bot.join("refreshToken")
                } else {
                    assert!(!bot.join("refreshToken").exists());
                    bot.join("refreshToken.renewing")
                };
                assert_eq!(std::fs::read_to_string(token).unwrap(), "test token");
            }
            other => panic!("unexpected test mode {other}"),
        }
        return;
    }

    use std::os::unix::fs::PermissionsExt;

    let root = common::temp_dir("screen-query");
    let data = root.join("data");
    let bot = data.join("bots").join(ADMIN.to_string()).join("duck");
    let bin = root.join("bin");
    std::fs::create_dir_all(&bot).unwrap();
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::write(bot.join("refreshToken"), "test token").unwrap();
    let owner = bot.parent().unwrap();
    std::fs::create_dir_all(owner.join("goose")).unwrap();
    std::fs::write(owner.join("goose").join("refreshToken"), "test token").unwrap();
    std::fs::create_dir_all(owner.join("crane")).unwrap();

    let mut value: toml::Value = toml::from_str(common::example_config()).unwrap();
    value["paths"]["base_dir"] = toml::Value::String(data.to_str().unwrap().to_string());
    value["runtime"]["screen_prefix"] = toml::Value::String("lookup_".to_string());
    value["runtime"]["screen_operation_concurrency"] = toml::Value::Integer(2);
    value["startup_queue"]["bot_login_interval"] = toml::Value::Integer(1);
    for (table, field) in [
        ("startup_queue", "batch_login_interval"),
        ("timing", "check_grace"),
        ("timing", "stop_grace"),
        ("timing", "stop_settle"),
    ] {
        value[table][field] = toml::Value::Float(0.001);
    }
    let jar = value["paths"]["jar"].as_str().unwrap();
    std::fs::write(data.join(jar), b"test jar").unwrap();
    std::fs::write(
        root.join(common::TEST_CONFIG_FILE_NAME),
        toml::to_string(&value).unwrap(),
    )
    .unwrap();

    let screen = bin.join("screen");
    std::fs::write(
        &screen,
        r#"#!/bin/sh
wait_for_file() {
  attempts=0
  while [ ! -f "$1" ] && [ "$attempts" -lt 100 ]; do
    /bin/sleep 0.02
    attempts=$((attempts + 1))
  done
  [ -f "$1" ]
}
case "$FISHBOT_QUERY_FAILURE_TEST_CHILD" in
  status)
    if [ "$1" = "-S" ]; then
      for file in "$FISHBOT_BOT_PATH"/logs/*.log; do
        [ -f "$file" ] && printf '[2026] [INFO   ] Fishing status: unavailable\n' >> "$file"
      done
      exit 0
    fi
    printf x >> "$FISHBOT_SCREEN_COUNTER"
    printf 'There are screens on:\n\t123.lookup_duck\t(Detached)\n\t456.lookup_goose\t(Dead ???)\n\t789.lookup_crane\t(Detached)\n'
    exit 0 ;;
  startall_seconds)
    if [ "$1" = "-dmS" ]; then
      : > "$FISHBOT_SCREEN_COUNTER.launched"
      exit 0
    fi
    printf 'There are screens on:\n\t456.lookup_goose\t(Detached)\n'
    if [ -f "$FISHBOT_SCREEN_COUNTER.launched" ]; then
      printf '\t123.lookup_duck\t(Detached)\n'
    fi
    exit 0 ;;
  start_and_status_online|start_status_unavailable|start_status_timeout)
    if [ "$1" = "-dmS" ]; then
      for file in "$FISHBOT_BOT_PATH"/logs/*.log; do
        printf 'Welcome to the xxx server\n' >> "$file"
      done
      : > "$FISHBOT_SCREEN_COUNTER.launched"
      exit 0
    fi
    if [ "$1" = "-S" ]; then
      for file in "$FISHBOT_BOT_PATH"/logs/*.log; do
        [ -f "$file" ] || continue
        case "$FISHBOT_QUERY_FAILURE_TEST_CHILD" in
          start_status_unavailable) printf '[2026] [INFO   ] Fishing status: unavailable\n' >> "$file" ;;
          start_status_timeout) : ;;
          *) printf '[2026] [INFO   ] Fishing status: paused=false joined=true no_rod_available=false has_bobber=true last_fish=42\n' >> "$file" ;;
        esac
      done
      exit 0
    fi
    if [ -f "$FISHBOT_SCREEN_COUNTER.launched" ]; then
      printf 'There is a screen on:\n\t123.lookup_duck\t(Detached)\n'
      exit 0
    fi
    printf 'No Sockets found in /tmp/test.\n'
    exit 1 ;;
  status_transitions)
    if [ "$1" = "-S" ]; then
      read -r joined paused no_rod bobber last_fish < "$FISHBOT_SCREEN_COUNTER.state"
      if [ "$joined" = unavailable ]; then
        printf '[2026] [INFO   ] Fishing status: unavailable\n' >> "$FISHBOT_BOT_PATH/logs/9999-12-31-23-59-59.log"
      else
        printf '[2026] [INFO   ] Fishing status: paused=%s joined=%s no_rod_available=%s has_bobber=%s last_fish=%s\n' "$paused" "$joined" "$no_rod" "$bobber" "$last_fish" >> "$FISHBOT_BOT_PATH/logs/9999-12-31-23-59-59.log"
      fi
      exit 0
    fi
    printf 'There is a screen on:\n\t123.lookup_duck\t(Detached)\n'
    exit 0 ;;
  pauseall)
    case "$1" in
      -list)
        printf 'There are screens on:\n\t123.lookup_duck\t(Detached)\n\t222.lookup_falcon\t(Detached)\n\t456.lookup_goose\t(Dead ???)\n\t789.lookup_crane\t(Detached)\n\t999.lookup_owl\t(Detached)\n\t888.lookup_raven\t(Detached)\n'
        exit 0 ;;
      -S)
        if [ "$3" != "-X" ] || [ "$4" != "stuff" ]; then exit 2; fi
        printf '%s:%s' "$2" "$5" >> "$FISHBOT_SCREEN_COUNTER"
        case "$2" in
          lookup_goose) exit 1 ;;
          lookup_falcon) ;;
          lookup_owl)
            if [ -f "$FISHBOT_SCREEN_COUNTER.owl_unavailable" ]; then
              case "$5" in
                /status*)
                  printf '[2026] [INFO   ] Fishing status: unavailable\n' >> "$FISHBOT_BOT_PATH/../owl/logs/9999-12-31-23-59-59.log" ;;
              esac
            fi ;;
          lookup_duck|lookup_raven)
            name="${2#lookup_}"
            case "$5" in
              /pause*)
                if [ "$name" = duck ]; then state=true; else state=false; fi
                printf '%s\n' "$state" > "$FISHBOT_SCREEN_COUNTER.$name" ;;
              /unpause*)
                if [ "$name" = duck ]; then state=false; else state=true; fi
                printf '%s\n' "$state" > "$FISHBOT_SCREEN_COUNTER.$name" ;;
              /status*)
                state=false
                if [ -f "$FISHBOT_SCREEN_COUNTER.$name" ]; then
                  read -r state < "$FISHBOT_SCREEN_COUNTER.$name"
                fi
                log="$FISHBOT_BOT_PATH/../$name/logs/9999-12-31-23-59-59.log"
                if [ -f "$FISHBOT_SCREEN_COUNTER.rotate" ]; then
                  : > "$log"
                fi
                printf '[2026] [INFO   ] Fishing status: paused=%s joined=true no_rod_available=false has_bobber=true last_fish=0\n' "$state" >> "$log" ;;
              *) exit 2 ;;
            esac ;;
          *) exit 2 ;;
        esac
        exit 0 ;;
      *) exit 2 ;;
    esac ;;
  pauseall_empty) printf 'No Sockets found in /tmp/test.\n'; exit 1 ;;
  pauseall_recheck_error)
    if [ "$1" != "-list" ]; then exit 2; fi
    if [ -f "$FISHBOT_SCREEN_COUNTER" ]; then
      printf 'simulated recheck error\n' >&2
      exit 1
    fi
    : > "$FISHBOT_SCREEN_COUNTER"
    printf 'There is a screen on:\n\t123.lookup_duck\t(Detached)\n'
    exit 0 ;;
  pauseall_recheck_stopped)
    if [ "$1" = "-S" ]; then
      : > "$FISHBOT_SCREEN_COUNTER.sent"
      exit 0
    fi
    if [ "$1" != "-list" ]; then exit 2; fi
    if [ -f "$FISHBOT_SCREEN_COUNTER" ]; then
      printf 'No Sockets found in /tmp/test.\n'
      exit 1
    fi
    : > "$FISHBOT_SCREEN_COUNTER"
    printf 'There is a screen on:\n\t123.lookup_duck\t(Detached)\n'
    exit 0 ;;
  routing_permissions)
    printf x >> "$FISHBOT_SCREEN_COUNTER"
    printf 'There is a screen on:\n\t123.lookup_owl\t(Detached)\n'
    exit 0 ;;
  anti_afk_timestamp)
    case "$1" in
      -version) printf 'Screen version 5.0.2\n'; exit 0 ;;
      -list) printf 'There is a screen on:\n\t123.lookup_duck\t(10/29/26 21:40:59)\t(Detached)\n'; exit 0 ;;
      -S)
        if [ "$2" != "123.lookup_duck" ] || [ "$3" != "-X" ] || [ "$4" != "stuff" ]; then
          printf 'unexpected screen invocation: %s %s %s %s\n' "$1" "$2" "$3" "$4" >&2
          exit 1
        fi
        printf '%s' "$5" >> "$FISHBOT_SCREEN_COUNTER"
        exit 0 ;;
      *) exit 2 ;;
    esac ;;
  permanent_failure|permanent_failure_logged|permanent_failure_logger_disabled|signal_without_context)
    if [ "$1" = "-X" ]; then
      : > "$FISHBOT_SCREEN_COUNTER.stopping"
      exit 0
    fi
    if [ -f "$FISHBOT_SCREEN_COUNTER.stopping" ]; then
      printf 'No Sockets found in /tmp/test.\n'
      exit 1
    fi
    printf 'There is a screen on:\n\t123.lookup_duck\t(Detached)\n'
    exit 0 ;;
  permanent_failure_cleanup_error) printf 'simulated cleanup failure\n' >&2; exit 1 ;;
  failure) printf 'simulated screen query error\n' >&2; exit 1 ;;
  empty) printf 'No Sockets found in /tmp/test.\n'; exit 1 ;;
  race)
    if [ -f "$FISHBOT_SCREEN_COUNTER" ]; then
      printf x >> "$FISHBOT_SCREEN_COUNTER"
      printf 'No Sockets found in /tmp/test.\n'
      exit 1
    fi
    printf x > "$FISHBOT_SCREEN_COUNTER"
    printf 'There is a screen on:\n\t123.lookup_duck\t(Detached)\n'
    exit 0 ;;
  verify_failure)
    if [ "$1" = "-dmS" ]; then
      : > "$FISHBOT_SCREEN_COUNTER.launched"
      exit 0
    fi
    if [ -f "$FISHBOT_SCREEN_COUNTER.launched" ]; then
      printf 'verification screen error\n' >&2
      exit 1
    fi
    printf 'No Sockets found in /tmp/test.\n'
    exit 1 ;;
  stop_failure|restart_failure)
    if [ "$1" = "-dmS" ]; then
      : > "$FISHBOT_SCREEN_COUNTER.launched"
      exit 0
    fi
    if [ "$1" = "-X" ]; then
      : > "$FISHBOT_SCREEN_COUNTER.stopping"
      exit 0
    fi
    if [ -f "$FISHBOT_SCREEN_COUNTER.stopping" ]; then
      printf 'stop screen error\n' >&2
      exit 1
    fi
    printf 'There is a screen on:\n\t123.lookup_duck\t(Detached)\n'
    exit 0 ;;
  stop_parallel_stages)
    case "$1" in
      -list)
        if [ -f "$FISHBOT_SCREEN_COUNTER.quit_started" ]; then
          if [ ! -f "$FISHBOT_SCREEN_COUNTER.quit_duck_done" ] || [ ! -f "$FISHBOT_SCREEN_COUNTER.quit_goose_done" ]; then
            printf 'final snapshot ran before all quits completed\n' >&2
            exit 1
          fi
          printf 'No Sockets found in /tmp/test.\n'
          exit 1
        fi
        if [ -f "$FISHBOT_SCREEN_COUNTER.signal_started" ]; then
          if [ ! -f "$FISHBOT_SCREEN_COUNTER.duck_done" ] || [ ! -f "$FISHBOT_SCREEN_COUNTER.goose_done" ] || [ ! -f "$FISHBOT_SCREEN_COUNTER.crane_done" ]; then
            printf 'snapshot ran before all signals completed\n' >&2
            exit 1
          fi
          printf 'There are screens on:\n\t123.lookup_duck\t(Detached)\n\t456.lookup_goose\t(Detached)\n'
          exit 0
        fi
        printf 'There are screens on:\n\t123.lookup_duck\t(Detached)\n\t456.lookup_goose\t(Detached)\n\t789.lookup_crane\t(Detached)\n'
        exit 0 ;;
      -X)
        case "$4:$3" in
          stuff:lookup_duck|stuff:lookup_goose|stuff:lookup_crane)
            : > "$FISHBOT_SCREEN_COUNTER.signal_started"
            name="${3#lookup_}"
            : > "$FISHBOT_SCREEN_COUNTER.signal_${name}_started"
            case "$name" in
              duck) peer=goose ;;
              goose) peer=duck ;;
              *) peer= ;;
            esac
            if [ -n "$peer" ] && ! wait_for_file "$FISHBOT_SCREEN_COUNTER.signal_${peer}_started"; then
              printf 'stop signals did not run concurrently\n' >&2
              exit 1
            fi
            /bin/sleep 0.05
            : > "$FISHBOT_SCREEN_COUNTER.${name}_done"
            exit 0 ;;
          quit:lookup_duck|quit:lookup_goose)
            : > "$FISHBOT_SCREEN_COUNTER.quit_started"
            name="${3#lookup_}"
            : > "$FISHBOT_SCREEN_COUNTER.quit_${name}_started"
            if [ "$name" = duck ]; then peer=goose; else peer=duck; fi
            if ! wait_for_file "$FISHBOT_SCREEN_COUNTER.quit_${peer}_started"; then
              printf 'force quits did not run concurrently\n' >&2
              exit 1
            fi
            /bin/sleep 0.05
            : > "$FISHBOT_SCREEN_COUNTER.quit_${name}_done"
            exit 0 ;;
          quit:*)
            : > "$FISHBOT_SCREEN_COUNTER.unexpected_quit"
            exit 1 ;;
          *) exit 2 ;;
        esac ;;
      *) exit 2 ;;
    esac ;;
  restart_no_token)
    if [ "$1" != "-list" ]; then
      : > "$FISHBOT_SCREEN_COUNTER.unexpected"
      exit 2
    fi
    printf 'There is a screen on:\n\t123.lookup_crane\t(Detached)\n'
    exit 0 ;;
  restartall_already_running)
    case "$1" in
      -X) : > "$FISHBOT_SCREEN_COUNTER.stopping"; exit 0 ;;
      -list)
        if [ -f "$FISHBOT_SCREEN_COUNTER.stopping" ] && [ ! -f "$FISHBOT_SCREEN_COUNTER.stopped" ]; then
          if [ -f "$FISHBOT_SCREEN_COUNTER.grace" ]; then
            : > "$FISHBOT_SCREEN_COUNTER.stopped"
          else
            : > "$FISHBOT_SCREEN_COUNTER.grace"
          fi
          printf 'No Sockets found in /tmp/test.\n'; exit 1
        fi
        printf 'There is a screen on:\n\t123.lookup_duck\t(Detached)\n'; exit 0 ;;
      *) exit 2 ;;
    esac ;;
  restart_success|restartall_success|restart_unconfirmed|restartall_unconfirmed)
    if [ "$1" = "-dmS" ]; then
      case "$FISHBOT_QUERY_FAILURE_TEST_CHILD" in
        *unconfirmed*)
          for file in "$FISHBOT_BOT_PATH"/logs/*.log; do printf 'initializing\n' > "$file"; done ;;
        *)
          for file in "$FISHBOT_BOT_PATH"/logs/*.log; do printf 'Welcome to the xxx server\n' >> "$file"; done ;;
      esac
      : > "$FISHBOT_SCREEN_COUNTER.launched"
      exit 0
    fi
    if [ "$1" = "-X" ]; then
      : > "$FISHBOT_SCREEN_COUNTER.stopping"
      exit 0
    fi
    if [ "$1" = "-S" ]; then
      case "$FISHBOT_QUERY_FAILURE_TEST_CHILD" in
        *unconfirmed*) joined=false ;;
        *) joined=true ;;
      esac
      for file in "$FISHBOT_BOT_PATH"/logs/*.log; do
        [ -f "$file" ] && printf '[2026] [INFO   ] Fishing status: paused=false joined=%s no_rod_available=false has_bobber=false last_fish=0\n' "$joined" >> "$file"
      done
      exit 0
    fi
    if [ -f "$FISHBOT_SCREEN_COUNTER.stopping" ] && [ ! -f "$FISHBOT_SCREEN_COUNTER.launched" ]; then
      printf 'No Sockets found in /tmp/test.\n'
      exit 1
    fi
    printf 'There is a screen on:\n\t123.lookup_duck\t(Detached)\n'
    exit 0 ;;
  restart_start_failed)
    if [ "$1" = "-dmS" ]; then
      : > "$FISHBOT_SCREEN_COUNTER.launched"
      exit 0
    fi
    if [ "$1" = "-X" ]; then
      : > "$FISHBOT_SCREEN_COUNTER.stopping"
      exit 0
    fi
    if [ -f "$FISHBOT_SCREEN_COUNTER.stopping" ]; then
      printf 'No Sockets found in /tmp/test.\n'
      exit 1
    fi
    printf 'There is a screen on:\n\t123.lookup_duck\t(Detached)\n'
    exit 0 ;;
  start_dead|restart_dead|restartall_dead)
    if [ "$1" = "-dmS" ]; then
      for file in "$FISHBOT_BOT_PATH"/logs/*.log; do
        printf 'Welcome to the xxx server\n' >> "$file"
      done
      : > "$FISHBOT_SCREEN_COUNTER.launched"
      exit 0
    fi
    if [ "$1" = "-X" ]; then
      : > "$FISHBOT_SCREEN_COUNTER.stopping"
      exit 0
    fi
    if [ -f "$FISHBOT_SCREEN_COUNTER.launched" ]; then
      if [ -f "$FISHBOT_SCREEN_COUNTER.verified" ]; then
        printf 'There is a screen on:\n\t123.lookup_duck\t(Dead ???)\n'
      else
        : > "$FISHBOT_SCREEN_COUNTER.verified"
        printf 'There is a screen on:\n\t123.lookup_duck\t(Detached)\n'
      fi
      exit 0
    fi
    if [ "$FISHBOT_QUERY_FAILURE_TEST_CHILD" = "start_dead" ] || [ -f "$FISHBOT_SCREEN_COUNTER.stopping" ]; then
      printf 'No Sockets found in /tmp/test.\n'
      exit 1
    fi
    printf 'There is a screen on:\n\t123.lookup_duck\t(Detached)\n'
    exit 0 ;;
  login_failure|login_await_failure|login_recover)
    if [ "$1" = "-dmS" ]; then
      : > "$FISHBOT_SCREEN_COUNTER.launched"
      if [ "$FISHBOT_QUERY_FAILURE_TEST_CHILD" = "login_await_failure" ]; then
        for file in "$FISHBOT_BOT_PATH"/logs/*.log; do
          printf 'Please log in using the following code ABCD1234 at https://www.microsoft.com/link.\n' >> "$file"
        done
      fi
      exit 0
    fi
    if [ "$1" = "-X" ]; then
      : > "$FISHBOT_SCREEN_COUNTER.stopping"
      exit 0
    fi
    if [ "$FISHBOT_QUERY_FAILURE_TEST_CHILD" = "login_recover" ] && [ -f "$FISHBOT_SCREEN_COUNTER.stopping" ]; then
      printf 'No Sockets found in /tmp/test.\n'
      exit 1
    fi
    if [ -f "$FISHBOT_SCREEN_COUNTER.launched" ]; then
      printf 'login screen error\n' >&2
      exit 1
    fi
    printf 'No Sockets found in /tmp/test.\n'
    exit 1 ;;
  *) exit 2 ;;
esac
"#,
    )
    .unwrap();
    std::fs::set_permissions(&screen, std::fs::Permissions::from_mode(0o700)).unwrap();
    let executable = root.join("query-failures-test");
    std::fs::copy(std::env::current_exe().unwrap(), &executable).unwrap();

    let mut failures = Vec::new();
    for mode in [
        "game_config",
        "checkserver",
        "status",
        "startall_seconds",
        "start_and_status_online",
        "start_status_unavailable",
        "start_status_timeout",
        "status_transitions",
        "pauseall",
        "pauseall_empty",
        "pauseall_recheck_error",
        "pauseall_recheck_stopped",
        "anti_afk_timestamp",
        "failure",
        "empty",
        "missing",
        "race",
        "verify_failure",
        "stop_failure",
        "stop_parallel_stages",
        "restart_failure",
        "restart_no_token",
        "restartall_already_running",
        "restart_success",
        "restart_unconfirmed",
        "restartall_success",
        "restartall_unconfirmed",
        "restart_start_failed",
        "start_dead",
        "restart_dead",
        "restartall_dead",
        "login_failure",
        "login_await_failure",
        "login_recover",
        "routing_permissions",
        "permanent_failure",
        "permanent_failure_cleanup_error",
        "permanent_failure_logged",
        "permanent_failure_logger_disabled",
        "signal_without_context",
    ] {
        if mode.starts_with("login_") {
            let backup = bot.join("refreshToken.renewing");
            if backup.exists() {
                std::fs::remove_file(backup).unwrap();
            }
            std::fs::write(bot.join("refreshToken"), "test token").unwrap();
        }
        let output = std::process::Command::new(&executable)
            .args([
                "--exact",
                "screen_queries_login_and_anti_afk",
                "--nocapture",
            ])
            .env(CHILD, mode)
            .env(
                "FISHBOT_SCREEN_COUNTER",
                root.join(format!("counter-{mode}")),
            )
            .env("FISHBOT_BOT_PATH", &bot)
            .env(
                "PATH",
                if mode == "missing" {
                    root.join("missing-bin")
                } else {
                    bin.clone()
                },
            )
            .output()
            .expect("run isolated test process");
        let success = if mode.starts_with("permanent_failure") {
            let report_written = mode != "permanent_failure_logged"
                || std::fs::read_dir(root.join("logs"))
                    .unwrap()
                    .flatten()
                    .any(|entry| {
                        std::fs::read_to_string(entry.path())
                            .is_ok_and(|content| content.contains("test permanent failure"))
                    });
            let cleanup_observed = if mode == "permanent_failure_cleanup_error" {
                String::from_utf8_lossy(&output.stderr).contains("simulated cleanup failure")
            } else {
                root.join(format!("counter-{mode}.stopping")).is_file()
            };
            output.status.code() == Some(1)
                && String::from_utf8_lossy(&output.stderr).contains("test permanent failure")
                && cleanup_observed
                && report_written
        } else if mode == "signal_without_context" {
            let stderr = String::from_utf8_lossy(&output.stderr);
            output.status.code() == Some(0)
                && root.join(format!("counter-{mode}.stopping")).is_file()
                && stderr.contains("shutdown signal received, wrap-up")
        } else {
            output.status.success()
        };
        if !success {
            failures.push(format!(
                "{mode}:\n{}\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            ));
        }
    }
    common::remove_dir(&root);
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

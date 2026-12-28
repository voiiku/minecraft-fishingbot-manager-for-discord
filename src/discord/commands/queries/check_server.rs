//! `/checkserver`: queries this fishing server's resource usage.

use chrono::Local;
use sysinfo::{Disks, System};

use super::{format_uptime, process_elapsed_seconds};
use crate::runtime::config;
use crate::text::report::Report;

/// Collects CPU, memory, disk, uptime, and system time for a formatted report.
pub async fn check_server() -> Result<String, String> {
    // Only CPU and memory data are needed, avoiding the process list.
    let mut sys =
        System::new().map_err(|error| crate::text!("checkserver_system_failed", error))?;

    // Calculate CPU usage from two samples.
    sys.refresh_cpu_all();
    tokio::time::sleep(
        config::ManagerConfig::get_or_init()
            .constants
            .cpu_sample_interval,
    )
    .await;
    sys.refresh_cpu_all();

    let cpu_usage = sys.global_cpu_usage();

    sys.refresh_memory();
    let total_mem = sys.total_memory();
    let used_mem = sys.used_memory();
    let total_mem_mb = total_mem / (1024 * 1024);
    let used_mem_mb = used_mem / (1024 * 1024);
    let mem_usage_pct = if total_mem > 0 {
        (used_mem as f64 / total_mem as f64) * 100.0
    } else {
        0.0
    };

    // Aggregate disk capacity.
    let disks = Disks::new_with_refreshed_list()
        .map_err(|error| crate::text!("checkserver_disks_failed", error))?;
    let total_disk: u64 = disks.iter().map(|d| d.total_space()).sum();
    let available_disk: u64 = disks.iter().map(|d| d.available_space()).sum();
    let used_disk = total_disk.saturating_sub(available_disk);

    let disk_usage_pct = if total_disk > 0 {
        (used_disk as f64 / total_disk as f64) * 100.0
    } else {
        0.0
    };

    let system_time = Local::now()
        .format(
            config::ManagerConfig::get_or_init()
                .constants
                .display_timestamp_format,
        )
        .to_string();

    let uptime =
        System::uptime().map_err(|error| crate::text!("checkserver_uptime_failed", error))?;
    let mut report = Report::new(
        crate::runtime::config::ManagerConfig::get_or_init()
            .constants
            .max_reply_chars,
    );
    report.set_title(crate::text!("checkserver_title"));
    report.basics.push(crate::text!(
        "checkserver_cpu_usage",
        format!("{:.1}", cpu_usage)
    ));
    report
        .basics
        .push(memory_used_total(used_mem_mb, total_mem_mb));
    report.basics.push(crate::text!(
        "checkserver_memory_usage",
        format!("{:.1}", mem_usage_pct)
    ));
    report.basics.push(crate::text!(
        "checkserver_disk_usage",
        format!("{:.1}", disk_usage_pct)
    ));
    report
        .basics
        .push(crate::text!("checkserver_uptime", format_uptime(uptime)));
    if let Some(process_elapsed_secs) = process_elapsed_seconds(std::process::id()) {
        report.basics.push(crate::text!(
            "checkserver_process_uptime",
            format_uptime(process_elapsed_secs)
        ));
    }
    report
        .basics
        .push(crate::text!("checkserver_system_time", system_time));

    Ok(report.render())
}

fn memory_used_total(used_mb: u64, total_mb: u64) -> String {
    let (used, total, unit) = if total_mb >= 1024 {
        (
            format!("{:.1}", used_mb as f64 / 1024.0),
            format!("{:.1}", total_mb as f64 / 1024.0),
            "GB",
        )
    } else {
        (used_mb.to_string(), total_mb.to_string(), "MB")
    };
    crate::text!("checkserver_memory_used_total", used, total, unit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_totals_keep_units_and_precision_at_the_threshold() {
        config::load_test_config();
        assert_eq!(
            memory_used_total(512, 1023),
            "Memory used/total: 512 MB / 1023 MB"
        );
        assert_eq!(
            memory_used_total(512, 1024),
            "Memory used/total: 0.5 GB / 1.0 GB"
        );
    }
}

//! `/ping`: probes game-server connectivity and online player count.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::time::{Duration, Instant};

use craftping::{PROTOCOL_VERSION_NOT_SET, tokio::ping as craftping_ping};
use tokio::net::TcpStream;

use crate::runtime::config;
use crate::text::report::Report;

/// Probes a Minecraft server and returns a formatted report.
///
/// Uses the `[ping]` default when no target is given. Explicit targets must resolve to public
/// addresses; configured defaults are provided by operators and are trusted.
pub async fn ping_server(host: Option<&str>, port: Option<u16>) -> Result<String, String> {
    let ping_config = &config::ManagerConfig::get_or_init().ping;
    let target_host = host.unwrap_or(ping_config.default_ping_host.as_str());
    let target_port = port.unwrap_or(ping_config.default_ping_port);
    let timeout = Duration::from_millis(ping_config.timeout_ms);
    let require_public_target = host.is_some();

    let start = Instant::now();

    // Resolve once and reuse the result to prevent DNS rebinding.
    let target_addresses =
        match tokio::time::timeout(timeout, tokio::net::lookup_host((target_host, target_port)))
            .await
        {
            Ok(Ok(addresses)) => {
                let addresses: Vec<_> = addresses.collect();
                if addresses.is_empty() {
                    return Err(crate::text!(
                        "ping_connect_failed",
                        target_host,
                        target_port,
                        crate::text!("ping_no_address_reason")
                    ));
                }
                addresses
            }
            Ok(Err(e)) => {
                return Err(crate::text!(
                    "ping_connect_failed",
                    target_host,
                    target_port,
                    e
                ));
            }
            Err(_) => {
                return Err(crate::text!(
                    "ping_timeout",
                    target_host,
                    target_port,
                    crate::runtime::format_seconds(timeout)
                ));
            }
        };

    // Explicit user targets must be public; configured defaults are trusted.
    if require_public_target
        && target_addresses
            .iter()
            .any(|address| is_disallowed_target_ip(address.ip()))
    {
        return Err(crate::text!("ping_local_target", target_host, target_port));
    }

    let mut stream = None;
    let mut last_connect_error = None;
    for target_address in target_addresses {
        let remaining = timeout.saturating_sub(start.elapsed());
        match tokio::time::timeout(remaining, TcpStream::connect(target_address)).await {
            Ok(Ok(connected)) => {
                stream = Some(connected);
                break;
            }
            Ok(Err(error)) => last_connect_error = Some(error),
            Err(_) => {
                return Err(crate::text!(
                    "ping_timeout",
                    target_host,
                    target_port,
                    crate::runtime::format_seconds(timeout)
                ));
            }
        }
    }

    let Some(mut stream) = stream else {
        let reason = last_connect_error.map_or_else(
            || crate::text!("ping_connection_failed_reason").to_string(),
            |error| error.to_string(),
        );
        return Err(crate::text!(
            "ping_connect_failed",
            target_host,
            target_port,
            reason
        ));
    };

    // The handshake uses the remaining total timeout without specifying a protocol version.
    let remaining = timeout.saturating_sub(start.elapsed());
    match tokio::time::timeout(
        remaining,
        craftping_ping(
            &mut stream,
            target_host,
            target_port,
            PROTOCOL_VERSION_NOT_SET,
        ),
    )
    .await
    {
        Ok(Ok(response)) => {
            let latency = start.elapsed().as_millis();

            let mut report = Report::new(
                crate::runtime::config::ManagerConfig::get_or_init()
                    .constants
                    .max_reply_chars,
            );
            report.set_title(crate::text!("ping_title", target_host, target_port));
            report
                .basics
                .push(crate::text!("ping_status_online").to_string());
            report.basics.push(crate::text!(
                "ping_players",
                response.online_players,
                response.max_players
            ));
            report.basics.push(crate::text!("ping_latency", latency));

            Ok(report.render())
        }
        Ok(Err(e)) => Err(crate::text!(
            "ping_protocol_failed",
            target_host,
            target_port,
            e
        )),
        Err(_) => Err(crate::text!(
            "ping_timeout",
            target_host,
            target_port,
            crate::runtime::format_seconds(timeout)
        )),
    }
}

/// Checks whether an address is loopback, private, link-local, shared, or otherwise reserved.
fn is_disallowed_target_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => is_disallowed_ipv4(ip),
        IpAddr::V6(ip) => {
            is_disallowed_ipv6(ip) || ip.to_ipv4_mapped().is_some_and(is_disallowed_ipv4)
        }
    }
}

fn is_disallowed_ipv4(ip: Ipv4Addr) -> bool {
    let octets = ip.octets();

    ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_documentation()
        || ip.is_unspecified()
        || ip.is_multicast()
        || octets[0] == 0
        || (octets[0] == 100 && (64..=127).contains(&octets[1]))
        || (octets[0] == 198 && (octets[1] == 18 || octets[1] == 19))
        || (octets[0] == 192 && octets[1] == 0 && octets[2] == 0)
        || (octets[0] == 192 && octets[1] == 88 && octets[2] == 99)
        || octets[0] >= 240
}

fn is_disallowed_ipv6(ip: Ipv6Addr) -> bool {
    ip.is_loopback()
        || ip.is_unspecified()
        || ip.is_unique_local()
        || ip.is_unicast_link_local()
        || ip.is_multicast()
        || (ip.segments()[0] == 0x2001 && ip.segments()[1] == 0x0db8)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Local, private, link-local, multicast, and reserved addresses must be rejected.
    #[test]
    fn local_and_private_addresses_are_rejected() {
        for address in [
            "127.0.0.1",
            "10.0.0.1",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.1.1",
            "100.64.0.1",
            "198.18.0.1",
            "240.0.0.1",
            "0.0.0.0",
            "255.255.255.255",
            "::1",
            "fc00::1",
            "fe80::1",
            "2001:db8::1",
            "::ffff:127.0.0.1",
        ] {
            assert!(
                is_disallowed_target_ip(address.parse().expect("test address")),
                "{address} should be rejected"
            );
        }
    }

    /// Public unicast addresses must not be blocked by local-address rules.
    #[test]
    fn public_addresses_are_allowed() {
        for address in ["8.8.8.8", "1.1.1.1", "2001:4860:4860::8888"] {
            assert!(
                !is_disallowed_target_ip(address.parse().expect("test address")),
                "{address} should be allowed"
            );
        }
    }
}

use crate::services::quiet_program;
use reqwest::Client as HttpClient;
use std::{collections::HashSet, time::Duration};
#[cfg(target_os = "linux")]
use tokio::fs;
use tokio::time::timeout;

pub(crate) const BROWSER_PREVIEW_DISCOVERY_HTTP_TIMEOUT: Duration = Duration::from_millis(500);

/// `lsof` can wait for ever for a network drive that is gone.
const PORT_LIST_TIME: Duration = Duration::from_secs(5);

pub(crate) async fn discover_loopback_listening_ports(excluded_ports: &[u16]) -> Vec<u16> {
    let mut ports = HashSet::new();
    let excluded: HashSet<u16> = excluded_ports.iter().copied().collect();

    if let Some(output) = read_command_stdout("lsof", &["-nP", "-iTCP", "-sTCP:LISTEN"]).await {
        collect_ports_from_lsof(&output, &mut ports);
    }

    #[cfg(target_os = "linux")]
    {
        if let Ok(contents) = fs::read_to_string("/proc/net/tcp").await {
            collect_ports_from_linux_proc_net(&contents, false, &mut ports);
        }
        if let Ok(contents) = fs::read_to_string("/proc/net/tcp6").await {
            collect_ports_from_linux_proc_net(&contents, true, &mut ports);
        }
    }

    #[cfg(target_os = "windows")]
    {
        if let Some(output) = read_command_stdout("netstat", &["-ano"]).await {
            collect_ports_from_netstat(&output, &mut ports);
        }
    }

    let mut result = ports
        .into_iter()
        .filter(|port| !excluded.contains(port))
        .collect::<Vec<_>>();
    result.sort_unstable();
    result.dedup();
    result
}

pub(crate) async fn read_command_stdout(program: &str, args: &[&str]) -> Option<String> {
    let output = quiet_program(program).args(args).output();
    let output = timeout(PORT_LIST_TIME, output).await.ok()?.ok()?;
    if !output.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&output.stdout).into_owned())
}

pub(crate) fn collect_ports_from_lsof(output: &str, ports: &mut HashSet<u16>) {
    for line in output.lines() {
        if !line.contains("(LISTEN)") {
            continue;
        }
        let Some(address) = line
            .split(" TCP ")
            .nth(1)
            .and_then(|rest| rest.split_whitespace().next())
        else {
            continue;
        };
        if let Some(port) = parse_listening_socket_port(address) {
            ports.insert(port);
        }
    }
}

#[cfg(target_os = "linux")]
pub(crate) fn collect_ports_from_linux_proc_net(
    output: &str,
    is_ipv6: bool,
    ports: &mut HashSet<u16>,
) {
    for line in output.lines().skip(1) {
        let columns = line.split_whitespace().collect::<Vec<_>>();
        if columns.len() < 4 || columns[3] != "0A" {
            continue;
        }
        let Some((address_hex, port_hex)) = columns[1].split_once(':') else {
            continue;
        };
        if !linux_proc_address_is_loopback_or_any(address_hex, is_ipv6) {
            continue;
        }
        if let Ok(port) = u16::from_str_radix(port_hex, 16) {
            ports.insert(port);
        }
    }
}

#[cfg(target_os = "linux")]
pub(crate) fn linux_proc_address_is_loopback_or_any(value: &str, is_ipv6: bool) -> bool {
    if !is_ipv6 {
        return matches!(value, "00000000" | "0100007F");
    }

    matches!(
        value,
        "00000000000000000000000000000000"
            | "00000000000000000000000000000001"
            | "00000000000000000000000001000000"
    )
}

#[cfg(target_os = "windows")]
pub(crate) fn collect_ports_from_netstat(output: &str, ports: &mut HashSet<u16>) {
    for line in output.lines() {
        let columns = line.split_whitespace().collect::<Vec<_>>();
        if columns.len() < 4 {
            continue;
        }
        // The word for a socket that listens is in the language of the computer. Only such a
        // socket has nobody on the other side.
        if columns[0] != "TCP" || !columns[2].ends_with(":0") {
            continue;
        }
        if let Some(port) = parse_listening_socket_port(columns[1]) {
            ports.insert(port);
        }
    }
}

pub(crate) fn parse_listening_socket_port(value: &str) -> Option<u16> {
    let value = value.trim();
    if value.is_empty() {
        return None;
    }

    if let Some(rest) = value.strip_prefix('[') {
        let (host, remainder) = rest.split_once(']')?;
        let port = remainder.strip_prefix(':')?;
        if !is_loopback_listen_host(host) {
            return None;
        }
        return port.parse::<u16>().ok();
    }

    let (host, port) = value.rsplit_once(':')?;
    if !is_loopback_listen_host(host) {
        return None;
    }
    port.parse::<u16>().ok()
}

pub(crate) fn is_loopback_listen_host(host: &str) -> bool {
    matches!(
        host,
        "*" | "127.0.0.1" | "0.0.0.0" | "::1" | "::" | "localhost"
    )
}

/// The address at which a web server answers on this port. One that listens on `localhost` often
/// does so for IPv6 only.
pub(crate) async fn loopback_http_url(http: &HttpClient, port: u16) -> Option<String> {
    for host in ["127.0.0.1", "[::1]"] {
        let url = format!("http://{host}:{port}");
        let request = http
            .get(&url)
            .header("accept", "text/html,application/json,*/*");
        let answer = timeout(BROWSER_PREVIEW_DISCOVERY_HTTP_TIMEOUT, request.send()).await;
        if answer.is_ok_and(|answer| answer.is_ok()) {
            return Some(url);
        }
    }
    None
}

pub(crate) fn browser_preview_label_for_port(port: u16) -> String {
    match port {
        3000 => "Local dev server on :3000".to_string(),
        3001 => "Local dev server on :3001".to_string(),
        3002 => "Local dev server on :3002".to_string(),
        3003 => "Local dev server on :3003".to_string(),
        3004 => "Local dev server on :3004".to_string(),
        3005 => "Local dev server on :3005".to_string(),
        4173 => "Vite preview on :4173".to_string(),
        4200 => "Angular dev server on :4200".to_string(),
        4321 => "Metro / Expo web on :4321".to_string(),
        5000 => "Local dev server on :5000".to_string(),
        5173 => "Vite dev server on :5173".to_string(),
        5500 => "Live Server on :5500".to_string(),
        8000 => "Local dev server on :8000".to_string(),
        8080 => "Local dev server on :8080".to_string(),
        8081 => "Metro bundler on :8081".to_string(),
        _ => format!("Local dev server on :{port}"),
    }
}

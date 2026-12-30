//! The QR code that pairs a phone, printed where the bridge was started.

use crate::config::BridgeConfig;
use serde_json::json;
use std::io::Write;

pub(crate) fn is_unspecified_bind_host(host: &str) -> bool {
    matches!(
        host.trim().to_ascii_lowercase().as_str(),
        "0.0.0.0" | "::" | "[::]"
    )
}

pub(crate) fn format_host_for_url(host: &str) -> String {
    let trimmed = host.trim();
    if trimmed.contains(':') && !trimmed.starts_with('[') && !trimmed.ends_with(']') {
        return format!("[{}]", trimmed);
    }
    trimmed.to_string()
}

pub(crate) fn bridge_access_url(config: &BridgeConfig) -> Option<String> {
    if let Some(url) = config.connect_url.clone() {
        return Some(url);
    }

    if is_unspecified_bind_host(&config.host) {
        return None;
    }

    Some(format!(
        "http://{}:{}",
        format_host_for_url(&config.host),
        config.port
    ))
}

pub(crate) fn build_pairing_payload(config: &BridgeConfig) -> Option<String> {
    let bridge_token = config.auth_token.clone()?;
    let bridge_url = bridge_access_url(config)?;

    Some(
        json!({
            "type": "clawdex-bridge-pair",
            "bridgeUrl": bridge_url,
            "bridgeToken": bridge_token,
        })
        .to_string(),
    )
}

pub(crate) fn build_token_only_pairing_payload(config: &BridgeConfig) -> Option<String> {
    let bridge_token = config.auth_token.clone()?;

    Some(
        json!({
            "type": "clawdex-bridge-token",
            "bridgeToken": bridge_token,
        })
        .to_string(),
    )
}

pub(crate) fn flush_pairing_output() {
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().flush();
}

pub(crate) fn maybe_print_pairing_qr(config: &BridgeConfig) {
    if !config.show_pairing_qr {
        return;
    }

    if let Some(payload) = build_pairing_payload(config) {
        println!();
        println!("Bridge pairing QR (scan from mobile onboarding):");
        if let Err(error) = qr2term::print_qr(payload.as_bytes()) {
            eprintln!("failed to render pairing QR: {error}");
            flush_pairing_output();
            return;
        }
        println!("QR contains bridge URL + token for one-tap onboarding.");
        println!();
        flush_pairing_output();
        return;
    }

    let Some(payload) = build_token_only_pairing_payload(config) else {
        eprintln!("bridge token QR skipped because BRIDGE_AUTH_TOKEN is not set");
        flush_pairing_output();
        return;
    };

    println!();
    println!("Bridge token QR fallback (scan from mobile onboarding):");
    if let Err(error) = qr2term::print_qr(payload.as_bytes()) {
        eprintln!("failed to render pairing QR: {error}");
        flush_pairing_output();
        return;
    }
    println!(
        "Full pairing QR unavailable because no phone-connectable bridge URL was resolved. Enter URL manually in onboarding."
    );
    println!();
    flush_pairing_output();
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn build_pairing_payload_includes_url_and_token_for_connectable_host() {
        let config = BridgeConfig {
            show_pairing_qr: true,
            ..BridgeConfig::for_tests()
        };

        let payload = build_pairing_payload(&config).expect("pairing payload");
        let parsed: Value = serde_json::from_str(&payload).expect("valid json");

        assert_eq!(parsed["type"], "clawdex-bridge-pair");
        assert_eq!(parsed["bridgeUrl"], "http://127.0.0.1:8787");
        assert_eq!(parsed["bridgeToken"], "secret-token");
    }

    #[test]
    fn build_pairing_payload_uses_token_only_fallback_for_unspecified_bind_host() {
        let config = BridgeConfig {
            host: "0.0.0.0".to_string(),
            show_pairing_qr: true,
            ..BridgeConfig::for_tests()
        };

        assert!(build_pairing_payload(&config).is_none());

        let fallback = build_token_only_pairing_payload(&config).expect("token-only payload");
        let parsed: Value = serde_json::from_str(&fallback).expect("valid json");

        assert_eq!(parsed["type"], "clawdex-bridge-token");
        assert_eq!(parsed["bridgeToken"], "secret-token");
    }

    #[test]
    fn build_pairing_payload_prefers_connect_url_when_configured() {
        let config = BridgeConfig {
            connect_url: Some("https://octocat-8787.app.github.dev".to_string()),
            preview_connect_url: Some("https://octocat-8788.app.github.dev".to_string()),
            show_pairing_qr: true,
            ..BridgeConfig::for_tests()
        };

        let payload = build_pairing_payload(&config).expect("pairing payload");
        let parsed: Value = serde_json::from_str(&payload).expect("valid json");

        assert_eq!(parsed["type"], "clawdex-bridge-pair");
        assert_eq!(parsed["bridgeUrl"], "https://octocat-8787.app.github.dev");
        assert_eq!(parsed["bridgeToken"], "secret-token");
    }
}

//! `codex-rust-bridge agents --json`, which `clawdex agents` reads.

use serde_json::Value;
use std::{fs, process::Command};

#[test]
fn the_agents_are_listed_without_a_running_bridge() {
    let home = tempfile::tempdir().unwrap();
    let opencode = home.path().join(if cfg!(windows) {
        "opencode.cmd"
    } else {
        "opencode"
    });
    let script = if cfg!(windows) {
        "@echo opencode v2.6.7\r\n"
    } else {
        "#!/bin/sh\necho opencode v2.6.7\n"
    };
    fs::write(&opencode, script).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&opencode, fs::Permissions::from_mode(0o755)).unwrap();
    }

    let output = Command::new(env!("CARGO_BIN_EXE_codex-rust-bridge"))
        .args(["agents", "--json"])
        .env("HOME", home.path())
        .env("USERPROFILE", home.path())
        .env("SHELL", "/bin/sh")
        .env("BRIDGE_ENABLED_ENGINES", "opencode,claude,pi")
        .env("OPENCODE_CLI_BIN", &opencode)
        .env("CLAUDE_CLI_BIN", home.path().join("nowhere"))
        .env_remove("BRIDGE_AUTH_TOKEN")
        .output()
        .unwrap();
    let notes = String::from_utf8(output.stderr).unwrap();
    assert!(output.status.success(), "{notes}");
    assert!(notes.contains("BRIDGE_ENABLED_ENGINES names pi"), "{notes}");

    let list: Value = serde_json::from_slice(&output.stdout).unwrap();
    let agents = list["agents"].as_array().unwrap();
    let states: Vec<_> = agents
        .iter()
        .map(|agent| {
            (
                agent["id"].as_str().unwrap(),
                agent["state"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        states,
        [
            ("codex", "disabled"),
            ("opencode", "stopped"),
            ("claude", "notInstalled"),
            ("cursor", "disabled"),
        ]
    );
    assert_eq!(agents[1]["version"], "2.6.7");
}

//! The bridge as a program: what the start script, a service manager and the apps see of its start.

use std::{env, fs, path::Path, process::Stdio, time::Duration};
use tokio::{net::TcpListener, process::Command, time::timeout};

/// Far more than anything here takes.
const LIMIT: Duration = Duration::from_secs(60);

/// The bridge with an environment of its own, in an empty folder.
fn bridge(folder: &Path, port: u16) -> Command {
    fs::create_dir(folder.join("work")).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_codex-rust-bridge"));
    command
        .current_dir(folder)
        .env_clear()
        .env("PATH", env::var_os("PATH").unwrap_or_default())
        // Windows opens no connection without it.
        .envs(env::var_os("SystemRoot").map(|root| ("SystemRoot", root)))
        .env("HOME", folder)
        .env("USERPROFILE", folder)
        .env("BRIDGE_WORKDIR", folder.join("work"))
        .env("BRIDGE_STATE_DIR", folder.join("state"))
        .env("BRIDGE_PORT", port.to_string())
        .env("BRIDGE_AUTH_TOKEN", "secret-token")
        .env("BRIDGE_SHOW_PAIRING_QR", "false")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    command
}

#[tokio::test]
async fn a_bridge_whose_port_is_taken_ends_and_touches_nothing() {
    let folder = tempfile::tempdir().unwrap();
    let taken = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = taken.local_addr().unwrap();
    let bridge = bridge(folder.path(), address.port()).output();
    let ended = timeout(LIMIT, bridge).await.unwrap().unwrap();
    assert_eq!(ended.status.code(), Some(1));
    let errors = String::from_utf8(ended.stderr).unwrap();
    let start = format!("failed to bind {address}: ");
    assert!(errors.starts_with(&start), "{errors}");
    assert_eq!(errors.lines().count(), 1, "{errors}");
    // The files belong to the bridge that runs. Agents are started after they were opened.
    assert!(!folder.path().join("state").exists());
}

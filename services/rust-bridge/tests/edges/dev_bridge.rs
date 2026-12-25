//! `clawdex dev-bridge`, which the tests of the apps talk to.

use super::{new_apps::phone, *};
#[tokio::test]
async fn the_bridge_for_developers_starts_and_answers_by_the_first_word() {
    let mut computer = Computer::with_agent("codex", &[]);
    // It would build what this test runs with.
    let built = [
        ("codex-rust-bridge", env!("CARGO_BIN_EXE_codex-rust-bridge")),
        ("scripted_agent", env!("CARGO_BIN_EXE_scripted_agent")),
    ];
    let lines = built
        .map(|(name, path)| json!({ "target": { "name": name }, "executable": path }).to_string());
    // Not beside the `node` that plays Codex.
    fs::create_dir(computer.path("bin")).unwrap();
    computer.program(
        "bin/cargo",
        &format!("cat <<'END'\n{}\nEND", lines.join("\n")),
    );
    let path = env::var("PATH").unwrap_or_default();
    let clawdex = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../bin/clawdex.js");
    let mut dev = Command::new("node")
        .arg(clawdex)
        .arg("dev-bridge")
        .env("PATH", format!("{}:{path}", computer.path("bin").display()))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let mut output = BufReader::new(dev.stdout.take().unwrap());
    let mut line = String::new();
    timeout(LIMIT, output.read_line(&mut line))
        .await
        .unwrap()
        .unwrap();
    let started: Value = serde_json::from_str(&line).unwrap();
    let address = started["url"].as_str().unwrap();
    computer.address = address.trim_start_matches("http://").to_string();
    computer.token = started["token"].as_str().unwrap().to_string();

    let mut phone = phone(&computer).await;
    let hello = phone.heard[0]["result"].clone();
    assert_eq!(hello["defaultAgentId"], "scripted", "{hello}");
    let new = json!({
        "createId": "create", "agentId": "scripted", "cwd": hello["bridge"]["root"], "options": {},
        "message": { "messageId": "first", "content": [{ "type": "text", "text": "approval please" }] },
    });
    let made = phone.ask("session.create", new).await;
    assert!(made["result"].is_object(), "{made}");
    let asks = |frame: &Value| frame["params"]["request"]["state"] == "open";
    if !phone.heard.iter().any(asks) {
        phone.until(asks).await;
    }

    dev.stdin.take();
    let ended = timeout(LIMIT, dev.wait()).await.unwrap().unwrap();
    assert_eq!(ended.code(), Some(0));
}

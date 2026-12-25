//! Folders whose own settings the person must trust, for an agent that keeps no record of its own.

use super::*;
use crate::core::model::AgentState;
use std::path::PathBuf;

fn opencode() -> AgentId {
    AgentId("opencode".to_string())
}

/// The answer to every folder of the project `/work/app` until somebody trusts it.
fn untrusted() -> CoreError {
    CoreError::new(ErrorCode::FolderUntrusted, "Do you trust it?")
        .with(|data| data.root = Some("/work/app".to_string()))
}

fn list(bridge: &Bridge, agent: AgentId, sessions: &[(&str, &str)]) {
    let row = |(id, cwd): &(&str, &str)| json!({ "sessionId": id, "cwd": cwd, "title": "A title" });
    bridge.registry.listed(AgentSessions {
        agent_id: agent,
        sessions: sessions.iter().map(row).collect(),
    });
}

fn create(bridge: &Bridge, agent_id: AgentId, cwd: &str) -> Reply<NewSession> {
    bridge.registry.create(CreateSession {
        create_id: cwd.to_string(),
        agent_id,
        cwd: PathBuf::from(cwd),
        options: Vec::new(),
        message: None,
    })
}

fn run(bridge: &Bridge) -> Arc<FakeConn> {
    let conn = FakeConn::new("opencode", 1, InitInfo::default());
    bridge.agents.run(conn.clone());
    conn
}

#[tokio::test(start_paused = true)]
async fn a_project_where_the_person_used_the_agent_before_is_trusted() {
    let bridge = Bridge::start();
    let conn = run(&bridge);
    bridge.agents.refuse_folders(Some(untrusted()));
    // Right after the start the list is still to come.
    let reply = tokio::spawn(create(&bridge, opencode(), "/work/app/api"));
    conn.expect_nothing().await;
    list(&bridge, opencode(), &[("a", "/work/app/web")]);
    let call = conn.expect("session/new").await;
    assert_eq!(call.params["cwd"], "/work/app/api");
    call.answer(json!({ "sessionId": "s" }));
    reply.await.unwrap().unwrap();
    let folder = Path::new("/work/app/api");
    assert_eq!(bridge.agents.trusted_by_sessions(), [folder]);
}

#[tokio::test(start_paused = true)]
async fn a_project_that_is_new_to_the_agent_is_asked_about() {
    let bridge = Bridge::start();
    let conn = run(&bridge);
    bridge.agents.refuse_folders(Some(untrusted()));
    let codex = AgentId("codex".to_string());
    // Sessions beside the project, around it, and in it but of another agent.
    list(&bridge, codex.clone(), &[("c", "/work/app")]);
    let around = [("a", "/work/app-2"), ("b", "/work")];
    list(&bridge, opencode(), &around);
    let refused = create(&bridge, opencode(), "/work/app").await;
    assert_eq!(refused.unwrap_err(), untrusted());
    // Codex keeps a record of its own, so its sessions say nothing.
    let refused = create(&bridge, codex, "/work/app").await;
    assert_eq!(refused.unwrap_err(), untrusted());
    conn.expect_nothing().await;
    assert!(bridge.agents.trusted_by_sessions().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_chat_from_the_phone_says_nothing_about_settings_that_came_later() {
    let bridge = Bridge::start();
    let conn = run(&bridge);
    let reply = create(&bridge, opencode(), "/work/app");
    let call = conn.expect("session/new").await;
    call.answer(json!({ "sessionId": "s" }));
    let made = reply.await.unwrap();
    // The agent names it as it names those that the person made.
    list(&bridge, opencode(), &[("s", "/work/app")]);
    bridge.agents.refuse_folders(Some(untrusted()));
    let params = || {
        let registry = &bridge.registry;
        registry.folder_params(&opencode(), "/work/app", Some("s"))
    };
    assert_eq!(params().unwrap_err(), untrusted());
    let refused = create(&bridge, opencode(), "/work/app/api").await;
    assert_eq!(refused.unwrap_err(), untrusted());

    let trusted = bridge
        .agents
        .trust_folder(&opencode(), Path::new("/work/app"));
    trusted.unwrap();
    let expected = json!({ "sessionId": "s", "cwd": "/work/app", "mcpServers": [] });
    assert_eq!(params().unwrap(), expected);
    assert_eq!(made.id.0, "opencode:s");
}

#[tokio::test(start_paused = true)]
async fn without_a_list_the_person_is_asked() {
    let bridge = Bridge::start();
    let _conn = run(&bridge);
    bridge.agents.refuse_folders(Some(untrusted()));
    bridge.set_agent("opencode", |view| view.state = AgentState::NotInstalled);
    let refused = create(&bridge, opencode(), "/work/app").await;
    assert_eq!(refused.unwrap_err(), untrusted());
}

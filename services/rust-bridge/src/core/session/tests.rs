//! What a test outside cannot bring about. Everything else about the actor is in `tests/actor.rs`.

use super::*;
use crate::{
    acp::agent::InitInfo,
    clock::Clock,
    core::{
        api::{AgentSessions, Message},
        hub::Hub,
        model::{AgentId, Delivery, Disposition, SessionId},
        registry::Registry,
    },
    state_dir::StateDir,
    testing::{FakeAgents, FakeConn},
};
use serde_json::json;

const NOW: i64 = 1_798_190_400_000;

fn message(force: bool) -> Outgoing {
    Outgoing {
        message: Message {
            id: Some("m1".to_string()),
            content: Vec::new(),
        },
        delivery: Delivery::Auto,
        force,
        options: Vec::new(),
        keep: false,
    }
}

/// OpenCode does not refuse a session that another program works in.
#[tokio::test(start_paused = true)]
async fn q1_a_chat_that_another_program_works_in_is_not_written_to_unasked() {
    for (age, is_refused) in [(59_000, true), (60_000, false)] {
        let folder = tempfile::tempdir().unwrap();
        let hub = Hub::new();
        let agents = FakeAgents::new(hub.clone());
        let state = StateDir::at(folder.path().join("state")).unwrap();
        let clock: Clock = Arc::new(|| NOW);
        let uploads = folder.path().join("uploads");
        let load = loader(uploads.clone());
        let registry = Registry::start(agents.clone(), hub, state, clock, load);
        let init = InitInfo {
            resume: true,
            ..InitInfo::default()
        };
        let conn = FakeConn::new("opencode", 1, init);
        agents.run(conn.clone());
        registry.listed(AgentSessions {
            agent_id: AgentId("opencode".to_string()),
            sessions: vec![json!({ "sessionId": "s1", "cwd": "/work", "title": "A title" })],
        });

        let (calls, waiting) = mpsc::unbounded_channel();
        let bytes = Arc::new(AtomicUsize::new(0));
        let own_calls = (calls.clone(), waiting);
        let id = SessionId("opencode:s1".to_string());
        let actor = Actor::new(registry, &id, None, own_calls, bytes.clone(), uploads);
        let mut actor = actor.unwrap();
        actor.timeline.session_mut().row.elsewhere_at = Some(NOW - age);
        tokio::spawn(actor.run());
        let session = Session { calls, bytes };

        if is_refused {
            let error = session.send(message(false)).await.unwrap_err();
            assert_eq!(error.code(), ErrorCode::SessionActiveElsewhere);
            assert_eq!(error.data.elsewhere_at, Some(NOW - age));
            conn.expect_nothing().await;
        }
        // The person was asked, or there is nothing to ask.
        let sent = session.send(message(is_refused));
        conn.expect("session/resume").await.answer(json!({}));
        assert_eq!(sent.await.unwrap().disposition, Disposition::Started);
    }
}

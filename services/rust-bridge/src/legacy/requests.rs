//! Approvals and questions: their lists, and the answers of a person (docs/legacy-contract.md,
//! section 8).

use super::{
    app::{response, Answer, Failure},
    approvals::{answers_to_answer, decision_to_answer, pending_approval, pending_user_input},
    Edge,
};
use crate::{
    core::{
        error::CoreError,
        model::{Request, RequestKind, RequestState, ResolvingClient},
    },
    error::BridgeError,
};
use serde_json::{json, Value};

/// The open ones of the visible threads, the newest first.
pub(super) fn list(edge: &Edge, approvals: bool) -> Answer {
    let open = edge.core.open_requests(usize::MAX).into_iter().rev();
    let open = open.filter(|request| is_approval(request) == approvals);
    Answer::Json(open.filter_map(|request| shown(edge, &request)).collect())
}

/// A request as the apps know it. `None` when they do not get to see it.
fn shown(edge: &Edge, request: &Request) -> Option<Value> {
    let session = request.session_id.as_ref()?;
    let profile = edge.profile_of(session)?;
    match is_approval(request) {
        true => pending_approval(request, &edge.core.row(session)?.cwd, profile),
        false => pending_user_input(request),
    }
}

fn is_approval(request: &Request) -> bool {
    request.kind != RequestKind::Question
}

/// Answers `bridge/approvals/resolve` or `bridge/userInput/resolve`. The response, the frame that
/// takes the request from the screen and the next request of the thread leave in this order.
pub(super) async fn resolve(edge: &Edge, app: u64, call: &Value, params: Value, approval: bool) {
    let Some(id) = params["id"].as_str() else {
        let error = BridgeError::invalid_params("missing field `id`");
        return edge.told().send(app, response(call, Err(error.into())));
    };
    let request = edge.core.request(id);
    let request = request.filter(|request| is_approval(request) == approval);
    let thread = json!(request.as_ref().map(|request| &request.session_id));
    let hold = edge.told().answering(id, thread, approval);
    let result = match &request {
        Some(request) if request.state == RequestState::Open => {
            answer(edge, request, &params).await
        }
        _ => Err(None),
    };
    let counted = result.is_ok();
    let now = edge.core.request(id);
    let is_open = now.is_some_and(|request| request.state == RequestState::Open);
    let unknown = matches!(result, Err(None));

    let mut told = edge.told();
    let result = result.map_err(|error| error.unwrap_or_else(|| not_found(approval)));
    told.send(app, response(call, result));
    if unknown || (approval && !counted) {
        // The banner has lost its buttons with the tap, and a question has no way out.
        told.close(app, id, request.as_ref(), approval);
    }
    told.answered(hold, counted);
    if approval && !counted && is_open {
        told.ask_one_again(app, id);
    }
}

/// `Err(None)`: the request was closed in the meantime.
async fn answer(edge: &Edge, request: &Request, params: &Value) -> Result<Answer, Option<Failure>> {
    let known = shown(edge, request).ok_or(None)?;
    let session = request.session_id.as_ref().ok_or(None)?;
    let profile = edge.profile_of(session).ok_or(None)?;
    let failure = |error: CoreError| Some(error.into());
    let decision = &params["decision"];
    let answer = match is_approval(request) {
        true => decision_to_answer(decision, request, profile),
        false => answers_to_answer(&params["answers"], request),
    };
    let answer = answer.map_err(failure)?;
    let row = edge.core.row(session);
    let turn = row.and_then(|row| row.active_turn_id);
    let by = ResolvingClient {
        name: "Clawdex".to_string(),
        device_id: None,
    };
    let resolved = edge.core.resolve(&request.id, answer, by).await;
    if !resolved.map_err(failure)?.applied {
        return Err(None);
    }
    if matches!(decision.as_str(), Some("cancel" | "abort")) && turn == request.turn_id {
        // The answer counts whatever comes of this.
        if let Err(error) = edge.core.session(session).stop().await {
            eprintln!("{} was not stopped: {}", session.0, error.message);
        }
    }
    Ok(Answer::Json(match is_approval(request) {
        true => json!({ "ok": true, "approval": known, "decision": decision }),
        false => json!({ "ok": true, "request": known }),
    }))
}

fn not_found(approval: bool) -> Failure {
    let (message, word) = match approval {
        true => ("Approval not found.", "approval_not_found"),
        false => ("Question not found.", "user_input_not_found"),
    };
    let data = json!({ "error": word });
    Failure(json!({ "code": -32004, "message": message, "data": data }))
}

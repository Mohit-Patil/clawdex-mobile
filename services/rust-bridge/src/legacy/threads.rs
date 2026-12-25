//! Threads, turns and the queue (docs/legacy-contract.md, sections 4 and 6).

use super::{
    app::{Answer, Failure, Later},
    project::{current_settings, policy_to_options, queue_state, thread, thread_with_turns},
    Edge,
};
use crate::{
    core::{
        api::{CreateSession, Message, OptionChange, Outgoing, QueueChange, SessionApi, Whole},
        error::{CoreError, Result as CoreResult},
        model::{
            AgentId, AgentOptions, ContentBlock, Delivery, Disposition, ErrorCode, HistoryState,
            ItemBody, Request, RequestState, Rev, SendResult, SessionDetail, SessionId, ShownBlock,
        },
    },
    error::BridgeError,
    id::new_id,
    paths::Purpose,
    services::{blocking, uploads::shown},
};
use serde_json::{json, Value};
use std::{
    collections::VecDeque,
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError},
};

type Started = Result<Later, Failure>;

/// Threads whose last answer to `thread/read` is kept. An app asks again every few seconds for the
/// one on its screen.
const READ: usize = 8;

/// What `thread/read` answered last, as text.
#[derive(Default)]
pub(super) struct LastRead(Mutex<VecDeque<(SessionId, Rev, Arc<str>)>>);

/// Does what has to happen in the turn of the request. The rest only waits for an answer. `None`
/// for a method that is not one of these.
pub(super) async fn start(
    edge: &Arc<Edge>,
    app: u64,
    method: &str,
    params: &Value,
) -> Option<Started> {
    Some(match method {
        "thread/start" => create(edge, params).await,
        "thread/read" => read(edge, params),
        "thread/resume" => resume(edge, params),
        "thread/name/set" => rename(edge, params),
        "thread/fork" => fork(edge, params),
        "review/start" => review(edge, params).await,
        "thread/compact/start" => compact(edge, params).await,
        "turn/start" => turn(edge, params).await,
        "turn/steer" => steer_turn(edge, params).await,
        "turn/interrupt" => interrupt(edge, params),
        "bridge/thread/queue/read" => read_queue(edge, params),
        "bridge/thread/queue/send" => queue(edge, params).await,
        "bridge/thread/queue/steer" => change_queue(edge, params, QueueChange::Steer),
        "bridge/thread/queue/cancel" => change_queue(edge, params, QueueChange::Remove),
        "model/list" => {
            let (edge, params) = (edge.clone(), params.clone());
            Ok(later(super::methods::models(edge, params)))
        }
        "bridge/thread/list/stream/start" => super::methods::start_list(edge, app, params),
        _ => return None,
    })
}

fn later(
    answer: impl std::future::Future<Output = Result<Answer, Failure>> + Send + 'static,
) -> Later {
    Box::pin(answer)
}

pub(super) fn invalid(message: &str) -> Failure {
    BridgeError::invalid_params(message).into()
}

fn refused(message: &str) -> Failure {
    BridgeError::server(message).into()
}

/// The thread that a request names. An id without an agent belongs to the default agent.
pub(super) fn session_id(edge: &Edge, params: &Value) -> Result<SessionId, Failure> {
    let id = params["threadId"].as_str().map_or("", str::trim);
    if id.is_empty() {
        return Err(invalid("threadId must not be empty"));
    }
    if !id.contains(':') {
        let agent = edge.default_agent()?;
        return Ok(SessionId(format!("{}:{id}", agent.0)));
    }
    let id = SessionId(id.to_string());
    let agent = id.parse().map(|(agent, _)| agent);
    if agent
        .as_ref()
        .is_some_and(|agent| edge.profile(agent).is_some())
    {
        return Ok(id);
    }
    if agent.is_some_and(|agent| edge.agents.profile(&agent).is_some()) {
        let message = "This chat is not on the computer any more.";
        return Err(CoreError::new(ErrorCode::NotFound, message).into());
    }
    Err(invalid(&format!(
        "There is no agent for the chat {}.",
        id.0
    )))
}

async fn create(edge: &Arc<Edge>, params: &Value) -> Started {
    let agent = match params["engine"].as_str() {
        Some(engine) => AgentId(engine.to_string()),
        None => edge.default_agent()?,
    };
    let Some(profile) = edge.profile(&agent) else {
        let view = edge.agents.view(&agent);
        let name = view.map_or(agent.0, |view| view.name);
        let message = format!("{name} is turned off on this bridge.");
        return Err(CoreError::new(ErrorCode::AgentDisabled, message).into());
    };
    let cwd = match params["cwd"].as_str().filter(|cwd| !cwd.trim().is_empty()) {
        Some(cwd) => folder(edge, PathBuf::from(cwd)).await?,
        None => edge.services.paths.root().to_path_buf(),
    };
    let created = edge.core.create(CreateSession {
        create_id: new_id("c", crate::clock::now()),
        agent_id: agent,
        cwd,
        options: policy_to_options(params, profile),
        message: None,
    });
    let edge = edge.clone();
    Ok(later(async move {
        let id = created.await?.id;
        let session = edge.core.session(&id).detail().await?;
        let mut thread = thread(&session.row);
        thread["turns"] = json!([]);
        with_settings(&edge, &session, json!({ "thread": thread }))
    }))
}

async fn folder(edge: &Edge, cwd: PathBuf) -> CoreResult<PathBuf> {
    let (rules, in_session) = (edge.services.paths.clone(), edge.in_session());
    blocking(move || rules.check(&cwd, Purpose::SessionCwd, &in_session)).await
}

/// Adds the model and the effort that the app shows for the thread.
fn with_settings(
    edge: &Edge,
    session: &SessionDetail,
    mut answer: Value,
) -> Result<Answer, Failure> {
    let agent = &session.row.agent_id;
    let settings = edge.profile(agent).map(|profile| {
        let last = edge.agents.last_options(agent).unwrap_or(NOTHING);
        match session.options.is_empty() {
            true => current_settings(&last.options, profile),
            false => current_settings(&session.options, profile),
        }
    });
    let (model, effort) = settings.map_or((None, None), |now| (now.model, now.effort));
    answer["model"] = json!(model);
    answer["reasoningEffort"] = json!(effort);
    Ok(Answer::Json(answer))
}

const NOTHING: AgentOptions = AgentOptions {
    options: Vec::new(),
    commands: Vec::new(),
};

fn resume(edge: &Arc<Edge>, params: &Value) -> Started {
    let id = session_id(edge, params)?;
    let session = edge.core.session(&id).detail();
    let edge = edge.clone();
    Ok(later(async move {
        let session = session.await?;
        let answer = json!({ "threadId": id, "thread": thread(&session.row) });
        with_settings(&edge, &session, answer)
    }))
}

fn read(edge: &Arc<Edge>, params: &Value) -> Started {
    let id = session_id(edge, params)?;
    let session = edge.core.session(&id);
    if params["includeTurns"] != true {
        let detail = session.detail();
        return Ok(later(async move {
            let thread = thread(&detail.await?.row);
            Ok(Answer::Json(json!({ "thread": thread })))
        }));
    }
    let last = edge.read.get(&id);
    let whole = session.whole(last.as_ref().map(|(rev, _)| *rev));
    let edge = edge.clone();
    Ok(later(async move {
        let Some(whole) = whole.await? else {
            let text = last.map(|(_, text)| text);
            return text
                .map(Answer::Text)
                .ok_or_else(|| refused("The chat could not be read."));
        };
        let history = &whole.session.history;
        if whole.turns.is_empty() && history.state == HistoryState::Unavailable {
            // The app would replace its own copy of the chat with an empty one.
            let message = history.message.as_deref();
            return Err(refused(message.unwrap_or("The chat cannot be read now.")));
        }
        let thread = json!({ "thread": thread_with_turns(&whole, &open_requests(&whole)) });
        let text: Arc<str> = thread.to_string().into();
        edge.read.keep(id, whole.rev, text.clone());
        Ok(Answer::Text(text))
    }))
}

/// Those of the same moment as the rest.
fn open_requests(whole: &Whole) -> Vec<Request> {
    let requests = whole.items.iter().filter_map(|item| match &item.body {
        ItemBody::Request { request } if request.state == RequestState::Open => Some(request),
        _ => None,
    });
    requests.cloned().collect()
}

impl LastRead {
    fn get(&self, id: &SessionId) -> Option<(Rev, Arc<str>)> {
        let read = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let mut read = read.iter();
        let (_, rev, text) = read.find(|(read, ..)| read == id)?;
        Some((*rev, text.clone()))
    }

    fn keep(&self, id: SessionId, rev: Rev, text: Arc<str>) {
        let mut read = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        read.retain(|(read, ..)| *read != id);
        read.push_front((id, rev, text));
        read.truncate(READ);
    }
}

fn rename(edge: &Arc<Edge>, params: &Value) -> Started {
    let id = session_id(edge, params)?;
    let name = params["name"].as_str().or(params["threadName"].as_str());
    let name = name.ok_or_else(|| invalid("name must not be empty"))?;
    let renamed = edge.core.session(&id).rename(name);
    Ok(later(async move {
        renamed.await?;
        Ok(Answer::Json(json!({})))
    }))
}

fn fork(edge: &Arc<Edge>, params: &Value) -> Started {
    let id = session_id(edge, params)?;
    let agent = id.parse().and_then(|(agent, _)| edge.agents.view(&agent));
    if agent.is_some_and(|agent| !agent.can.fork) {
        return Err(refused("This agent cannot copy a chat."));
    }
    let create_id = new_id("c", crate::clock::now());
    let forked = edge.core.fork(&id, &create_id);
    let edge = edge.clone();
    Ok(later(async move {
        let id = forked.await?.id;
        let whole = edge.core.session(&id).whole(None).await?;
        let whole = whole.ok_or_else(|| refused("The copy could not be read."))?;
        let thread = thread_with_turns(&whole, &open_requests(&whole));
        Ok(Answer::Json(json!({ "thread": thread })))
    }))
}

async fn review(edge: &Arc<Edge>, params: &Value) -> Started {
    let sent = command(
        edge,
        params,
        "review",
        "Review is not available for this chat.",
    )
    .await?;
    let thread = session_id(edge, params)?;
    Ok(later(async move {
        let turn = sent.await?.turn_id;
        let answer = json!({ "turn": { "id": turn }, "reviewThreadId": thread });
        Ok(Answer::Json(answer))
    }))
}

async fn compact(edge: &Arc<Edge>, params: &Value) -> Started {
    let refusal = "Compacting is not available for this chat.";
    let sent = command(edge, params, "compact", refusal).await?;
    Ok(later(async move {
        sent.await?;
        Ok(Answer::Json(json!({})))
    }))
}

/// Sends a command of the agent as a message, if the agent has it.
async fn command(edge: &Edge, params: &Value, name: &str, refusal: &str) -> Result<Sent, Failure> {
    let id = session_id(edge, params)?;
    let session = edge.core.session(&id);
    let detail = session.detail().await?;
    let mut commands = detail.commands;
    if commands.is_empty() {
        let last = edge.agents.last_options(&detail.row.agent_id);
        commands = last.unwrap_or(NOTHING).commands;
    }
    if !commands.iter().any(|command| command.name == name) {
        return Err(refused(refusal));
    }
    let text = ShownBlock::Text {
        text: format!("/{name}"),
        truncated: None,
    };
    let options = options(edge, &id, params);
    Ok(session.send(message(vec![text], Delivery::Auto, options, false)))
}

type Sent = crate::core::api::Reply<SendResult>;

fn message(
    content: Vec<ShownBlock>,
    delivery: Delivery,
    options: Vec<OptionChange>,
    keep: bool,
) -> Outgoing {
    let id = Some(new_id("m", crate::clock::now()));
    Outgoing {
        message: Message { id, content },
        delivery,
        force: true,
        options,
        keep,
    }
}

fn options(edge: &Edge, id: &SessionId, params: &Value) -> Vec<OptionChange> {
    let profile = edge.profile_of(id);
    profile.map_or(Vec::new(), |profile| policy_to_options(params, profile))
}

async fn turn(edge: &Arc<Edge>, params: &Value) -> Started {
    let id = session_id(edge, params)?;
    let session = edge.core.session(&id);
    let content = input(edge, &*session, params).await?;
    let options = options(edge, &id, params);
    let sent = session.send(message(content, Delivery::Auto, options, false));
    Ok(later(async move {
        let turn = sent.await?.turn_id;
        Ok(Answer::Json(super::project::turn_start_result(&turn)))
    }))
}

/// `input` of a turn, as the core takes it.
async fn input(
    edge: &Edge,
    session: &dyn SessionApi,
    params: &Value,
) -> Result<Vec<ShownBlock>, Failure> {
    let given = params["input"].as_array().filter(|input| !input.is_empty());
    let given = given.ok_or_else(|| invalid("input must not be empty"))?;
    let mut content = Vec::with_capacity(given.len());
    for block in given {
        let word = |name: &str| {
            let word = block[name].as_str().map(str::to_string);
            word.ok_or_else(|| invalid(&format!("input is missing its `{name}`")))
        };
        content.push(match block["type"].as_str() {
            Some("text") => ContentBlock::Text {
                text: word("text")?,
            },
            Some("mention") => ContentBlock::File {
                path: word("path")?,
                name: block["name"].as_str().map(str::to_string),
            },
            Some("localImage") => ContentBlock::Image {
                path: word("path")?,
            },
            other => {
                let other = other.unwrap_or("nothing");
                return Err(invalid(&format!("unknown input type: {other}")));
            }
        });
    }
    let only_text = |block: &ContentBlock| matches!(block, ContentBlock::Text { .. });
    let cwd = match content.iter().all(only_text) {
        true => PathBuf::new(),
        false => PathBuf::from(session.detail().await?.row.cwd),
    };
    let Edge { services, .. } = edge;
    let content = shown(
        content,
        &cwd,
        &services.uploads,
        &services.paths,
        edge.in_session(),
    );
    content.await.map_err(|error| match error.code() {
        ErrorCode::PathNotFound => invalid(&error.message),
        _ => error.into(),
    })
}

async fn steer_turn(edge: &Arc<Edge>, params: &Value) -> Started {
    let id = session_id(edge, params)?;
    let session = edge.core.session(&id);
    let content = input(edge, &*session, params).await?;
    let row = session.detail().await?.row;
    let Some(turn) = row.active_turn_id else {
        return Err(refused("no active turn available to steer"));
    };
    let expected = params["expectedTurnId"].as_str();
    if let Some(expected) = expected.filter(|expected| **expected != turn) {
        let message = format!("expected active turn id `{expected}` but found `{turn}`");
        return Err(CoreError::new(ErrorCode::InvalidRequest, message).into());
    }
    let sent = session.send(message(content, Delivery::Steer, Vec::new(), false));
    Ok(later(async move {
        let turn = sent.await?.turn_id;
        Ok(Answer::Json(json!({ "turnId": turn })))
    }))
}

fn interrupt(edge: &Arc<Edge>, params: &Value) -> Started {
    let stopped = edge.core.session(&session_id(edge, params)?).stop();
    Ok(later(async move {
        stopped.await?;
        Ok(Answer::Json(json!({})))
    }))
}

fn read_queue(edge: &Arc<Edge>, params: &Value) -> Started {
    let detail = edge.core.session(&session_id(edge, params)?).detail();
    Ok(later(async move {
        Ok(Answer::Json(queue_state(&detail.await?)))
    }))
}

async fn queue(edge: &Arc<Edge>, params: &Value) -> Started {
    let id = session_id(edge, params)?;
    let session = edge.core.session(&id);
    let turn = &params["turnStart"];
    let content = input(edge, &*session, turn).await?;
    let options = options(edge, &id, turn);
    // When another program holds the chat, the message waits instead of being lost: the app has
    // already emptied its input field.
    let sent = session.send(message(content, Delivery::Auto, options, true));
    Ok(later(async move {
        let sent = sent.await?;
        let queue = queue_state(&session.detail().await?);
        let turn = (sent.disposition != Disposition::Queued).then_some(sent.turn_id);
        let word = if turn.is_some() { "sent" } else { "queued" };
        Ok(Answer::Json(
            json!({ "disposition": word, "queue": queue, "turnId": turn }),
        ))
    }))
}

fn change_queue(edge: &Arc<Edge>, params: &Value, change: fn(String) -> QueueChange) -> Started {
    let session = edge.core.session(&session_id(edge, params)?);
    let item = params["itemId"].as_str().map_or("", str::trim);
    if item.is_empty() {
        return Err(invalid("itemId must not be empty"));
    }
    let changed = session.queue(change(item.to_string()));
    Ok(later(async move {
        let gone = || refused("queued message not found");
        let changed = changed.await?;
        if changed.removed == Some(false) {
            return Err(gone());
        }
        let queue = queue_state(&session.detail().await?);
        Ok(Answer::Json(json!({ "ok": true, "queue": queue })))
    }))
}

//! One handler for each method of the protocol (docs/bridge-protocol.md, section 8), except for
//! those that say what the app gets to hear: `sync` has `hello`, `session.open`, `session.leave`
//! and `client.setState`.

use super::{frames::params, Edge, Services};
use crate::{
    clock,
    core::{
        api::{
            Answer, CreateSession, ListQuery, Message, NewSession, OptionChange, OptionRef,
            Outgoing, QueueChange, Reply, SessionApi,
        },
        error::{CoreError, Result},
        hub::Change,
        model::*,
    },
    error::BridgeError,
    paths::Purpose,
    services::{
        blocking, fs, git,
        http::{invalid, shutting_down},
        uploads::shown,
        voice,
    },
};
use serde::Serialize;
use serde_json::{to_value, Value};
use std::{
    path::{Path, PathBuf},
    sync::{atomic::Ordering, Arc},
};

const SESSIONS: u64 = 50;
const SESSIONS_MAX: u64 = 100;
const ITEMS: u64 = 60;
const ITEMS_MAX: u64 = 100;
const PART_BYTES: u64 = 196_608;
const WORKSPACES: u64 = 50;
const WORKSPACES_MAX: u64 = 200;

/// Who makes a call.
pub struct Caller {
    /// What the app said about itself in `hello`.
    pub info: ClientInfo,
    /// The address at which it reached the bridge, without the port.
    pub host: Option<String>,
}

/// A call whose turn has come.
pub enum Started {
    Answer(Reply<Value>),
    /// The answer is a session that the app follows from there on.
    Create(Reply<NewSession>),
}

/// The next call of the same app waits until this has returned. So whatever has to happen in the
/// order of the calls, like handing a message to the core, happens in here, and everything that
/// takes long in the `Reply`. The reply goes on when the app is gone.
pub async fn start(
    edge: Arc<Edge>,
    caller: Arc<Caller>,
    method: String,
    given: Value,
) -> Result<Started> {
    if edge.services.ending.load(Ordering::SeqCst) {
        return Err(shutting_down());
    }
    let core = &edge.core;
    match method.as_str() {
        "bridge.status" => later(blocking(move || Ok(edge.status()))),
        "bridge.update" => {
            let BridgeUpdateParams { version } = params(given)?;
            later(async move {
                let update = edge.services.updater.start_update(version.as_deref());
                Ok(edge.job_started(update.await?))
            })
        }
        "bridge.restart" => later(async move {
            let asked = edge.clone();
            let update = blocking(move || asked.services.updater.start_restart());
            Ok(edge.job_started(update.await?))
        }),

        "agents.list" => {
            let AgentsListParams { refresh } = params(given)?;
            later(async move {
                if refresh == Some(true) {
                    edge.agents.refresh(None).await;
                }
                let agents = edge.agents.views();
                Ok(AgentList { agents })
            })
        }
        "agents.options" => {
            let AgentOptionsParams { agent_id, cwd } = params(given)?;
            later(async move {
                let cwd = edge.session_folder(cwd).await?;
                edge.agents.options(&agent_id, &cwd).await
            })
        }
        "agents.trustFolder" => {
            let TrustFolderParams { agent_id, cwd } = params(given)?;
            later(async move {
                let cwd = edge.session_folder(cwd).await?;
                blocking(move || edge.agents.trust_folder(&agent_id, &cwd)).await
            })
        }
        "agents.signIn" => {
            let SignInParams {
                agent_id,
                method_id,
            } = params(given)?;
            later(async move {
                let request = edge.agents.sign_in(&agent_id, &method_id).await?;
                let agent = edge.agent(&agent_id)?;
                Ok(SignInResult { request, agent })
            })
        }
        "agents.signOut" => {
            let AgentParams { agent_id } = params(given)?;
            later(async move {
                let agent = edge.agents.sign_out(&agent_id).await?;
                Ok(AgentResult { agent })
            })
        }
        "agents.set" => {
            // The one place where `null` says something else than a key that is missing.
            let has_mode = given["defaults"].get("mode").is_some();
            let AgentSetParams { agent_id, defaults } = params(given)?;
            let agent = match has_mode {
                true => edge.agents.set_default_mode(&agent_id, defaults.mode)?,
                false => edge.agent(&agent_id)?,
            };
            now(AgentResult { agent })
        }
        "agents.restart" => {
            let AgentParams { agent_id } = params(given)?;
            later(async move {
                let agent = edge.agents.restart(&agent_id).await?;
                Ok(AgentResult { agent })
            })
        }

        "sessions.list" => {
            let list: SessionsListParams = params(given)?;
            if list.refresh == Some(true) {
                let (edge, agent_id) = (edge.clone(), list.agent_id.clone());
                // What the agents answer arrives as changes.
                tokio::spawn(async move { edge.agents.refresh(agent_id.as_ref()).await });
            }
            now(core.list(&ListQuery {
                cursor: list.cursor,
                limit: within(list.limit, SESSIONS, SESSIONS_MAX) as usize,
                query: list.query,
                agents: list.agent_id.map(|agent| vec![agent]),
                cwd: list.cwd,
                archived: list.archived == Some(true),
            })?)
        }
        "session.create" => {
            let create: CreateParams = params(given)?;
            let cwd = edge.session_folder(create.cwd).await?;
            let message = match create.message {
                Some(message) => Some(Message {
                    id: Some(message.message_id),
                    content: edge.content(message.content, &cwd).await?,
                }),
                None => None,
            };
            let options = create.options.into_iter().flatten();
            Ok(Started::Create(
                core.create(CreateSession {
                    create_id: create.create_id,
                    agent_id: create.agent_id,
                    cwd,
                    options: options
                        .map(|(id, value)| OptionChange {
                            option: OptionRef::Id(id),
                            value,
                            only_if: None,
                            required: true,
                        })
                        .collect(),
                    message,
                }),
            ))
        }
        "session.history" => {
            let history: HistoryParams = params(given)?;
            let limit = within(history.limit, ITEMS, ITEMS_MAX) as usize;
            let session = core.session(&history.session_id);
            answer(session.history(&history.before, limit), |page| page)
        }
        "session.setOption" => {
            let SetOptionParams {
                session_id,
                option_id,
                value,
            } = params(given)?;
            let set = core.session(&session_id).set_option(&option_id, value);
            answer(set, |value| SetOptionResult { option_id, value })
        }
        "session.rename" => {
            let RenameParams { session_id, title } = params(given)?;
            let renamed = core.session(&session_id).rename(&title);
            answer(renamed, |title| RenameResult { title })
        }
        "session.archive" => {
            let ArchiveParams {
                session_id,
                archived,
            } = params(given)?;
            core.set_archived(&session_id, archived)?;
            now(ArchiveResult { archived })
        }
        "session.delete" => {
            let SessionParams { session_id } = params(given)?;
            answer(core.session(&session_id).delete(), |()| Empty {})
        }
        "session.fork" => {
            let ForkParams {
                session_id,
                create_id,
            } = params(given)?;
            let copy = core.fork(&session_id, &create_id);
            later(async move {
                let NewSession { id, duplicate, .. } = copy.await?;
                let session = edge.core.session(&id).detail().await?;
                Ok(Forked { session, duplicate })
            })
        }
        "session.release" => {
            let SessionParams { session_id } = params(given)?;
            let released = core.session(&session_id).release();
            answer(released, |lock| ReleaseResult { lock })
        }
        "session.seen" => {
            let SeenParams { session_id, at } = params(given)?;
            now(core.set_seen(&session_id, at)?)
        }

        "session.send" => {
            let send: SendParams = params(given)?;
            let session = core.session(&send.session_id);
            let cwd = edge.folder_of(&send.session_id, &*session).await?;
            let content = edge.content(send.content, &cwd).await?;
            let sent = session.send(Outgoing {
                message: Message {
                    id: Some(send.message_id),
                    content,
                },
                delivery: send.delivery.unwrap_or(Delivery::Auto),
                force: send.force == Some(true),
                options: Vec::new(),
                keep: false,
            });
            answer(sent, |sent| sent)
        }
        "session.stop" => {
            let SessionParams { session_id } = params(given)?;
            answer(core.session(&session_id).stop(), |stopped| stopped)
        }
        "queue.update" => {
            let QueueUpdateParams {
                session_id,
                op,
                queue_item_id,
            } = params(given)?;
            let item = || {
                let missing = || invalid("queueItemId", "queueItemId is required for this op.");
                queue_item_id.ok_or_else(missing)
            };
            let change = match op {
                QueueOp::Remove => QueueChange::Remove(item()?),
                QueueOp::Steer => QueueChange::Steer(item()?),
                QueueOp::Resume => QueueChange::Resume,
                QueueOp::Clear => QueueChange::Clear,
            };
            answer(core.session(&session_id).queue(change), |queue| queue)
        }

        "request.resolve" => {
            let ResolveParams {
                request_id,
                option_id,
                answers,
                action,
            } = params(given)?;
            let given = match (option_id, answers, action) {
                (Some(option), None, None) => Answer::Option(option),
                (None, Some(answers), None) => Answer::Fields(answers),
                (None, None, Some(action)) => Answer::Action(action),
                _ => {
                    let message = "Send one of optionId, answers and action.";
                    return Err(invalid("optionId", message));
                }
            };
            let by = ResolvingClient {
                name: caller.info.name.clone(),
                device_id: Some(caller.info.device_id.clone()),
            };
            answer(core.resolve(&request_id, given, by), |resolved| resolved)
        }

        "item.read" => {
            let read: ItemReadParams = params(given)?;
            if read.part == Part::Diff && read.path.is_none() {
                return Err(invalid("path", "path is required for a diff."));
            }
            let chunk = core.session(&read.session_id).part(
                &read.item_id,
                read.part,
                read.path.as_deref(),
                read.offset.unwrap_or(0),
                within(read.limit, PART_BYTES, PART_BYTES),
            );
            answer(chunk, |chunk| chunk)
        }

        "workspaces.list" => {
            let WorkspacesParams { limit } = params(given)?;
            let limit = within(limit, WORKSPACES, WORKSPACES_MAX) as usize;
            // It looks whether the folders exist.
            later(blocking(move || {
                let paths = &edge.services.paths;
                Ok(Workspaces {
                    root: paths.root().to_string_lossy().into_owned(),
                    allow_outside_root: paths.outside_allowed(),
                    workspaces: edge.core.workspaces(limit, None),
                })
            }))
        }
        "fs.list" => {
            let list = params(given)?;
            later(async move { fs::list(&edge.services.paths, list).await })
        }
        "fs.search" => {
            let search = params(given)?;
            later(async move {
                let services = &edge.services;
                let in_session = edge.clone().in_session();
                let found = services.search.search(&services.paths, in_session, search);
                found.await
            })
        }

        "terminal.exec" => {
            let exec: ExecParams = params(given)?;
            later(async move {
                let services = &edge.services;
                services.terminal.exec(&services.paths, &exec).await
            })
        }
        "voice.transcribe" => {
            let TranscribeParams { upload_id, prompt } = params(given)?;
            later(async move { edge.transcribe(&upload_id, prompt.as_deref()).await })
        }
        "push.register" => {
            let device: PushRegisterParams = params(given)?;
            let push = edge.services.push.clone();
            later(blocking(move || {
                push.register(device)?;
                Ok(PushRegisterResult { registered: true })
            }))
        }
        "push.unregister" => {
            let PushUnregisterParams { device_id } = params(given)?;
            let push = edge.services.push.clone();
            later(blocking(move || {
                let removed = push.unregister(&device_id)?;
                Ok(PushUnregisterResult { removed })
            }))
        }
        "preview.create" => {
            let PreviewCreateParams { target_url } = params(given)?;
            later(async move { edge.open_preview(&target_url, &caller).await })
        }
        "preview.close" => {
            let PreviewCloseParams { preview_id } = params(given)?;
            later(async move {
                let closed = edge.services.preview.close_session(&preview_id).await;
                Ok(PreviewCloseResult { closed })
            })
        }
        "preview.discover" => later(async move {
            let found = edge.services.preview.discover_targets().await;
            let suggestions = found.suggestions.into_iter();
            Ok(PreviewTargets {
                scanned_at: clock::now(),
                suggestions: suggestions
                    .map(|found| PreviewTarget {
                        target_url: found.target_url,
                        port: found.port,
                        label: found.label,
                    })
                    .collect(),
            })
        }),
        _ if method.starts_with("git.") => start_git(edge, &method, given),
        _ => Err(unknown_method(&method)),
    }
}

fn start_git(edge: Arc<Edge>, method: &str, given: Value) -> Result<Started> {
    // These do not touch the index, and they can take minutes.
    let goes_out = matches!(method, "git.push" | "git.fetch");
    /// A call that reads.
    macro_rules! read {
        (|$paths:ident, $params:ident: $type:ty| $call:expr) => {{
            let $params: $type = params(given)?;
            later(async move {
                let $paths = &edge.services.paths;
                $call.await
            })
        }};
    }
    /// A call that changes the repository.
    macro_rules! change {
        (|$paths:ident, $params:ident: $type:ty| $call:expr) => {{
            let $params: $type = params(given)?;
            later(async move {
                let $paths = &edge.services.paths;
                let result = {
                    let _turn = match goes_out {
                        true => None,
                        false => Some(edge.services.index(&$params.cwd).await),
                    };
                    $call.await
                };
                // Also after a failure: a hook may have changed files.
                edge.git_changed(&$params.cwd);
                result
            })
        }};
    }
    match method {
        "git.status" => read!(|paths, it: GitParams| git::status(paths, &it.cwd)),
        "git.diff" => read!(|paths, it: GitDiffParams| git::diff(
            paths,
            &it.cwd,
            &it.path,
            it.staged == Some(true)
        )),
        "git.history" => {
            read!(|paths, it: GitHistoryParams| git::history(paths, &it.cwd, it.limit))
        }
        "git.branches" => read!(|paths, it: GitParams| git::branches(paths, &it.cwd)),
        "git.stage" => change!(|paths, it: GitFileParams| git::stage(paths, &it.cwd, &it.path)),
        "git.unstage" => change!(|paths, it: GitFileParams| git::unstage(paths, &it.cwd, &it.path)),
        "git.stageAll" => change!(|paths, it: GitParams| git::stage_all(paths, &it.cwd)),
        "git.unstageAll" => change!(|paths, it: GitParams| git::unstage_all(paths, &it.cwd)),
        "git.restore" => change!(|paths, it: GitFileParams| git::restore(paths, &it.cwd, &it.path)),
        "git.commit" => {
            change!(|paths, it: GitCommitParams| git::commit(paths, &it.cwd, &it.message))
        }
        "git.switch" => {
            change!(|paths, it: GitSwitchParams| git::switch(paths, &it.cwd, &it.branch))
        }
        "git.push" => change!(|paths, it: GitParams| git::push(paths, &it.cwd)),
        "git.pull" => change!(|paths, it: GitParams| git::pull(paths, &it.cwd)),
        "git.fetch" => change!(|paths, it: GitParams| git::fetch(paths, &it.cwd)),
        "git.clone" => read!(|paths, it: GitCloneParams| git::clone(
            paths,
            &it.url,
            it.parent_path.as_deref(),
            &it.directory_name
        )),
        _ => Err(unknown_method(method)),
    }
}

fn unknown_method(method: &str) -> CoreError {
    let message = format!("Unknown method: {method}");
    CoreError::new(ErrorCode::MethodNotFound, message)
}

impl Edge {
    /// Everybody hears of a job, not only the app that asked for it.
    fn job_started(&self, update: Job) -> JobStarted {
        self.services.job.notify_one();
        JobStarted { update }
    }

    fn agent(&self, id: &AgentId) -> Result<AgentView> {
        self.agents.view(id).ok_or_else(|| {
            let error = CoreError::new(ErrorCode::NotFound, "There is no such agent.");
            error.with(|data| data.what = Some("agent".to_string()))
        })
    }

    /// A folder that is handed to an agent.
    async fn session_folder(self: &Arc<Self>, cwd: String) -> Result<PathBuf> {
        let edge = self.clone();
        blocking(move || {
            let paths = &edge.services.paths;
            paths.check(Path::new(&cwd), Purpose::SessionCwd, &|_| false)
        })
        .await
    }

    /// Where the relative paths of a message start.
    async fn folder_of(&self, id: &SessionId, session: &dyn SessionApi) -> Result<PathBuf> {
        let cwd = match self.core.row(id) {
            Some(row) => row.cwd,
            // Right after a start it waits for the first list.
            None => session.detail().await?.row.cwd,
        };
        Ok(PathBuf::from(cwd))
    }

    async fn content(
        self: &Arc<Self>,
        content: Vec<ContentBlock>,
        cwd: &Path,
    ) -> Result<Vec<ShownBlock>> {
        if content.is_empty() {
            return Err(invalid("content", "A message needs some content."));
        }
        let Services { uploads, paths, .. } = &self.services;
        shown(content, cwd, uploads, paths, self.clone().in_session()).await
    }

    fn in_session(self: Arc<Self>) -> impl Fn(&Path) -> bool + Clone + Send + 'static {
        move |path| self.in_session_folder(path)
    }

    fn git_changed(&self, cwd: &str) {
        let cwd = PathBuf::from(cwd);
        self.hub.publish(Change::Git { cwd });
    }

    async fn transcribe(&self, upload_id: &str, prompt: Option<&str>) -> Result<TranscribeResult> {
        let upload = self.services.uploads.get(upload_id).await?;
        if upload.kind != UploadKind::Audio {
            return Err(invalid("uploadId", "This upload is no recording."));
        }
        let path = upload.path.clone();
        let audio = blocking(move || {
            std::fs::read(&path).map_err(|error| {
                let message = format!("The recording cannot be read: {error}.");
                CoreError::new(ErrorCode::Internal, message)
            })
        });
        let (name, mime) = (Some(upload.name.as_str()), Some(upload.mime.as_str()));
        let text = voice::transcribe(audio.await?, name, mime, prompt).await?;
        Ok(TranscribeResult { text })
    }

    async fn open_preview(&self, target_url: &str, caller: &Caller) -> Result<Preview> {
        let previews = &self.services.preview;
        if !previews.is_available() {
            let message = "Browser previews are not available on this bridge.";
            let error = CoreError::new(ErrorCode::NotSupported, message);
            return Err(error.with(|data| data.capability = Some("preview".to_string())));
        }
        let preview = previews.create_session(target_url).await;
        let preview = preview.map_err(|error: BridgeError| match error.code {
            -32602 => invalid("targetUrl", error.message),
            _ => CoreError::new(ErrorCode::Internal, error.message),
        })?;
        let host = caller.host.as_deref().unwrap_or("127.0.0.1");
        let port = preview.preview_port;
        Ok(Preview {
            preview_id: preview.session_id,
            target_url: preview.target_url,
            preview_port: port,
            preview_base_url: preview
                .preview_base_url
                .unwrap_or_else(|| format!("http://{host}:{port}")),
            bootstrap_path: preview.bootstrap_path,
            created_at: clock::read(&preview.created_at).unwrap_or_else(clock::now),
        })
    }
}

fn within(limit: Option<u64>, usual: u64, max: u64) -> u64 {
    limit.unwrap_or(usual).clamp(1, max)
}

/// An answer that is there.
fn now(result: impl Serialize) -> Result<Started> {
    let result = json(result);
    Ok(Started::Answer(Box::pin(async { result })))
}

/// An answer that nothing has to wait for.
fn later<T: Serialize>(
    result: impl std::future::Future<Output = Result<T>> + Send + 'static,
) -> Result<Started> {
    Ok(Started::Answer(Box::pin(async { json(result.await?) })))
}

/// The answer to a call that the core has in line.
fn answer<T: 'static, R: Serialize>(
    reply: Reply<T>,
    result: impl FnOnce(T) -> R + Send + 'static,
) -> Result<Started> {
    later(async { Ok(result(reply.await?)) })
}

fn json(result: impl Serialize) -> Result<Value> {
    to_value(result).map_err(|error| crate::services::bug(&error))
}

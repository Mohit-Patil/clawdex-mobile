//! Every method and every notification of the protocol with the types of its frames
//! (docs/bridge-protocol.md, sections 7 and 9). An edge that serves the protocol is complete when
//! it knows each name listed here.

use super::*;
use serde::de::DeserializeOwned;
use serde_json::Value;

/// A call and its answer.
pub struct Method {
    pub name: &'static str,
    pub params: Shape,
    pub result: Shape,
}

/// A message without an answer.
pub struct Notification {
    pub name: &'static str,
    pub params: Shape,
}

/// Reads JSON as the type that belongs in a place and writes it back.
pub type Shape = fn(&Value) -> Result<Value, ShapeError>;

/// Names the field that does not fit, and says why.
pub type ShapeError = serde_path_to_error::Error<serde_json::Error>;

/// In the order of the protocol's method index.
pub static METHODS: [Method; 54] = [
    method::<HelloParams, HelloResult>("hello"),
    method::<Empty, BridgeView>("bridge.status"),
    method::<BridgeUpdateParams, JobStarted>("bridge.update"),
    method::<Empty, JobStarted>("bridge.restart"),
    method::<ClientStateParams, Empty>("client.setState"),
    method::<AgentsListParams, AgentList>("agents.list"),
    method::<AgentOptionsParams, AgentOptionsResult>("agents.options"),
    method::<TrustFolderParams, TrustFolderResult>("agents.trustFolder"),
    method::<SignInParams, SignInResult>("agents.signIn"),
    method::<AgentParams, AgentResult>("agents.signOut"),
    method::<AgentSetParams, AgentResult>("agents.set"),
    method::<AgentParams, AgentResult>("agents.restart"),
    method::<SessionsListParams, SessionsPage>("sessions.list"),
    method::<CreateParams, Created>("session.create"),
    method::<OpenParams, Opened>("session.open"),
    method::<SessionParams, Empty>("session.leave"),
    method::<HistoryParams, HistoryPage>("session.history"),
    method::<SetOptionParams, SetOptionResult>("session.setOption"),
    method::<RenameParams, RenameResult>("session.rename"),
    method::<ArchiveParams, ArchiveResult>("session.archive"),
    method::<SessionParams, Empty>("session.delete"),
    method::<ForkParams, Created>("session.fork"),
    method::<SessionParams, ReleaseResult>("session.release"),
    method::<SeenParams, SeenResult>("session.seen"),
    method::<SendParams, SendResult>("session.send"),
    method::<SessionParams, StopResult>("session.stop"),
    method::<QueueUpdateParams, QueueUpdateResult>("queue.update"),
    method::<ResolveParams, Resolved>("request.resolve"),
    method::<ItemReadParams, PartChunk>("item.read"),
    method::<WorkspacesParams, Workspaces>("workspaces.list"),
    method::<FsListParams, FsListing>("fs.list"),
    method::<FsSearchParams, FsMatches>("fs.search"),
    method::<GitParams, GitStatus>("git.status"),
    method::<GitDiffParams, GitDiff>("git.diff"),
    method::<GitHistoryParams, GitHistory>("git.history"),
    method::<GitParams, GitBranches>("git.branches"),
    method::<GitFileParams, GitStaged>("git.stage"),
    method::<GitFileParams, GitUnstaged>("git.unstage"),
    method::<GitParams, GitStagedAll>("git.stageAll"),
    method::<GitParams, GitUnstagedAll>("git.unstageAll"),
    method::<GitFileParams, GitRestored>("git.restore"),
    method::<GitCommitParams, GitCommitted>("git.commit"),
    method::<GitSwitchParams, GitSwitched>("git.switch"),
    method::<GitParams, GitPushed>("git.push"),
    method::<GitParams, GitPulled>("git.pull"),
    method::<GitParams, GitFetched>("git.fetch"),
    method::<GitCloneParams, GitCloned>("git.clone"),
    method::<ExecParams, ExecResult>("terminal.exec"),
    method::<TranscribeParams, TranscribeResult>("voice.transcribe"),
    method::<PushRegisterParams, PushRegisterResult>("push.register"),
    method::<PushUnregisterParams, PushUnregisterResult>("push.unregister"),
    method::<PreviewCreateParams, Preview>("preview.create"),
    method::<PreviewCloseParams, PreviewCloseResult>("preview.close"),
    method::<Empty, PreviewTargets>("preview.discover"),
];

/// In the order of section 9.
pub static NOTIFICATIONS: [Notification; 6] = [
    notification::<SessionEvents>("session.event"),
    notification::<SessionsChanged>("sessions.changed"),
    notification::<RequestChanged>("request.changed"),
    notification::<AgentList>("agents.changed"),
    notification::<BridgeChanged>("bridge.changed"),
    notification::<GitChanged>("git.changed"),
];

const fn method<P, R>(name: &'static str) -> Method
where
    P: DeserializeOwned + Serialize,
    R: DeserializeOwned + Serialize,
{
    Method {
        name,
        params: shape::<P>,
        result: shape::<R>,
    }
}

const fn notification<P: DeserializeOwned + Serialize>(name: &'static str) -> Notification {
    Notification {
        name,
        params: shape::<P>,
    }
}

fn shape<T: DeserializeOwned + Serialize>(json: &Value) -> Result<Value, ShapeError> {
    let typed: T = serde_path_to_error::deserialize(json)?;
    serde_path_to_error::serialize(&typed, serde_json::value::Serializer)
}

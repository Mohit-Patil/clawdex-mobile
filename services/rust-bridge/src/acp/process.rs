//! The process of an agent: how it is started and how it ends (design, section 6.7).
//!
//! An agent starts programs of its own, like commands and servers for tools. They must end with it,
//! also when the agent crashes or the bridge itself dies. Every system has its own way for that:
//! `Group` in `process/unix.rs` and `process/windows.rs`.

#[cfg(unix)]
#[path = "process/unix.rs"]
mod system;
#[cfg(windows)]
#[path = "process/windows.rs"]
mod system;

pub use system::reap_orphans;
pub(crate) use system::Group;

use super::profile::AgentProfile;
use crate::{core::model::AgentId, state_dir::StateDir};
use std::{
    ffi::OsString,
    future::Future,
    io,
    path::PathBuf,
    process::{ExitStatus, Stdio},
    time::Duration,
};
use tokio::{
    process::{Child, ChildStderr, ChildStdin, ChildStdout, Command},
    select,
    sync::Notify,
    time::sleep,
};

/// How long an agent has to react to each step before the next one.
const STEP: Duration = Duration::from_secs(1);

/// How to start an agent.
#[derive(Debug, Clone, PartialEq)]
pub struct Launch {
    pub program: PathBuf,
    pub args: Vec<String>,
    /// Replaces variables of the same name that come from the bridge.
    pub env: Vec<(String, String)>,
    pub cwd: PathBuf,
}

/// A running agent. Dropping it kills the agent and everything it started.
pub(super) struct Process {
    child: Child,
    group: Group,
}

pub(super) struct Pipes {
    pub input: ChildStdin,
    pub output: ChildStdout,
    pub errors: ChildStderr,
}

impl Process {
    /// `bridge_env` is the environment of the bridge.
    pub fn start(
        agent: &AgentId,
        launch: &Launch,
        profile: &AgentProfile,
        bridge_env: Vec<(OsString, OsString)>,
        state: &StateDir,
    ) -> io::Result<(Self, Pipes)> {
        let (mut child, mut group) = Group::spawn(&mut command(launch, profile, bridge_env))?;
        group.record(agent, state);
        let (Some(input), Some(output), Some(errors)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            return Err(io::Error::other("the program has no pipes"));
        };
        let pipes = Pipes {
            input,
            output,
            errors,
        };
        Ok((Self { child, group }, pipes))
    }

    /// Waits for the end of the agent and says how it came. When `asked` is first, the agent's
    /// input is closed: it has one step to go by itself, a second one after it was told to, and is
    /// then killed. `now` skips to that. What the agent started and left behind is killed too.
    pub async fn finish(mut self, asked: impl Future<Output = ()>, now: &Notify) -> String {
        let status = select! {
            status = self.child.wait() => status,
            _ = asked => self.end(now).await,
        };
        match status {
            Ok(status) => status.to_string(),
            Err(error) => format!("the end of the process is not known: {error}"),
        }
    }

    async fn end(&mut self, now: &Notify) -> io::Result<ExitStatus> {
        let Self { child, group } = self;
        let patience = async {
            sleep(STEP).await;
            group.terminate();
            sleep(STEP).await;
        };
        select! {
            status = child.wait() => return status,
            _ = patience => {}
            _ = now.notified() => {}
        }
        group.kill();
        child.wait().await
    }
}

/// The program with the environment that the agent gets.
pub(crate) fn command(
    launch: &Launch,
    profile: &AgentProfile,
    bridge_env: Vec<(OsString, OsString)>,
) -> Command {
    let passed = bridge_env
        .into_iter()
        .filter(|(name, _)| profile.passes(&name.to_string_lossy()));
    let login = profile.login.iter().flat_map(|login| login.env);
    let mut command = Command::new(&launch.program);
    command
        .args(&launch.args)
        .current_dir(&launch.cwd)
        .env_clear()
        .envs(passed)
        .envs(login.copied())
        .envs(launch.env.iter().map(|(name, value)| (name, value)))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
}

//! The coding agents of this computer: which ones there are, whether they can run here, and which
//! folders may be handed to them (docs/plans/2026-12-25-acp-bridge-design.md, sections 9 and 11.1).

pub mod catalog;
mod custom;
pub mod detect;
pub mod host;
mod install;
pub mod supervisor;
pub mod trust;

use crate::core::model::AgentList;
use catalog::Catalog;
use futures_util::future::join_all;
use host::Host;
use std::{
    collections::BTreeMap,
    env,
    ffi::{OsStr, OsString},
    io::{self, Write},
    path::{Path, PathBuf},
};

/// Prints the agents and what keeps them from running, for `clawdex agents`. It starts no agent and
/// needs no running bridge.
pub async fn print_list() -> io::Result<()> {
    let env = Env::current()?;
    let catalog = Catalog::load(&env);
    for note in &catalog.notes {
        eprintln!("{note}");
    }
    let workdir = env.home().to_path_buf();
    let host = Host::new(env, workdir).await;
    let agents = catalog.agents.iter();
    let agents = agents.map(|agent| async { host.detect(agent).await.view(agent) });
    let agents = join_all(agents).await;
    let list = serde_json::to_string(&AgentList { agents })?;
    writeln!(io::stdout(), "{list}")
}

/// The variables that the bridge was started with. Not `Debug`, because some of them are secrets.
#[derive(Clone)]
pub struct Env {
    variables: BTreeMap<OsString, OsString>,
    home: PathBuf,
}

impl Env {
    /// Those of this process.
    pub fn current() -> io::Result<Self> {
        Self::new(env::vars_os())
    }

    /// Fails without a home folder: no agent works then.
    pub fn new(
        variables: impl IntoIterator<Item = (impl Into<OsString>, impl Into<OsString>)>,
    ) -> io::Result<Self> {
        let mut env = Self {
            variables: variables
                .into_iter()
                .map(|(name, value)| (key(&name.into()), value.into()))
                .collect(),
            home: PathBuf::new(),
        };
        let name = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
        env.home = env
            .get(name)
            .map(PathBuf::from)
            .ok_or_else(|| io::Error::other(format!("{name} is not set")))?;
        Ok(env)
    }

    /// The value of a variable. One that is set but blank counts as not set: env files have such
    /// lines for settings that nobody made.
    pub fn get(&self, name: &str) -> Option<&OsStr> {
        self.variables
            .get(&key(OsStr::new(name)))
            .map(OsString::as_os_str)
            .filter(|value| !value.to_string_lossy().trim().is_empty())
    }

    /// All of them, for a program that the bridge starts.
    pub fn variables(&self) -> Vec<(OsString, OsString)> {
        self.variables.clone().into_iter().collect()
    }

    pub fn home(&self) -> &Path {
        &self.home
    }

    /// `~/.clawdex`, which all bridges of a person share.
    pub fn shared_folder(&self) -> PathBuf {
        self.home.join(".clawdex")
    }
}

/// Windows does not tell `Path` from `PATH`.
fn key(name: &OsStr) -> OsString {
    if cfg!(windows) {
        name.to_ascii_uppercase()
    } else {
        name.to_os_string()
    }
}

//! Whether an agent can run on this computer, and how it is started.

use super::{
    catalog::{Adapter, AdapterSource, CatalogEntry, Program, Setting},
    host::Host,
    install::{ensure_embedded, find_installed},
    trust::Trust,
};
use crate::{
    acp::{process::Launch, profile::profile},
    core::{
        error::{CoreError, Result},
        model::{
            Action, ActionKind, AgentCan, AgentDefaults, AgentState, AgentView, Auth, AuthState,
            ErrorCode, Problem,
        },
    },
};
use std::{
    io,
    path::{self, Path, PathBuf},
};
use tokio::task;

/// What is known about an agent before it is started.
#[derive(Debug, Clone)]
pub struct Detection {
    /// Version of the agent's program.
    pub version: Option<String>,
    pub adapter_version: Option<String>,
    launch: Result<Launch>,
}

impl Host {
    /// Looks for everything that the agent needs. Every call looks again, so a program that was
    /// installed in the meantime is found.
    pub async fn detect(&self, agent: &CatalogEntry) -> Detection {
        let mut version = None;
        let mut adapter_version = None;
        let launch = self
            .find_all(agent, &mut version, &mut adapter_version)
            .await;
        Detection {
            version,
            adapter_version,
            launch: launch
                .map_err(|error| error.with(|data| data.agent_id = Some(agent.id.clone()))),
        }
    }

    async fn find_all(
        &self,
        agent: &CatalogEntry,
        version: &mut Option<String>,
        adapter_version: &mut Option<String>,
    ) -> Result<Launch> {
        let name = &agent.name;
        if !agent.enabled {
            return Err(disabled(agent));
        }
        let program = self.find(&agent.program).await;
        let program = program.ok_or_else(|| not_installed(agent))?;
        // The command of a custom agent may be a tool that starts it. Its version says nothing.
        if let Some(install) = &agent.install {
            let found = self.version(&program, &agent.env, agent.profile).await;
            *version = found.map(|found| found.to_string());
            match (found, install.oldest) {
                (Some(found), Some((oldest, update))) if found < oldest => {
                    let message =
                        format!("{name} {found} is too old. Version {oldest} or newer is needed.");
                    let error = CoreError::new(ErrorCode::AgentUnsupportedVersion, message);
                    return Err(error.with(|data| {
                        data.found = Some(found.to_string());
                        data.needed = Some(oldest.to_string());
                        data.action = Some(command(format!("Update {name}"), update));
                    }));
                }
                (None, _) => eprintln!("{} does not tell its version", program.display()),
                _ => {}
            }
        }
        let Some(adapter) = &agent.adapter else {
            return Ok(self.launch(program, agent.args.clone(), agent.env.clone()));
        };
        let node = self.node(name, adapter).await?;
        let file = self.adapter(agent, adapter, adapter_version).await?;
        let args = [text(&file)].into_iter().chain(agent.args.clone());
        let program = (adapter.program_env.to_string(), text(&program));
        let env = agent.env.iter().cloned().chain([program]);
        Ok(self.launch(node, args.collect(), env.collect()))
    }

    /// The Node that runs the adapter.
    async fn node(&self, agent_name: &str, adapter: &Adapter) -> Result<PathBuf> {
        let missing = |message| Err(CoreError::new(ErrorCode::AgentAdapterMissing, message));
        let node = Program::read(&self.env, "CLAWDEX_NODE_BIN", "node");
        let found = match self.find(&node).await {
            Some(file) => {
                let version = self.version(&file, &[], profile("generic")).await;
                version.map(|version| (file, version))
            }
            None => None,
        };
        let Some((file, version)) = found else {
            let mut message = "Node.js was not found on this computer.".to_string();
            if let Program::Set(setting) = &node {
                message += &sentence(setting, "does not run");
            }
            return missing(message);
        };
        match adapter.needed_node(version) {
            Some(needed) => missing(format!(
                "Node.js {version} is too old for {agent_name}. \
                 Version {needed} or newer is needed."
            )),
            None => Ok(file),
        }
    }

    /// The file of the adapter. The one that is part of the bridge is written when it is missing.
    async fn adapter(
        &self,
        agent: &CatalogEntry,
        adapter: &Adapter,
        found: &mut Option<String>,
    ) -> Result<PathBuf> {
        let name = &agent.name;
        let error = |message| CoreError::new(ErrorCode::AgentAdapterMissing, message);
        let missing = format!("The {name} adapter is not installed on this computer.");
        let folder = self.env.shared_folder().join("agents");
        let (path, version) = match &adapter.source {
            AdapterSource::Embedded {
                file,
                version,
                content,
            } => {
                let shown = folder.display().to_string();
                let (file, content) = (file.clone(), *content);
                let write = task::spawn_blocking(move || ensure_embedded(content, &file, &folder));
                let written = write.await.map_err(io::Error::other).flatten();
                let path = written.map_err(|problem| {
                    error(format!(
                        "The {name} adapter cannot be written to {shown}: {problem}"
                    ))
                })?;
                (path, version)
            }
            AdapterSource::Installed { package, version } => {
                let path = find_installed(package, version, &folder).ok_or_else(|| {
                    let install = format!("clawdex agents install {}", agent.id.0);
                    let action = command("Run on the computer".to_string(), &install);
                    error(missing).with(|data| data.action = Some(action))
                })?;
                (path, version)
            }
            AdapterSource::Set(setting) => {
                let path = path::absolute(&setting.value).ok();
                return path
                    .filter(|path| path.is_file())
                    .ok_or_else(|| error(missing + &sentence(setting, "was not found")));
            }
        };
        *found = Some(version.clone());
        Ok(path)
    }
}

impl Detection {
    /// An agent that nobody looks for, because the operator turned it off.
    pub(super) fn disabled(agent: &CatalogEntry) -> Self {
        Self {
            version: None,
            adapter_version: None,
            launch: Err(disabled(agent)),
        }
    }

    /// Why the agent cannot be started.
    pub(super) fn problem(&self) -> Option<&CoreError> {
        self.launch.as_ref().err()
    }

    /// How the agent is started, or why it cannot be.
    pub fn launch(&self, agent: &CatalogEntry, trust: &Trust) -> Result<Launch> {
        let launch = self.launch.clone()?;
        let cwd = trust.start_folder(agent, &launch.cwd);
        Ok(Launch { cwd, ..launch })
    }

    /// The agent as an app sees it before it is started.
    pub fn view(&self, agent: &CatalogEntry) -> AgentView {
        let problem = self.problem();
        AgentView {
            id: agent.id.clone(),
            name: agent.name.clone(),
            icon_key: agent.icon_key.clone(),
            state: match problem.map(CoreError::code) {
                None => AgentState::Stopped,
                Some(ErrorCode::AgentDisabled) => AgentState::Disabled,
                Some(ErrorCode::AgentNotInstalled) => AgentState::NotInstalled,
                Some(ErrorCode::AgentUnsupportedVersion) => AgentState::UnsupportedVersion,
                Some(_) => AgentState::AdapterMissing,
            },
            problem: problem.map(|problem| Problem {
                code: problem.code(),
                message: problem.message.clone(),
                action: problem.data.action.clone(),
            }),
            version: self.version.clone(),
            adapter_version: self.adapter_version.clone(),
            experimental: agent.experimental,
            auth: Auth {
                state: AuthState::Unknown,
                account: None,
                methods: Vec::new(),
            },
            can: AgentCan {
                list: false,
                follow: false,
                steer: false,
                fork: false,
                delete: false,
                rename: false,
                images: false,
                questions: false,
                sign_out: false,
            },
            defaults: AgentDefaults { mode: None },
            listed_at: None,
            quota: None,
        }
    }
}

fn disabled(agent: &CatalogEntry) -> CoreError {
    let message = format!("{} is turned off on this bridge.", agent.name);
    CoreError::new(ErrorCode::AgentDisabled, message)
        .with(|data| data.agent_id = Some(agent.id.clone()))
}

fn not_installed(agent: &CatalogEntry) -> CoreError {
    let mut message = format!("{} is not installed on this computer.", agent.name);
    let mut action = None;
    match (&agent.program, &agent.install) {
        // The usual command would not put a program there.
        (Program::Set(setting), _) => message += &sentence(setting, "was not found"),
        (_, Some(install)) => {
            action = Some(command(format!("Install {}", agent.name), install.command));
        }
        _ => {}
    }
    CoreError::new(ErrorCode::AgentNotInstalled, message).with(|data| data.action = action)
}

/// Tells the person which setting leads nowhere.
fn sentence(setting: &Setting, problem: &str) -> String {
    let value = setting.value.to_string_lossy();
    format!(" {} names {value}, which {problem}.", setting.place)
}

/// Something for the person to run on the computer.
fn command(label: String, line: &str) -> Action {
    Action {
        kind: ActionKind::Command,
        label,
        command: Some(line.to_string()),
    }
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        agents::{catalog::Catalog, host::tests::script, trust::TrustedBy, Env},
        core::model::AgentId,
        state_dir::StateDir,
    };
    use serde_json::{json, Value};
    use std::{env, ffi::OsString, fs};
    use tempfile::TempDir;

    /// A computer with nothing on it but a home folder. Its PATH has one folder.
    struct Computer {
        home: TempDir,
        settings: Vec<(OsString, OsString)>,
    }

    impl Computer {
        fn new() -> Self {
            let home = tempfile::tempdir().unwrap();
            fs::create_dir(home.path().join("bin")).unwrap();
            let mut computer = Self {
                home,
                settings: Vec::new(),
            };
            for name in ["HOME", "USERPROFILE"] {
                computer.set(name, computer.home.path().to_owned());
            }
            // Windows starts scripts with it.
            if let Some(system) = env::var_os("SystemRoot") {
                computer.set("SystemRoot", system);
            }
            computer
        }

        fn set(&mut self, name: &str, value: impl Into<OsString>) {
            self.settings.push((name.into(), value.into()));
        }

        /// Adds a program that prints a text whatever it is asked.
        fn add(&self, name: &str, prints: &str) -> PathBuf {
            script(
                &self.home.path().join("bin").join(name),
                &format!("echo {prints}"),
            )
        }

        /// The file that the Codex adapter is written to, or the one of the Claude adapter.
        fn adapter(&self, name: &str) -> PathBuf {
            let folder = self.home.path().join(".clawdex").join("agents");
            folder.join(Path::new(name).components().collect::<PathBuf>())
        }

        async fn detect(&self, agent: &str) -> (CatalogEntry, Detection) {
            let env = Env::new(self.settings.clone()).unwrap();
            let id = AgentId(agent.to_string());
            let agent = Catalog::load(&env).get(&id).unwrap().clone();
            let workdir = self.home.path().join("work");
            fs::create_dir_all(&workdir).unwrap();
            let host = Host::with_path(env, self.home.path().join("bin"), workdir);
            let detection = host.detect(&agent).await;
            (agent, detection)
        }

        async fn problem(&self, agent: &str) -> CoreError {
            self.detect(agent).await.1.launch.unwrap_err()
        }
    }

    fn example(name: &str) -> Value {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contracts/v2");
        let text = fs::read(folder.join(format!("{name}.json"))).unwrap();
        serde_json::from_slice::<Value>(&text).unwrap()["frame"].take()
    }

    fn env_of(launch: &Launch) -> Vec<(&str, &str)> {
        let pairs = launch.env.iter().map(|(name, value)| (&**name, &**value));
        pairs.collect()
    }

    #[tokio::test]
    async fn an_agent_with_an_adapter_is_started_through_node() {
        let computer = Computer::new();
        let codex = computer.add("codex", "codex-cli 0.180.0");
        let claude = computer.add("claude", "2.1.330 [Claude Code]");
        let node = computer.add("node", "v22.24.0");
        let path = computer.home.path().join("bin");

        let (agent, found) = computer.detect("codex").await;
        let launch = found.launch.as_ref().unwrap();
        let adapter = computer.adapter("codex-acp-2.18.0.mjs");
        assert_eq!(launch.program, node);
        assert_eq!(launch.args, [adapter.to_str().unwrap()]);
        assert_eq!(
            env_of(launch),
            [
                ("PATH", path.to_str().unwrap()),
                ("NO_BROWSER", "1"),
                ("CODEX_PATH", codex.to_str().unwrap()),
            ]
        );
        assert_eq!(launch.cwd, computer.home.path().join("work"));
        assert_eq!(fs::metadata(&adapter).unwrap().len(), 2_452_749);

        let view = found.view(&agent);
        assert_eq!(view.state, AgentState::Stopped);
        assert_eq!(view.problem, None);
        assert_eq!(view.version.unwrap(), "0.180.0");
        assert_eq!(view.adapter_version.unwrap(), "2.18.0");

        let adapter = computer.adapter(
            "claude-agent-acp-0.119.2/node_modules/@agentclientprotocol/claude-agent-acp/dist/index.js",
        );
        fs::create_dir_all(adapter.parent().unwrap()).unwrap();
        fs::write(&adapter, "").unwrap();
        let (_, found) = computer.detect("claude").await;
        let launch = found.launch.unwrap();
        assert_eq!(launch.program, node);
        assert_eq!(launch.args, [adapter.to_str().unwrap()]);
        assert_eq!(
            env_of(&launch)[1..],
            [
                ("NO_BROWSER", "1"),
                ("CLAUDE_AGENT_ACP_PROTOCOL", "v1"),
                ("CLAUDE_CODE_EXECUTABLE", claude.to_str().unwrap()),
            ]
        );
        assert_eq!(found.version.unwrap(), "2.1.330");
        assert_eq!(found.adapter_version.unwrap(), "0.119.2");
    }

    #[tokio::test]
    async fn an_agent_is_not_started_in_a_folder_that_nobody_trusts() {
        let computer = Computer::new();
        computer.add("codex", "codex-cli 0.180.0");
        computer.add("node", "v22.3.0");
        let (codex, found) = computer.detect("codex").await;
        let env = Env::new(computer.settings.clone()).unwrap();
        let own = computer.home.path().join("bridge");
        let trust = Trust::new(StateDir::at(&own).unwrap(), &env);
        let shared = computer.home.path().join("work");
        let folder = || found.launch(&codex, &trust).unwrap().cwd;
        assert_eq!(folder(), shared);

        fs::create_dir(shared.join(".codex")).unwrap();
        fs::write(shared.join(".codex/config.toml"), "").unwrap();
        assert_eq!(folder(), own);
        trust
            .allow(&codex.id, &shared, TrustedBy::Client, 1)
            .unwrap();
        assert_eq!(folder(), shared);
    }

    #[tokio::test]
    async fn an_agent_that_speaks_acp_is_started_itself() {
        let computer = Computer::new();
        let opencode = computer.add("opencode", "opencode v2.6.7");
        let cursor = computer.add("cursor-agent", "2026.12.23-045d656");
        for (agent, program, version) in [
            ("opencode", opencode, "2.6.7"),
            ("cursor", cursor, "2026.12.23"),
        ] {
            let (_, found) = computer.detect(agent).await;
            let launch = found.launch.unwrap();
            assert_eq!(launch.program, program);
            assert_eq!(launch.args, ["acp"]);
            assert_eq!(found.version.unwrap(), version);
            assert_eq!(found.adapter_version, None);
        }
    }

    #[tokio::test]
    async fn what_is_missing_is_told_in_the_words_of_the_protocol() {
        let mut computer = Computer::new();
        computer.add("codex", "codex-cli 0.150.0");
        computer.add("claude", "2.1.330 [Claude Code]");
        computer.add("node", "v22.24.0");
        for (agent, expected) in [
            ("opencode", "error.agent_not_installed"),
            ("codex", "error.agent_unsupported_version"),
            ("claude", "error.agent_adapter_missing"),
        ] {
            let mut expected = example(expected)["error"].take();
            if cfg!(windows) && agent == "opencode" {
                expected["data"]["action"]["command"] = json!("npm i -g @opencode/cli");
            }
            let error = computer.problem(agent).await;
            assert_eq!(expected["message"], error.message);
            assert_eq!(expected["data"], serde_json::to_value(error.data).unwrap());
        }

        computer.set("BRIDGE_ENABLED_ENGINES", "codex");
        let expected = example("error.agent_disabled")["error"].take();
        let error = computer.problem("claude").await;
        assert_eq!(expected["message"], error.message);
        assert_eq!(expected["data"], serde_json::to_value(error.data).unwrap());
    }

    #[tokio::test]
    async fn an_app_gets_the_whole_agent_also_when_it_cannot_run() {
        let computer = Computer::new();
        computer.add("claude", "2.1.330 [Claude Code]");
        computer.add("node", "v22.24.0");
        let list = example("agents.list.response");
        let agents = list["result"]["agents"].as_array().unwrap();
        let unusable = agents.iter().filter(|agent| !agent["problem"].is_null());
        let mut compared = 0;
        for expected in unusable {
            let id = expected["id"].as_str().unwrap();
            let mut expected = expected.clone();
            if cfg!(windows) && id == "cursor" {
                expected["problem"]["action"]["command"] =
                    json!("irm 'https://cursor.com/install?win32=true' | iex");
            }
            let (agent, found) = computer.detect(id).await;
            assert_eq!(serde_json::to_value(found.view(&agent)).unwrap(), expected);
            compared += 1;
        }
        assert!(compared > 0);
    }

    #[tokio::test]
    async fn a_node_that_does_not_fit_is_named() {
        for (node, agent, message) in [
            (None, "codex", "Node.js was not found on this computer."),
            (
                Some("v18.12.0"),
                "codex",
                "Node.js 18.12.0 is too old for Codex. Version 18.17 or newer is needed.",
            ),
            (
                Some("v20.2.0"),
                "codex",
                "Node.js 20.2.0 is too old for Codex. Version 20.3 or newer is needed.",
            ),
            (
                Some("v20.19.5"),
                "claude",
                "Node.js 20.19.5 is too old for Claude. Version 22 or newer is needed.",
            ),
        ] {
            let computer = Computer::new();
            computer.add("codex", "codex-cli 0.180.0");
            computer.add("claude", "2.1.330 [Claude Code]");
            if let Some(version) = node {
                computer.add("node", version);
            }
            let error = computer.problem(agent).await;
            assert_eq!(error.message, message);
            assert_eq!(error.code(), ErrorCode::AgentAdapterMissing);
            assert_eq!(error.data.action, None);
        }
    }

    #[tokio::test]
    async fn a_setting_that_leads_nowhere_is_named() {
        let mut computer = Computer::new();
        computer.add("codex", "codex-cli 0.180.0");
        let other = computer.add("other", "hello");
        let nowhere = computer.home.path().join("nowhere");
        let nowhere = nowhere.to_str().unwrap();
        // The person of the menu app writes the path of Node down. It may be another program.
        for node in [nowhere, other.to_str().unwrap()] {
            computer.set("CLAWDEX_NODE_BIN", node);
            assert_eq!(
                computer.problem("codex").await.message,
                format!(
                    "Node.js was not found on this computer. \
                     CLAWDEX_NODE_BIN names {node}, which does not run."
                )
            );
        }

        computer.set("OPENCODE_CLI_BIN", nowhere);
        let error = computer.problem("opencode").await;
        assert_eq!(error.code(), ErrorCode::AgentNotInstalled);
        assert_eq!(error.data.action, None);
        assert_eq!(
            error.message,
            format!(
                "OpenCode is not installed on this computer. \
                 OPENCODE_CLI_BIN names {nowhere}, which was not found."
            )
        );

        computer.set("CLAWDEX_NODE_BIN", computer.add("node", "v22.24.0"));
        computer.set("CLAWDEX_CODEX_ACP", nowhere);
        assert_eq!(
            computer.problem("codex").await.message,
            format!(
                "The Codex adapter is not installed on this computer. \
                 CLAWDEX_CODEX_ACP names {nowhere}, which was not found."
            )
        );
    }

    #[tokio::test]
    async fn settings_replace_the_program_the_adapter_and_node() {
        let mut computer = Computer::new();
        let codex = computer.add("codex-nightly", "codex-cli 0.190.0");
        let node = script(&computer.home.path().join("node-22"), "echo v22.24.0");
        let adapter = computer.home.path().join("my-adapter.js");
        fs::write(&adapter, "").unwrap();
        computer.set("CODEX_CLI_BIN", "codex-nightly");
        computer.set("CLAWDEX_NODE_BIN", &node);
        computer.set("CLAWDEX_CODEX_ACP", &adapter);

        let (_, found) = computer.detect("codex").await;
        let launch = found.launch.unwrap();
        assert_eq!(launch.program, node);
        assert_eq!(launch.args, [adapter.to_str().unwrap()]);
        assert!(env_of(&launch).contains(&("CODEX_PATH", codex.to_str().unwrap())));
        assert_eq!(found.version.unwrap(), "0.190.0");
        assert_eq!(found.adapter_version, None);
    }

    #[tokio::test]
    async fn a_program_that_tells_no_version_is_used() {
        let computer = Computer::new();
        let opencode = computer.add("opencode", "nightly");
        let (_, found) = computer.detect("opencode").await;
        assert_eq!(found.launch.unwrap().program, opencode);
        assert_eq!(found.version, None);
    }

    #[tokio::test]
    async fn an_agent_of_the_person_is_not_asked_for_its_version() {
        let computer = Computer::new();
        let mine = computer.add("mine", "10.9.8");
        let list = json!({"v": 1, "agents": [
            {"id": "mine", "name": "Mine", "command": "mine", "args": ["acp"], "env": {"PATH": "/mine"}},
            {"id": "gone", "name": "Gone", "command": "gone"},
        ]});
        fs::create_dir(computer.home.path().join(".clawdex")).unwrap();
        let file = computer.home.path().join(".clawdex").join("agents.json");
        fs::write(file, list.to_string()).unwrap();

        let (_, found) = computer.detect("mine").await;
        let launch = found.launch.unwrap();
        assert_eq!(launch.program, mine);
        assert_eq!(launch.args, ["acp"]);
        // The last one counts.
        assert_eq!(env_of(&launch).last(), Some(&("PATH", "/mine")));
        assert_eq!(found.version, None);
        assert_eq!(
            computer.problem("gone").await.message,
            "Gone is not installed on this computer. agents.json names gone, which was not found."
        );
    }

    #[tokio::test]
    async fn an_adapter_that_cannot_be_written_is_a_problem_of_the_agent() {
        let computer = Computer::new();
        computer.add("codex", "codex-cli 0.180.0");
        computer.add("node", "v22.24.0");
        fs::write(computer.home.path().join(".clawdex"), "a file").unwrap();
        let error = computer.problem("codex").await;
        assert_eq!(error.code(), ErrorCode::AgentAdapterMissing);
        assert!(
            error
                .message
                .starts_with("The Codex adapter cannot be written to "),
            "{}",
            error.message
        );
    }
}

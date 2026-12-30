//! Which agents there are, and what the settings of the bridge make of them.

use super::{custom::add_custom, Env};
use crate::{
    acp::profile::{profile, AgentProfile},
    core::model::AgentId,
};
use serde::Deserialize;
use std::{
    ffi::OsString,
    fmt,
    path::{Path, PathBuf},
};

/// The Codex adapter, one file of JavaScript. Only `scripts/update-acp-adapters.js` changes it and
/// its entry in the lock.
static CODEX_ACP: &[u8] = include_bytes!("../../vendor/acp/codex-acp.mjs");
static LOCK: &str = include_str!("../../vendor/acp/agents.lock.json");

/// Settings of 5.x that mean nothing to this bridge.
const UNUSED: &[&str] = &[
    "BRIDGE_OPENCODE_HOST",
    "BRIDGE_OPENCODE_PORT",
    "BRIDGE_OPENCODE_SERVER_USERNAME",
    "BRIDGE_OPENCODE_SERVER_PASSWORD",
    "OPENCODE_SERVER_USERNAME",
    "OPENCODE_SERVER_PASSWORD",
    "CODEX_CLI_TIMEOUT_MS",
    "CURSOR_APP_SERVER_BIN",
];

/// The agents, with the settings of the bridge applied.
pub struct Catalog {
    /// In the order in which apps show them. At least one is enabled.
    pub agents: Vec<CatalogEntry>,
    /// The agent of a new session when the client names none. It is enabled.
    pub default_agent: AgentId,
    /// The agents that shipped apps get to see, first the one they mean when they name none.
    pub legacy_agents: Vec<AgentId>,
    /// Lines for the log: settings that have no effect, or not the one that was meant.
    pub notes: Vec<String>,
}

/// An agent, whether it is installed or not.
#[derive(Clone)]
pub struct CatalogEntry {
    pub id: AgentId,
    pub name: String,
    pub icon_key: String,
    /// False when the operator turned it off.
    pub enabled: bool,
    pub program: Program,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    /// `None` for an agent that speaks ACP itself.
    pub adapter: Option<Adapter>,
    /// `None` for an agent of `agents.json`.
    pub install: Option<Install>,
    pub profile: &'static AgentProfile,
    pub experimental: bool,
}

#[derive(Clone)]
pub enum Program {
    /// Its usual name. It is looked for on the PATH.
    Usual(&'static str),
    /// A path when it holds a separator, else a name like the usual one.
    Set(Setting),
}

/// What a person wrote down instead of the usual.
#[derive(Clone)]
pub struct Setting {
    pub value: OsString,
    /// The variable or the file that holds it.
    pub place: String,
}

/// How a person gets the agent's program.
#[derive(Clone)]
pub struct Install {
    pub command: &'static str,
    /// The oldest version that works, and the command that brings a newer one.
    pub oldest: Option<(Version, &'static str)>,
}

/// A Node program that stands between the bridge and an agent without ACP.
#[derive(Clone)]
pub struct Adapter {
    pub source: AdapterSource,
    /// The first Node that works, as major and minor version, for each line of releases. What lies
    /// between two lines does not work.
    pub node: Vec<(u64, u64)>,
    /// The variable that tells the adapter where the agent's program is.
    pub program_env: &'static str,
}

#[derive(Clone)]
pub enum AdapterSource {
    /// Part of the bridge program.
    Embedded {
        file: String,
        version: String,
        content: &'static [u8],
    },
    /// Put on the computer by `clawdex agents install`.
    Installed { package: String, version: String },
    /// The path of a file.
    Set(Setting),
}

/// The version `x.y.z` of a program.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(pub [u64; 3]);

impl Catalog {
    pub fn load(env: &Env) -> Self {
        let mut notes = Vec::new();
        let mut agents = built_in(env);
        add_custom(&mut agents, env, &mut notes);

        let listed = named_agents(env, "BRIDGE_ENABLED_ENGINES");
        let known = |name: &str| agents.iter().any(|agent| agent.id.0 == name);
        for name in listed.iter().filter(|name| !known(name)) {
            notes.push(format!(
                "BRIDGE_ENABLED_ENGINES names {name}, which this bridge does not know"
            ));
        }
        if !listed.is_empty() {
            for agent in &mut agents {
                agent.enabled = listed.contains(&agent.id.0);
            }
            if !agents.iter().any(|agent| agent.enabled) {
                // The list was meant as a limit, so it does not turn on every agent.
                agents[0].enabled = true;
                notes.push(format!(
                    "BRIDGE_ENABLED_ENGINES names no agent that this bridge knows. Only {} is on",
                    agents[0].name
                ));
            }
        }

        let enabled = || {
            let agents = agents.iter().filter(|agent| agent.enabled);
            agents.map(|agent| &agent.id)
        };
        let wanted = named_agents(env, "BRIDGE_ACTIVE_ENGINE");
        let default_agent = enabled()
            .find(|id| wanted.contains(&id.0))
            .or_else(|| enabled().next())
            .unwrap_or(&agents[0].id)
            .clone();
        if !wanted.is_empty() && !wanted.contains(&default_agent.0) {
            notes.push(format!(
                "BRIDGE_ACTIVE_ENGINE names {}, which is not on. New sessions get {}",
                wanted.join(","),
                default_agent.0
            ));
        }

        // Shipped apps know three agents. They got Cursor only where somebody asked for it.
        let mut legacy_agents: Vec<AgentId> = enabled()
            .filter(|id| match id.0.as_str() {
                "codex" | "opencode" => true,
                "cursor" => listed.contains(&id.0) || wanted.contains(&id.0),
                _ => false,
            })
            .cloned()
            .collect();
        legacy_agents.sort_by_key(|id| *id != default_agent);

        let unused = UNUSED.iter().filter(|name| env.get(name).is_some());
        let unused: Vec<_> = unused.copied().collect();
        if !unused.is_empty() {
            notes.push(format!("not used by this bridge: {}", unused.join(", ")));
        }

        Self {
            agents,
            default_agent,
            legacy_agents,
            notes,
        }
    }

    pub fn get(&self, id: &AgentId) -> Option<&CatalogEntry> {
        self.agents.iter().find(|agent| agent.id == *id)
    }
}

/// The agents that a setting names, separated by commas.
fn named_agents(env: &Env, variable: &str) -> Vec<String> {
    let value = env.get(variable).unwrap_or_default().to_string_lossy();
    value
        .split(',')
        .map(|name| name.trim().to_ascii_lowercase())
        .filter(|name| !name.is_empty())
        .map(|name| match name.as_str() {
            "claude-code" => "claude".to_string(),
            _ => name,
        })
        .collect()
}

/// Folders where installers put programs. A bridge that was started as a service does not have them
/// on its PATH.
pub fn program_folders(env: &Env) -> Vec<PathBuf> {
    let in_home = [
        ".local/bin",
        ".npm-global/bin",
        ".bun/bin",
        ".codex/bin",
        ".opencode/bin",
    ];
    let mut folders: Vec<PathBuf> = in_home
        .iter()
        .map(|folder| env.home().join(folder).components().collect())
        .collect();
    if cfg!(windows) {
        let from = |variable, folder| Some(Path::new(env.get(variable)?).join(folder));
        folders.extend(from("APPDATA", "npm"));
        folders.extend(from("LOCALAPPDATA", "cursor-agent"));
    } else {
        folders.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
    }
    folders
}

fn built_in(env: &Env) -> Vec<CatalogEntry> {
    let lock: Lock = serde_json::from_str(LOCK).expect("the lock is part of the program");
    let agent = |id: &str, name: &str, program: Program, install: Install| CatalogEntry {
        id: AgentId(id.to_string()),
        name: name.to_string(),
        icon_key: id.to_string(),
        enabled: true,
        program,
        args: Vec::new(),
        env: Vec::new(),
        adapter: None,
        install: Some(install),
        profile: profile(id),
        experimental: false,
    };
    let adapter = |variable: &str, source: AdapterSource, node, program_env| {
        Some(Adapter {
            source: Setting::read(env, variable).map_or(source, AdapterSource::Set),
            node,
            program_env,
        })
    };
    let on_windows = cfg!(windows);

    vec![
        CatalogEntry {
            env: variables(&[("NO_BROWSER", "1")]),
            adapter: adapter(
                "CLAWDEX_CODEX_ACP",
                AdapterSource::Embedded {
                    file: format!("codex-acp-{}.mjs", lock.codex.version),
                    version: lock.codex.version,
                    content: CODEX_ACP,
                },
                // The first ones with `AbortSignal.any`. Node 19 never got it.
                vec![(18, 17), (20, 3)],
                "CODEX_PATH",
            ),
            ..agent(
                "codex",
                "Codex",
                Program::read(env, "CODEX_CLI_BIN", "codex"),
                Install {
                    command: "npm i -g @openai/codex",
                    oldest: Version::find(&lock.codex.min_agent_version)
                        .map(|version| (version, "npm i -g @openai/codex@latest")),
                },
            )
        },
        CatalogEntry {
            args: vec!["acp".to_string()],
            // It would replace itself under the running bridge.
            env: variables(&[("OPENCODE_DISABLE_AUTOUPDATE", "1")]),
            ..agent(
                "opencode",
                "OpenCode",
                Program::read(env, "OPENCODE_CLI_BIN", "opencode"),
                Install {
                    command: if on_windows {
                        "npm i -g @opencode/cli"
                    } else {
                        "curl -fsSL https://opencode.ai/install | bash"
                    },
                    oldest: None,
                },
            )
        },
        CatalogEntry {
            env: variables(&[("NO_BROWSER", "1"), ("CLAUDE_AGENT_ACP_PROTOCOL", "v1")]),
            adapter: adapter(
                "CLAWDEX_CLAUDE_ACP",
                AdapterSource::Installed {
                    package: lock.claude.package,
                    version: lock.claude.version,
                },
                vec![at_least(&lock.claude.node)],
                "CLAUDE_CODE_EXECUTABLE",
            ),
            experimental: true,
            ..agent(
                "claude",
                "Claude",
                Program::read(env, "CLAUDE_CLI_BIN", "claude"),
                Install {
                    command: "npm i -g @anthropic-ai/claude-code",
                    oldest: Some((Version([2, 1, 327]), "claude update")),
                },
            )
        },
        CatalogEntry {
            args: vec!["acp".to_string()],
            experimental: true,
            // Its installer also makes a program named `agent`. Other tools do that, too, so the
            // bridge does not look for it.
            ..agent(
                "cursor",
                "Cursor",
                Program::read(env, "CURSOR_CLI_BIN", "cursor-agent"),
                Install {
                    command: if on_windows {
                        "irm 'https://cursor.com/install?win32=true' | iex"
                    } else {
                        "curl https://cursor.com/install -fsS | bash"
                    },
                    oldest: None,
                },
            )
        },
    ]
}

fn variables(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .map(|(name, value)| (name.to_string(), value.to_string()))
        .collect()
}

/// What the bridge uses of `agents.lock.json`: the versions of the adapters that it works with.
#[derive(Deserialize)]
struct Lock {
    #[serde(rename = "codex-acp")]
    codex: CodexLock,
    #[serde(rename = "claude-agent-acp")]
    claude: ClaudeLock,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CodexLock {
    version: String,
    min_agent_version: String,
}

#[derive(Deserialize)]
struct ClaudeLock {
    package: String,
    version: String,
    /// The Node that it needs, like `>=22`.
    node: String,
}

/// The major and minor version in `>=22` or `>=22.12.0`.
fn at_least(range: &str) -> (u64, u64) {
    let mut numbers = range
        .trim_start_matches(">=")
        .split('.')
        .map(|number| number.parse().unwrap_or(0));
    (numbers.next().unwrap_or(0), numbers.next().unwrap_or(0))
}

impl Program {
    /// What the variable says, else the usual name.
    pub fn read(env: &Env, variable: &str, usual: &'static str) -> Self {
        match Setting::read(env, variable) {
            // The setup scripts write the usual name into the env file.
            Some(setting) if setting.value != usual => Self::Set(setting),
            _ => Self::Usual(usual),
        }
    }
}

impl Setting {
    fn read(env: &Env, variable: &str) -> Option<Self> {
        Some(Self {
            value: env.get(variable)?.to_os_string(),
            place: variable.to_string(),
        })
    }
}

impl Adapter {
    /// What the person needs instead when this Node does not run the adapter, like `18.17`.
    pub fn needed_node(&self, node: Version) -> Option<String> {
        let [major, minor, _] = node.0;
        let (line, first) = *self.node.iter().find(|(line, _)| major <= *line)?;
        (major < line || minor < first).then(|| match first {
            0 => line.to_string(),
            _ => format!("{line}.{first}"),
        })
    }
}

impl Version {
    /// The first `x.y.z` in what a program prints about itself.
    pub fn find(text: &str) -> Option<Self> {
        text.split(|char: char| !char.is_ascii_digit() && char != '.')
            .find_map(|word| {
                let mut numbers = word.split('.').map(|number| number.parse().ok());
                Some(Self([numbers.next()??, numbers.next()??, numbers.next()??]))
            })
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [major, minor, patch] = self.0;
        write!(f, "{major}.{minor}.{patch}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{engine::general_purpose::STANDARD, Engine};
    use serde_json::Value;
    use sha2::{Digest, Sha512};

    /// The agents for the lines of an env file, in an empty home folder.
    fn load(file: &str) -> Catalog {
        let home = tempfile::tempdir().unwrap();
        let home = ["HOME", "USERPROFILE"].map(|name| (name, home.path().to_str().unwrap()));
        let lines = file.lines().filter_map(|line| line.trim().split_once('='));
        Catalog::load(&Env::new(home.into_iter().chain(lines)).unwrap())
    }

    fn ids<'a>(ids: impl IntoIterator<Item = &'a AgentId>) -> String {
        let ids: Vec<_> = ids.into_iter().map(|id| id.0.as_str()).collect();
        ids.join(",")
    }

    fn enabled(catalog: &Catalog) -> String {
        let enabled = catalog.agents.iter().filter(|agent| agent.enabled);
        ids(enabled.map(|agent| &agent.id))
    }

    #[test]
    fn env_files_of_5_x_keep_their_meaning() {
        let all = "codex,opencode,claude,cursor";
        for (settings, on, default, legacy, notes) in [
            ("", all, "codex", "codex,opencode", 0),
            (
                "BRIDGE_ACTIVE_ENGINE=codex\nBRIDGE_ENABLED_ENGINES=codex,opencode",
                "codex,opencode",
                "codex",
                "codex,opencode",
                0,
            ),
            (
                "BRIDGE_ACTIVE_ENGINE=opencode\nBRIDGE_ENABLED_ENGINES=opencode,codex",
                "codex,opencode",
                "opencode",
                "opencode,codex",
                0,
            ),
            (
                "BRIDGE_ACTIVE_ENGINE=cursor\nBRIDGE_ENABLED_ENGINES=cursor,codex",
                "codex,cursor",
                "cursor",
                "cursor,codex",
                0,
            ),
            (
                "BRIDGE_ACTIVE_ENGINE=cursor\nBRIDGE_ENABLED_ENGINES=cursor",
                "cursor",
                "cursor",
                "cursor",
                0,
            ),
            // One line for each name, one for the list and one for the active engine.
            (
                "BRIDGE_ACTIVE_ENGINE=pi\nBRIDGE_ENABLED_ENGINES=pi,t3code",
                "codex",
                "codex",
                "codex",
                4,
            ),
            (
                "BRIDGE_ENABLED_ENGINES=Claude-Code, pi ,",
                "claude",
                "claude",
                "",
                1,
            ),
            // The setup writes blank values for what was not chosen.
            (
                "BRIDGE_ACTIVE_ENGINE=\nBRIDGE_ENABLED_ENGINES=,",
                all,
                "codex",
                "codex,opencode",
                0,
            ),
            (
                "BRIDGE_ACTIVE_ENGINE=cursor",
                all,
                "cursor",
                "cursor,codex,opencode",
                0,
            ),
            (
                "BRIDGE_ACTIVE_ENGINE=opencode\nBRIDGE_ENABLED_ENGINES=cursor,codex",
                "codex,cursor",
                "codex",
                "codex,cursor",
                1,
            ),
        ] {
            let catalog = load(settings);
            assert_eq!(enabled(&catalog), on, "{settings}");
            assert_eq!(catalog.default_agent.0, default, "{settings}");
            assert_eq!(ids(&catalog.legacy_agents), legacy, "{settings}");
            assert_eq!(
                catalog.notes.len(),
                notes,
                "{settings}: {:?}",
                catalog.notes
            );
            assert_eq!(catalog.agents.len(), 4, "{settings}");
        }
    }

    #[test]
    fn settings_that_mean_nothing_any_more_are_named_once() {
        let catalog = load(
            "CODEX_CLI_BIN=codex
            CURSOR_API_KEY=secret
            CURSOR_APP_SERVER_BIN=/opt/cursor-app-server
            OPENCODE_SERVER_USERNAME=
            CODEX_CLI_TIMEOUT_MS=300000",
        );
        assert_eq!(
            catalog.notes,
            ["not used by this bridge: CODEX_CLI_TIMEOUT_MS, CURSOR_APP_SERVER_BIN"]
        );
    }

    #[test]
    fn a_setting_replaces_a_program_or_an_adapter() {
        let catalog = load(
            "CODEX_CLI_BIN=codex
            OPENCODE_CLI_BIN=opencode-next
            CLAUDE_CLI_BIN=
            CURSOR_CLI_BIN=/opt/cursor/cursor-agent
            CLAWDEX_CLAUDE_ACP=/src/claude-agent-acp/dist/index.js",
        );
        let programs = catalog.agents.iter().map(|agent| match &agent.program {
            Program::Usual(name) => format!("usual {name}"),
            Program::Set(set) => format!("{}={}", set.place, set.value.to_str().unwrap()),
        });
        assert_eq!(
            programs.collect::<Vec<_>>(),
            [
                "usual codex",
                "OPENCODE_CLI_BIN=opencode-next",
                "usual claude",
                "CURSOR_CLI_BIN=/opt/cursor/cursor-agent",
            ]
        );
        let adapter = |index: usize| &catalog.agents[index].adapter.as_ref().unwrap().source;
        assert!(matches!(adapter(0), AdapterSource::Embedded { .. }));
        assert!(matches!(adapter(2), AdapterSource::Set(set) if set.place == "CLAWDEX_CLAUDE_ACP"));
    }

    #[test]
    fn the_embedded_adapter_is_the_one_that_the_lock_describes() {
        let lock: Value = serde_json::from_str(LOCK).unwrap();
        let entry = &lock["codex-acp"];
        assert_eq!(entry["bytes"], CODEX_ACP.len());
        let digest = STANDARD.encode(Sha512::digest(CODEX_ACP));
        assert_eq!(entry["sha512"], digest);

        let codex = &load("").agents[0];
        let oldest = codex.install.as_ref().unwrap().oldest.unwrap().0;
        assert_eq!(entry["minAgentVersion"], oldest.to_string());
    }

    #[test]
    fn a_version_is_found_in_what_programs_print() {
        for (printed, version) in [
            ("codex-cli 0.180.0\n", Some([0, 180, 0])),
            ("opencode v2.6.7", Some([2, 6, 7])),
            ("2.1.330 (Claude Code)", Some([2, 1, 330])),
            ("2026.12.23-045d656", Some([2026, 12, 23])),
            ("v22.24.0", Some([22, 24, 0])),
            ("0.181.0-alpha.3", Some([0, 181, 0])),
            ("version 3, built 12.5 days ago", None),
            ("", None),
        ] {
            assert_eq!(
                Version::find(printed).map(|found| found.0),
                version,
                "{printed}"
            );
        }
        assert!(Version([0, 166, 0]) > Version([0, 99, 9]));
    }

    #[test]
    fn an_adapter_says_which_node_it_needs() {
        let catalog = load("");
        let needed = |index: usize, node| {
            let adapter = catalog.agents[index].adapter.as_ref().unwrap();
            adapter.needed_node(Version(node)).unwrap_or_default()
        };
        let codex: [([u64; 3], &str); 9] = [
            ([16, 20, 2], "18.17"),
            ([18, 12, 0], "18.17"),
            ([18, 17, 0], ""),
            ([18, 20, 8], ""),
            ([19, 9, 0], "20.3"),
            ([20, 2, 0], "20.3"),
            ([20, 3, 0], ""),
            ([21, 0, 0], ""),
            ([24, 1, 0], ""),
        ];
        for (node, version) in codex {
            assert_eq!(needed(0, node), version, "{node:?}");
        }
        assert_eq!(needed(2, [20, 19, 0]), "22");
        assert_eq!(needed(2, [22, 0, 0]), "");
        assert_eq!(at_least(">=22.12.0"), (22, 12));
    }
}

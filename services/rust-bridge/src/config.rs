//! The settings of the bridge: environment variables, which the start script takes from
//! `.env.secure`.

use crate::*;

#[derive(Clone)]
pub(crate) struct BridgeConfig {
    pub(crate) host: String,
    pub(crate) port: u16,
    pub(crate) preview_port: u16,
    pub(crate) connect_url: Option<String>,
    pub(crate) preview_connect_url: Option<String>,
    pub(crate) workdir: PathBuf,
    pub(crate) cli_bin: String,
    pub(crate) opencode_cli_bin: String,
    pub(crate) cursor_app_server_bin: String,
    pub(crate) active_engine: BridgeRuntimeEngine,
    pub(crate) enabled_engines: Vec<BridgeRuntimeEngine>,
    pub(crate) opencode_host: String,
    pub(crate) opencode_port: u16,
    pub(crate) opencode_server_username: String,
    pub(crate) opencode_server_password: Option<String>,
    pub(crate) auth_token: Option<String>,
    pub(crate) auth_enabled: bool,
    pub(crate) allow_insecure_no_auth: bool,
    pub(crate) allow_query_token_auth: bool,
    pub(crate) allow_outside_root_cwd: bool,
    pub(crate) disable_terminal_exec: bool,
    pub(crate) terminal_allowed_commands: HashSet<String>,
    pub(crate) show_pairing_qr: bool,
}

#[cfg(test)]
impl BridgeConfig {
    /// A loopback bridge with a token and closed gates. Tests change only the fields they are about.
    pub(crate) fn for_tests() -> Self {
        Self {
            host: "127.0.0.1".to_string(),
            port: 8787,
            preview_port: 8788,
            connect_url: None,
            preview_connect_url: None,
            workdir: PathBuf::from("/tmp/workdir"),
            cli_bin: "codex".to_string(),
            opencode_cli_bin: "opencode".to_string(),
            cursor_app_server_bin: "cursor-app-server".to_string(),
            active_engine: BridgeRuntimeEngine::Codex,
            enabled_engines: vec![BridgeRuntimeEngine::Codex],
            opencode_host: "127.0.0.1".to_string(),
            opencode_port: 4090,
            opencode_server_username: "opencode".to_string(),
            opencode_server_password: Some("secret-token".to_string()),
            auth_token: Some("secret-token".to_string()),
            auth_enabled: true,
            allow_insecure_no_auth: false,
            allow_query_token_auth: false,
            allow_outside_root_cwd: false,
            disable_terminal_exec: false,
            terminal_allowed_commands: HashSet::new(),
            show_pairing_qr: false,
        }
    }
}

impl BridgeConfig {
    /// The error is a sentence for the person who started the bridge.
    pub(crate) fn from_env() -> Result<Self, String> {
        Self::read(&|name| {
            let value = env::var_os(name)?;
            Some(value.to_string_lossy().into_owned())
        })
    }

    /// `variable` gives the value of an environment variable. An empty one counts as not set, as in
    /// `agents::Env`: the setup script writes lines without a value.
    fn read(variable: &dyn Fn(&str) -> Option<String>) -> Result<Self, String> {
        let set = |name: &str| {
            let value = variable(name)?.trim().to_string();
            (!value.is_empty()).then_some(value)
        };
        let flag = |name: &str, default: bool| match set(name) {
            None => default,
            Some(value) if value.eq_ignore_ascii_case("true") => true,
            Some(value) if value.eq_ignore_ascii_case("false") => false,
            Some(value) => {
                eprintln!("{name}={value} is neither true nor false. The bridge takes {default}");
                default
            }
        };
        let port_of = |name: &str, default: u16| match set(name) {
            None => default,
            Some(value) => value.parse().unwrap_or_else(|_| {
                eprintln!("{name}={value} is not a port. The bridge takes {default}");
                default
            }),
        };
        let url = |name: &str| match set(name) {
            None => Ok(None),
            Some(value) => normalize_connect_url(&value)
                .map(Some)
                .ok_or_else(|| format!("{name} must be a valid http:// or https:// base URL")),
        };

        let port = port_of("BRIDGE_PORT", 8787);
        let next = match port {
            // For both the system chooses a port that is free.
            0 => 0,
            port => port.checked_add(1).unwrap_or(8788),
        };
        let preview_port = port_of("BRIDGE_PREVIEW_PORT", next);
        if preview_port == port && port != 0 {
            return Err("BRIDGE_PREVIEW_PORT must differ from BRIDGE_PORT".to_string());
        }
        let workdir = match set("BRIDGE_WORKDIR") {
            Some(path) => PathBuf::from(path),
            None => env::current_dir().map_err(|error| format!("no folder to work in: {error}"))?,
        };

        let auth_token = set("BRIDGE_AUTH_TOKEN");
        let allow_insecure_no_auth = flag("BRIDGE_ALLOW_INSECURE_NO_AUTH", false);
        if auth_token.is_none() && !allow_insecure_no_auth {
            return Err(
                "BRIDGE_AUTH_TOKEN is required. Set BRIDGE_ALLOW_INSECURE_NO_AUTH=true only for local development."
                    .to_string(),
            );
        }

        let or = |name: &str, default: &str| set(name).unwrap_or_else(|| default.to_string());
        let (active_engine, enabled_engines) =
            engines(set("BRIDGE_ACTIVE_ENGINE"), set("BRIDGE_ENABLED_ENGINES"));
        Ok(Self {
            host: or("BRIDGE_HOST", "127.0.0.1"),
            port,
            preview_port,
            connect_url: url("BRIDGE_CONNECT_URL")?,
            preview_connect_url: url("BRIDGE_PREVIEW_CONNECT_URL")?,
            workdir: resolve_bridge_workdir(workdir)?,
            cli_bin: or("CODEX_CLI_BIN", "codex"),
            opencode_cli_bin: or("OPENCODE_CLI_BIN", "opencode"),
            cursor_app_server_bin: or("CURSOR_APP_SERVER_BIN", "cursor-app-server"),
            active_engine,
            enabled_engines,
            opencode_host: or("BRIDGE_OPENCODE_HOST", "127.0.0.1"),
            opencode_port: port_of("BRIDGE_OPENCODE_PORT", 4090),
            opencode_server_username: set("BRIDGE_OPENCODE_SERVER_USERNAME")
                .unwrap_or_else(|| or("OPENCODE_SERVER_USERNAME", "opencode")),
            opencode_server_password: set("BRIDGE_OPENCODE_SERVER_PASSWORD")
                .or_else(|| set("OPENCODE_SERVER_PASSWORD"))
                .or_else(|| auth_token.clone()),
            auth_enabled: auth_token.is_some(),
            auth_token,
            allow_insecure_no_auth,
            allow_query_token_auth: flag("BRIDGE_ALLOW_QUERY_TOKEN_AUTH", false),
            allow_outside_root_cwd: flag("BRIDGE_ALLOW_OUTSIDE_ROOT_CWD", true),
            disable_terminal_exec: flag("BRIDGE_DISABLE_TERMINAL_EXEC", false),
            terminal_allowed_commands: or("BRIDGE_TERMINAL_ALLOWED_COMMANDS", "pwd,ls,cat,git")
                .split(',')
                .map(|command| command.trim().to_string())
                .filter(|command| !command.is_empty())
                .collect(),
            show_pairing_qr: flag("BRIDGE_SHOW_PAIRING_QR", true),
        })
    }

    pub(crate) fn is_authorized_with_bridge_token(
        &self,
        headers: &HeaderMap,
        query_token: Option<&str>,
    ) -> bool {
        let expected = match &self.auth_token {
            Some(token) => token,
            None => return false,
        };

        if let Some(token) = extract_bearer_token(headers) {
            if constant_time_eq(token, expected) {
                return true;
            }
        }

        if self.allow_query_token_auth {
            if let Some(token) = query_token.map(str::trim).filter(|token| !token.is_empty()) {
                if constant_time_eq(token, expected) {
                    return true;
                }
            }
        }

        false
    }
}

pub(crate) fn extract_bearer_token(headers: &HeaderMap) -> Option<&str> {
    let raw = headers.get("authorization")?.to_str().ok()?;
    let mut parts = raw.split_whitespace();
    let scheme = parts.next()?;
    let token = parts.next()?;
    if !scheme.eq_ignore_ascii_case("bearer") || parts.next().is_some() {
        return None;
    }
    let trimmed = token.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(trimmed)
}

pub(crate) fn resolve_bridge_workdir(raw_workdir: PathBuf) -> Result<PathBuf, String> {
    if !raw_workdir.is_absolute() {
        return Err(format!(
            "BRIDGE_WORKDIR must be an absolute path (got: {})",
            raw_workdir.to_string_lossy()
        ));
    }

    let canonical = std::fs::canonicalize(&raw_workdir).map_err(|error| {
        format!(
            "BRIDGE_WORKDIR is invalid or inaccessible ({}): {error}",
            raw_workdir.to_string_lossy()
        )
    })?;

    Ok(normalize_path(&canonical))
}

pub(crate) fn read_non_empty_env(name: &str) -> Option<String> {
    env::var(name)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

pub(crate) fn normalize_connect_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    let mut parsed = Url::parse(trimmed).ok()?;
    match parsed.scheme() {
        "http" | "https" => {}
        _ => return None,
    }
    if parsed.host_str().is_none() || !parsed.username().is_empty() || parsed.password().is_some() {
        return None;
    }

    let normalized_path = parsed.path().trim_end_matches('/').to_string();
    let final_path = if normalized_path.is_empty() {
        ""
    } else {
        normalized_path.as_str()
    };
    parsed.set_path(final_path);
    parsed.set_query(None);
    parsed.set_fragment(None);

    Some(parsed.to_string().trim_end_matches('/').to_string())
}

pub(crate) fn constant_time_eq(left: &str, right: &str) -> bool {
    let left_bytes = left.as_bytes();
    let right_bytes = right.as_bytes();
    let max_len = left_bytes.len().max(right_bytes.len());

    let mut diff = left_bytes.len() ^ right_bytes.len();
    for index in 0..max_len {
        let left_byte = *left_bytes.get(index).unwrap_or(&0);
        let right_byte = *right_bytes.get(index).unwrap_or(&0);
        diff |= (left_byte ^ right_byte) as usize;
    }

    diff == 0
}

/// The engine that is meant when nobody names one, and the ones that are on. `agents::catalog` reads
/// the same settings, with the same rules, for the agents that take their place.
fn engines(
    active: Option<String>,
    enabled: Option<String>,
) -> (BridgeRuntimeEngine, Vec<BridgeRuntimeEngine>) {
    use BridgeRuntimeEngine::{Codex, Cursor, Opencode};
    let wanted = active.and_then(|name| {
        let engine = parse_bridge_runtime_engine(&name);
        if engine.is_none() {
            eprintln!("BRIDGE_ACTIVE_ENGINE={name} is no engine of this bridge");
        }
        engine
    });
    let on = match enabled {
        None => legacy_default_enabled_engines(wanted.unwrap_or(Codex)),
        Some(list) => parse_enabled_bridge_engines_csv(&list).unwrap_or_else(|error| {
            // The list was meant as a limit, so it does not turn on every engine.
            eprintln!("{error}. Only codex is on");
            vec![Codex]
        }),
    };
    let first = [Codex, Opencode, Cursor]
        .into_iter()
        .find(|it| on.contains(it));
    let active = wanted.filter(|it| on.contains(it)).or(first);
    (active.unwrap_or(Codex), on)
}

pub(crate) fn parse_enabled_bridge_engines_csv(
    raw: &str,
) -> Result<Vec<BridgeRuntimeEngine>, String> {
    let mut parsed = Vec::new();
    let mut seen = HashSet::new();
    for entry in raw.split(',') {
        let normalized = entry.trim().to_ascii_lowercase();
        if normalized.is_empty() {
            continue;
        }
        let Some(engine) = parse_bridge_runtime_engine(&normalized) else {
            continue;
        };
        if seen.insert(engine) {
            parsed.push(engine);
        }
    }

    if parsed.is_empty() {
        return Err(
            "BRIDGE_ENABLED_ENGINES must include one or more of: codex, opencode, cursor"
                .to_string(),
        );
    }

    Ok(parsed)
}

pub(crate) fn legacy_default_enabled_engines(
    requested_active_engine: BridgeRuntimeEngine,
) -> Vec<BridgeRuntimeEngine> {
    match requested_active_engine {
        BridgeRuntimeEngine::Codex => {
            vec![BridgeRuntimeEngine::Codex, BridgeRuntimeEngine::Opencode]
        }
        BridgeRuntimeEngine::Opencode => {
            vec![BridgeRuntimeEngine::Opencode, BridgeRuntimeEngine::Codex]
        }
        BridgeRuntimeEngine::Cursor => {
            vec![BridgeRuntimeEngine::Cursor, BridgeRuntimeEngine::Codex]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use BridgeRuntimeEngine::{Codex, Cursor, Opencode};

    /// Reads a file of settings that has a token and a folder, unless `lines` say otherwise.
    fn read(lines: &str) -> Result<BridgeConfig, String> {
        let workdir = env::temp_dir().to_string_lossy().into_owned();
        let lines = format!("BRIDGE_AUTH_TOKEN=secret\nBRIDGE_WORKDIR={workdir}\n{lines}");
        let set: HashMap<&str, &str> = lines
            .lines()
            .filter_map(|line| line.trim().split_once('='))
            .collect();
        BridgeConfig::read(&|name| set.get(name).map(|value| value.to_string()))
    }

    fn refused(lines: &str) -> String {
        match read(lines) {
            Ok(_) => panic!("{lines} is accepted"),
            Err(error) => error,
        }
    }

    #[test]
    fn the_engines_of_an_older_install_stay_on() {
        for (lines, active, enabled) in [
            ("", Codex, vec![Codex, Opencode]),
            (
                "BRIDGE_ENABLED_ENGINES=codex,opencode",
                Codex,
                vec![Codex, Opencode],
            ),
            (
                "BRIDGE_ENABLED_ENGINES=opencode,codex\nBRIDGE_ACTIVE_ENGINE=opencode",
                Opencode,
                vec![Opencode, Codex],
            ),
            (
                "BRIDGE_ENABLED_ENGINES=cursor,codex",
                Codex,
                vec![Cursor, Codex],
            ),
            ("BRIDGE_ENABLED_ENGINES=cursor", Cursor, vec![Cursor]),
            (
                "BRIDGE_ENABLED_ENGINES=cursor\nBRIDGE_ACTIVE_ENGINE=codex",
                Cursor,
                vec![Cursor],
            ),
            // A list that names nothing the bridge has is still a limit.
            ("BRIDGE_ENABLED_ENGINES=pi", Codex, vec![Codex]),
            ("BRIDGE_ENABLED_ENGINES=", Codex, vec![Codex, Opencode]),
            // An agent that only the new catalogue knows.
            ("BRIDGE_ACTIVE_ENGINE=claude", Codex, vec![Codex, Opencode]),
        ] {
            let config = read(lines).unwrap();
            assert_eq!(config.active_engine, active, "{lines}");
            assert_eq!(config.enabled_engines, enabled, "{lines}");
        }
    }

    #[test]
    fn a_file_of_the_old_setup_script_is_read() {
        let config = read(
            "BRIDGE_NETWORK_MODE=tailscale
             BRIDGE_HOST=100.64.0.7
             BRIDGE_PORT=8790
             BRIDGE_PREVIEW_PORT=8791
             BRIDGE_CONNECT_URL=http://100.64.0.7:8790/
             BRIDGE_PREVIEW_CONNECT_URL=http://100.64.0.7:8791
             BRIDGE_AUTH_TOKEN=0f3a
             BRIDGE_ALLOW_QUERY_TOKEN_AUTH=true
             BRIDGE_ACTIVE_ENGINE=codex
             BRIDGE_ENABLED_ENGINES=codex
             CODEX_CLI_BIN=codex
             OPENCODE_CLI_BIN=opencode
             CURSOR_APP_SERVER_BIN=cursor-app-server
             CURSOR_API_KEY=
             CURSOR_MODEL=",
        )
        .unwrap();

        assert_eq!((config.host.as_str(), config.port), ("100.64.0.7", 8790));
        assert_eq!(config.preview_port, 8791);
        assert_eq!(
            config.connect_url.as_deref(),
            Some("http://100.64.0.7:8790")
        );
        assert_eq!(config.auth_token.as_deref(), Some("0f3a"));
        assert!(config.auth_enabled && config.allow_query_token_auth);
        assert!(config.allow_outside_root_cwd && !config.disable_terminal_exec);
        assert_eq!(config.workdir, env::temp_dir().canonicalize().unwrap());
    }

    #[test]
    fn a_line_without_a_value_changes_nothing() {
        let empty = "BRIDGE_HOST=\nBRIDGE_PORT= \nBRIDGE_CONNECT_URL=\nBRIDGE_SHOW_PAIRING_QR=
                     BRIDGE_ALLOW_OUTSIDE_ROOT_CWD=\nBRIDGE_TERMINAL_ALLOWED_COMMANDS=";
        for lines in ["", empty] {
            let config = read(lines).unwrap();
            assert_eq!((config.host.as_str(), config.port), ("127.0.0.1", 8787));
            assert_eq!((config.preview_port, config.connect_url), (8788, None));
            assert!(config.show_pairing_qr && config.allow_outside_root_cwd);
            // An empty list does not allow every command.
            let mut commands: Vec<_> = config.terminal_allowed_commands.into_iter().collect();
            commands.sort();
            assert_eq!(commands, ["cat", "git", "ls", "pwd"]);
        }
    }

    #[test]
    fn a_value_that_makes_no_sense_is_as_good_as_none() {
        let config = read(
            "BRIDGE_PORT=87870
             BRIDGE_ALLOW_OUTSIDE_ROOT_CWD=maybe
             BRIDGE_DISABLE_TERMINAL_EXEC=maybe",
        )
        .unwrap();
        assert_eq!((config.port, config.preview_port), (8787, 8788));
        assert!(config.allow_outside_root_cwd && !config.disable_terminal_exec);
    }

    #[test]
    fn a_bridge_without_a_token_starts_only_when_it_is_told_to() {
        assert!(refused("BRIDGE_AUTH_TOKEN= ").contains("BRIDGE_AUTH_TOKEN is required"));
        let config = read("BRIDGE_AUTH_TOKEN=\nBRIDGE_ALLOW_INSECURE_NO_AUTH=TRUE").unwrap();
        assert!(!config.auth_enabled && config.auth_token.is_none());
    }

    #[test]
    fn a_setting_that_cannot_work_stops_the_bridge_with_a_sentence() {
        let missing = env::temp_dir().join("clawdex-no-such-folder");
        for (lines, sentence) in [
            (
                "BRIDGE_PORT=9000\nBRIDGE_PREVIEW_PORT=9000",
                "must differ from BRIDGE_PORT",
            ),
            (
                "BRIDGE_CONNECT_URL=100.64.0.7",
                "BRIDGE_CONNECT_URL must be",
            ),
            ("BRIDGE_WORKDIR=project", "must be an absolute path"),
            (
                &format!("BRIDGE_WORKDIR={}", missing.display()),
                "is invalid or inaccessible",
            ),
        ] {
            let error = refused(lines);
            assert!(error.contains(sentence), "{lines}: {error}");
        }
    }
}

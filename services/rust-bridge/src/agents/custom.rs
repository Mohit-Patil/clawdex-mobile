//! Agents that a person added in `~/.clawdex/agents.json`.

use super::{
    catalog::{CatalogEntry, Program, Setting},
    Env,
};
use crate::{acp::profile::profile, core::model::AgentId};
use serde::Deserialize;
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs,
    io::{self, Read},
    path::Path,
};

/// The content of the file.
#[derive(Deserialize)]
struct AgentsFile {
    agents: Vec<Value>,
}

#[derive(Deserialize)]
struct CustomAgent {
    id: String,
    name: String,
    command: String,
    #[serde(default)]
    args: Vec<String>,
    #[serde(default)]
    env: BTreeMap<String, String>,
}

/// Adds the agents of `agents.json`. One that cannot be used is left out and does not affect the
/// others.
pub fn add_custom(agents: &mut Vec<CatalogEntry>, env: &Env, notes: &mut Vec<String>) {
    let path = env.shared_folder().join("agents.json");
    let shown = path.display();
    let file = read_own_file(&path)
        .and_then(|text| serde_json::from_str::<AgentsFile>(&text).map_err(io::Error::from));
    let file = match file {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return,
        Err(error) => {
            notes.push(format!("{shown} is ignored: {error}"));
            return;
        }
    };
    for (index, agent) in file.agents.into_iter().enumerate() {
        let taken = |id: &str| id == "claude-code" || agents.iter().any(|agent| agent.id.0 == id);
        let agent = serde_json::from_value::<CustomAgent>(agent).map_err(|error| error.to_string());
        let agent = agent.and_then(|agent| match agent.id.as_str() {
            id if !is_agent_id(id) => Err(format!("the id {id:?} does not fit [a-z0-9-]{{1,32}}")),
            id if taken(id) => Err(format!("the id {id:?} belongs to another agent")),
            _ => Ok(agent),
        });
        match agent {
            Ok(agent) => agents.push(CatalogEntry {
                id: AgentId(agent.id),
                name: agent.name,
                icon_key: "generic".to_string(),
                enabled: true,
                program: Program::Set(Setting {
                    value: agent.command.into(),
                    place: "agents.json".to_string(),
                }),
                args: agent.args,
                env: agent.env.into_iter().collect(),
                adapter: None,
                install: None,
                profile: profile("generic"),
                experimental: true,
            }),
            Err(error) => {
                let number = index + 1;
                notes.push(format!("agent {number} in {shown} is left out: {error}"));
            }
        }
    }
}

fn is_agent_id(id: &str) -> bool {
    let fits = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-';
    (1..=32).contains(&id.len()) && id.bytes().all(fits)
}

/// The content of a file that says which programs the bridge runs. It counts only when nobody but
/// the user of the bridge can change it.
fn read_own_file(path: &Path) -> io::Result<String> {
    let mut file = fs::File::open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let metadata = file.metadata()?;
        // SAFETY: the call takes nothing and cannot fail.
        if metadata.uid() != unsafe { libc::geteuid() } || metadata.mode() & 0o022 != 0 {
            return Err(io::Error::other(
                "it must belong to the user of the bridge, and nobody else may write to it",
            ));
        }
    }
    let mut text = String::new();
    file.read_to_string(&mut text)?;
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::catalog::Catalog;
    use tempfile::TempDir;

    fn load(home: &TempDir) -> Catalog {
        let home = ["HOME", "USERPROFILE"].map(|name| (name, home.path()));
        Catalog::load(&Env::new(home).unwrap())
    }

    /// A home folder with this list, and what the bridge makes of it.
    fn with_list(content: &str) -> (TempDir, Catalog) {
        let home = tempfile::tempdir().unwrap();
        let folder = home.path().join(".clawdex");
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("agents.json"), content).unwrap();
        let catalog = load(&home);
        (home, catalog)
    }

    #[test]
    fn a_person_can_add_agents() {
        let (_home, catalog) = with_list(
            r#"{"v":1,"agents":[
                {"id":"my-agent","name":"My Agent","command":"/opt/my-agent","args":["acp"],"env":{"MY_FLAG":"1"}},
                {"id":"other","name":"Other","command":"other"}]}"#,
        );
        assert_eq!(catalog.notes, [""; 0]);
        let ids: Vec<_> = catalog.agents.iter().map(|agent| &*agent.id.0).collect();
        assert_eq!(ids[4..], ["my-agent", "other"]);
        assert_eq!(catalog.legacy_agents.len(), 2);

        let agent = catalog.get(&AgentId("my-agent".to_string())).unwrap();
        assert_eq!((&*agent.name, &*agent.icon_key), ("My Agent", "generic"));
        assert_eq!(agent.args, ["acp"]);
        assert_eq!(agent.env, [("MY_FLAG".to_string(), "1".to_string())]);
        assert!(agent.enabled && agent.experimental);
        assert!(agent.install.is_none() && agent.adapter.is_none());
        assert!(matches!(&agent.program, Program::Set(set) if set.value == "/opt/my-agent"));
    }

    #[test]
    fn a_wrong_agent_does_not_affect_the_others() {
        let long = "a".repeat(33);
        let (_home, catalog) = with_list(&format!(
            r#"{{"v":1,"agents":[
                {{"id":"codex","name":"Mine","command":"mine"}},
                {{"id":"claude-code","name":"Mine","command":"mine"}},
                {{"id":"My Agent","name":"Mine","command":"mine"}},
                {{"id":"{long}","name":"Mine","command":"mine"}},
                {{"id":"nothing","name":"Mine"}},
                {{"id":"good","name":"Good","command":"good"}},
                {{"id":"good","name":"Again","command":"again"}}]}}"#
        ));
        assert_eq!(catalog.agents.len(), 5);
        assert_eq!(catalog.agents[4].name, "Good");
        assert_eq!(catalog.notes.len(), 6, "{:?}", catalog.notes);
        assert!(catalog.notes[0].starts_with("agent 1 in "));
        assert!(catalog.notes[4].ends_with("missing field `command`"));
    }

    #[test]
    fn a_broken_list_of_agents_is_ignored() {
        for content in ["", "[]", r#"{"agents":{}}"#] {
            let (_home, catalog) = with_list(content);
            assert_eq!(catalog.agents.len(), 4, "{content}");
            assert!(catalog.notes[0].contains("agents.json is ignored: "));
        }
    }

    /// Who may write to a file is not checked on Windows.
    #[cfg(unix)]
    #[test]
    fn a_list_that_others_can_change_is_ignored() {
        use std::os::unix::fs::PermissionsExt;
        let content = r#"{"v":1,"agents":[{"id":"mine","name":"Mine","command":"mine"}]}"#;
        let (home, catalog) = with_list(content);
        assert_eq!(catalog.agents.len(), 5);

        let path = home.path().join(".clawdex/agents.json");
        for mode in [0o620, 0o602] {
            fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
            let catalog = load(&home);
            assert_eq!(catalog.agents.len(), 4);
            assert!(catalog.notes[0].contains("nobody else may write to it"));
        }
    }
}

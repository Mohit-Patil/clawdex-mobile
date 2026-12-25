//! The bridge's own files, one folder per port. This is the only module that knows their names.
//!
//! Losing them costs marks and settings, never a conversation, so a broken file does not stop the
//! bridge: it is set aside and its reader starts empty.

use serde::{de::DeserializeOwned, Serialize};
use serde_json::{json, Value};
use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

/// The format of the files. A file with a higher number was written by a newer bridge.
const VERSION: u64 = 1;

/// A file that holds one JSON object and is replaced as a whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StateFile {
    /// Default modes of the agents.
    Settings,
    /// Archived, seen and renamed sessions.
    Marks,
    /// Folders whose own agent settings may be used.
    Trust,
    /// The options that each agent offered last.
    AgentOptions,
    /// Agent processes that this bridge started and that may still run.
    Children,
    /// Devices that get push notifications.
    Push,
    /// Files that apps uploaded.
    Uploads,
}

impl StateFile {
    fn name(self) -> &'static str {
        match self {
            Self::Settings => "settings.json",
            Self::Marks => "marks.json",
            Self::Trust => "trust.json",
            Self::AgentOptions => "agent-options.json",
            Self::Children => "children.json",
            Self::Push => "push.json",
            Self::Uploads => "uploads.json",
        }
    }
}

#[derive(Debug, Clone)]
pub struct StateDir {
    root: Arc<PathBuf>,
}

impl StateDir {
    /// `BRIDGE_STATE_DIR`, or `~/.clawdex/bridge-<port>`.
    pub fn for_port(port: u16) -> io::Result<Self> {
        let set = env::var_os("BRIDGE_STATE_DIR").filter(|value| !value.is_empty());
        let root = match set {
            Some(path) => PathBuf::from(path),
            None => home_dir()?.join(".clawdex").join(format!("bridge-{port}")),
        };
        Self::at(root)
    }

    /// Creates the folder when it is missing. Nobody else on the computer may read it.
    pub fn at(root: impl Into<PathBuf>) -> io::Result<Self> {
        let root = root.into();
        fs::create_dir_all(&root)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&root, fs::Permissions::from_mode(0o700))?;
        }
        Ok(Self {
            root: Arc::new(root),
        })
    }

    /// For modules that keep files of their own kind, like the ledger of turns.
    pub fn path(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }

    /// The content of the file, or the default when there is none that can be read.
    pub fn read<T: DeserializeOwned + Default>(&self, file: StateFile) -> T {
        let path = self.path(file.name());
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) => {
                if error.kind() != io::ErrorKind::NotFound {
                    eprintln!("cannot read {}: {error}", path.display());
                }
                return T::default();
            }
        };
        let content = serde_json::from_slice::<Value>(&bytes)
            .ok()
            .filter(|content| content["v"].as_u64() == Some(VERSION))
            .and_then(|content| serde_json::from_value(content).ok());
        content.unwrap_or_else(|| {
            set_aside(&path);
            T::default()
        })
    }

    /// Replaces the file. `content` must be written as a JSON object. After a crash the file holds
    /// the old or the new content, never a part.
    pub fn write<T: Serialize>(&self, file: StateFile, content: &T) -> io::Result<()> {
        let mut object = json!({ "v": VERSION });
        match (&mut object, serde_json::to_value(content)?) {
            (Value::Object(object), Value::Object(content)) => object.extend(content),
            _ => return Err(io::Error::other("a state file holds a JSON object")),
        }
        replace_file(&self.path(file.name()), &serde_json::to_vec(&object)?)
    }
}

/// Writes a file so that a reader sees the old or the new content, never a part.
pub fn replace_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let folder = path.parent().unwrap_or(Path::new("."));
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(format!(".{:016x}.tmp", unique_number()?));
    let temporary = folder.join(name);
    let written = (|| {
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&temporary)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::rename(&temporary, path)
    })();
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    written
}

fn unique_number() -> io::Result<u64> {
    let mut bytes = [0; 8];
    getrandom::fill(&mut bytes).map_err(io::Error::other)?;
    Ok(u64::from_ne_bytes(bytes))
}

fn set_aside(path: &Path) {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs());
    let mut name = path.as_os_str().to_os_string();
    name.push(format!(".bad-{seconds}"));
    match fs::rename(path, &name) {
        Ok(()) => eprintln!(
            "{} cannot be read. It was renamed to {} and starts empty.",
            path.display(),
            Path::new(&name).display()
        ),
        Err(error) => eprintln!("cannot rename the broken {}: {error}", path.display()),
    }
}

fn home_dir() -> io::Result<PathBuf> {
    let variable = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    env::var_os(variable)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| io::Error::other(format!("{variable} is not set")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;
    use std::collections::BTreeMap;

    #[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
    struct Marks {
        sessions: BTreeMap<String, bool>,
    }

    fn marks() -> Marks {
        Marks {
            sessions: BTreeMap::from([("codex:1".to_string(), true)]),
        }
    }

    fn names(folder: &Path) -> Vec<String> {
        let entries = fs::read_dir(folder).unwrap();
        let mut names: Vec<_> = entries
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_file_reads_back_as_written() {
        let folder = tempfile::tempdir().unwrap();
        let state = StateDir::at(folder.path().join("bridge-1")).unwrap();
        assert_eq!(state.read::<Marks>(StateFile::Marks), Marks::default());

        state.write(StateFile::Marks, &marks()).unwrap();
        state.write(StateFile::Marks, &marks()).unwrap();
        assert_eq!(state.read::<Marks>(StateFile::Marks), marks());
        assert_eq!(names(&state.path("")), ["marks.json"]);
        assert_eq!(
            fs::read_to_string(state.path("marks.json")).unwrap(),
            r#"{"v":1,"sessions":{"codex:1":true}}"#
        );
    }

    #[test]
    fn a_file_that_cannot_be_read_is_set_aside() {
        let broken = [
            r#"{"v":1,"sessions":"#,
            r#"{"v":2,"sessions":{}}"#,
            r#"{"sessions":{}}"#,
            r#"{"v":1,"sessions":[]}"#,
            "[]",
        ];
        for content in broken {
            let folder = tempfile::tempdir().unwrap();
            let state = StateDir::at(folder.path()).unwrap();
            fs::write(state.path("marks.json"), content).unwrap();

            assert_eq!(state.read::<Marks>(StateFile::Marks), Marks::default());
            let left = names(folder.path());
            assert_eq!(left.len(), 1, "{content}");
            assert!(
                left[0].starts_with("marks.json.bad-"),
                "{content}: {left:?}"
            );
            state.write(StateFile::Marks, &marks()).unwrap();
            assert_eq!(state.read::<Marks>(StateFile::Marks), marks());
        }
    }

    #[cfg(unix)]
    #[test]
    fn only_the_owner_can_read_it() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        let state = StateDir::at(folder.path().join("new")).unwrap();
        state.write(StateFile::Push, &marks()).unwrap();
        let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&state.path("")), 0o700);
        assert_eq!(mode(&state.path("push.json")), 0o600);
    }
}

//! The bridge's own files, one folder per port. This is the only module that knows their names.
//!
//! Losing them costs marks and settings, never a conversation, so a broken file does not stop the
//! bridge: it is set aside and its reader starts empty.

use crate::{clock::now, id::new_id};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::{json, Value};
use std::{
    env, fs,
    io::{self, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::Arc,
};

/// The format of the files. A file with a higher number was written by a newer bridge.
const VERSION: u64 = 1;

/// A file of lines that grows above this loses its older half.
const LINES_BYTES: u64 = 1_048_576;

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
    /// `BRIDGE_STATE_DIR`, or `~/.clawdex/bridge-<port>`. The bridge also runs with a folder that
    /// cannot be written: then every write says so. The error is that there is no home folder.
    pub fn for_port(port: u16) -> io::Result<Self> {
        let set = env::var_os("BRIDGE_STATE_DIR").filter(|value| !value.is_empty());
        let root = match set {
            Some(path) => PathBuf::from(path),
            None => home_dir()?.join(".clawdex").join(format!("bridge-{port}")),
        };
        if let Err(error) = make_private_folder(&root) {
            eprintln!("cannot write to {}: {error}", root.display());
        }
        Ok(Self {
            root: Arc::new(root),
        })
    }

    /// Creates the folder when it is missing. Nobody else on the computer may read it.
    pub fn at(root: impl Into<PathBuf>) -> io::Result<Self> {
        let root = root.into();
        make_private_folder(&root)?;
        Ok(Self {
            root: Arc::new(root),
        })
    }

    /// As `at`, but the first write creates the folder.
    pub(crate) fn later(root: PathBuf) -> Self {
        Self {
            root: Arc::new(root),
        }
    }

    /// The id by which the apps know this bridge. It is made at the first start.
    pub fn bridge_id(&self) -> String {
        let path = self.path("bridge-id");
        let bytes = read_file(&path).unwrap_or_default();
        let held = String::from_utf8_lossy(&bytes).trim().to_string();
        if held.len() == 28 && held.starts_with("b_") {
            return held;
        }
        let id = new_id("b", now());
        if let Err(error) = replace_file(&path, format!("{id}\n").as_bytes()) {
            eprintln!("cannot write {}: {error}", path.display());
        }
        id
    }

    /// For modules that keep files of their own kind, like the ledger of turns.
    pub fn path(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }

    /// The content of the file, or the default when there is none that can be read.
    pub fn read<T: DeserializeOwned + Default>(&self, file: StateFile) -> T {
        let path = self.path(file.name());
        let Some(bytes) = read_file(&path) else {
            return T::default();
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
        make_private_folder(&self.root)?;
        replace_file(&self.path(file.name()), &serde_json::to_vec(&object)?)
    }

    /// Adds a line to a file of JSON lines. It goes out in one `write`, so two bridges on one folder
    /// do not mix their lines. What a crash or a full disk left of the last line does not swallow
    /// it. A file that grows too large loses its older half.
    pub fn add_line<T: Serialize>(&self, name: &str, line: &T) -> io::Result<()> {
        let mut bytes = serde_json::to_vec(line)?;
        bytes.push(b'\n');
        let path = self.path(name);
        make_private_folder(&self.root)?;
        fs::create_dir_all(path.parent().unwrap_or(&self.root))?;
        let mut options = fs::OpenOptions::new();
        let mut file = options.read(true).append(true).create(true).open(&path)?;
        let length = file.metadata()?.len();
        if length > 0 {
            let mut last = [0];
            file.seek(SeekFrom::Start(length - 1))?;
            file.read_exact(&mut last)?;
            if last != *b"\n" {
                bytes.insert(0, b'\n');
            }
        }
        file.write_all(&bytes)?;
        drop(file);
        if length + bytes.len() as u64 > LINES_BYTES {
            drop_older_half(&path)?;
        }
        Ok(())
    }

    /// The lines of the file, without those that cannot be read.
    pub fn read_lines<T: DeserializeOwned>(&self, name: &str) -> Vec<T> {
        let bytes = read_file(&self.path(name)).unwrap_or_default();
        let lines = bytes.split(|byte| *byte == b'\n');
        lines
            .filter_map(|line| serde_json::from_slice(line).ok())
            .collect()
    }
}

/// The end of a line that is left at the start cannot be read, so it does no harm.
fn drop_older_half(path: &Path) -> io::Result<()> {
    let bytes = fs::read(path)?;
    replace_file(path, &bytes[bytes.len() / 2..])
}

/// `None` when there is no file, or none that can be read.
fn read_file(path: &Path) -> Option<Vec<u8>> {
    match fs::read(path) {
        Ok(bytes) => Some(bytes),
        Err(error) => {
            if error.kind() != io::ErrorKind::NotFound {
                eprintln!("cannot read {}: {error}", path.display());
            }
            None
        }
    }
}

/// Creates the folder when it is missing. Nobody else on the computer may read it.
fn make_private_folder(path: &Path) -> io::Result<()> {
    fs::create_dir_all(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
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
    let mut name = path.as_os_str().to_os_string();
    name.push(format!(".bad-{}", now() / 1_000));
    match fs::rename(path, &name) {
        Ok(()) => eprintln!(
            "{} cannot be read. It was renamed to {} and starts empty.",
            path.display(),
            Path::new(&name).display()
        ),
        Err(error) => eprintln!("cannot rename the broken {}: {error}", path.display()),
    }
}

/// The home folder of the person who runs the bridge.
pub(crate) fn home_dir() -> io::Result<PathBuf> {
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

    #[test]
    fn a_file_that_cannot_be_replaced_leaves_no_other_file_behind() {
        let folder = tempfile::tempdir().unwrap();
        let state = StateDir::at(folder.path()).unwrap();
        fs::create_dir(state.path("marks.json")).unwrap();
        assert!(state.write(StateFile::Marks, &marks()).is_err());
        assert_eq!(state.read::<Marks>(StateFile::Marks), Marks::default());
        assert_eq!(names(folder.path()), ["marks.json"]);
    }

    #[test]
    fn a_folder_that_goes_away_comes_back_with_the_next_file() {
        let folder = tempfile::tempdir().unwrap();
        let state = StateDir::at(folder.path().join("bridge-1")).unwrap();
        fs::remove_dir(state.path("")).unwrap();
        state.write(StateFile::Marks, &marks()).unwrap();
        assert_eq!(state.read::<Marks>(StateFile::Marks), marks());
        fs::remove_dir_all(state.path("")).unwrap();
        state.add_line("turns/a.jsonl", &1).unwrap();
        assert_eq!(state.read_lines::<u32>("turns/a.jsonl"), [1]);
    }

    #[test]
    fn a_bridge_keeps_its_id() {
        let folder = tempfile::tempdir().unwrap();
        let state = StateDir::at(folder.path()).unwrap();
        let id = state.bridge_id();
        assert!(id.starts_with("b_"));
        assert_eq!(state.bridge_id(), id);
        assert_eq!(StateDir::at(folder.path()).unwrap().bridge_id(), id);

        for broken in [&b""[..], b"\0\0\0", b"b_01\n", b"\xff\xfe"] {
            fs::write(state.path("bridge-id"), broken).unwrap();
            let new = state.bridge_id();
            assert!(new != id && new.len() == id.len(), "{new}");
            assert_eq!(state.bridge_id(), new);
        }
    }

    #[test]
    fn whatever_is_in_a_file_of_lines_the_whole_ones_count() {
        let folder = tempfile::tempdir().unwrap();
        let state = StateDir::at(folder.path()).unwrap();
        assert!(state.read_lines::<String>("a").is_empty());
        let leftovers = [
            &b"\"the bridge was kil"[..],
            b"\"cut inside of a \xe2\x82",
            b"\0\0\0\0\0\0\0\0",
            b"{\"another\":\"kind\"}\n",
            b"\n\n",
        ];
        let mut expected = Vec::new();
        for (number, left) in leftovers.iter().enumerate() {
            let line = format!("line {number}\n");
            state.add_line("a", &line).unwrap();
            expected.push(line);
            let mut file = fs::OpenOptions::new()
                .append(true)
                .open(state.path("a"))
                .unwrap();
            file.write_all(left).unwrap();
            assert_eq!(state.read_lines::<String>("a"), expected);
        }
        state.add_line("a", &"last").unwrap();
        expected.push("last".to_string());
        assert_eq!(state.read_lines::<String>("a"), expected);
    }

    #[test]
    fn a_file_of_lines_that_grows_too_large_loses_the_older_ones() {
        let folder = tempfile::tempdir().unwrap();
        let state = StateDir::at(folder.path()).unwrap();
        let long = "x".repeat(10_000);
        let mut largest = 0;
        for number in 0..300 {
            state.add_line("a", &(number, &long)).unwrap();
            let length = fs::metadata(state.path("a")).unwrap().len();
            assert!(length <= LINES_BYTES);
            largest = largest.max(length);
        }
        assert!(largest > LINES_BYTES - 20_000);
        let kept: Vec<_> = state.read_lines::<(u32, String)>("a");
        let numbers: Vec<_> = kept.iter().map(|line| line.0).collect();
        let first = *numbers.first().unwrap();
        assert_eq!(numbers, (first..300).collect::<Vec<_>>());
        assert!(numbers.len() > 50);

        fs::write(state.path("a"), vec![b'x'; 2 * LINES_BYTES as usize]).unwrap();
        state.add_line("a", &(1, "")).unwrap();
        assert_eq!(state.read_lines::<(u32, String)>("a").len(), 1);
    }

    #[test]
    fn two_bridges_on_one_folder_do_not_mix_their_lines() {
        let folder = tempfile::tempdir().unwrap();
        let write = |bridge: u32| {
            let state = StateDir::at(folder.path()).unwrap();
            // Longer than a page of the disk cache now and then.
            let text = |number: usize| "x".repeat(number * 97 % 6_000);
            move || {
                for number in 0..150 {
                    state
                        .add_line("a", &(bridge, number, text(number)))
                        .unwrap();
                }
            }
        };
        let (first, second) = (write(1), write(2));
        std::thread::scope(|scope| {
            scope.spawn(first);
            scope.spawn(second);
        });
        let lines = StateDir::at(folder.path())
            .unwrap()
            .read_lines::<(u32, usize, String)>("a");
        for bridge in [1, 2] {
            let own = lines.iter().filter(|line| line.0 == bridge);
            let numbers: Vec<_> = own.map(|line| line.1).collect();
            assert_eq!(numbers, (0..150).collect::<Vec<_>>());
        }
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_full_disk_is_an_error_and_no_more() {
        let folder = tempfile::tempdir().unwrap();
        let state = StateDir::at(folder.path()).unwrap();
        std::os::unix::fs::symlink("/dev/full", state.path("a")).unwrap();
        let error = state.add_line("a", &1).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::StorageFull);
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

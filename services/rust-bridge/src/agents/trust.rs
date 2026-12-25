//! Which folders may be handed to an agent (design, section 11.1).
//!
//! Some agents run what the settings in a folder say as soon as they get the folder: when a session
//! is opened there, or when they are started in it. A project from the internet could so start
//! programs on this computer. The person has to agree first: here, on the command line, or in the
//! agent itself.

use super::{catalog::CatalogEntry, Env};
use crate::{
    acp::profile::{RecordedTrust, TrustRule},
    core::{
        error::{CoreError, Result},
        model::{AgentId, ErrorCode, Ms},
    },
    paths::{normalize_path, real_path},
    state_dir::{StateDir, StateFile},
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
};

/// How many files an app is told about.
const MAX_FILES: usize = 20;

pub struct Trust {
    state: StateDir,
    home: PathBuf,
    codex_config: PathBuf,
    /// A decision changes the whole file.
    writing: Mutex<()>,
}

/// Who said that a project is trusted. `clawdex trust` writes `cli`.
#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TrustedBy {
    /// The person, in an app.
    Client,
    /// The sessions that the person had there with the agent's own program.
    Sessions,
}

/// The content of `trust.json`. `clawdex trust` writes it, too.
#[derive(Default, Serialize, Deserialize)]
struct Decisions {
    /// For each agent the roots of the projects, with when and how the person agreed.
    #[serde(default)]
    folders: BTreeMap<AgentId, BTreeMap<String, Value>>,
}

impl Trust {
    pub fn new(state: StateDir, env: &Env) -> Self {
        let codex_home = env.get("CODEX_HOME").map(PathBuf::from);
        Self {
            state,
            home: real_path(env.home()).unwrap_or_else(|_| env.home().to_path_buf()),
            codex_config: codex_home
                .unwrap_or_else(|| env.home().join(".codex"))
                .join("config.toml"),
            writing: Mutex::default(),
        }
    }

    /// Whether the folder may be handed to the agent. It may when the agent does not use settings of
    /// folders, when there are none, or when the person has decided about the project. The files are
    /// read at every call, because decisions are also made outside the bridge.
    pub fn check(&self, agent: &CatalogEntry, folder: &Path) -> Result<()> {
        let Some(rule) = &agent.profile.trust else {
            return Ok(());
        };
        let folder = real_or_written(folder);
        let root = project_root(&folder);
        let files = self.settings(rule, &folder, root);
        if files.is_empty() || self.is_decided(&agent.id, rule, &folder, root) {
            return Ok(());
        }
        let name = &agent.name;
        let shown = match &files[..] {
            [first, second, third, _, ..] => format!("{first}, {second}, {third}, …"),
            all => all.join(", "),
        };
        let message =
            format!("This folder has its own {name} settings ({shown}). Trust them to go on.");
        Err(
            CoreError::new(ErrorCode::FolderUntrusted, message).with(|data| {
                data.agent_id = Some(agent.id.clone());
                data.root = Some(root.to_string_lossy().into_owned());
                data.files = Some(files);
            }),
        )
    }

    /// The folder to start the agent in: the shared one, if the agent may have it. OpenCode 1 runs
    /// plugins of the folder that it is started in, before it answers the first call.
    pub(super) fn start_folder(&self, agent: &CatalogEntry, shared: &Path) -> PathBuf {
        let Err(error) = self.check(agent, shared) else {
            return shared.to_path_buf();
        };
        let (name, shared) = (&agent.name, shared.display());
        eprintln!("{name} is not started in {shared}: {}", error.message);
        self.state.path("")
    }

    /// Records that the settings in the project that the folder belongs to are trusted, and returns
    /// the root of the project.
    pub fn allow(
        &self,
        agent: &AgentId,
        folder: &Path,
        by: TrustedBy,
        at: Ms,
    ) -> io::Result<PathBuf> {
        let folder = real_or_written(folder);
        let root = project_root(&folder);
        let _guard = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        let mut decisions: Decisions = self.state.read(StateFile::Trust);
        let folders = decisions.folders.entry(agent.clone()).or_default();
        let decision = json!({ "at": at, "by": by });
        folders.insert(root.to_string_lossy().into_owned(), decision);
        self.state.write(StateFile::Trust, &decisions)?;
        Ok(root.to_path_buf())
    }

    /// The settings that the agent would find on its way up from the folder, the nearest first.
    fn settings(&self, rule: &TrustRule, folder: &Path, root: &Path) -> Vec<String> {
        let places = folder
            .ancestors()
            .take_while(|place| rule.above_root || place.starts_with(root))
            // The person's own settings for every project.
            .filter(|place| *place != self.home);
        let settings = places.flat_map(|place| rule.settings.iter().map(|name| place.join(name)));
        settings
            .flat_map(|path| content(&path))
            .map(|file| seen_from(root, &file))
            .take(MAX_FILES)
            .collect()
    }

    fn is_decided(&self, agent: &AgentId, rule: &TrustRule, folder: &Path, root: &Path) -> bool {
        // A worktree is the same project as the checkout that it was made from.
        let main = main_checkout(root);
        let is_project = |path: &Path| path == root || Some(path) == main.as_deref();

        let decisions: Decisions = self.state.read(StateFile::Trust);
        let folders = decisions.folders.get(agent).into_iter().flatten();
        let mut decided = folders.filter_map(|(folder, _)| real_path(Path::new(folder)).ok());
        if decided.any(|path| is_project(&path)) {
            return true;
        }
        match rule.recorded {
            RecordedTrust::CodexConfig => {
                let places = [Some(folder), Some(root), main.as_deref()];
                let mut decided = self.decided_in_codex().into_iter();
                decided.any(|key| places.iter().flatten().any(|place| names(&key, place)))
            }
            // The core knows the sessions. It records what they say with `allow`.
            RecordedTrust::Sessions | RecordedTrust::None => false,
        }
    }

    /// The folders for which the person has answered Codex, as they are written there. It does not
    /// matter how: Codex leaves the settings of a folder off when the answer was no.
    fn decided_in_codex(&self) -> Vec<String> {
        #[derive(Deserialize)]
        struct Config {
            #[serde(default)]
            projects: BTreeMap<String, Project>,
        }
        #[derive(Deserialize)]
        struct Project {
            trust_level: Option<toml::Value>,
        }
        let config = fs::read_to_string(&self.codex_config)
            .and_then(|text| toml::from_str::<Config>(&text).map_err(io::Error::other));
        let projects = match config {
            Ok(config) => config.projects,
            Err(error) => {
                if error.kind() != io::ErrorKind::NotFound {
                    eprintln!("cannot read {}: {error}", self.codex_config.display());
                }
                return Vec::new();
            }
        };
        let decided = projects.into_iter();
        let decided = decided.filter(|(_, project)| project.trust_level.is_some());
        decided.map(|(key, _)| key).collect()
    }
}

/// The path with links followed. A folder that is gone can still have a session.
fn real_or_written(folder: &Path) -> PathBuf {
    real_path(folder).unwrap_or_else(|_| normalize_path(folder))
}

/// The nearest folder upwards that is a Git checkout, or the folder itself when there is none.
fn project_root(folder: &Path) -> &Path {
    let is_checkout = |folder: &&Path| {
        let git = folder.join(".git");
        // It is a file in a worktree and in a submodule.
        git.is_file() || git.join("HEAD").exists()
    };
    folder.ancestors().find(is_checkout).unwrap_or(folder)
}

/// The checkout that a Git worktree was made from. Anybody can write a `.git` file that points to
/// it, so its own record of the worktree must point back.
fn main_checkout(root: &Path) -> Option<PathBuf> {
    let git = root.join(".git");
    if !git.is_file() {
        return None;
    }
    let text = fs::read_to_string(&git).ok()?;
    // `<checkout>/.git/worktrees/<name>`
    let record = real_path(&root.join(text.strip_prefix("gitdir:")?.trim())).ok()?;
    let back = fs::read_to_string(record.join("gitdir")).ok()?;
    if real_path(&record.join(back.trim())).ok()? != git {
        return None;
    }
    let main = record.ancestors().nth(3)?;
    (main.join(".git") == record.ancestors().nth(2)?).then(|| main.to_path_buf())
}

/// Whether Codex looks for this key when it wants to know about the folder. It compares the text: a
/// key that leads to the folder through a link is no answer to it.
fn names(key: &str, folder: &Path) -> bool {
    let folder = folder.to_string_lossy();
    if cfg!(windows) {
        key.eq_ignore_ascii_case(&folder)
    } else {
        key == folder
    }
}

/// The file, or what is in the folder. What cannot be read counts as well.
fn content(path: &Path) -> Vec<PathBuf> {
    let content = || -> io::Result<Vec<PathBuf>> {
        if !fs::metadata(path)?.is_dir() {
            return Ok(vec![path.to_path_buf()]);
        }
        let mut entries = fs::read_dir(path)?
            .map(|entry| Ok(entry?.path()))
            .collect::<io::Result<Vec<_>>>()?;
        entries.sort();
        Ok(entries)
    };
    content().unwrap_or_else(|error| match error.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => Vec::new(),
        _ => vec![path.to_path_buf()],
    })
}

/// The path of a file from the root on, with `../` when it lies above.
fn seen_from(root: &Path, file: &Path) -> String {
    let mut steps = root.ancestors().enumerate();
    let (up, rest) = steps
        .find_map(|(up, place)| Some((up, file.strip_prefix(place).ok()?)))
        .unwrap_or((0, file));
    let up = std::iter::repeat_n("..".into(), up);
    let parts: Vec<_> = up
        .chain(rest.iter().map(|it| it.to_string_lossy()))
        .collect();
    parts.join("/")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agents::catalog::Catalog;
    use tempfile::TempDir;

    /// A home folder, a project in `work/app` and the bridge's own files.
    struct Computer {
        folder: TempDir,
        env: Env,
        trust: Trust,
    }

    impl Computer {
        fn new() -> Self {
            let folder = tempfile::tempdir().unwrap();
            let home = folder.path().join("home");
            fs::create_dir(&home).unwrap();
            let env = Env::new([("HOME", &home), ("USERPROFILE", &home)]).unwrap();
            let state = StateDir::at(folder.path().join("state")).unwrap();
            let computer = Self {
                trust: Trust::new(state, &env),
                env,
                folder,
            };
            computer.write("home/.codex/config.toml", "");
            computer.write("work/app/.git/HEAD", "ref: refs/heads/main");
            computer.write("work/app/packages/api/main.js", "");
            computer
        }

        /// The real path of something in the folder: the system's temporary folder can be a link.
        fn path(&self, name: &str) -> PathBuf {
            let folder = real_path(self.folder.path()).unwrap();
            folder.join(name.split('/').collect::<PathBuf>())
        }

        fn write(&self, name: &str, content: &str) {
            let path = self.path(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }

        fn remove(&self, name: &str) {
            fs::remove_dir_all(self.path(name)).unwrap();
        }

        fn agent(&self, id: &str) -> CatalogEntry {
            let id = AgentId(id.to_string());
            Catalog::load(&self.env).get(&id).unwrap().clone()
        }

        fn check(&self, agent: &str, folder: &str) -> Result<()> {
            self.trust.check(&self.agent(agent), &self.path(folder))
        }

        /// What a person would be asked about, and the project it belongs to. OpenCode also looks
        /// above the folder of this test, where a real home folder can lie.
        fn asks(&self, agent: &str, folder: &str) -> Option<(String, PathBuf)> {
            let error = self.check(agent, folder).err()?;
            assert_eq!(error.code(), ErrorCode::FolderUntrusted);
            let root = PathBuf::from(error.data.root.unwrap());
            let mut files = error.data.files.unwrap();
            files.retain(|file| normalize_path(&root.join(file)).starts_with(self.path("")));
            (!files.is_empty()).then(|| (files.join(" "), root))
        }

        fn allow(&self, agent: &str, folder: &str, by: TrustedBy) -> PathBuf {
            let agent = AgentId(agent.to_string());
            let folder = self.path(folder);
            self.trust
                .allow(&agent, &folder, by, 1798190398000)
                .unwrap()
        }

        /// Writes Codex's config with its answer for a folder.
        fn codex_says(&self, folder: &str, answer: &str) {
            self.codex_has(self.path(folder).to_str().unwrap(), answer);
        }

        fn codex_has(&self, key: &str, answer: &str) {
            let config = format!("model = 'm'\n[projects.'{key}']\n{answer}\n");
            self.write("home/.codex/config.toml", &config);
        }
    }

    #[test]
    fn settings_count_from_the_folder_up_to_the_root_of_the_project() {
        for (settings, asked) in [
            (
                "work/app/packages/api/.codex",
                "packages/api/.codex/config.toml",
            ),
            ("work/app/packages/.codex", "packages/.codex/config.toml"),
            ("work/app/.codex", ".codex/config.toml"),
            ("work/.codex", ""),
            ("work/app/packages/web/.codex", ""),
        ] {
            let computer = Computer::new();
            assert_eq!(computer.asks("codex", "work/app/packages/api"), None);
            computer.write(&format!("{settings}/config.toml"), "");
            let expected = (!asked.is_empty()).then(|| (asked.into(), computer.path("work/app")));
            assert_eq!(computer.asks("codex", "work/app/packages/api"), expected);

            // Without Git, the folder itself is the project.
            computer.remove("work/app/.git");
            let own = settings == "work/app/packages/api/.codex";
            let folder = "work/app/packages/api";
            let expected = own.then(|| (".codex/config.toml".into(), computer.path(folder)));
            assert_eq!(computer.asks("codex", folder), expected);
        }
    }

    #[test]
    fn an_answer_that_codex_got_counts_whatever_it_is() {
        let computer = Computer::new();
        computer.write("work/app/.codex/config.toml", "");
        let asks = || computer.asks("codex", "work/app/packages/api").is_some();
        assert!(asks());
        for (folder, answer, asked) in [
            ("work/app", "trust_level = 'trusted'", false),
            ("work/app", "trust_level = 'untrusted'", false),
            ("work/app/packages/api", "trust_level = 'trusted'", false),
            ("work/app/packages", "trust_level = 'trusted'", true),
            ("work", "trust_level = 'trusted'", true),
            ("work/gone", "trust_level = 'trusted'", true),
            ("work/app", "", true),
        ] {
            computer.codex_says(folder, answer);
            assert_eq!(asks(), asked, "{folder}: {answer}");
        }

        // What cannot be read says nothing.
        computer.write("home/.codex/config.toml", "[projects");
        assert!(asks());
        fs::remove_file(computer.path("home/.codex/config.toml")).unwrap();
        fs::create_dir(computer.path("home/.codex/config.toml")).unwrap();
        assert!(asks());
    }

    /// The adapter says yes for the person when Codex itself finds no answer. A "no" that Codex does
    /// not find must therefore not count here.
    #[test]
    fn an_answer_counts_only_for_the_text_that_codex_looks_up() {
        let computer = Computer::new();
        computer.write("work/Shop/.git/HEAD", "");
        computer.write("work/Shop/.codex/config.toml", "");
        let shop = computer.path("work/Shop").to_str().unwrap().to_string();
        for (key, asked) in [
            (shop.clone(), false),
            (format!("{shop}{}", std::path::MAIN_SEPARATOR), true),
            (format!("{shop} "), true),
            // On Windows, Codex writes a folder in lower case.
            (shop.to_lowercase(), !cfg!(windows)),
        ] {
            computer.codex_has(&key, "trust_level = 'untrusted'");
            let asks = computer.asks("codex", "work/Shop").is_some();
            assert_eq!(asks, asked, "{key:?}");
        }
    }

    #[test]
    fn opencode_uses_settings_up_to_the_top_of_the_file_system() {
        for (settings, asked) in [
            (
                "work/app/packages/api/opencode.json",
                "packages/api/opencode.json",
            ),
            ("work/app/opencode.jsonc", "opencode.jsonc"),
            ("work/app/.opencode/plugin/a.js", ".opencode/plugin"),
            ("work/opencode.json", "../opencode.json"),
            (".opencode/opencode.json", "../../.opencode/opencode.json"),
            ("work/app/packages/web/opencode.json", ""),
            ("work/app/packages/api/config.json", ""),
        ] {
            let computer = Computer::new();
            assert_eq!(computer.asks("opencode", "work/app/packages/api"), None);
            computer.write(settings, "");
            let expected = (!asked.is_empty()).then(|| (asked.into(), computer.path("work/app")));
            assert_eq!(
                computer.asks("opencode", "work/app/packages/api"),
                expected,
                "{settings}"
            );
        }
    }

    #[test]
    fn the_nearest_settings_come_first() {
        let computer = Computer::new();
        for settings in [
            "opencode.json",
            "work/app/.opencode/opencode.json",
            "work/app/.opencode/command/a.md",
            "work/app/opencode.json",
            "work/app/packages/api/opencode.jsonc",
        ] {
            computer.write(settings, "");
        }
        let (files, _) = computer.asks("opencode", "work/app/packages/api").unwrap();
        assert_eq!(
            files,
            "packages/api/opencode.jsonc opencode.json .opencode/command \
             .opencode/opencode.json ../../opencode.json"
        );
    }

    /// The core looks for such a session when the folder was refused, and records it here.
    #[test]
    fn a_project_passes_in_which_the_person_has_used_the_agent() {
        let computer = Computer::new();
        assert_eq!(computer.asks("opencode", "work/app"), None);
        computer.write("work/app/opencode.json", "");
        assert!(computer.asks("opencode", "work/app").is_some());

        let root = computer.allow("opencode", "work/app/packages/api", TrustedBy::Sessions);
        assert_eq!(root, computer.path("work/app"));
        assert_eq!(computer.asks("opencode", "work/app"), None);
        let written: Value = computer.trust.state.read(StateFile::Trust);
        let decision = &written["folders"]["opencode"][root.to_str().unwrap()];
        assert_eq!(decision, &json!({"at": 1798190398000i64, "by": "sessions"}));
    }

    #[test]
    fn codex_can_keep_its_config_elsewhere() {
        let mut computer = Computer::new();
        computer.write("work/app/.codex/config.toml", "");
        computer.codex_says("work/app", "trust_level = 'trusted'");
        let elsewhere = computer.path("elsewhere");
        fs::rename(computer.path("home/.codex"), &elsewhere).unwrap();
        assert!(computer.asks("codex", "work/app").is_some());

        let home = computer.path("home");
        let env = Env::new([
            ("HOME", &home),
            ("USERPROFILE", &home),
            ("CODEX_HOME", &elsewhere),
        ]);
        computer.trust = Trust::new(computer.trust.state.clone(), &env.unwrap());
        assert_eq!(computer.asks("codex", "work/app"), None);
    }

    #[test]
    fn a_decision_holds_for_one_agent_and_one_project() {
        let computer = Computer::new();
        computer.write("work/app/.codex/config.toml", "");
        computer.write("work/app/.claude/settings.json", "");
        computer.write("work/other/.codex/config.toml", "");
        let state = StateFile::Trust;
        // As `clawdex trust` writes it, for a project that is not there any more.
        let old = json!({"folders": {"codex": {"/gone": {"at": 1, "by": "cli"}}}});
        computer.trust.state.write(state, &old).unwrap();

        let root = computer.allow("codex", "work/app/packages/api", TrustedBy::Client);
        assert_eq!(root, computer.path("work/app"));
        assert_eq!(computer.asks("codex", "work/app/packages/api"), None);
        assert_eq!(computer.asks("codex", "work/app"), None);
        assert!(computer.asks("codex", "work/other").is_some());
        assert!(computer.asks("claude", "work/app").is_some());

        let written: Value = computer.trust.state.read(state);
        let expected = json!({"v": 1, "folders": {"codex": {
            "/gone": {"at": 1, "by": "cli"},
            root.to_str().unwrap(): {"at": 1798190398000i64, "by": "client"},
        }}});
        assert_eq!(written, expected);
    }

    #[test]
    fn the_answer_is_the_one_of_the_protocol() {
        let computer = Computer::new();
        computer.write("work/app/.codex/config.toml", "");
        let example = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../contracts/v2/error.folder_untrusted.json");
        let example: Value = serde_json::from_slice(&fs::read(example).unwrap()).unwrap();
        let mut expected = example["frame"]["error"].clone();
        expected["data"]["root"] = json!(computer.path("work/app"));

        let error = computer.check("codex", "work/app").unwrap_err();
        assert_eq!(expected["message"], error.message);
        assert_eq!(expected["data"], serde_json::to_value(error.data).unwrap());
    }

    #[test]
    fn a_long_list_of_settings_is_cut() {
        let computer = Computer::new();
        for number in 10..40 {
            computer.write(&format!("work/app/.codex/{number}.toml"), "");
        }
        let error = computer.check("codex", "work/app").unwrap_err();
        assert_eq!(
            error.message,
            "This folder has its own Codex settings \
             (.codex/10.toml, .codex/11.toml, .codex/12.toml, …). Trust them to go on."
        );
        assert_eq!(error.data.files.unwrap().len(), MAX_FILES);
    }

    #[test]
    fn each_agent_has_its_own_settings() {
        let computer = Computer::new();
        computer.write("work/app/.claude/commands/review.md", "");
        fs::create_dir(computer.path("work/app/.codex")).unwrap();
        for agent in ["codex", "opencode", "claude", "cursor"] {
            assert_eq!(computer.asks(agent, "work/app"), None, "{agent}");
        }
        computer.write("work/app/.mcp.json", "");
        computer.write("work/app/.claude/settings.local.json", "");
        let files = ".claude/settings.local.json .mcp.json".to_string();
        let expected = Some((files, computer.path("work/app")));
        assert_eq!(computer.asks("claude", "work/app"), expected);
        for agent in ["codex", "opencode", "cursor"] {
            assert_eq!(computer.asks(agent, "work/app"), None, "{agent}");
        }
    }

    #[test]
    fn the_settings_in_the_home_folder_are_the_persons_own() {
        let computer = Computer::new();
        computer.write("home/.claude/settings.json", "");
        // OpenCode installs itself there.
        computer.write("home/.opencode/bin/opencode", "");
        computer.write("home/notes/today.md", "");
        // Some people keep their home folder in Git.
        computer.write("home/.git/HEAD", "");
        for agent in ["codex", "opencode", "claude"] {
            assert_eq!(computer.asks(agent, "home"), None);
            assert_eq!(computer.asks(agent, "home/notes"), None);
        }
        computer.write("home/notes/.codex/config.toml", "");
        assert!(computer.asks("codex", "home/notes").is_some());
    }

    #[test]
    fn a_folder_that_is_gone_is_judged_by_what_is_left() {
        let computer = Computer::new();
        assert_eq!(computer.asks("codex", "work/app/gone/api"), None);
        // It can also be a file by now.
        let file = "work/app/packages/api/main.js";
        assert_eq!(computer.asks("codex", file), None);
        computer.write("work/app/.codex/config.toml", "");
        assert!(computer.asks("codex", "work/app/gone/api").is_some());
        assert!(computer.asks("codex", file).is_some());
    }

    #[test]
    fn a_worktree_belongs_to_the_checkout_that_it_was_made_from() {
        for relative in [false, true] {
            let computer = Computer::new();
            computer.write("work/tree/.codex/config.toml", "");
            let (link, back) = if relative {
                (
                    "../app/.git/worktrees/tree".into(),
                    "../../../../tree/.git".into(),
                )
            } else {
                let link = computer.path("work/app/.git/worktrees/tree");
                (link, computer.path("work/tree/.git"))
            };
            computer.write("work/tree/.git", &format!("gitdir: {}\n", link.display()));
            computer.codex_says("work/app", "trust_level = 'trusted'");

            // Somebody else's project says that it is a worktree. The checkout does not know it.
            assert!(computer.asks("codex", "work/tree").is_some());
            let record = "work/app/.git/worktrees/tree/gitdir";
            computer.write(
                record,
                &format!("{}\n", computer.path("work/other/.git").display()),
            );
            computer.write("work/other/.git", "");
            assert!(computer.asks("codex", "work/tree").is_some());

            computer.write(record, &format!("{}\n", back.display()));
            assert_eq!(computer.asks("codex", "work/tree"), None);
            computer.codex_says("work", "trust_level = 'trusted'");
            assert!(computer.asks("codex", "work/tree").is_some());

            computer.allow("codex", "work/app", TrustedBy::Client);
            assert_eq!(computer.asks("codex", "work/tree"), None);
        }
    }

    /// To make a link takes a special right on Windows.
    #[cfg(unix)]
    #[test]
    fn settings_that_cannot_be_read_count() {
        let computer = Computer::new();
        std::os::unix::fs::symlink(".codex", computer.path("work/app/.codex")).unwrap();
        let expected = (".codex".to_string(), computer.path("work/app"));
        assert_eq!(computer.asks("codex", "work/app"), Some(expected));
    }

    #[cfg(unix)]
    #[test]
    fn a_link_leads_to_the_same_project() {
        let computer = Computer::new();
        computer.write("work/app/.codex/config.toml", "");
        let link = computer.path("link");
        std::os::unix::fs::symlink(computer.path("work/app/packages"), &link).unwrap();
        let expected = (".codex/config.toml".to_string(), computer.path("work/app"));
        assert_eq!(computer.asks("codex", "link/api"), Some(expected));

        // Codex gets the real path and looks for that one.
        std::os::unix::fs::symlink(computer.path("work/app"), computer.path("app")).unwrap();
        computer.codex_says("app", "trust_level = 'untrusted'");
        assert!(computer.asks("codex", "link/api").is_some());
        computer.codex_says("work/app", "trust_level = 'untrusted'");
        assert_eq!(computer.asks("codex", "link/api"), None);
    }
}

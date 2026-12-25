//! Git against real repositories (docs/bridge-protocol.md, section 8.8).
#![cfg(unix)]

mod branches;
mod changed;
mod changes;
mod diff;
mod limits;
mod names;
mod programs;
mod remotes;
mod restore;
mod status;

use codex_rust_bridge::{
    core::{
        error::CoreError,
        model::{ErrorCode, GitOutput, GitStatus},
    },
    paths::PathRules,
    services::git,
};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
    sync::LazyLock,
};
use tempfile::TempDir;

/// Settings of a person that must not change an answer.
const SETTINGS: &str = r#"
[user]
    name = Test
    email = test@example.com
[init]
    defaultBranch = main
[color]
    ui = always
[column]
    ui = always
[core]
    pager = false
[diff]
    external = false
    noprefix = true
    renames = false
    submodule = log
    suppressBlankEmpty = true
[filter "own"]
    clean = tr a-z A-Z
[filter "hangs"]
    clean = ": >../hangs; sleep 1000"
[format]
    pretty = oneline
[i18n]
    logOutputEncoding = ISO-8859-1
[log]
    decorate = full
    showSignature = true
[pull]
    rebase = true
[status]
    branch = true
    relativePaths = true
    short = true
    showUntrackedFiles = no
"#;

/// Variables that Git sets when it starts a program. They lead to another repository.
const OF_GIT: [&str; 5] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_COMMON_DIR",
    "GIT_OBJECT_DIRECTORY",
];

/// The home folder of a computer that these tests have for themselves: no settings and no
/// variables come from outside.
static HOME: LazyLock<PathBuf> = LazyLock::new(|| {
    let home = Path::new(env!("CARGO_TARGET_TMPDIR")).join("home");
    let _ = fs::remove_dir_all(&home);
    fs::create_dir_all(&home).unwrap();
    fs::write(home.join("settings"), SETTINGS).unwrap();
    // It would open a window and ask for a password.
    write_script(&home.join("askpass"), ": >\"$HOME/asked\"");
    for (name, _) in env::vars_os() {
        if name.to_string_lossy().starts_with("GIT_") {
            env::remove_var(name);
        }
    }
    env::set_var("HOME", &home);
    env::set_var("LC_ALL", "C");
    env::set_var("GIT_CONFIG_GLOBAL", home.join("settings"));
    env::set_var("GIT_CONFIG_NOSYSTEM", "1");
    env::set_var("SSH_ASKPASS", home.join("askpass"));
    env::set_var("DISPLAY", ":0");
    for name in OF_GIT {
        env::set_var(name, home.join("elsewhere"));
    }
    home
});

/// Git as a person would call it.
fn run_git(folder: &Path, args: &[&str]) -> String {
    let mut command = Command::new("git");
    command.current_dir(folder).args(args);
    for name in OF_GIT {
        command.env_remove(name);
    }
    let output = command.output().unwrap();
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "git {args:?}: {errors}");
    String::from_utf8_lossy(&output.stdout)
        .trim_end()
        .to_string()
}

/// The bridge's root, with a repository in `app`.
struct Place {
    root: PathBuf,
    _folder: TempDir,
}

impl Place {
    /// The repository has no commit.
    fn new() -> Self {
        LazyLock::force(&HOME);
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().canonicalize().unwrap();
        run_git(&root, &["init", "--quiet", "app"]);
        Self {
            root,
            _folder: folder,
        }
    }

    /// The repository has one commit with these files. The content of each is its name.
    fn with(files: &[&str]) -> Self {
        let place = Self::new();
        for file in files {
            place.write(file, &format!("{file}\n"));
        }
        place.commit("one");
        place
    }

    /// `ours.txt` was changed on two branches, and Git could not merge it.
    fn with_conflict() -> Self {
        let place = Self::with(&["a.txt", "ours.txt"]);
        place.git(&["switch", "--quiet", "--create", "topic"]);
        place.write("ours.txt", "theirs\n");
        place.write("merged.txt", "theirs\n");
        place.commit("theirs");
        place.git(&["switch", "--quiet", "main"]);
        place.write("ours.txt", "ours\n");
        place.commit("ours");
        place.git(&["config", "alias.join", "!git merge --quiet topic || true"]);
        place.git(&["join"]);
        place
    }

    /// `sub` is a submodule, with a commit that this repository does not know yet.
    fn with_submodule() -> Self {
        let place = Self::with(&["a.txt"]);
        run_git(&place.root, &["clone", "--quiet", "app", "other"]);
        let allow = ["-c", "protocol.file.allow=always"];
        let add = ["submodule", "add", "--quiet", "../other", "sub"];
        place.git(&[&allow[..], &add].concat());
        place.commit("two");
        let commit = ["commit", "--quiet", "--allow-empty", "--message", "three"];
        run_git(&place.app("sub"), &commit);
        place
    }

    fn rules(&self) -> PathRules {
        PathRules::new(&self.root, false, &self.root, [])
    }

    fn app(&self, file: &str) -> PathBuf {
        self.root.join("app").join(file)
    }

    fn write(&self, file: &str, text: &str) {
        let file = self.app(file);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }

    fn read(&self, file: &str) -> String {
        fs::read_to_string(self.app(file)).unwrap()
    }

    fn git(&self, args: &[&str]) -> String {
        run_git(&self.root.join("app"), args)
    }

    /// Commits everything.
    fn commit(&self, message: &str) {
        self.git(&["add", "--all"]);
        self.git(&["commit", "--quiet", "--message", message]);
    }

    fn hook(&self, name: &str, script: &str) {
        let file = self.app(".git/hooks").join(name);
        write_script(&file, script);
    }

    async fn status(&self) -> GitStatus {
        git::status(&self.rules(), "app").await.unwrap()
    }

    /// The files of the status, as Git's short format shows them.
    async fn changes(&self) -> Vec<String> {
        let files = self.status().await.files.into_iter().map(|file| {
            let letters = file.index_status + &file.worktree_status;
            match file.original_path {
                Some(old) => format!("{letters} {old} -> {}", file.path),
                None => format!("{letters} {}", file.path),
            }
        });
        files.collect()
    }

    async fn stage(&self, path: &str) -> GitOutput {
        let staged = git::stage(&self.rules(), "app", path).await.unwrap();
        assert_eq!(
            (staged.staged, staged.path.as_str()),
            (staged.output.ok, path)
        );
        staged.output
    }

    async fn unstage(&self, path: &str) -> GitOutput {
        let unstaged = git::unstage(&self.rules(), "app", path).await.unwrap();
        assert_eq!(
            (unstaged.unstaged, unstaged.path.as_str()),
            (unstaged.output.ok, path)
        );
        unstaged.output
    }

    async fn diff(&self, path: &str, staged: bool) -> String {
        let diff = git::diff(&self.rules(), "app", path, staged).await.unwrap();
        assert_eq!(
            (diff.bytes, diff.too_large),
            (diff.diff.len() as u64, false)
        );
        diff.diff
    }
}

/// Another process writes it. A program does not start while somebody has it open for writing, and
/// what this process has open, a program that another test starts has for a moment, too.
fn write_script(file: &Path, script: &str) {
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    let write = "printf '#!/bin/sh\\n%s\\n' \"$1\" >\"$0\" && chmod 755 \"$0\"";
    let mut shell = Command::new("sh");
    shell.args(["-c", write]).arg(file).arg(script);
    assert!(shell.status().unwrap().success());
}

/// Checks that a call that changes something went well, and that it says so.
#[track_caller]
fn went_well(output: &GitOutput) {
    assert_eq!(
        (output.ok, output.code, output.timed_out),
        (true, Some(0), false),
        "{output:?}"
    );
}

/// Checks that Git refused, and that its reason contains `words`.
#[track_caller]
fn refused(output: &GitOutput, words: &str) {
    assert!(
        !output.ok && !output.timed_out && output.stderr.contains(words),
        "{output:?}"
    );
}

#[track_caller]
fn failed<T: std::fmt::Debug>(answer: Result<T, CoreError>, code: ErrorCode) -> CoreError {
    let error = answer.unwrap_err();
    assert_eq!(error.code(), code, "{error:?}");
    error
}

//! Git for an app (docs/bridge-protocol.md, section 8.8). A call works on the whole repository
//! that its folder belongs to. Files are named as `status` names them: from the top level.

mod branches;
mod changed;
mod diff;
mod history;
mod legacy;
mod reading;
mod remote;
mod restore;
mod status;

pub use branches::{branches, switch};
pub use changed::tell_changed;
pub use diff::diff;
pub use history::history;
pub(crate) use legacy::GitService;
pub(super) use reading::start_nothing;
pub use remote::{clone, fetch, pull, push};
pub use restore::restore;
pub use status::status;

use super::{
    program::{self, Ended, Keep},
    text::{last_parts, ROOM},
};
use crate::{
    core::{
        error::{CoreError, Result},
        model::{
            ErrorCode, GitCommitted, GitOutput, GitStaged, GitStagedAll, GitUnstaged,
            GitUnstagedAll,
        },
    },
    paths::{PathRules, Purpose},
};
use std::{
    collections::HashMap,
    ffi::OsString,
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, Mutex as StdMutex, PoisonError},
    time::Duration,
};
use tokio::{
    process::Command,
    sync::{Mutex, OnceCell, OwnedMutexGuard},
    time::Instant,
};

/// Time for a call that stays on the computer.
const LOCAL: Duration = Duration::from_secs(30);

/// Time for a call that talks to a remote, and for a commit, whose hooks can run linters and tests.
const LONG: Duration = Duration::from_secs(120);

/// How much an app gets of each output of a call that changes something.
const OUTPUT: usize = 64 * 1024;

/// How much is read of a list. It keeps the bridge small when somebody made a repository of a
/// whole disk.
const LIST: usize = 64 * 1024 * 1024;

/// Set when Git itself started the bridge, from a hook or an alias. They would lead every call to
/// that repository.
const OTHER_REPOSITORY: [&str; 5] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_COMMON_DIR",
    "GIT_OBJECT_DIRECTORY",
];

/// Puts the changes of one file into the index, from which the next commit is made.
pub async fn stage(rules: &PathRules, cwd: &str, path: &str) -> Result<GitStaged> {
    let git = Git::open_alone(rules, cwd).await?;
    let listing = git.listing("all").await?;
    let mut names = listing.names(path);
    // Of a rename that is staged already, the index does not have the old name any more.
    if listing.only(path).is_some_and(|row| row.index == 'R') {
        names.truncate(1);
    }
    let output = git.change(&["add"], &names).await?;
    Ok(GitStaged {
        staged: output.ok,
        path: path.to_string(),
        output,
    })
}

pub async fn unstage(rules: &PathRules, cwd: &str, path: &str) -> Result<GitUnstaged> {
    let git = Git::open_alone(rules, cwd).await?;
    let names = git.listing("all").await?.names(path);
    let output = git.change(&["reset", "--quiet"], &names).await?;
    Ok(GitUnstaged {
        unstaged: output.ok,
        path: path.to_string(),
        output,
    })
}

pub async fn stage_all(rules: &PathRules, cwd: &str) -> Result<GitStagedAll> {
    let git = Git::open_alone(rules, cwd).await?;
    let output = git.change(&["add", "--all"], &[]).await?;
    Ok(GitStagedAll {
        staged: output.ok,
        output,
    })
}

pub async fn unstage_all(rules: &PathRules, cwd: &str) -> Result<GitUnstagedAll> {
    let git = Git::open_alone(rules, cwd).await?;
    // With a path, because a plain reset would also end a merge that is not finished.
    let output = git.change(&["reset", "--quiet"], &[b".".to_vec()]).await?;
    Ok(GitUnstagedAll {
        unstaged: output.ok,
        output,
    })
}

/// Commits what is staged.
pub async fn commit(rules: &PathRules, cwd: &str, message: &str) -> Result<GitCommitted> {
    let mut git = Git::open_alone(rules, cwd).await?;
    git.limit = LONG;
    git.end = Instant::now() + LONG;
    let mut command = git.command(&["commit", "--file=-"], &[]);
    let ended = git.run(&mut command, message, Keep::Last(OUTPUT)).await?;
    let output = git.answer(&ended);
    Ok(GitCommitted {
        committed: output.ok,
        output,
    })
}

/// Git in one folder, for one call of an app.
struct Git {
    /// The folder that the answer names.
    cwd: String,
    /// Where Git runs. In a repository this is its top level.
    folder: PathBuf,
    /// Time for the call, however often it runs Git, and when that time is over.
    limit: Duration,
    end: Instant,
    /// The settings that keep a look from starting the filters of the repository.
    filters_off: OnceCell<Vec<OsString>>,
    /// Held by a call that writes the index.
    _turn: Option<OwnedMutexGuard<()>>,
}

impl Git {
    fn new(folder: PathBuf, limit: Duration) -> Self {
        Self {
            cwd: folder.to_string_lossy().into_owned(),
            folder,
            limit,
            end: Instant::now() + limit,
            filters_off: OnceCell::new(),
            _turn: None,
        }
    }

    /// The repository that `cwd` belongs to.
    async fn open(rules: &PathRules, cwd: &str, limit: Duration) -> Result<Self> {
        let allowed = |folder: &Path| rules.check(folder, Purpose::Git, &|_| false);
        let mut git = Self::new(allowed(Path::new(cwd))?, limit);
        let mut command = git.build(&["rev-parse", "--show-toplevel"], &[], start_nothing);
        // `unusable` compares the words, which are in the language of the computer otherwise.
        command.env("LC_ALL", "C");
        let ended = git.run(&mut command, "", Keep::First(LIST)).await?;
        let top = git.in_time(ended)?;
        if top.code != Some(0) {
            return Err(git.unusable(&top.stderr.text()));
        }
        let top = top.stdout.bytes.strip_suffix(b"\n").unwrap_or_default();
        git.folder = allowed(Path::new(&file_name(top)))?;
        Ok(git)
    }

    /// As `open`, for a call that writes the index. In one repository these calls run one after
    /// the other: Git refuses the second while the first still runs, and a person can tap faster
    /// than Git answers. `pull` does not belong to them: the others would have to wait for a
    /// remote.
    async fn open_alone(rules: &PathRules, cwd: &str) -> Result<Self> {
        static TURNS: LazyLock<StdMutex<HashMap<PathBuf, Arc<Mutex<()>>>>> =
            LazyLock::new(StdMutex::default);
        let mut git = Self::open(rules, cwd, LOCAL).await?;
        let turn = {
            let mut turns = TURNS.lock().unwrap_or_else(PoisonError::into_inner);
            turns.entry(git.folder.clone()).or_default().clone()
        };
        git._turn = Some(turn.lock_owned().await);
        git.end = Instant::now() + git.limit;
        Ok(git)
    }

    /// Git with `args`, for the files `paths`, for something that a person asked for: it runs their
    /// hooks and filters. A call that only looks is made by `look`.
    fn command(&self, args: &[&str], paths: &[Vec<u8>]) -> Command {
        self.build(args, paths, |_| {})
    }

    /// `paths` are names and never patterns. `options` adds what comes before `args`.
    fn build(
        &self,
        args: &[&str],
        paths: &[Vec<u8>],
        options: impl FnOnce(&mut Command),
    ) -> Command {
        let mut command = Command::new("git");
        command.arg("-C").arg(&self.folder);
        options(&mut command);
        if paths.is_empty() {
            command.args(args);
        } else {
            // Not for the other calls: hooks inherit it, and the patterns in the hooks of a commit
            // would find nothing.
            command.arg("--literal-pathspecs").args(args).arg("--");
            command.args(paths.iter().map(|path| file_name(path)));
        }
        // Nobody sits at the computer to answer: without a credential Git fails at once. The
        // second variable is for Git's credential manager, the last two are for ssh.
        command
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GCM_INTERACTIVE", "never")
            .env("SSH_ASKPASS_REQUIRE", "never")
            .env_remove("SSH_ASKPASS")
            // `git status` must not lock the index: an agent may be working with it.
            .env("GIT_OPTIONAL_LOCKS", "0");
        for variable in OTHER_REPOSITORY {
            command.env_remove(variable);
        }
        command
    }

    /// Runs Git in the time that the call has left.
    async fn run(&self, command: &mut Command, input: &str, keep: Keep) -> Result<Ended> {
        let left = self.end.saturating_duration_since(Instant::now());
        program::run(command, input, left, keep).await
    }

    /// Asks Git something. Without a complete answer there is only an error.
    async fn read(&self, args: &[&str]) -> Result<Vec<u8>> {
        let mut command = self.look(args, &[]).await?;
        let ended = self.run(&mut command, "", Keep::First(LIST)).await?;
        let ended = self.in_time(ended)?;
        match ended.code {
            Some(0) => Ok(ended.stdout.bytes),
            _ => Err(failed(&ended)),
        }
    }

    /// Lets Git change something. Its failure is an answer too, in its own words.
    async fn change(&self, args: &[&str], paths: &[Vec<u8>]) -> Result<GitOutput> {
        let mut command = self.command(args, paths);
        let ended = self.run(&mut command, "", Keep::Last(OUTPUT)).await?;
        Ok(self.answer(&ended))
    }

    fn answer(&self, ended: &Ended) -> GitOutput {
        let [stdout, stderr] = last_parts(&ended.stdout.text(), &ended.stderr.text(), OUTPUT, ROOM);
        GitOutput {
            cwd: self.cwd.clone(),
            ok: ended.code == Some(0),
            code: ended.code,
            stdout,
            stderr,
            timed_out: ended.timed_out,
        }
    }

    /// The answer when the bridge did something without Git, or has a reason not to.
    fn own_answer(&self, result: std::result::Result<(), String>) -> GitOutput {
        GitOutput {
            cwd: self.cwd.clone(),
            ok: result.is_ok(),
            code: Some(result.is_err().into()),
            stdout: String::new(),
            stderr: result.err().unwrap_or_default(),
            timed_out: false,
        }
    }

    fn in_time(&self, ended: Ended) -> Result<Ended> {
        if !ended.timed_out {
            return Ok(ended);
        }
        let seconds = self.limit.as_secs();
        Err(CoreError::new(
            ErrorCode::Timeout,
            format!("Git did not finish in {seconds} seconds."),
        )
        .with(|data| data.timeout_ms = Some(seconds * 1000)))
    }

    /// Why Git finds no top level, from its words.
    fn unusable(&self, words: &str) -> CoreError {
        let cwd = &self.cwd;
        let error = if words.contains("not a git repository (or any") {
            CoreError::new(
                ErrorCode::NotAGitRepo,
                format!("{cwd} is not a Git repository."),
            )
        } else {
            // A repository of another user, or a broken one. Git says what to do about it.
            CoreError::new(
                ErrorCode::CwdInvalid,
                format!("Git does not work in {cwd}. {}", words.trim()),
            )
        };
        error.with(|data| data.cwd = Some(cwd.clone()))
    }
}

/// The error for a question that Git could not answer.
fn failed(ended: &Ended) -> CoreError {
    let words = ended.stderr.text();
    let message = match words.trim() {
        "" => "Git stopped without saying why.",
        words => words,
    };
    CoreError::new(ErrorCode::Internal, message)
}

fn invalid(field: &str, message: &str) -> CoreError {
    CoreError::new(ErrorCode::InvalidParams, message).with(|data| data.field = Some(field.into()))
}

/// A name as Git gives it, for the system. It is not always UTF-8.
#[cfg(unix)]
fn file_name(bytes: &[u8]) -> OsString {
    use std::os::unix::ffi::OsStringExt;
    OsString::from_vec(bytes.to_vec())
}

#[cfg(windows)]
fn file_name(bytes: &[u8]) -> OsString {
    String::from_utf8_lossy(bytes).into_owned().into()
}

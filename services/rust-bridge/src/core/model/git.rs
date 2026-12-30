//! Git (docs/bridge-protocol.md, section 8.8).

use super::Ms;
use serde::{Deserialize, Serialize};

words! { "camelCase";
    /// `Restored`: the file is back at its committed content. `Deleted`: it was new and is gone.
    RestoreAction { Restored, Deleted }
}

/// Params of the calls that name only a folder.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitParams {
    pub cwd: String,
}

/// Params of the calls that change one file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitFileParams {
    pub cwd: String,
    /// Taken literally, never as a pattern.
    pub path: String,
}

/// Result of `git.status`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitStatus {
    pub cwd: String,
    /// The folder of the repository, from which `files` are named.
    pub top_level: String,
    /// The start of the commit's hash when no branch is checked out.
    pub branch: String,
    /// No branch is checked out.
    pub detached: bool,
    /// The branch of a remote that this one follows, like `origin/main`.
    pub upstream: Option<String>,
    pub has_remote: bool,
    pub clean: bool,
    /// Commits.
    pub ahead: u64,
    pub behind: u64,
    /// Covers all files, also those `files` leaves out.
    pub counts: GitCounts,
    /// At most 500.
    pub files: Vec<GitFile>,
    pub truncated: bool,
}

/// How many files differ, by where the difference is.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitCounts {
    pub staged: u64,
    pub unstaged: u64,
    pub untracked: u64,
}

/// A file that differs from the last commit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitFile {
    pub path: String,
    /// The name before a rename.
    pub original_path: Option<String>,
    /// A letter of Git's porcelain format, as `worktree_status`.
    pub index_status: String,
    pub worktree_status: String,
    pub staged: bool,
    pub unstaged: bool,
    pub untracked: bool,
    /// Lines.
    pub added: u64,
    pub removed: u64,
}

/// Params of `git.diff`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitDiffParams {
    pub cwd: String,
    pub path: String,
    /// False when missing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub staged: Option<bool>,
}

/// Result of `git.diff`: the unified diff of one file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitDiff {
    pub cwd: String,
    pub path: String,
    pub diff: String,
    /// Size of the whole diff.
    pub bytes: u64,
    /// The diff was above `Limits.diff_bytes`; `diff` holds its first part.
    pub too_large: bool,
}

/// Params of `git.history`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitHistoryParams {
    pub cwd: String,
    /// 12 when missing, at most 100.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<u64>,
}

/// Result of `git.history`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitHistory {
    pub cwd: String,
    pub commits: Vec<GitCommitInfo>,
}

/// A commit of the history.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitCommitInfo {
    pub hash: String,
    pub short_hash: String,
    pub subject: String,
    pub author_name: String,
    pub authored_at: Ms,
    /// Branches and tags that point here.
    pub ref_names: Vec<String>,
    pub is_head: bool,
}

/// Result of `git.branches`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitBranches {
    pub cwd: String,
    /// `null` when no branch is checked out.
    pub current: Option<String>,
    pub branches: Vec<GitBranch>,
    /// There are more branches than fit a frame.
    pub truncated: bool,
}

/// A branch of the repository or of a remote.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitBranch {
    pub name: String,
    pub remote: bool,
    pub current: bool,
}

/// Params of `git.commit`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitCommitParams {
    pub cwd: String,
    pub message: String,
}

/// Params of `git.switch`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitSwitchParams {
    pub cwd: String,
    pub branch: String,
}

/// Params of `git.clone`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitCloneParams {
    pub url: String,
    /// The bridge's root when missing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_path: Option<String>,
    pub directory_name: String,
}

/// How `git` ended. A failure of Git is a result, not an error, so that an app can show its words.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitOutput {
    pub cwd: String,
    pub ok: bool,
    /// `null` when the process was killed.
    pub code: Option<i32>,
    /// At most 64 KiB, as `stderr`.
    pub stdout: String,
    pub stderr: String,
    pub timed_out: bool,
}

/// Result of `git.stage`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitStaged {
    #[serde(flatten)]
    pub output: GitOutput,
    pub path: String,
    pub staged: bool,
}

/// Result of `git.unstage`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitUnstaged {
    #[serde(flatten)]
    pub output: GitOutput,
    pub path: String,
    pub unstaged: bool,
}

/// Result of `git.stageAll`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitStagedAll {
    #[serde(flatten)]
    pub output: GitOutput,
    pub staged: bool,
}

/// Result of `git.unstageAll`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitUnstagedAll {
    #[serde(flatten)]
    pub output: GitOutput,
    pub unstaged: bool,
}

/// Result of `git.restore`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitRestored {
    #[serde(flatten)]
    pub output: GitOutput,
    pub path: String,
    pub restored: bool,
    pub action: RestoreAction,
}

/// Result of `git.commit`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitCommitted {
    #[serde(flatten)]
    pub output: GitOutput,
    pub committed: bool,
}

/// Result of `git.switch`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitSwitched {
    #[serde(flatten)]
    pub output: GitOutput,
    pub switched: bool,
}

/// Result of `git.push`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitPushed {
    #[serde(flatten)]
    pub output: GitOutput,
    pub pushed: bool,
}

/// Result of `git.pull`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitPulled {
    #[serde(flatten)]
    pub output: GitOutput,
    pub pulled: bool,
}

/// Result of `git.fetch`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitFetched {
    #[serde(flatten)]
    pub output: GitOutput,
    pub fetched: bool,
}

/// Result of `git.clone`. `cwd` is the new folder.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitCloned {
    #[serde(flatten)]
    pub output: GitOutput,
    pub cloned: bool,
}

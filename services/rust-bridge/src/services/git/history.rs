//! The commits of the branch that is checked out.

use super::{Git, LOCAL};
use crate::{
    core::{
        error::Result,
        model::{GitCommitInfo, GitHistory, Ms},
    },
    paths::PathRules,
    services::text::first_items,
};

/// The newest commits, at most 100.
pub async fn history(rules: &PathRules, cwd: &str, limit: Option<u64>) -> Result<GitHistory> {
    let git = Git::open(rules, cwd, LOCAL).await?;
    let limit = format!("--max-count={}", limit.unwrap_or(12).clamp(1, 100));
    let args = [
        "log",
        "-z",
        "--first-parent",
        "--decorate=short",
        "--no-show-signature",
        "--encoding=UTF-8",
        "--format=%H%x00%h%x00%s%x00%an%x00%at%x00%D",
        &limit,
        // Without this flag a repository without a commit would be a failure.
        "--ignore-missing",
        "HEAD",
        "--",
    ];
    let log = git.read(&args).await?;
    let log = String::from_utf8_lossy(&log);
    let fields: Vec<&str> = log.split('\0').collect();
    let commits = fields
        .as_chunks::<6>()
        .0
        .iter()
        .enumerate()
        .map(|(index, commit)| {
            let refs = commit[5].split(", ").filter(|name| !name.is_empty());
            GitCommitInfo {
                hash: commit[0].to_string(),
                short_hash: commit[1].to_string(),
                subject: commit[2].to_string(),
                author_name: commit[3].to_string(),
                authored_at: commit[4].parse::<Ms>().unwrap_or(0).saturating_mul(1000),
                ref_names: refs.map(str::to_string).collect(),
                is_head: index == 0,
            }
        });
    Ok(GitHistory {
        commits: first_items(commits),
        cwd: git.cwd,
    })
}

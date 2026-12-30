//! The branches of the repository and of its remotes.

use super::{invalid, Git, LOCAL};
use crate::{
    core::{
        error::Result,
        model::{GitBranch, GitBranches, GitSwitched},
    },
    paths::PathRules,
    services::text::first_items,
};

pub async fn branches(rules: &PathRules, cwd: &str) -> Result<GitBranches> {
    let git = Git::open(rules, cwd, LOCAL).await?;
    let branches = git.branches().await?;
    let current = branches.iter().find(|branch| branch.current);
    let current = current.map(|branch| branch.name.clone());
    let all = branches.len();
    let branches = first_items(branches);
    Ok(GitBranches {
        current,
        truncated: branches.len() < all,
        branches,
        cwd: git.cwd,
    })
}

/// Checks out a branch. `origin/topic` stands for the branch `topic` that follows it.
pub async fn switch(rules: &PathRules, cwd: &str, branch: &str) -> Result<GitSwitched> {
    let branch = branch.trim();
    if branch.is_empty() || branch.starts_with('-') {
        return Err(invalid("branch", "This cannot be the name of a branch."));
    }
    let git = Git::open_alone(rules, cwd).await?;
    let branches = git.branches().await?;
    let exists = |name: &str, remote: bool| {
        let mut branches = branches.iter();
        branches.any(|branch| branch.name == name && branch.remote == remote)
    };
    let mut args = vec!["switch"];
    let remotes = git.remotes().await?;
    if exists(branch, true) && !exists(branch, false) {
        let mut names = remotes.iter().map(|remote| format!("{remote}/"));
        match names.find_map(|remote| branch.strip_prefix(&remote)) {
            Some(own) if exists(own, false) => args.push(own),
            _ => args.extend(["--track", branch]),
        }
    } else {
        args.push(branch);
    }
    let output = git.change(&args, &[]).await?;
    Ok(GitSwitched {
        switched: output.ok,
        output,
    })
}

impl Git {
    /// The current branch first, then those of the repository, then those of the remotes.
    async fn branches(&self) -> Result<Vec<GitBranch>> {
        let args = [
            "for-each-ref",
            "--format=%(HEAD)%00%(symref)%00%(refname)",
            "refs/heads",
            "refs/remotes",
        ];
        let refs = self.read(&args).await?;
        let refs = String::from_utf8_lossy(&refs);
        let mut branches: Vec<GitBranch> = refs.lines().filter_map(branch).collect();
        branches.sort_by_cached_key(|one| (!one.current, one.remote, one.name.clone()));
        Ok(branches)
    }
}

fn branch(line: &str) -> Option<GitBranch> {
    let mut fields = line.split('\0');
    let current = fields.next()? == "*";
    let target = fields.next()?;
    let name = fields.next()?.strip_prefix("refs/")?;
    let (kind, name) = name.split_once('/')?;
    let remote = kind == "remotes";
    // `origin/HEAD` only points to the main branch of the remote.
    (!remote || target.is_empty()).then(|| GitBranch {
        name: name.to_string(),
        remote,
        current,
    })
}

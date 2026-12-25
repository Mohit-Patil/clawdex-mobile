//! The calls that talk to another computer.

use super::{invalid, Git, NETWORK, OUTPUT};
use crate::{
    core::{
        error::Result,
        model::{GitCloned, GitFetched, GitPulled, GitPushed},
    },
    paths::{PathRules, Purpose},
    services::program::Keep,
};
use std::path::{Component, Path};

/// Sends the commits of the current branch to its upstream. A branch without one gets it.
pub async fn push(rules: &PathRules, cwd: &str) -> Result<GitPushed> {
    let git = Git::open(rules, cwd, NETWORK).await?;
    let listing = git.listing("no").await?;
    let output = if listing.upstream.is_some() || listing.branch.is_none() {
        git.change(&["push"], &[]).await?
    } else if let Some(remote) = git.remote_of_new_branches().await? {
        git.change(&["push", "--set-upstream", &remote, "HEAD"], &[])
            .await?
    } else {
        let message = "No git remote configured for publishing this branch.";
        git.own_answer(Err(message.to_string()))
    };
    Ok(GitPushed {
        pushed: output.ok,
        output,
    })
}

/// Takes over the commits of the upstream, but only when the branch has none of its own that the
/// upstream does not have.
pub async fn pull(rules: &PathRules, cwd: &str) -> Result<GitPulled> {
    let git = Git::open(rules, cwd, NETWORK).await?;
    // Old versions of Git rebase in spite of the second flag when the settings ask for it.
    let output = git
        .change(&["pull", "--no-rebase", "--ff-only"], &[])
        .await?;
    Ok(GitPulled {
        pulled: output.ok,
        output,
    })
}

/// Asks all remotes what is new, and forgets the branches that they no longer have.
pub async fn fetch(rules: &PathRules, cwd: &str) -> Result<GitFetched> {
    let git = Git::open(rules, cwd, NETWORK).await?;
    let output = git.change(&["fetch", "--all", "--prune"], &[]).await?;
    Ok(GitFetched {
        fetched: output.ok,
        output,
    })
}

/// Clones into the new folder `directory_name`, which is made in `parent_path` or in the root.
pub async fn clone(
    rules: &PathRules,
    url: &str,
    parent_path: Option<&str>,
    directory_name: &str,
) -> Result<GitCloned> {
    let (url, name) = (url.trim(), directory_name.trim());
    if url.is_empty() {
        return Err(invalid("url", "The address of the repository is missing."));
    }
    if Path::new(name).components().next() != Some(Component::Normal(name.as_ref())) {
        let message = "The new folder needs a plain name, not a path.";
        return Err(invalid("directoryName", message));
    }
    let parent = Path::new(parent_path.unwrap_or("."));
    let parent = rules.check(parent, Purpose::Git, &|_| false)?;
    let folder = parent.join(name);
    let mut git = Git::new(parent, NETWORK);
    git.cwd = folder.to_string_lossy().into_owned();
    // Git would clone into an empty folder that exists, and through a link to any other place.
    let output = if folder.symlink_metadata().is_ok() {
        git.own_answer(Err(format!("{} already exists.", git.cwd)))
    } else {
        git.change(&["clone", "--", url, name], &[]).await?
    };
    Ok(GitCloned {
        cloned: output.ok,
        output,
    })
}

impl Git {
    /// Where a branch goes that has no upstream.
    async fn remote_of_new_branches(&self) -> Result<Option<String>> {
        let mut command = self.command(&["config", "--get", "remote.pushDefault"], &[]);
        let ended = self.run(&mut command, "", Keep::First(OUTPUT)).await?;
        if ended.code == Some(0) {
            return Ok(Some(ended.stdout.text().trim().to_string()));
        }
        let remotes = self.remotes().await?;
        let origin = remotes.iter().find(|name| *name == "origin");
        Ok(origin.or(remotes.first()).cloned())
    }
}

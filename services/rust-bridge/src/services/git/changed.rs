//! What the apps hear after something changed in a repository (docs/bridge-protocol.md, section
//! 9.6). Git is asked once for all of them.

use super::status;
use crate::{
    core::{
        error::Result,
        hub::{Change, Hub},
        model::{ErrorCode, GitChanged, GitStatus},
    },
    paths::PathRules,
};
use futures_util::{stream::FuturesUnordered, StreamExt};
use std::{collections::VecDeque, future::Future, path::PathBuf, sync::Arc, time::Duration};
use tokio::{
    select,
    sync::broadcast::{error::RecvError, Receiver},
    time::{sleep_until, Instant},
};

/// How long a change waits for the next one in its folder: an agent writes many files, and a
/// person stages one after the other.
const PAUSE: Duration = Duration::from_millis(300);

/// Follows each `Change::Git` that is published from this call on with a `Change::GitStatus`, for
/// as long as the future runs. Git is asked about one folder at a time, so that a large repository
/// does not make programs pile up.
pub fn tell_changed(hub: &Hub, rules: PathRules) -> impl Future<Output = ()> + Send {
    tell(hub.subscribe(), hub.clone(), rules)
}

async fn tell(mut changes: Receiver<Arc<Change>>, hub: Hub, rules: PathRules) {
    // The folders in which something changed, and when Git is asked about each.
    let mut waiting: VecDeque<(PathBuf, Instant)> = VecDeque::new();
    // At most one.
    let mut asking = FuturesUnordered::new();
    loop {
        let next = waiting.front().filter(|_| asking.is_empty());
        let next = next.map(|(_, at)| *at);
        select! {
            change = changes.recv() => match change.as_deref() {
                Ok(Change::Git { cwd }) => {
                    if !waiting.iter().any(|(folder, _)| folder == cwd) {
                        waiting.push_back((cwd.clone(), Instant::now() + PAUSE));
                    }
                }
                // This loop never waits for Git, so it misses a change only when the computer
                // stands still. An app then shows the old status until the next change.
                Ok(_) | Err(RecvError::Lagged(_)) => {}
                Err(RecvError::Closed) => return,
            },
            () = sleep_until(next.unwrap_or_else(Instant::now)), if next.is_some() => {
                if let Some((folder, _)) = waiting.pop_front() {
                    asking.push(ask(&rules, folder));
                }
            }
            Some((folder, status)) = asking.next() => match status {
                Ok(status) => {
                    let cwd = folder.to_string_lossy().into_owned();
                    hub.publish(Change::GitStatus(GitChanged { cwd, status }));
                }
                // Agents also work in folders without Git.
                Err(error) if error.code() == ErrorCode::NotAGitRepo => {}
                Err(error) => eprintln!("no Git status of {}: {}", folder.display(), error.message),
            },
        }
    }
}

async fn ask(rules: &PathRules, folder: PathBuf) -> (PathBuf, Result<GitStatus>) {
    let status = status(rules, &folder.to_string_lossy()).await;
    (folder, status)
}

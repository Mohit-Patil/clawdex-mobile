//! What a client can do besides talking to agents.

use crate::core::{
    error::{CoreError, Result},
    model::ErrorCode,
};

pub mod content;
pub mod files;
pub mod fs;
pub mod git;
pub(crate) mod http;
pub mod terminal;
#[cfg(test)]
pub(crate) mod testing;
pub mod update;
pub mod uploads;

pub(crate) use git::GitService;
pub(crate) use terminal::TerminalService;
pub(crate) use update::UpdateService;

/// Runs work that waits for the disk where it holds up nobody.
pub(crate) async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    tokio::task::spawn_blocking(work)
        .await
        .unwrap_or_else(|error| Err(bug(&error)))
}

/// A failure that nobody can act on but a developer.
pub(crate) fn bug(error: &dyn std::fmt::Display) -> CoreError {
    eprintln!("bug: {error}");
    CoreError::new(
        ErrorCode::Internal,
        "Something went wrong inside the bridge. The log on the computer has the details.",
    )
}

/// Bytes that nobody can guess.
pub(crate) fn random<const N: usize>() -> std::io::Result<[u8; N]> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(std::io::Error::other)?;
    Ok(bytes)
}

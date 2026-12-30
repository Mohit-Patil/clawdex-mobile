//! What a client can do besides talking to agents.

use crate::core::{
    error::{CoreError, Result},
    model::ErrorCode,
};
use std::{process::Stdio, time::Duration};
use tokio::{process::Command, task::spawn_blocking, time::timeout};

pub mod content;
pub mod files;
pub mod front;
pub mod fs;
pub mod git;
pub(crate) mod github_auth;
pub(crate) mod http;
mod legacy;
pub(crate) mod pairing;
pub(crate) mod preview;
mod preview_image;
mod program;
pub mod push;
pub mod terminal;
#[cfg(test)]
pub(crate) mod testing;
mod text;
pub(crate) mod ui_surface;
pub mod update;
pub mod uploads;
pub(crate) mod voice;

pub(crate) use git::GitService;
pub(crate) use terminal::TerminalService;
pub(crate) use update::UpdateService;

/// How long the disk may take. A Mac lets a program that opens `Documents` for the first time wait
/// until the person at the computer allows it.
const DISK_TIME: Duration = Duration::from_secs(30);

/// Runs work that waits for the disk where it holds up nobody. It also runs on when the time is
/// over or its caller goes away.
pub(crate) async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    let Ok(done) = timeout(DISK_TIME, spawn_blocking(work)).await else {
        let seconds = DISK_TIME.as_secs();
        let message = format!(
            "The computer did not open the file or folder within {seconds} seconds. \
             It may be asking for permission on its screen."
        );
        let error = CoreError::new(ErrorCode::Timeout, message);
        return Err(error.with(|data| data.timeout_ms = Some(DISK_TIME.as_millis() as u64)));
    };
    done.unwrap_or_else(|error| Err(bug(&error)))
}

/// A failure that nobody can act on but a developer.
pub(crate) fn bug(error: &dyn std::fmt::Display) -> CoreError {
    eprintln!("bug: {error}");
    CoreError::new(
        ErrorCode::Internal,
        "Something went wrong inside the bridge. The log on the computer has the details.",
    )
}

/// A program that tells the bridge something. The person at the computer does not see it, and it
/// ends when nobody waits for its answer any more.
pub(crate) fn quiet_program(name: &str) -> Command {
    let mut program = Command::new(name);
    program
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    program.creation_flags(crate::process_group::CREATE_NO_WINDOW);
    program
}

/// Bytes that nobody can guess.
pub(crate) fn random<const N: usize>() -> std::io::Result<[u8; N]> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(std::io::Error::other)?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use tokio::{task::yield_now, time::advance};

    #[tokio::test(start_paused = true)]
    async fn a_disk_that_does_not_answer_is_given_up() {
        let (allow, asked) = mpsc::channel::<()>();
        let work = tokio::spawn(blocking(move || {
            let _ = asked.recv();
            Ok(())
        }));
        yield_now().await;
        advance(DISK_TIME + Duration::from_millis(1)).await;
        yield_now().await;
        // Too late.
        drop(allow);
        let error = work.await.unwrap().unwrap_err();
        assert_eq!(error.code(), ErrorCode::Timeout);
        assert_eq!(error.data.timeout_ms, Some(30_000));
    }
}

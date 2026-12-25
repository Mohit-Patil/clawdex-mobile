//! Runs one program to its end: Git, and the commands of the terminal.

use crate::core::{
    error::{CoreError, Result},
    model::ErrorCode,
};
use futures_util::future::{select, Either};
use std::{io, pin::pin, process::Stdio, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWriteExt},
    process::{Child, ChildStdin, Command},
    time::timeout,
};

/// How long a program that is out of time may clean up. Git removes its lock files then, and the
/// folder of a clone that is not complete.
const GRACE: Duration = Duration::from_secs(2);

/// How long the output is read after the program has ended. All that it wrote is there by then,
/// but a process that it left in the background can keep the pipe open for ever.
const LINGER: Duration = Duration::from_millis(500);

/// Which part of its output is kept when a program writes a lot.
#[derive(Clone, Copy)]
pub(super) enum Keep {
    First(usize),
    /// This many bytes and some more. The first characters can be broken, so the caller cuts the
    /// text again.
    Last(usize),
}

/// How a program ended.
pub(super) struct Ended {
    /// `None` when it was killed.
    pub(super) code: Option<i32>,
    pub(super) timed_out: bool,
    pub(super) stdout: Output,
    pub(super) stderr: Output,
}

/// What a program wrote to one of its streams.
pub(super) struct Output {
    keep: Keep,
    pub(super) bytes: Vec<u8>,
    /// Counts also what was not kept.
    pub(super) total: u64,
}

/// Runs `command` with `input` as its standard input until it ends or `limit` is over. Out of time,
/// it is ended together with everything that it started.
///
/// The program runs on when the caller goes away: a phone that loses its connection must not cut
/// off a commit in the middle.
pub(super) async fn run(
    command: &mut Command,
    input: &str,
    limit: Duration,
    keep: Keep,
) -> Result<Ended> {
    command
        .stdin(if input.is_empty() {
            Stdio::null()
        } else {
            Stdio::piped()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    own_session(command);
    let child = command.spawn();
    let child = child.map_err(|error| not_started(command, &error))?;
    let run = tokio::spawn(to_the_end(child, input.to_string(), limit, keep));
    let ended = run
        .await
        .unwrap_or_else(|error| Err(io::Error::other(error)));
    ended.map_err(|error| CoreError::new(ErrorCode::Internal, error.to_string()))
}

async fn to_the_end(
    mut child: Child,
    input: String,
    limit: Duration,
    keep: Keep,
) -> io::Result<Ended> {
    let mut stdout = Output::new(keep);
    let mut stderr = Output::new(keep);
    let streams = {
        let (stdin, out, err) = (child.stdin.take(), child.stdout.take(), child.stderr.take());
        let (stdout, stderr) = (&mut stdout, &mut stderr);
        async move {
            tokio::join!(write(stdin, input), stdout.read(out), stderr.read(err));
        }
    };
    let (code, timed_out) = match select(pin!(end(child, limit)), pin!(streams)).await {
        Either::Left((ended, streams)) => {
            let _ = timeout(LINGER, streams).await;
            ended?
        }
        Either::Right(((), end)) => end.await?,
    };
    Ok(Ended {
        code,
        timed_out,
        stdout,
        stderr,
    })
}

/// The exit code, and whether the program was out of time.
async fn end(mut child: Child, limit: Duration) -> io::Result<(Option<i32>, bool)> {
    let mut group = Group(child.id());
    if let Ok(status) = timeout(limit, child.wait()).await {
        group.0 = None;
        return Ok((status?.code(), false));
    }
    group.signal(Signal::Terminate);
    let _ = timeout(GRACE, child.wait()).await;
    group.signal(Signal::Kill);
    let _ = timeout(GRACE, child.wait()).await;
    group.0 = None;
    Ok((None, true))
}

async fn write(stdin: Option<ChildStdin>, input: String) {
    if let Some(mut stdin) = stdin {
        // A program may end without reading its input. Its exit code tells whether that is bad.
        let _ = stdin.write_all(input.as_bytes()).await;
    }
}

impl Output {
    fn new(keep: Keep) -> Self {
        Self {
            keep,
            bytes: Vec::new(),
            total: 0,
        }
    }

    async fn read(&mut self, stream: Option<impl AsyncRead + Unpin>) {
        let Some(mut stream) = stream else { return };
        let mut chunk = vec![0; 16 * 1024];
        // An error means the same as the end: there is nothing more to read.
        while let Ok(count @ 1..) = stream.read(&mut chunk).await {
            self.add(&chunk[..count]);
        }
    }

    fn add(&mut self, chunk: &[u8]) {
        self.total += chunk.len() as u64;
        match self.keep {
            Keep::First(most) => {
                let room = most.saturating_sub(self.bytes.len());
                self.bytes
                    .extend_from_slice(&chunk[..room.min(chunk.len())]);
            }
            Keep::Last(most) => {
                self.bytes.extend_from_slice(chunk);
                // Not after every chunk, because the rest has to move.
                if self.bytes.len() > 2 * most {
                    // A character that is cut in two leaves at most three bytes.
                    self.bytes.drain(..self.bytes.len() - most - 3);
                }
            }
        }
    }

    pub(super) fn is_cut(&self) -> bool {
        self.total > self.bytes.len() as u64
    }

    /// Bytes that are not UTF-8 become the replacement character.
    pub(super) fn text(&self) -> String {
        String::from_utf8_lossy(&self.bytes).into_owned()
    }
}

fn not_started(command: &Command, error: &io::Error) -> CoreError {
    let program = command.as_std().get_program().to_string_lossy();
    match error.kind() {
        io::ErrorKind::NotFound => CoreError::new(
            ErrorCode::PathNotFound,
            format!("The program {program} was not found on this computer."),
        )
        .with(|data| data.path = Some(program.to_string())),
        // An argument with a zero byte. No program can take it.
        io::ErrorKind::InvalidInput => CoreError::new(
            ErrorCode::InvalidParams,
            "A name or a command cannot contain a zero character.",
        ),
        _ => CoreError::new(
            ErrorCode::Internal,
            format!("The program {program} cannot be started: {error}."),
        ),
    }
}

/// Gives the program a session of its own. Without a terminal, a question to a person fails at
/// once instead of waiting for an answer. The session is also a process group, so that a timeout
/// can end everything that belongs to it.
#[cfg(unix)]
fn own_session(command: &mut Command) {
    // SAFETY: the closure runs between `fork` and `exec`, where only calls like `setsid` are
    // allowed. It does nothing else.
    unsafe {
        command.pre_exec(|| match libc::setsid() {
            -1 => Err(io::Error::last_os_error()),
            _ => Ok(()),
        });
    }
}

#[cfg(windows)]
fn own_session(_command: &mut Command) {}

enum Signal {
    Terminate,
    Kill,
}

/// The program and everything that it started. When it is dropped with the program still running,
/// which happens when the bridge stops, it asks them to end.
struct Group(Option<u32>);

impl Group {
    #[cfg(unix)]
    fn signal(&self, signal: Signal) {
        let Some(id) = self.0 else { return };
        let signal = match signal {
            Signal::Terminate => libc::SIGTERM,
            Signal::Kill => libc::SIGKILL,
        };
        // It fails when nothing of the group is left, which is what is wanted.
        // SAFETY: the call takes two numbers and touches no memory.
        unsafe { libc::killpg(id as i32, signal) };
    }

    #[cfg(windows)]
    fn signal(&self, _signal: Signal) {
        // Windows knows no polite way to end a program that has no window.
        let Some(id) = self.0 else { return };
        let _ = std::process::Command::new("taskkill")
            .args(["/PID", &id.to_string(), "/T", "/F"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        self.signal(Signal::Terminate);
    }
}

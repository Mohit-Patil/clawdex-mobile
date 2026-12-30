//! What the programs have in common that the bridge starts and may have to end: the agents, Git, and
//! the commands of the terminal.

#[cfg(unix)]
use std::{io, thread, time::Duration};
use tokio::process::Command;

/// The bridge runs in the background. From there Windows opens a window for every program that does
/// not ask for none.
#[cfg(windows)]
pub(crate) const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Gives the program a session of its own, without a terminal: `Ctrl-C` in the terminal of the
/// bridge does not reach it, and a question to a person fails at once instead of waiting for an
/// answer. The session is also a process group, so the program can be ended together with
/// everything that it started.
#[cfg(unix)]
pub(crate) fn own_session(command: &mut Command) {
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
pub(crate) fn own_session(command: &mut Command) {
    command.creation_flags(CREATE_NO_WINDOW);
}

/// Asks everything in the group of `leader` to end.
#[cfg(unix)]
pub(crate) fn terminate_group(leader: u32) {
    signal(leader, libc::SIGTERM);
}

/// Ends everything in the group of `leader`. When somebody was left in it, that takes some
/// milliseconds.
///
/// macOS first looks up who is in the group and then signals one after the other. So it misses a
/// program that one of them is starting at that moment: 6 of 150 times in a measurement, and never
/// when the signal came again a millisecond later.
#[cfg(unix)]
pub(crate) fn kill_group(leader: u32) {
    for _ in 0..3 {
        if !signal(leader, libc::SIGKILL) {
            return;
        }
        thread::sleep(Duration::from_millis(5));
    }
}

/// False when nobody is left in the group.
#[cfg(unix)]
fn signal(leader: u32, signal: libc::c_int) -> bool {
    libc::pid_t::try_from(leader).is_ok_and(|group| {
        // SAFETY: a plain system call.
        unsafe { libc::killpg(group, signal) == 0 }
    })
}

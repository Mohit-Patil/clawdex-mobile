use crate::*;

pub(crate) fn configure_managed_child_command(command: &mut Command) {
    command.kill_on_drop(true);
    #[cfg(unix)]
    command.process_group(0);
}

pub(crate) async fn terminate_managed_child(pid: u32, label: &str) {
    #[cfg(unix)]
    {
        terminate_process_group_unix(pid, label).await;
        return;
    }

    #[cfg(windows)]
    {
        terminate_process_tree_windows(pid, label).await;
        return;
    }

    #[allow(unreachable_code)]
    let _ = (pid, label);
}

/// What ends the bridge. A signal counts from the moment this exists, also when nobody waits for
/// one yet.
pub(crate) struct Signals {
    #[cfg(unix)]
    interrupt: tokio::signal::unix::Signal,
    #[cfg(unix)]
    terminate: tokio::signal::unix::Signal,
    #[cfg(windows)]
    interrupt: tokio::signal::windows::CtrlC,
}

impl Signals {
    #[cfg(unix)]
    pub(crate) fn new() -> std::io::Result<Self> {
        use tokio::signal::unix::{signal, SignalKind};
        Ok(Self {
            interrupt: signal(SignalKind::interrupt())?,
            terminate: signal(SignalKind::terminate())?,
        })
    }

    #[cfg(windows)]
    pub(crate) fn new() -> std::io::Result<Self> {
        Ok(Self {
            interrupt: tokio::signal::windows::ctrl_c()?,
        })
    }

    #[cfg(unix)]
    pub(crate) async fn next(&mut self) -> &'static str {
        tokio::select! {
            _ = self.interrupt.recv() => "SIGINT",
            _ = self.terminate.recv() => "SIGTERM",
        }
    }

    #[cfg(windows)]
    pub(crate) async fn next(&mut self) -> &'static str {
        self.interrupt.recv().await;
        "Ctrl+C"
    }
}

#[cfg(unix)]
pub(crate) async fn terminate_process_group_unix(pid: u32, label: &str) {
    let process_group = pid as i32;
    if process_group <= 0 {
        return;
    }

    let terminate_result = unsafe { libc::killpg(process_group, libc::SIGTERM) };
    if terminate_result != 0 {
        let error = std::io::Error::last_os_error();
        if error.raw_os_error() != Some(libc::ESRCH) {
            eprintln!("failed to terminate {label} process group {process_group}: {error}");
        }
        return;
    }

    tokio::time::sleep(Duration::from_millis(400)).await;

    let kill_result = unsafe { libc::killpg(process_group, 0) };
    if kill_result == 0 {
        let force_result = unsafe { libc::killpg(process_group, libc::SIGKILL) };
        if force_result != 0 {
            let error = std::io::Error::last_os_error();
            if error.raw_os_error() != Some(libc::ESRCH) {
                eprintln!("failed to force-kill {label} process group {process_group}: {error}");
            }
        }
    }
}

#[cfg(windows)]
pub(crate) async fn terminate_process_tree_windows(pid: u32, label: &str) {
    let status = Command::new("taskkill")
        .arg("/PID")
        .arg(pid.to_string())
        .arg("/T")
        .arg("/F")
        .status()
        .await;

    match status {
        Ok(result) if result.success() => {}
        Ok(result) => eprintln!("failed to terminate {label} process tree {pid}: {result}"),
        Err(error) => eprintln!("failed to terminate {label} process tree {pid}: {error}"),
    }
}

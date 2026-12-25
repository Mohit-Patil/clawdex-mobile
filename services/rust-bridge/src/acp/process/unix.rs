//! On Unix a group is a process group. It does not end with the bridge, so the running agents stand
//! in `children.json`, and the next bridge ends those that a dead one left behind.

use crate::{
    core::model::{AgentId, Ms},
    state_dir::{StateDir, StateFile},
};
use serde::{Deserialize, Serialize};
use std::{
    io,
    sync::{Mutex, PoisonError},
};
use tokio::process::{Child, Command};

/// A program and everything it started, except what left the group on purpose. Dropping it kills
/// them all.
pub struct Group {
    /// The program leads the group, so its process id is also the number of the group.
    leader: u32,
    recorded_in: Option<StateDir>,
}

impl Group {
    pub fn spawn(command: &mut Command) -> io::Result<(Child, Self)> {
        // A session of its own is also a process group of its own, and it has no terminal: `Ctrl-C`
        // in the bridge's terminal does not reach the agent, and the agent cannot ask questions
        // there.
        // SAFETY: `setsid` may be called between `fork` and `exec`.
        unsafe {
            command.pre_exec(|| match libc::setsid() {
                -1 => Err(io::Error::last_os_error()),
                _ => Ok(()),
            });
        }
        let child = command.spawn()?;
        let leader = child
            .id()
            .ok_or_else(|| io::Error::other("the program has no process id"))?;
        let group = Self {
            leader,
            recorded_in: None,
        };
        Ok((child, group))
    }

    /// Lets the next bridge find the group when this one dies.
    pub fn record(&mut self, agent: &AgentId, state: &StateDir) {
        // A program that has already ended needs no record.
        if let Some(started_at) = started_at(self.leader) {
            let record = Record {
                pid: self.leader,
                started_at,
                agent_id: agent.clone(),
            };
            edit_records(state, |records| records.push(record));
            self.recorded_in = Some(state.clone());
        }
    }

    pub fn terminate(&self) {
        signal(self.leader, libc::SIGTERM);
    }

    pub fn kill(&self) {
        signal(self.leader, libc::SIGKILL);
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        // The number still names the group when its leader has ended: the system gives it to nobody
        // else while the group has a member. Without one, nobody can have got it in the moment since
        // the leader ended: the system gives a number out again only after all others.
        self.kill();
        if let Some(state) = &self.recorded_in {
            edit_records(state, |records| {
                records.retain(|record| record.pid != self.leader)
            });
        }
    }
}

/// An error means that nobody is left.
fn signal(leader: u32, signal: libc::c_int) {
    if let Ok(group) = libc::pid_t::try_from(leader) {
        // SAFETY: a plain system call.
        unsafe { libc::killpg(group, signal) };
    }
}

/// The content of `children.json`.
#[derive(Default, Serialize, Deserialize)]
struct Records {
    children: Vec<Record>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    pid: u32,
    /// As the system tells it.
    started_at: Ms,
    agent_id: AgentId,
}

impl Record {
    /// False also when another process has got the number: that one was started at another time.
    fn still_runs(&self) -> bool {
        // The time that Linux tells moves a little when the clock is set.
        let same = |time: Ms| time.abs_diff(self.started_at) <= 2_000;
        // A signal to the group 1 goes to every process of the person.
        self.pid > 1 && started_at(self.pid).is_some_and(same)
    }
}

/// Several agents start and end at the same time, and every change writes the whole file.
fn edit_records<T>(state: &StateDir, edit: impl FnOnce(&mut Vec<Record>) -> T) -> T {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _guard = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    let mut records: Records = state.read(StateFile::Children);
    let result = edit(&mut records.children);
    if let Err(error) = state.write(StateFile::Children, &records) {
        eprintln!("cannot write the list of running agents: {error}");
    }
    result
}

/// Kills the agents that a bridge left behind when it died, with everything they started, and
/// returns their process ids. The bridge calls it once at its start, after it has got its port:
/// before that, the agents in the list may belong to a bridge that still runs.
pub fn reap_orphans(state: &StateDir) -> Vec<u32> {
    edit_records(state, |records| {
        records.retain(Record::still_runs);
        let orphans: Vec<_> = records.drain(..).map(|record| record.pid).collect();
        for orphan in &orphans {
            signal(*orphan, libc::SIGKILL);
        }
        orphans
    })
}

/// When the process was started. `None` when there is no such process.
#[cfg(target_os = "macos")]
fn started_at(pid: u32) -> Option<Ms> {
    let pid = libc::pid_t::try_from(pid).ok()?;
    let size = size_of::<libc::proc_bsdinfo>() as libc::c_int;
    // SAFETY: all fields are numbers, and the system writes at most `size` bytes.
    let (info, read) = unsafe {
        let mut info: libc::proc_bsdinfo = std::mem::zeroed();
        let place = (&raw mut info).cast();
        let read = libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, place, size);
        (info, read)
    };
    let started = info.pbi_start_tvsec * 1_000 + info.pbi_start_tvusec / 1_000;
    (read == size).then(|| Ms::try_from(started).ok())?
}

/// When the process was started. `None` when there is no such process.
#[cfg(not(target_os = "macos"))]
fn started_at(pid: u32) -> Option<Ms> {
    let process = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // The name of the program stands in brackets and may hold anything, brackets too. The time is
    // the 20th field after it, counted in ticks since the computer was started.
    let (_, fields) = process.rsplit_once(')')?;
    let ticks: Ms = fields.split_whitespace().nth(19)?.parse().ok()?;
    let system = std::fs::read_to_string("/proc/stat").ok()?;
    let boot = system
        .lines()
        .find_map(|line| line.strip_prefix("btime "))?;
    // SAFETY: a plain system call.
    let ticks_per_second = Ms::from(unsafe { libc::sysconf(libc::_SC_CLK_TCK) }).max(1);
    Some(boot.trim().parse::<Ms>().ok()? * 1_000 + ticks * 1_000 / ticks_per_second)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn the_system_tells_when_a_process_was_started() {
        let started = started_at(std::process::id()).unwrap();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis() as Ms;
        // The test program itself runs for a few seconds.
        assert!(
            (now - started).abs() < 600_000,
            "{started} is not near {now}"
        );
        assert_eq!(started_at(u32::MAX), None);
    }

    #[test]
    fn a_number_alone_does_not_name_a_process() {
        let record = |pid, later: Ms| Record {
            pid,
            // For the first process, macOS tells the time to nobody.
            started_at: started_at(pid).unwrap_or_default() + later,
            agent_id: AgentId("some-agent".to_string()),
        };
        let own = std::process::id();
        for (later, still_runs) in [(0, true), (2_000, true), (-2_000, true), (2_001, false)] {
            assert_eq!(record(own, later).still_runs(), still_runs, "{later}");
        }
        assert!(!record(1, 0).still_runs());
    }
}

//! On Windows a group is a job. The system ends everything in a job when its last handle is closed,
//! also when it closes the handle itself because the bridge has died. So nothing is left behind, and
//! `children.json` is not needed.

use crate::{core::model::AgentId, state_dir::StateDir};
use std::{
    ffi::c_void,
    io,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle, RawHandle},
};
use tokio::process::{Child, Command};

const CREATE_SUSPENDED: u32 = 0x0000_0004;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// A program and everything it started, except what left the job on purpose. Dropping it kills them
/// all.
pub struct Group {
    job: OwnedHandle,
}

impl Group {
    pub fn spawn(command: &mut Command) -> io::Result<(Child, Self)> {
        let group = Self { job: new_job()? };
        // It sleeps until it belongs to the job, so that it starts nothing outside. Until then only
        // `kill_on_drop` ends it.
        let child = command
            .creation_flags(CREATE_SUSPENDED | CREATE_NO_WINDOW)
            .kill_on_drop(true)
            .spawn()?;
        let process = child
            .raw_handle()
            .ok_or_else(|| io::Error::other("the program has no handle"))?;
        // SAFETY: both handles are open.
        unsafe {
            done(AssignProcessToJobObject(group.job.as_raw_handle(), process))?;
            if NtResumeProcess(process) < 0 {
                return Err(io::Error::other("the program does not wake up"));
            }
        }
        Ok((child, group))
    }

    /// Nothing to do: the job does it.
    pub fn record(&mut self, _agent: &AgentId, _state: &StateDir) {}

    /// Nothing to do: Windows has no polite signal that a program without a window gets.
    pub fn terminate(&self) {}

    pub fn kill(&self) {
        // SAFETY: the handle is open.
        if let Err(error) = done(unsafe { TerminateJobObject(self.job.as_raw_handle(), 1) }) {
            eprintln!("cannot end an agent: {error}");
        }
    }
}

/// Nothing to do: the jobs of a bridge that died have ended with it.
pub fn reap_orphans(_state: &StateDir) -> Vec<u32> {
    Vec::new()
}

fn new_job() -> io::Result<OwnedHandle> {
    const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION: i32 = 9;
    const JOB_OBJECT_LIMIT_BREAKAWAY_OK: u32 = 0x0000_0800;
    const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x0000_2000;

    let mut limits = Limits::default();
    limits.flags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK;
    // SAFETY: the handle is used only when it is one, and `limits` is as long as it says.
    unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if job.is_null() {
            return Err(io::Error::last_os_error());
        }
        let job = OwnedHandle::from_raw_handle(job);
        done(SetInformationJobObject(
            job.as_raw_handle(),
            JOB_OBJECT_EXTENDED_LIMIT_INFORMATION,
            (&raw const limits).cast(),
            size_of::<Limits>() as u32,
        ))?;
        Ok(job)
    }
}

fn done(result: i32) -> io::Result<()> {
    match result {
        0 => Err(io::Error::last_os_error()),
        _ => Ok(()),
    }
}

/// `JOBOBJECT_EXTENDED_LIMIT_INFORMATION`, of which only the flags are used.
#[repr(C)]
#[derive(Default)]
struct Limits {
    times: [i64; 2],
    flags: u32,
    working_set: [usize; 2],
    active_processes: u32,
    affinity: usize,
    priorities: [u32; 2],
    io_counters: [u64; 6],
    memory: [usize; 4],
}

#[link(name = "kernel32")]
extern "system" {
    fn CreateJobObjectW(attributes: *const c_void, name: *const u16) -> RawHandle;
    fn SetInformationJobObject(job: RawHandle, class: i32, info: *const c_void, size: u32) -> i32;
    fn AssignProcessToJobObject(job: RawHandle, process: RawHandle) -> i32;
    fn TerminateJobObject(job: RawHandle, exit_code: u32) -> i32;
}

#[link(name = "ntdll")]
extern "system" {
    fn NtResumeProcess(process: RawHandle) -> i32;
}

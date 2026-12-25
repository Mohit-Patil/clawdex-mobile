//! Talks to coding agents over the Agent Client Protocol. Nothing here knows sessions, turns or the
//! protocols of the apps (docs/plans/2026-12-25-acp-bridge-design.md, sections 6 and 12).
//!
//! `client` starts an agent and brings what it sends to the session it is about. It stands on `conn`
//! (messages over the pipes) and `process` (the program itself). `profile` holds what differs
//! between agents.

use std::sync::{Mutex, MutexGuard, PoisonError};

pub mod agent;
pub mod client;
mod conn;
mod handshake;
mod lines;
pub mod process;
pub mod profile;
mod sentence;

pub(crate) use sentence::first_sentence;

/// Nothing here panics while it holds a lock, so what a lock protects is always whole.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

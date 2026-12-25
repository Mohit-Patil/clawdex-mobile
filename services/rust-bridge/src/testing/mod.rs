//! Stand-ins for the parts of the bridge that are slow, need a program or need a person: one for a
//! running agent, one for all agents and one for the core. Only tests use them.
//!
//! They keep the promises of the traits that they implement: what works with them works with the
//! real part. What they answer comes from the examples in contracts/v2. When the code under test
//! does something that the test did not provide for, they panic and say what they expected.

mod agents;
mod conn;
mod core;
mod examples;
mod script;

pub use self::core::{CoreCall, FakeCore};
pub use agents::FakeAgents;
pub use conn::{Asked, Call, FakeConn};
pub use examples::{frames, result};

#[cfg(test)]
mod tests;

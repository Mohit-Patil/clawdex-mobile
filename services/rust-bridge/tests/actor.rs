//! The actor of a session (design, chapter 5) with an agent that does what the test says. Every test
//! is named after the row of the design that it proves.

#[path = "actor/binding.rs"]
mod binding;
#[path = "actor/leaving.rs"]
mod leaving;
#[path = "actor/properties.rs"]
mod properties;
#[path = "actor/queue.rs"]
mod queue;
#[path = "actor/requests.rs"]
mod requests;
#[path = "actor/support.rs"]
mod support;
#[path = "actor/turns.rs"]
mod turns;

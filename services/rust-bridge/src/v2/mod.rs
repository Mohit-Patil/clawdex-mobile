//! The edge for the new apps (docs/bridge-protocol.md). Every app that is connected has a `Client`,
//! and `server::ws_v2` carries its frames. What the edge remembers is what an app was told; it holds
//! nothing about an agent (docs/plans/2026-12-25-acp-bridge-design.md, section 12).

mod client;
mod frames;
mod list;
pub mod methods;
mod sync;

pub use client::Client;

use crate::{
    core::{
        api::{AgentsApi, CoreApi},
        hub::Hub,
        model::{BridgeInfo, Feature},
    },
    services::front::Front,
};
use std::sync::Arc;

/// Largest frame that an app may send.
pub const REQUEST_BYTES: usize = 1_048_576;

/// What the clients work with.
pub struct Edge {
    pub core: Arc<dyn CoreApi>,
    pub agents: Arc<dyn AgentsApi>,
    pub hub: Hub,
    pub front: Front,
    /// What `hello` says about this bridge, except for the time.
    pub bridge: BridgeInfo,
    pub features: Vec<Feature>,
}

#[cfg(test)]
mod tests;

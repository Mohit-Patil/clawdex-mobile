//! The edge for the new apps (docs/bridge-protocol.md). Every app that is connected has a `Client`,
//! and `server::ws_v2` carries its frames. What the edge remembers is what an app was told; it holds
//! nothing about an agent (docs/plans/2026-12-25-acp-bridge-design.md, section 12).

mod client;
mod frames;
mod list;
pub mod methods;
mod services;
mod short;
mod sync;

pub use client::Client;
pub use services::Services;

use crate::{
    core::{
        api::{AgentsApi, CoreApi},
        hub::Hub,
        model::{BridgeInfo, Feature, ProtocolRange},
    },
    services::front::Front,
};
use std::{path::Path, sync::Arc};

/// The number of the protocol in docs/bridge-protocol.md. The bridge speaks no other one.
const PROTOCOL: u64 = 1;
pub const PROTOCOLS: ProtocolRange = ProtocolRange {
    min: PROTOCOL,
    max: PROTOCOL,
};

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
    pub services: Services,
}

impl Edge {
    /// Whether the path is the folder of a session that the bridge knows, or lies in one.
    pub fn in_session_folder(&self, path: &Path) -> bool {
        self.core.in_session_folder(path)
    }
}

#[cfg(test)]
mod tests;

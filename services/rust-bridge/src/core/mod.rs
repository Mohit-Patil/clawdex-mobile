//! The part of the bridge that both edges share. It knows no agent by name
//! (docs/plans/2026-12-25-acp-bridge-design.md, section 12).

pub mod api;
pub mod error;
pub mod hub;
pub mod ledger;
pub mod model;
pub mod normalize;
pub mod registry;
pub mod session;
pub mod timeline;

//! The edge for the shipped apps: `GET /rpc`, frozen in docs/legacy-contract.md. It shows the
//! objects of the core in the words of the app that is in the stores, and keeps no state about an
//! agent (docs/plans/2026-12-25-acp-bridge-design.md, section 12).

pub mod approvals;
pub mod project;
pub mod replay;

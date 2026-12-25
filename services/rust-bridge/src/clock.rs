//! The time of day. What the core stores and shows comes from one function, so that a test can say
//! what time it is.

use crate::core::model::Ms;
use chrono::DateTime;
use std::{
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

pub type Clock = Arc<dyn Fn() -> Ms + Send + Sync>;

/// The computer's clock. It can jump, also backwards.
pub fn now() -> Ms {
    let time = SystemTime::now().duration_since(UNIX_EPOCH);
    time.map_or(0, |time| time.as_millis() as Ms)
}

/// A time as agents write it: `2026-12-25T10:15:00Z`.
pub fn read(time: &str) -> Option<Ms> {
    let time = DateTime::parse_from_rfc3339(time).ok()?;
    Some(time.timestamp_millis())
}

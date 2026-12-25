//! The time of day. What the core stores and shows comes from one function, so that a test can say
//! what time it is.

use crate::core::model::Ms;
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

//! What the released apps get from the services when a call fails or a program writes a lot
//! (docs/legacy-contract.md, section 4.8).

use super::program::Output;
use crate::{
    core::{error::CoreError, model::ErrorCode},
    error::BridgeError,
};

pub(super) type Result<T> = std::result::Result<T, BridgeError>;

/// How much of an output is kept: its first part.
pub(super) const OUTPUT: usize = 256 * 1024;

/// Without a folder, an app means the root.
pub(super) fn folder(cwd: Option<&str>) -> &str {
    cwd.filter(|cwd| !cwd.trim().is_empty()).unwrap_or(".")
}

pub(super) fn text(output: &Output) -> String {
    let text = output.text().trim_end().to_string();
    match (output.is_cut(), text.as_str()) {
        (false, _) => text,
        (true, "") => "[output truncated]".to_string(),
        (true, text) => format!("{text}\n[output truncated]"),
    }
}

/// These apps know numbers, not the words of the new protocol.
pub(super) fn error(error: CoreError) -> BridgeError {
    match error.code() {
        ErrorCode::InvalidParams
        | ErrorCode::CwdInvalid
        | ErrorCode::PathOutsideRoot
        | ErrorCode::PathNotFound
        | ErrorCode::CommandNotAllowed => BridgeError::invalid_params(&error.message),
        ErrorCode::TerminalDisabled => BridgeError::forbidden(
            "terminal_exec_disabled",
            "Terminal execution is disabled on this bridge.",
        ),
        _ => BridgeError::server(&error.message),
    }
}

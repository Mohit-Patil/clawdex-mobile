//! What the services that speak HTTP share (docs/bridge-protocol.md, section 12).

use crate::core::{
    error::CoreError,
    model::{ErrorCode, HttpError, HttpErrorObject},
};
use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};

impl IntoResponse for CoreError {
    fn into_response(self) -> Response {
        let status = status(&self);
        let error = HttpErrorObject {
            message: self.message,
            data: *self.data,
        };
        (status, Json(HttpError { error })).into_response()
    }
}

fn status(error: &CoreError) -> StatusCode {
    match error.code() {
        // Two headers have a status of their own.
        ErrorCode::InvalidParams => match error.data.field.as_deref() {
            Some("Content-Length") => StatusCode::LENGTH_REQUIRED,
            Some("Range") => StatusCode::RANGE_NOT_SATISFIABLE,
            _ => StatusCode::BAD_REQUEST,
        },
        ErrorCode::PathOutsideRoot => StatusCode::FORBIDDEN,
        ErrorCode::PathNotFound => StatusCode::NOT_FOUND,
        ErrorCode::Timeout => StatusCode::REQUEST_TIMEOUT,
        ErrorCode::TooLarge => StatusCode::PAYLOAD_TOO_LARGE,
        ErrorCode::BridgeShuttingDown => StatusCode::SERVICE_UNAVAILABLE,
        _ => StatusCode::INTERNAL_SERVER_ERROR,
    }
}

/// A param or header that is missing or makes no sense.
pub(crate) fn invalid(field: &str, message: impl Into<String>) -> CoreError {
    CoreError::new(ErrorCode::InvalidParams, message).with(|data| data.field = Some(field.into()))
}

pub(crate) fn shutting_down() -> CoreError {
    let message = "The bridge is restarting. Try again in a few seconds.";
    let error = CoreError::new(ErrorCode::BridgeShuttingDown, message);
    error.with(|data| data.retry_after_ms = Some(5_000))
}

/// Undoes percent-encoding. A `+` stays a `+`: it stands for a space only in forms. What is no
/// encoding stays as it is, like the `%` of `100%`.
pub(crate) fn percent_decode(text: &[u8]) -> Vec<u8> {
    let digit = |byte: u8| char::from(byte).to_digit(16);
    let mut decoded = Vec::with_capacity(text.len());
    let mut rest = text;
    while let [byte, after @ ..] = rest {
        rest = after;
        decoded.push(match after {
            [high, low, after @ ..] if *byte == b'%' => match (digit(*high), digit(*low)) {
                (Some(high), Some(low)) => {
                    rest = after;
                    (high * 16 + low) as u8
                }
                _ => b'%',
            },
            _ => *byte,
        });
    }
    decoded
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_encoding_is_undone_and_nothing_else() {
        for (encoded, plain) in [
            ("%2Fhome%2Fdev%2fa%20b", "/home/dev/a b"),
            ("/c++/a+b.txt", "/c++/a+b.txt"),
            ("gr%C3%BC%C3%9Fe", "grüße"),
            ("100%", "100%"),
            ("%zz%4", "%zz%4"),
            ("%%41", "%A"),
            ("", ""),
        ] {
            assert_eq!(
                percent_decode(encoded.as_bytes()),
                plain.as_bytes(),
                "{encoded}"
            );
        }
    }
}

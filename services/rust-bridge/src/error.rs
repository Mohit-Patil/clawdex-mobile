use crate::{
    core::{error::CoreError, model::ErrorCode},
    *,
};

#[derive(Debug)]
pub(crate) struct BridgeError {
    pub(crate) code: i64,
    pub(crate) message: String,
    pub(crate) data: Option<Value>,
}

impl BridgeError {
    pub(crate) fn method_not_found(message: &str) -> Self {
        Self {
            code: -32601,
            message: message.to_string(),
            data: None,
        }
    }

    pub(crate) fn invalid_params(message: &str) -> Self {
        Self {
            code: -32602,
            message: message.to_string(),
            data: None,
        }
    }

    pub(crate) fn server(message: &str) -> Self {
        Self {
            code: -32000,
            message: message.to_string(),
            data: None,
        }
    }

    pub(crate) fn forbidden(error: &str, message: &str) -> Self {
        Self {
            code: -32003,
            message: message.to_string(),
            data: Some(json!({ "error": error })),
        }
    }
}

/// Shipped apps show the number and the sentence.
impl From<CoreError> for BridgeError {
    fn from(error: CoreError) -> Self {
        let code = match error.code() {
            ErrorCode::InvalidParams => -32602,
            ErrorCode::TranscriptionUnavailable => -32002,
            _ => -32000,
        };
        let data = json!({ "code": error.data.code, "retryable": error.data.retryable });
        Self {
            code,
            message: error.message,
            data: Some(data),
        }
    }
}

pub(crate) async fn send_rpc_error(
    state: &Arc<AppState>,
    client_id: u64,
    id: Value,
    code: i64,
    message: &str,
    data: Option<Value>,
) {
    let mut payload = json!({
        "id": id,
        "error": {
            "code": code,
            "message": message,
        }
    });

    if let Some(data) = data {
        payload["error"]["data"] = data;
    }

    state.hub.send_json(client_id, payload).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shipped_app_gets_the_number_that_it_knows() {
        for (code, number, word, retryable) in [
            (ErrorCode::InvalidParams, -32602, "invalid_params", false),
            (
                ErrorCode::TranscriptionUnavailable,
                -32002,
                "transcription_unavailable",
                false,
            ),
            (ErrorCode::PathNotFound, -32000, "path_not_found", false),
            (ErrorCode::Timeout, -32000, "timeout", true),
        ] {
            let error = BridgeError::from(CoreError::new(code, "A sentence."));
            assert_eq!(
                (error.code, error.message.as_str()),
                (number, "A sentence.")
            );
            let data = json!({ "code": word, "retryable": retryable });
            assert_eq!(error.data, Some(data));
        }
    }
}

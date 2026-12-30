//! Why a call failed, in the words of docs/bridge-protocol.md, section 14.

use super::model::{ErrorCode, ErrorData};

pub type Result<T> = std::result::Result<T, CoreError>;

/// The v2 edge sends it as it is, the edge for shipped apps translates it.
#[derive(Debug, Clone, PartialEq)]
pub struct CoreError {
    /// A sentence that an app can show as it is.
    pub message: String,
    /// Boxed, because it is large and most calls succeed.
    pub data: Box<ErrorData>,
}

impl CoreError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            data: Box::new(ErrorData::new(code)),
        }
    }

    pub fn code(&self) -> ErrorCode {
        self.data.code
    }

    /// Adds the facts that go with the word: `.with(|data| data.field = Some("cwd".into()))`.
    pub fn with(mut self, set: impl FnOnce(&mut ErrorData)) -> Self {
        set(&mut self.data);
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::model::ErrorFrame;
    use std::{fs, path::Path};

    #[test]
    fn a_word_is_retryable_as_the_examples_say() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contracts/v2");
        let mut words = 0;
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            if !name.starts_with("error.") {
                continue;
            }
            let example: serde_json::Value =
                serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
            let frame: ErrorFrame = serde_json::from_value(example["frame"].clone()).unwrap();
            let expected = frame.error.data;
            let error = CoreError::new(expected.code, "");
            assert_eq!(error.data.retryable, expected.retryable, "{name}");
            words += 1;
        }
        assert!(words > 30, "only {words} examples were read");
    }
}

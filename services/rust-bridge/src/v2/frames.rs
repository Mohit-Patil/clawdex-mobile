//! The envelope of the protocol (docs/bridge-protocol.md, section 4): it reads the calls of an app
//! and writes the frames for it.

use crate::{
    core::{
        error::{CoreError, Result},
        model::{
            ErrorCode, ErrorFrame, ErrorObject, FrameId, JsonRpc, NotificationFrame, ResponseFrame,
        },
        timeline::FRAME_BYTES,
    },
    services::bug,
};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::{json, Value};

/// Longest id of a call, in bytes. The answer has to carry it back in a frame of its own size.
const ID_BYTES: usize = 128;

/// Left in a frame for what stands around the objects in it.
pub const ENVELOPE_BYTES: usize = 1_024;

/// Longest reason in a message about a param: the reason repeats what the app sent.
const REASON_CHARS: usize = 200;

/// What an app asks for.
#[derive(Debug, Clone, PartialEq)]
pub struct Call {
    pub id: FrameId,
    pub method: String,
    /// Always an object.
    pub params: Value,
}

impl Call {
    /// Reads a frame. The error comes with the id that it has to be answered with.
    pub fn read(text: &str) -> std::result::Result<Self, (Option<FrameId>, CoreError)> {
        let unusable = |why: &str| (None, CoreError::new(ErrorCode::InvalidRequest, why));
        let frame = serde_json::from_str(text);
        let frame: Value = frame.map_err(|_| unusable("That frame is not valid JSON."))?;
        let Value::Object(mut frame) = frame else {
            return Err(unusable("That frame is not an object."));
        };
        let id = match frame.remove("id") {
            Some(Value::String(id)) if id.len() <= ID_BYTES => FrameId::Text(id),
            Some(Value::Number(id)) => match id.as_i64() {
                Some(id) => FrameId::Number(id),
                None => return Err(unusable("The id of a call is a whole number or a text.")),
            },
            _ => {
                let why = "A call needs an id: a whole number or a text of at most 128 bytes.";
                return Err(unusable(why));
            }
        };
        let method = match frame.remove("method") {
            Some(Value::String(method)) => method,
            _ => return Err((Some(id), invalid("method", "method is required."))),
        };
        let params = match frame.remove("params") {
            None | Some(Value::Null) => json!({}),
            Some(params @ Value::Object(_)) => params,
            Some(_) => return Err((Some(id), invalid("params", "params is an object."))),
        };
        Ok(Self { id, method, params })
    }
}

/// Reads the params of a method.
pub fn params<T: DeserializeOwned>(params: Value) -> Result<T> {
    serde_path_to_error::deserialize(params).map_err(|error| {
        let place = Some(error.path().to_string()).filter(|place| place != ".");
        let reason = error.inner().to_string();
        // Of a field that is missing serde names only the object around it.
        let missing = reason.strip_prefix("missing field `");
        if let Some(name) = missing.and_then(|rest| rest.split('`').next()) {
            let field = match place {
                Some(place) => format!("{place}.{name}"),
                None => name.to_string(),
            };
            return invalid(&field, format!("{field} is required."));
        }
        let field = place.unwrap_or_else(|| "params".to_string());
        let reason: String = reason.chars().take(REASON_CHARS).collect();
        invalid(&field, format!("{field} does not fit: {reason}"))
    })
}

/// A param that is missing or makes no sense.
pub fn invalid(field: &str, message: impl Into<String>) -> CoreError {
    CoreError::new(ErrorCode::InvalidParams, message).with(|data| data.field = Some(field.into()))
}

/// Frames for one app, in the order in which they are written.
#[derive(Debug, Default)]
pub struct Frames(Vec<String>);

impl Frames {
    /// Without an id only for a frame that had none that can be used.
    pub fn error(&mut self, id: Option<FrameId>, error: CoreError) {
        let frame = |id: Option<FrameId>, error: CoreError| {
            encode(&ErrorFrame {
                jsonrpc: JsonRpc::V2,
                id,
                error: ErrorObject {
                    code: number(error.code()),
                    message: error.message,
                    data: *error.data,
                },
            })
        };
        let frame = frame(id.clone(), error).or_else(|why| frame(id, bug(&why)));
        match frame {
            Ok(frame) => self.0.push(frame),
            Err(why) => eprintln!("an error was not sent: {why}"),
        }
    }

    pub fn answer(&mut self, id: FrameId, result: Result<impl Serialize>) {
        let error = match result {
            Err(error) => error,
            Ok(result) => {
                let frame = encode(&ResponseFrame {
                    jsonrpc: JsonRpc::V2,
                    id: id.clone(),
                    result,
                });
                match frame {
                    Ok(frame) => return self.0.push(frame),
                    Err(why) => bug(&format!("an answer was not sent: {why}")),
                }
            }
        };
        self.error(Some(id), error);
    }

    /// False when nothing was written, because the app could not read it.
    pub fn notify(&mut self, method: &str, params: impl Serialize) -> bool {
        let frame = encode(&NotificationFrame {
            jsonrpc: JsonRpc::V2,
            method: method.to_string(),
            params,
        });
        match frame {
            Ok(frame) => {
                self.0.push(frame);
                true
            }
            Err(why) => {
                eprintln!("{method} was not sent: {why}");
                false
            }
        }
    }

    pub fn take(&mut self) -> Vec<String> {
        std::mem::take(&mut self.0)
    }
}

/// Bytes of an object in a frame.
pub fn size(object: &impl Serialize) -> usize {
    serde_json::to_vec(object).map_or(0, |json| json.len())
}

/// The core keeps what it hands out within a frame. An app closes a socket that brings a larger
/// one, so nothing larger leaves here either.
fn encode(frame: &impl Serialize) -> std::result::Result<String, String> {
    let frame = serde_json::to_string(frame).map_err(|error| error.to_string())?;
    if frame.len() > FRAME_BYTES {
        return Err(format!("it has {} bytes", frame.len()));
    }
    Ok(frame)
}

fn number(code: ErrorCode) -> i64 {
    match code {
        ErrorCode::MethodNotFound => -32_601,
        ErrorCode::InvalidParams => -32_602,
        ErrorCode::InvalidRequest => -32_700,
        _ => -32_000,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        core::model::{HelloParams, OpenParams},
        testing::frames as example,
    };

    /// The id and the error with which an unreadable frame is answered.
    fn refused(text: &str) -> (Option<FrameId>, ErrorCode, Option<String>) {
        let (id, error) = Call::read(text).unwrap_err();
        (id, error.code(), error.data.field.clone())
    }

    #[test]
    fn a_call_is_read_with_the_id_that_the_app_chose() {
        let call = |id| Call {
            id,
            method: "session.stop".to_string(),
            params: json!({"sessionId": "codex:1"}),
        };
        for (text, id) in [
            ("7", FrameId::Number(7)),
            ("-1", FrameId::Number(-1)),
            (r#""a-7""#, FrameId::Text("a-7".to_string())),
        ] {
            let text = format!(
                r#"{{"id":{text},"method":"session.stop","params":{{"sessionId":"codex:1"}}}}"#
            );
            assert_eq!(Call::read(&text).unwrap(), call(id));
        }
        for text in [
            r#"{"jsonrpc":"2.0","id":1,"method":"bridge.status"}"#,
            r#"{"jsonrpc":"2.0","id":1,"method":"bridge.status","params":null}"#,
        ] {
            assert_eq!(Call::read(text).unwrap().params, json!({}));
        }
    }

    #[test]
    fn a_frame_without_a_usable_id_is_answered_with_the_id_null() {
        let long = format!(r#"{{"id":"{}","method":"hello"}}"#, "x".repeat(129));
        for text in [
            "",
            "hello",
            "{",
            "[]",
            "7",
            r#"[{"id":1,"method":"hello"}]"#,
            r#"{"method":"hello","params":{}}"#,
            r#"{"id":null,"method":"hello"}"#,
            r#"{"id":true,"method":"hello"}"#,
            r#"{"id":1.5,"method":"hello"}"#,
            r#"{"id":99999999999999999999,"method":"hello"}"#,
            &"[".repeat(100_000),
            &long,
        ] {
            assert_eq!(refused(text), (None, ErrorCode::InvalidRequest, None));
        }
    }

    #[test]
    fn a_call_that_makes_no_sense_is_answered_under_its_id() {
        for (text, field) in [
            (r#"{"id":3}"#, "method"),
            (r#"{"id":3,"method":7}"#, "method"),
            (r#"{"id":3,"method":"hello","params":[1]}"#, "params"),
            (r#"{"id":3,"method":"hello","params":"x"}"#, "params"),
        ] {
            let expected = (
                Some(FrameId::Number(3)),
                ErrorCode::InvalidParams,
                Some(field.to_string()),
            );
            assert_eq!(refused(text), expected, "{text}");
        }
    }

    #[test]
    fn an_error_names_the_param_that_is_wrong() {
        fn wrong<T: DeserializeOwned>(json: Value) -> (String, String) {
            let error = params::<T>(json).err().unwrap();
            assert_eq!(error.code(), ErrorCode::InvalidParams);
            (error.data.field.clone().unwrap(), error.message)
        }
        let mut hello = example("hello.request").remove(0)["params"].take();
        hello["client"].as_object_mut().unwrap().remove("deviceId");

        let (field, message) = wrong::<OpenParams>(json!({}));
        assert_eq!(
            (&*field, &*message),
            ("sessionId", "sessionId is required.")
        );
        let (field, message) = wrong::<HelloParams>(hello);
        assert_eq!(field, "client.deviceId");
        assert_eq!(message, "client.deviceId is required.");
        let have = json!({"sessionId": "codex:1", "have": {"rev": "x".repeat(300_000)}});
        let (field, message) = wrong::<OpenParams>(have);
        assert_eq!(field, "have.rev");
        assert!(message.starts_with("have.rev does not fit: invalid type"));
        assert!(message.len() < 300);
    }

    #[test]
    fn errors_have_the_numbers_of_the_examples() {
        for name in [
            "method_not_found",
            "invalid_params",
            "invalid_request",
            "hello_required",
        ] {
            let frame = example(&format!("error.{name}")).remove(0);
            let expected: ErrorFrame = serde_json::from_value(frame.clone()).unwrap();
            let error = CoreError {
                message: expected.error.message,
                data: Box::new(expected.error.data),
            };
            let mut frames = Frames::default();
            frames.error(expected.id, error);
            let written: Value = serde_json::from_str(&frames.take()[0]).unwrap();
            assert_eq!(written, frame, "{name}");
        }
    }

    #[test]
    fn nothing_larger_than_a_frame_is_written() {
        let text = |bytes: usize| json!({ "text": "x".repeat(bytes) });
        let id = || FrameId::Number(1);
        let mut frames = Frames::default();

        assert!(!frames.notify("agents.changed", text(FRAME_BYTES)));
        assert!(frames.take().is_empty());

        frames.answer(id(), Ok(text(FRAME_BYTES)));
        let long = CoreError::new(ErrorCode::NotFound, "x".repeat(FRAME_BYTES));
        frames.answer(id(), Err::<(), _>(long));
        let written = frames.take();
        assert_eq!(written.len(), 2);
        for frame in written {
            let frame: ErrorFrame = serde_json::from_str(&frame).unwrap();
            assert_eq!(frame.id, Some(id()));
            assert_eq!(frame.error.data.code, ErrorCode::Internal);
        }

        // As much as fits is written whole.
        let around = size(&json!({"jsonrpc": "2.0", "id": 1, "result": {"text": ""}}));
        frames.answer(id(), Ok(text(FRAME_BYTES - around)));
        assert_eq!(frames.take()[0].len(), FRAME_BYTES);
    }
}

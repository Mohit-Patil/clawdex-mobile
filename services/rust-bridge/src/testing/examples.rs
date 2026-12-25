use serde::de::DeserializeOwned;
use serde_json::Value;
use std::{fs, path::Path};

/// The frames of an example in contracts/v2: all of a scenario in their order, or the one frame of
/// any other example. `name` is the file name without `.json`.
pub fn frames(name: &str) -> Vec<Value> {
    let file = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../contracts/v2")
        .join(format!("{name}.json"));
    let text = fs::read(&file).unwrap_or_else(|error| panic!("{}: {error}", file.display()));
    let mut example: Value = serde_json::from_slice(&text).unwrap();
    match example.get_mut("frames").and_then(Value::as_array_mut) {
        Some(frames) => frames
            .iter_mut()
            .map(|entry| entry["frame"].take())
            .collect(),
        None => vec![example["frame"].take()],
    }
}

/// The result in the example of an answer to `method`.
pub fn result<T: DeserializeOwned>(method: &str) -> T {
    let mut frame = frames(&format!("{method}.response")).remove(0);
    read(frame["result"].take())
}

/// Reads JSON of an example as the type that it is an example of.
pub(super) fn read<T: DeserializeOwned>(value: Value) -> T {
    serde_path_to_error::deserialize(&value).unwrap_or_else(|error| panic!("{error} in {value}"))
}

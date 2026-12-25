//! What the real agents sent: the files in `contracts/acp`, with one message in every line.

use serde_json::Value;
use std::{fs, path::Path};

/// The messages of all recordings whose names start with this.
pub fn recorded(name: &str) -> Vec<Value> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../contracts/acp");
    let entries = fs::read_dir(folder).unwrap();
    let mut files: Vec<_> = entries.map(|entry| entry.unwrap().path()).collect();
    files.retain(|file| {
        let file = file.file_name().unwrap().to_str().unwrap();
        file.starts_with(name) && file.ends_with(".jsonl")
    });
    assert!(!files.is_empty(), "there is no recording {name}");
    files.sort();
    let mut messages = Vec::new();
    for file in files {
        let text = fs::read_to_string(file).unwrap();
        let lines = text.lines();
        messages.extend(lines.map(|line| serde_json::from_str::<Value>(line).unwrap()));
    }
    messages
}

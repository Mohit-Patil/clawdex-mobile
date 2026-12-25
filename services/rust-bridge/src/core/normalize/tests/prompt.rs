//! What the person sends (section 6.6).

use super::*;
use crate::core::model::{ErrorCode, ShownBlock};
use std::io;

fn cwd() -> &'static Path {
    Path::new(if cfg!(windows) {
        "C:\\my work"
    } else {
        "/my work"
    })
}

/// The address of a file in that folder.
fn uri(name: &str) -> String {
    let folder = if cfg!(windows) {
        "/C:/my%20work"
    } else {
        "/my%20work"
    };
    format!("file://{folder}/{name}")
}

fn message() -> Vec<ShownBlock> {
    let content = json!([
        { "type": "text", "text": "/review this" },
        { "type": "file", "path": "src/a.rs", "name": "a.rs" },
        { "type": "image", "path": "b.png", "name": "b.png", "mime": "image/png", "bytes": 5 },
        { "type": "text", "text": "Please" },
    ]);
    serde_json::from_value(content).unwrap()
}

#[test]
fn a_message_as_the_agent_takes_it() {
    let read = |path: &Path| match path == cwd().join("b.png") {
        true => Ok(b"image".to_vec()),
        false => Err(io::ErrorKind::NotFound.into()),
    };
    let blocks = prompt_blocks(&message(), cwd(), true, &read).unwrap();
    let expected = json!([
        { "type": "text", "text": "/review this" },
        { "type": "resource_link", "uri": uri("src/a.rs"), "name": "a.rs" },
        { "type": "image", "mimeType": "image/png", "data": "aW1hZ2U=" },
        { "type": "text", "text": "Please" },
    ]);
    assert_eq!(json!(blocks), expected);
}

#[test]
fn an_agent_that_takes_no_images_gets_their_paths() {
    let link = json!({ "type": "resource_link", "uri": uri("b.png"), "name": "b.png" });
    let blocks = prompt_blocks(&message(), cwd(), false, &|_| unreachable!()).unwrap();
    assert_eq!(blocks[2], link);

    let too_large = |_: &Path| Ok(vec![0; 20 * 1_048_576 + 1]);
    let blocks = prompt_blocks(&message(), cwd(), true, &too_large).unwrap();
    assert_eq!(blocks[2], link);
}

#[test]
fn an_image_that_is_gone_is_an_error() {
    let gone = |_: &Path| Err(io::ErrorKind::NotFound.into());
    let error = prompt_blocks(&message(), cwd(), true, &gone).unwrap_err();
    assert_eq!(error.data.code, ErrorCode::PathNotFound);
    let path = cwd().join("b.png").display().to_string();
    assert_eq!(error.message, format!("No such file: {path}"));
    assert_eq!(error.data.path, Some(path));
}

#[test]
fn the_hash_of_a_message_is_that_of_its_text() {
    let text = |text: &str| ShownBlock::Text {
        text: text.to_string(),
        truncated: None,
    };
    let hash = text_hash(&message());
    assert_eq!(hash, text_hash(&[text("/review this"), text("Please")]));
    assert_eq!(hash, text_hash(&[text("/review this\nPlease")]));
    assert_ne!(hash, text_hash(&[text("Please")]));
    assert_eq!(text_hash(&[text("image")]), "6105d6cc76af4003");
}

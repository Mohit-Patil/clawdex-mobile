//! What the person sends, as the agent takes it (section 6.6).

use crate::core::{
    error::{CoreError, Result},
    model::{ErrorCode, ShownBlock},
};
use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use reqwest::Url;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{io, path::Path};

/// Largest image that goes into a message. The agent gets the path of a larger one.
const IMAGE_BYTES: usize = 20 * 1_048_576;

/// A message as `session/prompt` takes it. `read` opens an image; a file that cannot be read is
/// `path_not_found`.
pub fn prompt_blocks(
    content: &[ShownBlock],
    cwd: &Path,
    can_images: bool,
    read: &dyn Fn(&Path) -> io::Result<Vec<u8>>,
) -> Result<Vec<Value>> {
    let mut blocks = Vec::new();
    for block in content {
        match block {
            ShownBlock::Text { text, .. } => blocks.push(json!({ "type": "text", "text": text })),
            ShownBlock::File { path, name } => blocks.push(link(&cwd.join(path), name)?),
            ShownBlock::Image {
                path, name, mime, ..
            } => {
                let path = cwd.join(path);
                let bytes = match can_images {
                    true => Some(read(&path).map_err(|_| not_found(&path))?),
                    false => None,
                };
                blocks.push(match bytes.filter(|bytes| bytes.len() <= IMAGE_BYTES) {
                    Some(bytes) => {
                        json!({ "type": "image", "mimeType": mime, "data": BASE64.encode(bytes) })
                    }
                    None => link(&path, name)?,
                });
            }
            ShownBlock::Unlisted => {}
        }
    }
    Ok(blocks)
}

/// How the ledger finds a message again: the first 16 hex digits of SHA-256 over its text blocks,
/// joined by line breaks.
pub fn text_hash(content: &[ShownBlock]) -> String {
    let texts = content.iter().filter_map(|block| match block {
        ShownBlock::Text { text, .. } => Some(text.as_str()),
        _ => None,
    });
    let texts: Vec<&str> = texts.collect();
    let mut hash = format!("{:x}", Sha256::digest(texts.join("\n")));
    hash.truncate(16);
    hash
}

fn link(path: &Path, name: &str) -> Result<Value> {
    let uri = Url::from_file_path(path).map_err(|()| not_found(path))?;
    Ok(json!({ "type": "resource_link", "uri": uri.as_str(), "name": name }))
}

fn not_found(path: &Path) -> CoreError {
    let path = path.display().to_string();
    CoreError::new(ErrorCode::PathNotFound, format!("No such file: {path}"))
        .with(|data| data.path = Some(path))
}

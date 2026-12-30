//! What the person sends: as the agent takes it (section 6.6), and as the timeline shows it, also
//! when it comes back in a history (section 7.10).

use super::{edits::relative, string, Step};
use crate::core::{
    error::{CoreError, Result},
    model::{ErrorCode, Item, ItemBody, ItemStatus, Ms, ShownBlock, UserBody},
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
    let mut hash = format!("{:x}", Sha256::digest(text_of(content)));
    hash.truncate(16);
    hash
}

fn text_of(content: &[ShownBlock]) -> String {
    let texts = content.iter().filter_map(|block| match block {
        ShownBlock::Text { text, .. } => Some(text.as_str()),
        _ => None,
    });
    texts.collect::<Vec<_>>().join("\n")
}

/// The item of a message. Its id is `<turn>:user` when the message started the turn, and
/// `<turn>:steer:<n>` when it was the n-th that joined it.
pub fn message_item(id: String, turn_id: &str, user: UserBody, at: Option<Ms>) -> Item {
    Item {
        id,
        seq: 0,
        turn_id: Some(turn_id.to_string()),
        status: ItemStatus::Done,
        created_at: at,
        title: "You".to_string(),
        text: text_of(&user.content),
        text_bytes: 0,
        truncated: false,
        parent_item_id: None,
        rev: 0,
        body: ItemBody::User { user },
    }
}

impl Step<'_> {
    /// What the chunks of a message in a history show: what `prompt_blocks` was given for it.
    pub(super) fn message(&mut self, chunks: &[&Value]) -> Vec<ShownBlock> {
        let cwd = self.ctx.cwd;
        let mut blocks = Vec::new();
        for block in chunks.iter().filter_map(|chunk| chunk.get("content")) {
            let file = match string(block, "type") {
                Some("image") => {
                    blocks.extend(self.image(block).map(|image| ShownBlock::Image {
                        path: image.path.display().to_string(),
                        name: file_name(&image.path),
                        mime: string(block, "mimeType").unwrap_or_default().to_string(),
                        bytes: image.bytes.len() as u64,
                        width: None,
                        height: None,
                    }));
                    continue;
                }
                Some("resource_link") => string(block, "name").zip(string(block, "uri")),
                _ => string(block, "text").and_then(attached),
            };
            let file = file.and_then(|(name, uri)| shown_file(name, uri, cwd));
            let text = || {
                let text = self.shown(block);
                (!text.is_empty()).then_some(ShownBlock::Text {
                    text,
                    truncated: None,
                })
            };
            blocks.extend(file.or_else(text));
        }
        blocks
    }
}

/// Some agents keep an attached file as the text `[@name](file:///path)`. Its content stands behind
/// that if a client sent it as well. Returns the name and the address.
fn attached(text: &str) -> Option<(&str, &str)> {
    let link = match text.split_once("\n<context ref=") {
        Some((link, content)) if content.ends_with("</context>") => link,
        _ => text,
    };
    let link = link.strip_prefix("[@")?.strip_suffix(')')?;
    let name = &link[..link.rfind("](file://")?];
    let uri = &link[name.len() + 2..];
    (!uri.contains(char::is_whitespace)).then_some((name, uri))
}

fn shown_file(name: &str, uri: &str, cwd: &Path) -> Option<ShownBlock> {
    let url = Url::parse(uri).ok().filter(|url| url.scheme() == "file")?;
    // On Windows a path without a drive is none. It is shown as it came.
    let path = url.to_file_path().map_or_else(
        |()| url.path().to_string(),
        |path| path.display().to_string(),
    );
    Some(ShownBlock::File {
        path: relative(cwd, &path),
        name: name.to_string(),
    })
}

fn file_name(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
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

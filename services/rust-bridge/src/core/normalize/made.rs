//! What a call made for the person to look at: pictures, pages and files. Each agent has its own way
//! to hand them over, and the text of the output does not show them.

use super::{edits::with_slashes, list, string, Step};
use crate::core::model::{ChangeKind, ItemBody, ItemStatus, Made, MadeKind};
use reqwest::Url;
use serde_json::Value;
use std::path::PathBuf;

impl Step<'_> {
    /// Adds what an update shows. What a call has made stays, also when a later update leaves it out.
    pub(super) fn merge_made(&mut self, id: &str, update: &Value) {
        let mut found = Vec::new();
        for block in list(update, "content") {
            found.extend(self.made_by_block(block.get("content").unwrap_or(&Value::Null)));
        }
        found.extend(self.published(update));

        let Some(mut item) = self.timeline.item(id).cloned() else {
            return;
        };
        let ItemBody::Tool { tool } = &mut item.body else {
            return;
        };
        if item.status == ItemStatus::Done {
            let files = self.timeline.patches(id).iter().map(|file| &file.change);
            // A changed file is a step of the work. A new one can be its result.
            let new = files.filter(|file| file.change == ChangeKind::Add);
            found.extend(new.filter_map(|file| {
                let path = with_slashes(&self.ctx.cwd.join(&file.path));
                Some(made(kind_of(&path)?, &path, Some(path.clone()), None))
            }));
        }
        let before = tool.made.clone();
        for new in found {
            let same = |held: &&mut Made| {
                let shares = |a: &Option<String>, b: &Option<String>| a.is_some() && a == b;
                shares(&held.path, &new.path) || shares(&held.url, &new.url)
            };
            match tool.made.iter_mut().find(same) {
                Some(held) => {
                    held.url = new.url.or(held.url.take());
                    held.path = new.path.or(held.path.take());
                }
                None => tool.made.push(new),
            }
        }
        if tool.made != before {
            self.put(item);
        }
    }

    fn made_by_block(&mut self, block: &Value) -> Option<Made> {
        match string(block, "type")? {
            "image" => {
                let name = string(block, "uri").unwrap_or("Image").to_string();
                let path = with_slashes(&self.image(block)?.path);
                Some(made(MadeKind::Image, &name, Some(path), None))
            }
            "resource_link" => {
                let uri = string(block, "uri")?;
                let name = string(block, "name").unwrap_or(uri);
                if uri.starts_with("https://") {
                    let is_page = string(block, "mimeType").is_some_and(is_html);
                    let kind = if is_page {
                        MadeKind::Page
                    } else {
                        MadeKind::File
                    };
                    return Some(made(kind, name, None, Some(uri.to_string())));
                }
                let path = file_of(uri)?;
                let path = path.is_absolute().then(|| with_slashes(&path))?;
                let kind = kind_of(&path).unwrap_or(MadeKind::File);
                Some(made(kind, name, Some(path), None))
            }
            // The page itself, as tools of MCP servers send it.
            "resource" => {
                let page = block.get("resource")?;
                let text = string(page, "text")?;
                string(page, "mimeType").filter(|mime| is_html(mime))?;
                let name = string(page, "uri").unwrap_or("Page").to_string();
                let path = with_slashes(&self.keep(text.into(), "html").path);
                Some(made(MadeKind::Page, &name, Some(path), None))
            }
            _ => None,
        }
    }

    /// The page of the agent's own tool for pages. The call names the file, the result the address.
    fn published(&self, update: &Value) -> Vec<Made> {
        let Some(tool) = &self.ctx.profile.page_tool else {
            return Vec::new();
        };
        let word = |path| update.pointer(path).and_then(Value::as_str);
        if word(tool.name_path) != Some(tool.name) {
            return Vec::new();
        }
        let blocks = list(update, "content").iter();
        let mut texts = blocks.filter_map(|block| block.pointer("/content/text")?.as_str());
        let url = texts.find_map(|text| {
            let rest = &text[text.find(tool.address)?..];
            let end = rest.find(|c: char| c.is_whitespace() || "\"'`<>()[]{}\\,".contains(c));
            Some(rest[..end.unwrap_or(rest.len())].trim_end_matches('.'))
        });
        let id = string(update, "toolCallId").unwrap_or_default();
        let held = self.tool(self.id_of_call(id));
        // The result does not repeat the call.
        let input = held.and_then(|held| serde_json::from_str::<Value>(held.input.as_ref()?).ok());
        let call = serde_json::json!({ "rawInput": input });
        let file = word(tool.file_path).or_else(|| call.pointer(tool.file_path)?.as_str());
        let path = file.map(|file| with_slashes(&self.ctx.cwd.join(file)));
        let name = path.as_deref().or(url).unwrap_or_default().to_string();
        let is_known = path.is_some() || url.is_some();
        let page = is_known.then(|| made(MadeKind::Page, &name, path, url.map(str::to_string)));
        page.into_iter().collect()
    }
}

/// The path in a `file:` address, where a blank is `%20`, or a path as it is.
fn file_of(uri: &str) -> Option<PathBuf> {
    if uri.starts_with("file:") {
        return Url::parse(uri).ok()?.to_file_path().ok();
    }
    Some(PathBuf::from(uri))
}

/// `name` can be a path or an address: its last part is the name.
fn made(kind: MadeKind, name: &str, path: Option<String>, url: Option<String>) -> Made {
    let short = name.trim_end_matches('/').rsplit(['/', '\\']).next();
    let name = short.filter(|short| !short.is_empty()).unwrap_or(name);
    Made {
        kind,
        name: name.to_string(),
        path,
        url,
    }
}

fn is_html(mime: &str) -> bool {
    mime.starts_with("text/html")
}

/// What a file is by its name. `None` for the files that a program is made of.
fn kind_of(path: &str) -> Option<MadeKind> {
    let (_, extension) = path.rsplit_once('.')?;
    match extension.to_ascii_lowercase().as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "svg" | "heic" => Some(MadeKind::Image),
        "html" | "htm" => Some(MadeKind::Page),
        "pdf" | "csv" | "xlsx" | "docx" | "pptx" | "mp4" | "mov" | "mp3" | "wav" => {
            Some(MadeKind::File)
        }
        _ => None,
    }
}

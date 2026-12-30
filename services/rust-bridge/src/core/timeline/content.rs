//! What a timeline holds of an item, and what the item shows of it.

use super::{
    limits::{self, LIST_BYTES},
    tool, INLINE_TEXT_BYTES, INPUT_BYTES, KEEP_BYTES, OUTPUT_TAIL_BYTES,
};
use crate::core::{
    hub::{OUTPUT_HEAD_BYTES, PATCH_BYTES},
    model::{FileChange, Item, ItemBody, ToolKind, ToolOutput},
};
use crate::cut;
use std::mem;

/// The patch of one file of an edit.
#[derive(Debug, Clone, PartialEq)]
pub struct FilePatch {
    pub change: FileChange,
    /// Empty when the agent named the file and sent no diff.
    pub patch: String,
    /// False when the positions in the hunks are not those in the file.
    pub line_numbers: bool,
}

/// The content of an item that the item does not show.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Rest {
    /// The whole text, when the item shows only its start.
    pub text: Option<String>,
    /// The whole input, when the item shows only its start.
    pub input: Option<String>,
    pub output: Output,
    pub patches: Vec<FilePatch>,
}

/// What a command printed.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Output {
    /// Length of all of it.
    pub bytes: u64,
    /// Its end, at least `KEEP_BYTES` when there is more.
    pub end: String,
    /// Its start, once it is no longer in `end`.
    start: String,
}

impl Rest {
    /// Cuts what `item` shows and keeps the whole of it. `held` is the same item as it was until
    /// now. Returns whether its text or its input is another one.
    pub fn take_over(&mut self, item: &mut Item, held: Option<&Item>) -> bool {
        let shown = held.map(|held| &held.text);
        let mut new = keep(&mut item.text, shown, &mut self.text, INLINE_TEXT_BYTES);
        item.text_bytes = self.text.as_ref().unwrap_or(&item.text).len() as u64;
        item.truncated = self.text.is_some();
        if let ItemBody::Tool { tool: call } = &mut item.body {
            match &mut call.input {
                Some(input) => {
                    let shown = held.and_then(tool).and_then(|tool| tool.input.as_ref());
                    new |= keep(input, shown, &mut self.input, INPUT_BYTES);
                }
                None => self.input = None,
            }
            call.output = self.output.shown(call.kind);
            call.files = self.files();
        }
        limits::item(item);
        new
    }

    pub fn bytes(&self) -> usize {
        let texts = [&self.text, &self.input].into_iter().flatten();
        let patches = self.patches.iter().map(|file| file.patch.len());
        let output = self.output.start.len() + self.output.end.capacity();
        output + texts.map(String::len).chain(patches).sum::<usize>()
    }

    pub fn files(&self) -> Option<Vec<FileChange>> {
        let changes = self.patches.iter().map(|file| file.change.clone());
        let mut files = changes.collect();
        limits::fit(&mut files, LIST_BYTES);
        (!files.is_empty()).then_some(files)
    }

    /// See `ItemContent::patch`.
    pub fn joined_patch(&self) -> Option<String> {
        let mut joined = String::new();
        for file in &self.patches {
            joined.push_str(&file.patch);
            if !joined.is_empty() && !joined.ends_with('\n') {
                joined.push('\n');
            }
            if joined.len() > PATCH_BYTES {
                let lines = cut::raw_start(&joined, PATCH_BYTES).rfind('\n');
                joined.truncate(lines.map_or(0, |at| at + 1));
                break;
            }
        }
        (!joined.is_empty()).then_some(joined)
    }
}

impl Output {
    pub fn push(&mut self, more: &str) {
        self.bytes += more.len() as u64;
        self.end.push_str(more);
        // Some more than has to be kept, so that a long output is not moved with every piece.
        if self.end.len() > KEEP_BYTES + KEEP_BYTES / 4 {
            if self.start.is_empty() {
                self.start = cut::start(&self.end, OUTPUT_HEAD_BYTES).to_string();
            }
            let gone = self.end.len() - cut::raw_end(&self.end, KEEP_BYTES).len();
            self.end.drain(..gone);
            self.end.shrink_to(2 * KEEP_BYTES);
        }
    }

    /// Bytes at the start that are no longer kept.
    pub fn dropped(&self) -> u64 {
        self.bytes - self.end.len() as u64
    }

    /// What comes after everything that was printed until now, when `output` starts with it.
    pub fn continued_by<'a>(&self, output: &'a str) -> Option<&'a str> {
        let kept = output.get(self.dropped() as usize..self.bytes as usize)?;
        (kept == self.end && output.starts_with(&self.start))
            .then(|| &output[self.bytes as usize..])
    }

    /// What a tool call shows. A command always has an output, another tool when there is one.
    pub fn shown(&self, kind: ToolKind) -> Option<ToolOutput> {
        if self.bytes == 0 && kind != ToolKind::Execute {
            return None;
        }
        let tail = cut::end(&self.end, OUTPUT_TAIL_BYTES);
        Some(ToolOutput {
            bytes: self.bytes,
            tail: tail.to_string(),
            truncated: (tail.len() as u64) < self.bytes,
        })
    }

    /// See `ItemContent::output_head`.
    pub fn hidden_start(&self) -> Option<String> {
        let start = match self.dropped() {
            0 => cut::start(&self.end, OUTPUT_HEAD_BYTES),
            _ => &self.start,
        };
        let shown = cut::end(&self.end, OUTPUT_TAIL_BYTES).len() as u64;
        (shown < self.bytes).then(|| start.to_string())
    }
}

/// Leaves in `text` what an item shows of it, and puts the whole into `rest` when that is more.
/// `shown` is what the item showed until now: given again, it stands for the whole. Returns whether
/// it is another text.
fn keep(text: &mut String, shown: Option<&String>, rest: &mut Option<String>, max: usize) -> bool {
    text.truncate(cut::raw_start(text, KEEP_BYTES).len());
    if let Some(shown) = shown {
        if text == shown || rest.as_ref() == Some(text) {
            text.clone_from(shown);
            return false;
        }
    }
    *rest = None;
    show_start(text, rest, max);
    true
}

pub fn show_start(text: &mut String, rest: &mut Option<String>, max: usize) {
    let start = cut::start(text, max);
    if start.len() < text.len() {
        let start = start.to_string();
        *rest = Some(mem::replace(text, start));
    }
}

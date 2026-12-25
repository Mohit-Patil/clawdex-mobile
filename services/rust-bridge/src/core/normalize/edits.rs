//! Edits: one patch per file from what the agents send (section 7.5).

use super::{list, string, Step};
use crate::core::{
    model::{ChangeKind, FileChange, ItemBody, ItemStatus, ToolKind},
    timeline::FilePatch,
};
use serde_json::Value;
use similar::{ChangeTag, TextDiff};
use std::{path::Path, time::Duration};

/// Two large texts that have little in common could take minutes to compare. What is not compared
/// after this time counts as replaced. An ordinary edit takes less than a millisecond.
const COMPARE_TIME: Duration = Duration::from_secs(1);

impl Step<'_> {
    /// Takes over what an update says about files. A file keeps its patch until another one comes:
    /// some agents show the diff only when they ask for permission.
    pub(super) fn merge_edits(&mut self, id: &str, update: &Value) {
        let Some(item) = self.timeline.item(id) else {
            return;
        };
        let ItemBody::Tool { tool } = &item.body else {
            return;
        };
        let cwd = self.ctx.cwd;
        let of_agent = list(
            update
                .pointer("/rawOutput/metadata")
                .unwrap_or(&Value::Null),
            "files",
        );
        let blocks = by_path(update, cwd);
        let is_edit = tool.kind == ToolKind::Edit;
        let written = update
            .get("rawInput")
            .filter(|_| is_edit)
            .and_then(|input| {
                let path = ["path", "filePath", "file_path"].iter();
                let path = path.clone().find_map(|field| string(input, field))?;
                Some((relative(cwd, path), string(input, "content")?))
            });
        let is_done = is_edit && item.status == ItemStatus::Done;
        if of_agent.is_empty() && blocks.is_empty() && written.is_none() && !is_done {
            // As long as there is no diff at all, one may still come.
            return;
        }

        let mut files = Files(self.timeline.patches(id).to_vec());
        files.0.retain(|file| file.change.no_diff.is_none());
        for (path, blocks) in &blocks {
            files.put(from_blocks(path, change_of(blocks), blocks));
        }
        for file in of_agent {
            if let Some(file) = from_agent(file, cwd) {
                files.put(file);
            }
        }
        if let Some((path, text)) = written.filter(|(path, _)| !files.names(path)) {
            // What the file held before is not known.
            let block = Block {
                old: None,
                new: text,
                kind: None,
            };
            files.put(from_blocks(&path, ChangeKind::Modify, &[block]));
        }
        if is_edit {
            for location in &tool.locations {
                let path = relative(cwd, &location.path);
                if !files.names(&path) {
                    files.put(file(path, ChangeKind::Modify, String::new(), false));
                }
            }
        }
        self.timeline.set_patches(id, files.0);
    }
}

/// The files of an edit, in the order in which the agent named them.
struct Files(Vec<FilePatch>);

impl Files {
    fn put(&mut self, file: FilePatch) {
        match self
            .0
            .iter_mut()
            .find(|held| held.change.path == file.change.path)
        {
            Some(held) => *held = file,
            None => self.0.push(file),
        }
    }

    /// Also by the name that the file had before.
    fn names(&self, path: &str) -> bool {
        let mut changes = self.0.iter().map(|file| &file.change);
        changes.any(|change| change.path == path || change.old_path.as_deref() == Some(path))
    }
}

/// `{"type":"diff"}` in the content of a call. An agent may send one for each hunk of a file.
struct Block<'a> {
    old: Option<&'a str>,
    new: &'a str,
    kind: Option<&'a str>,
}

fn by_path<'a>(update: &'a Value, cwd: &Path) -> Vec<(String, Vec<Block<'a>>)> {
    let mut files: Vec<(String, Vec<Block>)> = Vec::new();
    for diff in list(update, "content") {
        let is_diff = string(diff, "type") == Some("diff");
        let Some(path) = string(diff, "path").filter(|_| is_diff) else {
            continue;
        };
        let path = relative(cwd, path);
        let block = Block {
            old: diff.get("oldText").and_then(Value::as_str),
            new: string(diff, "newText").unwrap_or_default(),
            kind: diff.pointer("/_meta/kind").and_then(Value::as_str),
        };
        match files.iter_mut().find(|(held, _)| *held == path) {
            Some((_, blocks)) => blocks.push(block),
            None => files.push((path, vec![block])),
        }
    }
    files
}

fn change_of(blocks: &[Block]) -> ChangeKind {
    let is_new = |block: &Block| block.old.is_none() || block.kind == Some("add");
    if blocks.iter().any(|block| block.kind == Some("delete")) {
        ChangeKind::Delete
    } else if blocks.iter().all(is_new) {
        ChangeKind::Add
    } else {
        ChangeKind::Modify
    }
}

fn from_blocks(path: &str, change: ChangeKind, blocks: &[Block]) -> FilePatch {
    let (old_name, new_name) = (
        format!("a/{}", unrooted(path)),
        format!("b/{}", unrooted(path)),
    );
    let (old_name, new_name) = match change {
        ChangeKind::Add => ("/dev/null", new_name.as_str()),
        ChangeKind::Delete => (old_name.as_str(), "/dev/null"),
        _ => (old_name.as_str(), new_name.as_str()),
    };
    let mut patch = format!("--- {old_name}\n+++ {new_name}\n");
    for block in blocks {
        push_hunks(&mut patch, block.old.unwrap_or_default(), block.new);
    }
    file(path.to_string(), change, patch, false)
}

/// The texts may be a piece out of the middle of a file, so every hunk starts at line 1.
fn push_hunks(patch: &mut String, old: &str, new: &str) {
    let diff = TextDiff::configure()
        .timeout(COMPARE_TIME)
        .diff_lines(old, new);
    for group in diff.grouped_ops(3) {
        let (mut lines, mut old_lines, mut new_lines) = (String::new(), 0, 0);
        for change in group.iter().flat_map(|op| diff.iter_changes(op)) {
            let sign = match change.tag() {
                ChangeTag::Equal => ' ',
                ChangeTag::Delete => '-',
                ChangeTag::Insert => '+',
            };
            old_lines += u64::from(sign != '+');
            new_lines += u64::from(sign != '-');
            let line = change.value();
            lines.push(sign);
            lines.push_str(line.strip_suffix('\n').unwrap_or(line));
            lines.push('\n');
        }
        let (old_start, new_start) = (old_lines.min(1), new_lines.min(1));
        let head = format!("@@ -{old_start},{old_lines} +{new_start},{new_lines} @@\n");
        patch.push_str(&head);
        patch.push_str(&lines);
    }
}

/// `{file, patch, status}`: the patch that the agent made itself, with positions that are right.
fn from_agent(file: &Value, cwd: &Path) -> Option<FilePatch> {
    let patch = string(file, "patch")?;
    let path = relative(cwd, string(file, "file")?);
    let old_path = patch
        .lines()
        .find_map(|line| line.strip_prefix("--- "))
        .map(|name| relative(cwd, name.split('\t').next().unwrap_or(name)))
        .filter(|name| *name != path && name != "/dev/null");
    let change = match (&old_path, string(file, "status")) {
        (Some(_), _) => ChangeKind::Rename,
        (None, Some("added")) => ChangeKind::Add,
        (None, Some("deleted")) => ChangeKind::Delete,
        _ => ChangeKind::Modify,
    };
    let mut file = self::file(path, change, patch.to_string(), true);
    file.change.old_path = old_path;
    Some(file)
}

/// Without a patch it is a file that the agent only names.
fn file(path: String, change: ChangeKind, patch: String, line_numbers: bool) -> FilePatch {
    let (added, removed) = count(&patch);
    let change = FileChange {
        path,
        old_path: None,
        change,
        added,
        removed,
        too_large: None,
        no_diff: patch.is_empty().then_some(true),
    };
    FilePatch {
        change,
        patch,
        line_numbers,
    }
}

/// The lines that a patch adds and removes. What stands above the first hunk are names.
fn count(patch: &str) -> (u64, u64) {
    let hunks = patch.lines().skip_while(|line| !line.starts_with("@@"));
    hunks.fold((0, 0), |(added, removed), line| {
        let added = added + u64::from(line.starts_with('+'));
        (added, removed + u64::from(line.starts_with('-')))
    })
}

/// A path as the person knows it: from the session's folder on when it lies in it, and then with `/`
/// on every system.
pub(super) fn relative(cwd: &Path, path: &str) -> String {
    let inside = Path::new(path).strip_prefix(cwd);
    match inside {
        Ok(inside) => with_slashes(inside),
        Err(_) => path.to_string(),
    }
}

/// Windows takes both `\` and `/`.
pub(super) fn with_slashes(path: &Path) -> String {
    let path = path.display().to_string();
    match cfg!(windows) {
        true => path.replace('\\', "/"),
        false => path,
    }
}

/// In a patch every name stands behind `a/` or `b/`.
fn unrooted(path: &str) -> &str {
    path.trim_start_matches('/')
}

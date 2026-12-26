//! Items of the timeline, the content of messages and `item.read` (docs/bridge-protocol.md,
//! sections 6.5, 6.8 and 8.6).

use super::{Ms, Request, Rev, SessionId};
use serde::{Deserialize, Deserializer, Serialize};

words! { "camelCase";
    /// `Pending`: not started, or waiting for a person. The bridge decides what `Failed` is: a
    /// non-zero exit code is, whatever the agent said.
    ItemStatus { Pending, Running, Done, Failed, Declined, Interrupted }

    /// How a message reached its turn: it started it, waited in the queue, or joined it.
    UserIntent { Turn, Queued, Steer }

    /// `Client`: sent through this bridge.
    UserOrigin { Client, Elsewhere }

    /// `Agent` stands for a sub-agent.
    ToolKind { Execute, Read, Edit, Search, Fetch, Think, Agent, Mcp, Other }

    /// What happened to a file.
    ChangeKind { Add, Modify, Delete, Rename }

    /// The verdict of the agent's own reviewer.
    ReviewStatus { Approved, Denied, Pending }

    /// How serious a notice is.
    NoticeLevel { Info, Warning, Error }
}

words! { "snake_case";
    /// Where a step of a plan stands.
    PlanEntryStatus { Pending, InProgress, Completed }
}

/// One row of the timeline. `title` and `text` are enough to draw a kind that is not known.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    /// Unique within the session.
    pub id: String,
    /// Its place in the timeline: a new item has a higher one than all others, and it never
    /// changes. 0 while the item is in no timeline.
    pub seq: u64,
    pub turn_id: Option<String>,
    pub status: ItemStatus,
    /// `null` for history whose time is not known.
    pub created_at: Option<Ms>,
    /// One line, never empty.
    pub title: String,
    /// At most `Limits.inline_text_bytes`. Empty for tools.
    pub text: String,
    /// Length of the whole text.
    pub text_bytes: u64,
    /// True when `text` is not the whole text; `item.read` has the rest.
    pub truncated: bool,
    /// The `Agent` tool item of the sub-agent that made this item.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent_item_id: Option<String>,
    /// Value of the session's counter at the item's last change.
    pub rev: Rev,
    #[serde(flatten)]
    pub body: ItemBody,
}

/// `kind` and its payload, which stands in the field named like the kind.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ItemBody {
    User {
        user: UserBody,
    },
    Assistant,
    Thought,
    Tool {
        tool: ToolBody,
    },
    Plan {
        plan: PlanBody,
    },
    /// The item has the id of the request.
    Request {
        request: Request,
    },
    Notice {
        notice: NoticeBody,
    },
    #[serde(other, skip_serializing)]
    Unlisted,
}

/// A message of the person. `Item.text` holds its text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UserBody {
    /// The client's id of the message.
    pub message_id: Option<String>,
    pub intent: UserIntent,
    pub origin: UserOrigin,
    pub content: Vec<ShownBlock>,
}

/// A call of a tool. A field that does not apply to the tool is left out.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolBody {
    pub kind: ToolKind,
    /// The agent's own name of the tool.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The command line, without a shell wrapper.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    /// `None`: not a command, the field is left out. `Some(None)`: a command that has no exit code
    /// (yet), written as `null`.
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub exit_code: Option<Option<i64>>,
    /// True for a command that outlives its turn.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background: Option<bool>,
    pub started_at: Option<Ms>,
    pub ended_at: Option<Ms>,
    pub locations: Vec<Location>,
    /// The arguments as JSON text, at most 8 KiB.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub input: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output: Option<ToolOutput>,
    /// For edits, one entry per file.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub files: Option<Vec<FileChange>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mcp: Option<McpTool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub review: Option<Review>,
    /// What the call made for the person to look at.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub made: Vec<Made>,
}

/// A picture, a page or a file that an agent made. It has a `path`, a `url` or both: an agent can
/// write a page and publish it too.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Made {
    pub kind: MadeKind,
    pub name: String,
    /// Absolute. The bytes come from `GET /v2/files`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Always `https`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MadeKind {
    Image,
    /// HTML that can be used, not only looked at.
    Page,
    File,
}

/// Reads a field that is there, so that its `null` is not taken for a missing field.
fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
    field: D,
) -> Result<Option<T>, D::Error> {
    T::deserialize(field).map(Some)
}

/// A file that a call touches.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Location {
    /// Absolute.
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<u64>,
}

/// What a command printed so far. `item.read` has more of it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolOutput {
    /// Everything that was printed.
    pub bytes: u64,
    /// The end of it, at most `Limits.output_tail_bytes`.
    pub tail: String,
    /// True when `tail` is not everything.
    pub truncated: bool,
}

/// A changed file, in an edit item and in `Turn.files`. `item.read` has the patch.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileChange {
    /// Relative to the session's folder when the file is inside it.
    pub path: String,
    /// The name before a rename.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub old_path: Option<String>,
    pub change: ChangeKind,
    /// Lines.
    pub added: u64,
    pub removed: u64,
    /// The patch was above the limit and is cut.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub too_large: Option<bool>,
    /// The agent only named the file. There is no patch, and the lines were not counted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub no_diff: Option<bool>,
}

/// Where a tool of kind `Mcp` comes from.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct McpTool {
    pub server: String,
    pub tool: String,
}

/// What the agent's own reviewer said about the call.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Review {
    pub status: ReviewStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rationale: Option<String>,
}

/// A checklist (`entries`) or a plan proposed for review (`markdown`), never both.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanBody {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub entries: Option<Vec<PlanEntry>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub markdown: Option<String>,
}

/// One step of a checklist.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanEntry {
    pub text: String,
    pub status: PlanEntryStatus,
}

/// Something the bridge or the agent has to say. `Item.text` holds the sentence.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NoticeBody {
    pub level: NoticeLevel,
    /// A word such as `retrying`. The list is open, so this is no enum.
    pub code: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retry_at: Option<Ms>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attempt: Option<u64>,
}

/// A part of a message as a client sends it. The bridge refuses a type it does not know, so that
/// no part of a message is dropped silently.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ContentBlock {
    /// A slash command is a text that starts with `/`.
    Text { text: String },
    /// A mention of a file on the computer: absolute or relative to the session's folder.
    File {
        path: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        name: Option<String>,
    },
    /// An image that is already on the computer.
    Image { path: String },
    /// A file sent before with `POST /v2/uploads`.
    Upload { upload_id: String },
}

/// A part of a message as the bridge shows it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ShownBlock {
    Text {
        /// At most `Limits.block_text_bytes`.
        text: String,
        /// True when it was longer.
        #[serde(skip_serializing_if = "Option::is_none")]
        truncated: Option<bool>,
    },
    File {
        path: String,
        name: String,
    },
    /// `GET /v2/files` has the bytes.
    Image {
        path: String,
        name: String,
        mime: String,
        bytes: u64,
        /// In pixels, when the bridge can measure the image.
        #[serde(skip_serializing_if = "Option::is_none")]
        width: Option<u64>,
        #[serde(skip_serializing_if = "Option::is_none")]
        height: Option<u64>,
    },
    #[serde(other, skip_serializing)]
    Unlisted,
}

/// Params of `item.read`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemReadParams {
    pub session_id: SessionId,
    pub item_id: String,
    pub part: Part,
    /// For `Diff`: a `path` of the item's `tool.files`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// In bytes, 0 when missing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub offset: Option<u64>,
    /// In bytes. 196,608 when missing, and at most.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<u64>,
}

/// What `item.read` can return of an item. The bridge refuses a word it does not know.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Part {
    Text,
    Output,
    Diff,
    Input,
}

/// Result of `item.read`. Offsets count bytes from the start of the whole part.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PartChunk {
    pub part: Part,
    pub text: String,
    pub offset: u64,
    /// `null` at the end.
    pub next_offset: Option<u64>,
    /// Size of the whole part.
    pub bytes: u64,
    /// `Output` only: bytes at the start that the bridge no longer has.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dropped: Option<u64>,
    /// `Diff` only, as the next two.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// The patch was above `Limits.diff_bytes` and is cut.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub too_large: Option<bool>,
    /// False when the hunks hold no real positions; an app must not show line numbers then.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line_numbers: Option<bool>,
}

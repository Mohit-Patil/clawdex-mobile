//! Folders, files and uploads (docs/bridge-protocol.md, sections 8.7 and 12.1).

use super::Ms;
use serde::{Deserialize, Serialize};

words! { "camelCase";
    /// What a folder entry is.
    EntryKind { Directory, File }

    /// What the bridge takes an upload for.
    UploadKind { Image, Audio, File }
}

/// Params of `workspaces.list`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspacesParams {
    /// 50 when missing, at most 200.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<u64>,
}

/// Result of `workspaces.list`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Workspaces {
    pub root: String,
    pub allow_outside_root: bool,
    /// Newest first.
    pub workspaces: Vec<Workspace>,
}

/// A folder that has sessions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Workspace {
    pub path: String,
    /// How many.
    pub sessions: u64,
    pub updated_at: Ms,
}

/// Params of `fs.list`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FsListParams {
    /// The bridge's root when missing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// False when missing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub include_hidden: Option<bool>,
    /// True when missing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub directories_only: Option<bool>,
}

/// Result of `fs.list`: one folder.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FsListing {
    pub root: String,
    pub path: String,
    /// `null` where the client may go no higher.
    pub parent_path: Option<String>,
    /// Folders first, at most 1,000.
    pub entries: Vec<FsEntry>,
    pub truncated: bool,
}

/// A file or folder of a listing.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FsEntry {
    pub name: String,
    pub path: String,
    pub kind: EntryKind,
    pub hidden: bool,
    pub is_git_repo: bool,
}

/// Params of `fs.search`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FsSearchParams {
    pub cwd: String,
    /// An empty one returns the first entries.
    pub query: String,
    /// 50 when missing, at most 200.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<u64>,
}

/// Result of `fs.search`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FsMatches {
    pub cwd: String,
    pub entries: Vec<FsMatch>,
    /// The bridge did not look at every file.
    pub truncated: bool,
}

/// A file or folder that matches the search.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FsMatch {
    /// Relative to `cwd`.
    pub path: String,
    pub name: String,
    pub kind: EntryKind,
}

/// The body that `POST /v2/uploads` answers.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Upload {
    pub upload_id: String,
    /// Where the file is on the computer.
    pub path: String,
    pub name: String,
    pub mime: String,
    pub bytes: u64,
    pub kind: UploadKind,
    /// In pixels, for an image the bridge can measure.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<u64>,
    /// The bridge had a file of this upload id already.
    pub duplicate: bool,
}

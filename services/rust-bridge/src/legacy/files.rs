//! The files of the shipped apps: `bridge/attachments/upload` and `bridge/fs/list`.

use super::protocol::*;
use crate::{
    core::model::{EntryKind, FsListParams},
    error::BridgeError,
    paths::PathRules,
    services::{fs::read_folder, uploads::Uploads},
};

pub(crate) async fn save_uploaded_attachment(
    request: AttachmentUploadRequest,
    uploads: &Uploads,
) -> Result<AttachmentUploadResponse, BridgeError> {
    let name = request.file_name.as_deref();
    let mime = request.mime_type.as_deref().map(str::trim);
    let mime = mime.filter(|mime| !mime.is_empty());
    let kind = normalize_attachment_kind(request.kind.as_deref(), mime);
    let upload = uploads.store_base64(&request.data_base64, name, mime);
    let upload = upload.await?;
    Ok(AttachmentUploadResponse {
        path: upload.path,
        file_name: upload.name,
        mime_type: mime.map(str::to_string),
        size_bytes: upload.bytes as usize,
        kind: kind.to_string(),
    })
}

pub(crate) fn normalize_attachment_kind(
    kind: Option<&str>,
    mime_type: Option<&str>,
) -> &'static str {
    let normalized = kind
        .map(str::trim)
        .map(str::to_lowercase)
        .unwrap_or_default();
    if normalized == "image" {
        return "image";
    }
    if normalized == "file" {
        return "file";
    }

    if let Some(mime) = mime_type {
        if mime.trim().to_ascii_lowercase().starts_with("image/") {
            return "image";
        }
    }

    "file"
}

/// `bridge/fs/list`. The app shows whatever is in the folder, so nothing is cut off.
pub(crate) async fn list_filesystem_entries(
    paths: &PathRules,
    request: FileSystemListRequest,
) -> Result<FileSystemListResponse, BridgeError> {
    let find_repos = request.include_git_repo.unwrap_or(false);
    let params = FsListParams {
        path: request.path.map(|path| path.trim().to_string()),
        include_hidden: request.include_hidden,
        directories_only: request.directories_only,
    };
    let folder = read_folder(paths, params, usize::MAX, find_repos).await?;
    let entries = folder.entries.into_iter().map(|entry| {
        let is_directory = entry.kind == EntryKind::Directory;
        FileSystemEntry {
            name: entry.name,
            path: entry.path,
            kind: if is_directory { "directory" } else { "file" }.to_string(),
            hidden: entry.hidden,
            selectable: is_directory,
            is_git_repo: entry.is_git_repo,
        }
    });
    Ok(FileSystemListResponse {
        bridge_root: folder.root,
        path: folder.path,
        parent_path: folder.parent_path,
        entries: entries.collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{services::testing::Folder, state_dir::StateDir};
    use serde_json::{json, Value};
    use std::fs;

    #[tokio::test]
    async fn a_shipped_app_can_attach_files() {
        let folder = Folder::new();
        let state = StateDir::at(folder.at("state")).unwrap();
        let uploads = Uploads::new(&folder.at(""), state);
        let attach = |request: Value| {
            let request = serde_json::from_value(request).unwrap();
            save_uploaded_attachment(request, &uploads)
        };

        let request = json!({
            "dataBase64": "aGVsbG8=",
            "fileName": "../my notes",
            "mimeType": " text/plain ",
            "threadId": "codex:1",
            "kind": "file",
        });
        let answer = attach(request).await.unwrap();
        assert_eq!(fs::read(&answer.path).unwrap(), b"hello");
        let expected = json!({
            "path": answer.path,
            "fileName": "my_notes.txt",
            "mimeType": "text/plain",
            "sizeBytes": 5,
            "kind": "file",
        });
        assert_eq!(json!(answer), expected);

        // Older apps send only this.
        let answer = attach(json!({"dataBase64": "data:image/png;base64,aGVsbG8="})).await;
        let answer = answer.unwrap();
        assert_eq!((answer.mime_type, answer.kind.as_str()), (None, "file"));

        let error = attach(json!({"dataBase64": " "})).await.unwrap_err();
        assert_eq!(error.code, -32602);
        assert_eq!(error.message, "dataBase64 must not be empty.");
    }

    #[test]
    fn attachment_kind_normalization_uses_kind_then_mime_fallback() {
        assert_eq!(normalize_attachment_kind(Some("image"), None), "image");
        assert_eq!(normalize_attachment_kind(Some(" FILE "), None), "file");
        assert_eq!(
            normalize_attachment_kind(Some("unknown"), Some("image/png")),
            "image"
        );
        assert_eq!(
            normalize_attachment_kind(None, Some("application/pdf")),
            "file"
        );
    }

    #[tokio::test]
    async fn a_shipped_app_can_browse_folders() {
        let root = Folder::new();
        root.write("app/.git/HEAD", "x");
        root.write(".cache/a", "x");
        root.write("notes.txt", "x");
        let rules = root.rules(true);
        let list = |request: Value| {
            let request = serde_json::from_value(request).unwrap();
            list_filesystem_entries(&rules, request)
        };
        let entry = |name: &str, hidden: bool, is_git_repo: bool| {
            let is_directory = name != "notes.txt";
            json!({
                "name": name,
                "path": root.at(name),
                "kind": if is_directory { "directory" } else { "file" },
                "hidden": hidden,
                "selectable": is_directory,
                "isGitRepo": is_git_repo,
            })
        };
        let folder = |entries: Value| {
            json!({
                "bridgeRoot": root.at(""),
                "path": root.at(""),
                "parentPath": root.at("").parent(),
                "entries": entries,
            })
        };
        let answer = list(json!({ "path": " " })).await.unwrap();
        assert_eq!(json!(answer), folder(json!([entry("app", false, false)])));

        let everything = json!({
            "path": " app/.. ",
            "includeHidden": true,
            "directoriesOnly": false,
            "includeGitRepo": true,
        });
        let answer = list(everything).await.unwrap();
        let entries = json!([
            entry(".cache", true, false),
            entry("app", false, true),
            entry("notes.txt", false, false),
        ]);
        assert_eq!(json!(answer), folder(entries));

        let error = list(json!({ "path": "gone" })).await.unwrap_err();
        assert_eq!(error.message, "The folder gone does not exist.");
    }

    #[tokio::test]
    async fn a_shipped_app_gets_the_whole_folder() {
        let root = Folder::new();
        let long = "x".repeat(100);
        for number in 0..1_100 {
            fs::create_dir(root.at(&format!("{number}{long}"))).unwrap();
        }
        let rules = root.rules(true);
        let answer = list_filesystem_entries(&rules, FileSystemListRequest::default());
        let answer = answer.await.unwrap();
        assert_eq!(answer.entries.len(), 1_100);
        // More than a frame of the new protocol holds.
        assert!(serde_json::to_vec(&answer).unwrap().len() > 262_144);
    }
}

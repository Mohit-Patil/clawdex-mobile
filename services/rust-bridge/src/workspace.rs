use crate::{
    core::model::{EntryKind, FsListParams},
    services::fs::read_folder,
    *,
};

pub(crate) async fn list_workspace_roots(
    state: &Arc<AppState>,
    request: WorkspaceListRequest,
) -> Result<WorkspaceListResponse, BridgeError> {
    let limit = request.limit.unwrap_or(200).clamp(1, 1000);
    let result = state
        .backend
        .request_internal(
            "thread/list",
            Some(json!({
                "cursor": Value::Null,
                "limit": limit,
                "sortKey": "updated_at",
                "modelProviders": Value::Null,
                "sourceKinds": ["cli", "vscode", "exec", "appServer", "unknown"],
                "archived": false,
                "cwd": Value::Null,
            })),
        )
        .await
        .map_err(|error| BridgeError::server(&error))?;

    let entries = result
        .get("data")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    let mut workspaces_by_path: HashMap<String, (usize, u64)> = HashMap::new();

    for entry in entries {
        let Some(object) = entry.as_object() else {
            continue;
        };

        let Some(raw_cwd) = read_string(object.get("cwd")) else {
            continue;
        };

        let Some(canonical_path) =
            normalize_existing_directory(&state.config.workdir, raw_cwd.as_str()).await
        else {
            continue;
        };

        let workspace_path = path_to_string(&canonical_path);
        let updated_at = parse_internal_id(object.get("updatedAt")).unwrap_or(0);
        let workspace_entry = workspaces_by_path
            .entry(workspace_path)
            .or_insert((0, updated_at));
        workspace_entry.0 += 1;
        workspace_entry.1 = workspace_entry.1.max(updated_at);
    }

    let mut workspaces = workspaces_by_path
        .into_iter()
        .map(|(path, (chat_count, updated_at))| {
            (
                WorkspaceSummary {
                    path,
                    chat_count,
                    updated_at: (updated_at > 0).then_some(updated_at),
                },
                updated_at,
            )
        })
        .collect::<Vec<_>>();

    workspaces.sort_by(|(left, left_updated_at), (right, right_updated_at)| {
        right_updated_at
            .cmp(left_updated_at)
            .then_with(|| left.path.cmp(&right.path))
    });

    Ok(WorkspaceListResponse {
        bridge_root: path_to_string(&state.config.workdir),
        allow_outside_root_cwd: state.config.allow_outside_root_cwd,
        workspaces: workspaces
            .into_iter()
            .map(|(workspace, _)| workspace)
            .collect(),
    })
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

pub(crate) async fn normalize_existing_directory(base: &Path, raw_path: &str) -> Option<PathBuf> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        return None;
    }

    let candidate = PathBuf::from(trimmed);
    let resolved = if candidate.is_absolute() {
        candidate
    } else {
        base.join(candidate)
    };

    let canonical = fs::canonicalize(&resolved).await.ok()?;
    let metadata = fs::metadata(&canonical).await.ok()?;
    if !metadata.is_dir() {
        return None;
    }

    Some(normalize_path(&canonical))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::testing::Folder;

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
            std::fs::create_dir(root.at(&format!("{number}{long}"))).unwrap();
        }
        let rules = root.rules(true);
        let answer = list_filesystem_entries(&rules, FileSystemListRequest::default());
        let answer = answer.await.unwrap();
        assert_eq!(answer.entries.len(), 1_100);
        // More than a frame of the new protocol holds.
        assert!(serde_json::to_vec(&answer).unwrap().len() > 262_144);
    }
}

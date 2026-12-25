use crate::*;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TerminalExecRequest {
    pub(crate) command: String,
    pub(crate) cwd: Option<String>,
    pub(crate) timeout_ms: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TerminalExecResponse {
    pub(crate) command: String,
    pub(crate) cwd: String,
    pub(crate) code: Option<i32>,
    pub(crate) stdout: String,
    pub(crate) stderr: String,
    pub(crate) timed_out: bool,
    pub(crate) duration_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct BridgeUpdateStartRequest {
    pub(crate) version: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct GitStatusResponse {
    pub(crate) branch: String,
    pub(crate) clean: bool,
    pub(crate) raw: String,
    pub(crate) files: Vec<GitStatusEntry>,
    pub(crate) cwd: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct GitStatusEntry {
    pub(crate) path: String,
    pub(crate) original_path: Option<String>,
    pub(crate) index_status: String,
    pub(crate) worktree_status: String,
    pub(crate) staged: bool,
    pub(crate) unstaged: bool,
    pub(crate) untracked: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct GitDiffResponse {
    pub(crate) diff: String,
    pub(crate) cwd: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct GitHistoryCommit {
    pub(crate) hash: String,
    pub(crate) short_hash: String,
    pub(crate) subject: String,
    pub(crate) author_name: String,
    pub(crate) authored_at: String,
    pub(crate) ref_names: Vec<String>,
    pub(crate) is_head: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct GitHistoryResponse {
    pub(crate) commits: Vec<GitHistoryCommit>,
    pub(crate) cwd: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct GitBranchSummary {
    pub(crate) name: String,
    pub(crate) remote: bool,
    pub(crate) current: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct GitBranchesResponse {
    pub(crate) branches: Vec<GitBranchSummary>,
    pub(crate) current: Option<String>,
    pub(crate) cwd: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct GitCloneResponse {
    pub(crate) code: Option<i32>,
    pub(crate) stdout: String,
    pub(crate) stderr: String,
    pub(crate) cloned: bool,
    pub(crate) cwd: String,
    pub(crate) url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct GitStageResponse {
    pub(crate) code: Option<i32>,
    pub(crate) stdout: String,
    pub(crate) stderr: String,
    pub(crate) staged: bool,
    pub(crate) path: String,
    pub(crate) cwd: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct GitStageAllResponse {
    pub(crate) code: Option<i32>,
    pub(crate) stdout: String,
    pub(crate) stderr: String,
    pub(crate) staged: bool,
    pub(crate) cwd: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct GitUnstageResponse {
    pub(crate) code: Option<i32>,
    pub(crate) stdout: String,
    pub(crate) stderr: String,
    pub(crate) unstaged: bool,
    pub(crate) path: String,
    pub(crate) cwd: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct GitUnstageAllResponse {
    pub(crate) code: Option<i32>,
    pub(crate) stdout: String,
    pub(crate) stderr: String,
    pub(crate) unstaged: bool,
    pub(crate) cwd: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct GitCommitResponse {
    pub(crate) code: Option<i32>,
    pub(crate) stdout: String,
    pub(crate) stderr: String,
    pub(crate) committed: bool,
    pub(crate) cwd: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct GitSwitchResponse {
    pub(crate) code: Option<i32>,
    pub(crate) stdout: String,
    pub(crate) stderr: String,
    pub(crate) switched: bool,
    pub(crate) branch: String,
    pub(crate) cwd: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct GitPushResponse {
    pub(crate) code: Option<i32>,
    pub(crate) stdout: String,
    pub(crate) stderr: String,
    pub(crate) pushed: bool,
    pub(crate) cwd: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct GitQueryRequest {
    pub(crate) cwd: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct GitHubAuthInstallRequest {
    pub(crate) access_token: Option<String>,
    pub(crate) repositories: Option<Vec<String>>,
    pub(crate) grants: Option<Vec<GitHubAuthGrantInput>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct GitHubAuthGrantInput {
    pub(crate) access_token: String,
    pub(crate) repositories: Option<Vec<String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct GitHubAuthInstallResponse {
    pub(crate) installed: bool,
    pub(crate) host: String,
    pub(crate) login: Option<String>,
    pub(crate) scopes: Vec<String>,
    pub(crate) credential_file: String,
    pub(crate) grants_installed: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct GitHistoryRequest {
    pub(crate) cwd: Option<String>,
    pub(crate) limit: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct GitCloneRequest {
    pub(crate) url: String,
    pub(crate) parent_path: Option<String>,
    pub(crate) directory_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct GitFileRequest {
    pub(crate) path: String,
    pub(crate) cwd: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct EventReplayRequest {
    pub(crate) after_event_id: Option<u64>,
    pub(crate) limit: Option<usize>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ThreadListStreamStartRequest {
    pub(crate) stream_id: Option<String>,
    pub(crate) include_sub_agents: Option<bool>,
    pub(crate) limits: Option<Vec<usize>>,
    pub(crate) delay_ms: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ThreadListStreamCancelRequest {
    pub(crate) stream_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct GitCommitRequest {
    pub(crate) message: String,
    pub(crate) cwd: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct GitSwitchRequest {
    pub(crate) branch: String,
    pub(crate) cwd: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AttachmentUploadRequest {
    pub(crate) data_base64: String,
    pub(crate) file_name: Option<String>,
    pub(crate) mime_type: Option<String>,
    pub(crate) thread_id: Option<String>,
    pub(crate) kind: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WorkspaceListRequest {
    pub(crate) limit: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WorkspaceSummary {
    pub(crate) path: String,
    pub(crate) chat_count: usize,
    pub(crate) updated_at: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WorkspaceListResponse {
    pub(crate) bridge_root: String,
    pub(crate) allow_outside_root_cwd: bool,
    pub(crate) workspaces: Vec<WorkspaceSummary>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct FileSystemListRequest {
    pub(crate) path: Option<String>,
    pub(crate) include_hidden: Option<bool>,
    pub(crate) directories_only: Option<bool>,
    pub(crate) include_git_repo: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct FileSystemEntry {
    pub(crate) name: String,
    pub(crate) path: String,
    pub(crate) kind: String,
    pub(crate) hidden: bool,
    pub(crate) selectable: bool,
    pub(crate) is_git_repo: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct FileSystemListResponse {
    pub(crate) bridge_root: String,
    pub(crate) path: String,
    pub(crate) parent_path: Option<String>,
    pub(crate) entries: Vec<FileSystemEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AttachmentUploadResponse {
    pub(crate) path: String,
    pub(crate) file_name: String,
    pub(crate) mime_type: Option<String>,
    pub(crate) size_bytes: usize,
    pub(crate) kind: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct VoiceTranscribeRequest {
    pub(crate) data_base64: String,
    pub(crate) prompt: Option<String>,
    pub(crate) file_name: Option<String>,
    pub(crate) mime_type: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct VoiceTranscribeResponse {
    pub(crate) text: String,
}

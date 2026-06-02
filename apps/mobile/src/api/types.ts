export type ChatStatus = 'idle' | 'running' | 'error' | 'complete';
export type ChatEngine = 'codex' | 'opencode' | 'cursor' | 'pi' | 'claude';

export interface EngineDefaultSettings {
  modelId: string | null;
  effort: ReasoningEffort | null;
}

export type EngineDefaultSettingsMap = Partial<Record<ChatEngine, EngineDefaultSettings>>;

export type ChatMessageRole = 'user' | 'assistant' | 'system';

export interface ChatMessageSubAgentMeta {
  tool?: string;
  prompt?: string;
  senderThreadId?: string;
  receiverThreadIds?: string[];
  agentStatus?: string;
}

export interface ChatMessage {
  id: string;
  role: ChatMessageRole;
  content: string;
  createdAt: string;
  systemKind?: 'tool' | 'reasoning' | 'subAgent' | 'compaction' | 'error';
  subAgentMeta?: ChatMessageSubAgentMeta;
}

export interface ChatSummary {
  id: string;
  title: string;
  status: ChatStatus;
  createdAt: string;
  updatedAt: string;
  statusUpdatedAt: string;
  lastMessagePreview: string;
  cwd?: string;
  engine?: ChatEngine;
  modelProvider?: string;
  agentNickname?: string;
  agentRole?: string;
  sourceKind?: string;
  parentThreadId?: string;
  subAgentDepth?: number;
  lastRunStartedAt?: string;
  lastRunFinishedAt?: string;
  lastRunDurationMs?: number;
  lastRunExitCode?: number | null;
  lastRunTimedOut?: boolean;
  lastError?: string;
}

export interface ChatPlanSnapshot {
  threadId: string;
  turnId: string;
  explanation: string | null;
  steps: TurnPlanStep[];
}

export interface Chat extends ChatSummary {
  messages: ChatMessage[];
  latestPlan?: ChatPlanSnapshot | null;
  latestTurnPlan?: ChatPlanSnapshot | null;
  latestTurnStatus?: string | null;
  activeTurnId?: string | null;
}

export interface CreateChatRequest {
  title?: string;
  message?: string;
  cwd?: string;
  engine?: ChatEngine;
  model?: string;
  effort?: ReasoningEffort;
  serviceTier?: ServiceTier;
  approvalPolicy?: ApprovalPolicy;
}

export type CollaborationMode = 'default' | 'plan' | 'ask';

export interface SendChatMessageRequest {
  content: string;
  role?: ChatMessageRole;
  cwd?: string;
  model?: string;
  effort?: ReasoningEffort;
  serviceTier?: ServiceTier;
  approvalPolicy?: ApprovalPolicy;
  collaborationMode?: CollaborationMode;
  mentions?: MentionInput[];
  localImages?: LocalImageInput[];
}

export interface SteerChatTurnRequest {
  content: string;
  mentions?: MentionInput[];
  localImages?: LocalImageInput[];
}

export interface MentionInput {
  path: string;
  name?: string;
}

export interface LocalImageInput {
  path: string;
}

export interface BridgeQueuedMessage {
  id: string;
  createdAt: string;
  content: string;
}

export interface BridgeThreadQueueError {
  message: string;
  operation: string;
  at: string;
  itemId?: string | null;
}

export interface BridgeThreadQueueState {
  threadId: string;
  items: BridgeQueuedMessage[];
  lastError?: BridgeThreadQueueError | null;
}

export type BridgeThreadQueueDisposition = 'queued' | 'sent';

export interface BridgeThreadQueueSendResponse {
  disposition: BridgeThreadQueueDisposition;
  queue: BridgeThreadQueueState;
  turnId?: string | null;
}

export interface BridgeThreadQueueActionResponse {
  ok: boolean;
  queue: BridgeThreadQueueState;
}

export type AttachmentUploadKind = 'file' | 'image';

export interface UploadAttachmentRequest {
  dataBase64: string;
  fileName?: string;
  mimeType?: string;
  threadId?: string;
  kind?: AttachmentUploadKind;
}

export interface UploadAttachmentResponse {
  path: string;
  fileName: string;
  mimeType?: string;
  sizeBytes: number;
  kind: AttachmentUploadKind;
}

export interface WorkspaceSummary {
  path: string;
  chatCount: number;
  updatedAt?: string;
}

export interface WorkspaceListResponse {
  bridgeRoot: string;
  allowOutsideRootCwd: boolean;
  workspaces: WorkspaceSummary[];
}

export interface FileSystemListRequest {
  path?: string | null;
  includeHidden?: boolean;
  directoriesOnly?: boolean;
  includeGitRepo?: boolean;
}

export interface FileSystemEntry {
  name: string;
  path: string;
  kind: string;
  hidden: boolean;
  selectable: boolean;
  isGitRepo: boolean;
}

export interface FileSystemListResponse {
  bridgeRoot: string;
  path: string;
  parentPath: string | null;
  entries: FileSystemEntry[];
}

export type ReasoningEffort =
  | 'none'
  | 'minimal'
  | 'low'
  | 'medium'
  | 'high'
  | 'xhigh';

export type ServiceTier = 'flex' | 'fast';

export type PlanType =
  | 'free'
  | 'go'
  | 'plus'
  | 'pro'
  | 'team'
  | 'business'
  | 'enterprise'
  | 'edu'
  | 'unknown';

export interface AccountCreditsSnapshot {
  hasCredits: boolean;
  unlimited: boolean;
  balance: string | null;
}

export interface AccountRateLimitWindow {
  usedPercent: number;
  windowDurationMins: number | null;
  resetsAt: number | null;
}

export interface AccountRateLimitSnapshot {
  limitId: string | null;
  limitName: string | null;
  primary: AccountRateLimitWindow | null;
  secondary: AccountRateLimitWindow | null;
  credits: AccountCreditsSnapshot | null;
  planType: PlanType | null;
}

export interface AccountSnapshot {
  type: 'apiKey' | 'chatgpt' | null;
  email: string | null;
  planType: PlanType | null;
  requiresOpenaiAuth: boolean;
}

export type AccountLoginStartResponse =
  | {
      type: 'apiKey';
    }
  | {
      type: 'chatgpt';
      loginId: string;
      authUrl: string;
      userCode?: string | null;
    }
  | {
      type: 'chatgptDeviceCode';
      loginId: string;
      verificationUrl: string;
      userCode: string;
    }
  | {
      type: 'chatgptAuthTokens';
    };

export type ApprovalPolicy =
  | 'untrusted'
  | 'on-request'
  | 'on-failure'
  | 'never';

export type ApprovalMode = 'normal' | 'yolo';

export interface ModelReasoningEffortOption {
  effort: ReasoningEffort;
  description?: string;
}

export interface ModelOption {
  id: string;
  displayName: string;
  description?: string;
  providerId?: string;
  providerName?: string;
  contextWindow?: number;
  connected?: boolean;
  authRequired?: boolean;
  hidden?: boolean;
  supportsPersonality?: boolean;
  isDefault?: boolean;
  defaultReasoningEffort?: ReasoningEffort;
  reasoningEffort?: ModelReasoningEffortOption[];
}

export interface TerminalExecRequest {
  command: string;
  cwd?: string;
  timeoutMs?: number;
}

export interface TerminalExecResponse {
  command: string;
  cwd: string;
  code: number | null;
  stdout: string;
  stderr: string;
  timedOut: boolean;
  durationMs: number;
}

export interface GitHubAuthInstallRequest {
  accessToken?: string;
  repositories?: string[];
  grants?: GitHubAuthGrantInput[];
}

export interface GitHubAuthGrantInput {
  accessToken: string;
  repositories?: string[];
}

export interface GitHubAuthInstallResponse {
  installed: boolean;
  host: string;
  login: string | null;
  scopes: string[];
  credentialFile: string;
  grantsInstalled: number;
}

export interface GitStatusResponse {
  branch: string;
  clean: boolean;
  raw: string;
  files: GitStatusFile[];
  cwd?: string;
}

export interface GitStatusFile {
  path: string;
  originalPath?: string | null;
  indexStatus: string;
  worktreeStatus: string;
  staged: boolean;
  unstaged: boolean;
  untracked: boolean;
}

export interface GitDiffResponse {
  diff: string;
  cwd?: string;
}

export interface GitHistoryCommit {
  hash: string;
  shortHash: string;
  subject: string;
  authorName: string;
  authoredAt: string;
  refNames: string[];
  isHead: boolean;
}

export interface GitHistoryResponse {
  commits: GitHistoryCommit[];
  cwd?: string;
}

export interface GitBranchSummary {
  name: string;
  remote: boolean;
  current: boolean;
}

export interface GitBranchesResponse {
  branches: GitBranchSummary[];
  current?: string | null;
  cwd?: string;
}

export interface GitCloneRequest {
  url: string;
  parentPath?: string | null;
  directoryName: string;
}

export interface GitCloneResponse {
  code: number | null;
  stdout: string;
  stderr: string;
  cloned: boolean;
  cwd?: string;
  url: string;
}

export interface GitFileRequest {
  path: string;
  cwd?: string;
}

export interface GitStageResponse {
  code: number | null;
  stdout: string;
  stderr: string;
  staged: boolean;
  path: string;
  cwd?: string;
}

export interface GitStageAllResponse {
  code: number | null;
  stdout: string;
  stderr: string;
  staged: boolean;
  cwd?: string;
}

export interface GitUnstageResponse {
  code: number | null;
  stdout: string;
  stderr: string;
  unstaged: boolean;
  path: string;
  cwd?: string;
}

export interface GitUnstageAllResponse {
  code: number | null;
  stdout: string;
  stderr: string;
  unstaged: boolean;
  cwd?: string;
}

export interface GitCommitRequest {
  message: string;
  cwd?: string;
}

export interface GitCommitResponse {
  code: number | null;
  stdout: string;
  stderr: string;
  committed: boolean;
  cwd?: string;
}

export interface GitSwitchRequest {
  branch: string;
  cwd?: string;
}

export interface GitSwitchResponse {
  code: number | null;
  stdout: string;
  stderr: string;
  switched: boolean;
  branch: string;
  cwd?: string;
}

export interface GitPushResponse {
  code: number | null;
  stdout: string;
  stderr: string;
  pushed: boolean;
  cwd?: string;
}

export type ApprovalKind = 'commandExecution' | 'fileChange';

export interface ApprovalExecpolicyAmendmentDecision {
  acceptWithExecpolicyAmendment: {
    execpolicy_amendment: string[];
  };
}

export type ApprovalDecision =
  | 'accept'
  | 'acceptForSession'
  | 'decline'
  | 'cancel'
  | ApprovalExecpolicyAmendmentDecision;

export interface PendingApproval {
  id: string;
  kind: ApprovalKind;
  threadId: string;
  turnId: string;
  itemId: string;
  requestedAt: string;
  reason?: string;
  command?: string;
  cwd?: string;
  grantRoot?: string;
  proposedExecpolicyAmendment?: string[];
}

export interface ResolveApprovalRequest {
  decision: ApprovalDecision;
}

export interface ResolveApprovalResponse {
  ok: true;
  approval: PendingApproval;
  decision: ApprovalDecision;
}

export interface UserInputQuestionOption {
  label: string;
  description: string;
}

export interface UserInputQuestion {
  id: string;
  header: string;
  question: string;
  isOther: boolean;
  isSecret: boolean;
  options: UserInputQuestionOption[] | null;
}

export interface PendingUserInputRequest {
  id: string;
  threadId: string;
  turnId: string;
  itemId: string;
  requestedAt: string;
  questions: UserInputQuestion[];
}

export interface UserInputAnswerPayload {
  answers: string[];
}

export interface ResolveUserInputRequest {
  answers: Record<string, UserInputAnswerPayload>;
}

export interface ResolveUserInputResponse {
  ok: true;
  request: PendingUserInputRequest;
}

export type BridgeUiPresentation = 'workflowCard' | 'modal' | 'banner';
export type BridgeUiActionStyle = 'primary' | 'secondary' | 'destructive';
export type BridgeUiTone = 'neutral' | 'info' | 'success' | 'warning' | 'error';

export interface BridgeUiTextBlock {
  type: 'text';
  text: string;
}

export interface BridgeUiMarkdownBlock {
  type: 'markdown';
  markdown: string;
}

export interface BridgeUiChecklistItem {
  label: string;
  status?: 'pending' | 'inProgress' | 'completed';
  detail?: string;
}

export interface BridgeUiChecklistBlock {
  type: 'checklist';
  items: BridgeUiChecklistItem[];
}

export interface BridgeUiKeyValueItem {
  label: string;
  value: string;
}

export interface BridgeUiKeyValueBlock {
  type: 'keyValue';
  items: BridgeUiKeyValueItem[];
}

export interface BridgeUiCodeBlock {
  type: 'code';
  text: string;
  language?: string | null;
}

export interface BridgeUiProgressBlock {
  type: 'progress';
  label: string;
  value: number;
  max: number;
  detail?: string | null;
}

export type BridgeUiBlock =
  | BridgeUiTextBlock
  | BridgeUiMarkdownBlock
  | BridgeUiChecklistBlock
  | BridgeUiKeyValueBlock
  | BridgeUiCodeBlock
  | BridgeUiProgressBlock;

export interface BridgeUiAction {
  id: string;
  label: string;
  style?: BridgeUiActionStyle;
  dismissesSurface?: boolean;
}

export interface BridgeUiSurface {
  id: string;
  threadId: string;
  turnId?: string | null;
  kind?: string | null;
  presentation: BridgeUiPresentation;
  tone?: BridgeUiTone;
  title: string;
  subtitle?: string | null;
  bodyMarkdown?: string | null;
  blocks: BridgeUiBlock[];
  actions: BridgeUiAction[];
  dismissible?: boolean;
  createdAt?: string | null;
  updatedAt?: string | null;
}

export interface ResolveBridgeUiSurfaceRequest {
  threadId: string;
  turnId?: string | null;
  actionId: string;
}

export interface ResolveBridgeUiSurfaceResponse {
  ok: true;
  id: string;
  threadId: string;
  actionId: string;
}

export interface DismissBridgeUiSurfaceResponse {
  ok: true;
  id: string;
  threadId?: string | null;
}

export type TurnPlanStepStatus = 'pending' | 'inProgress' | 'completed';

export interface TurnPlanStep {
  step: string;
  status: TurnPlanStepStatus;
}

export interface TurnPlanUpdate {
  threadId: string;
  turnId: string;
  explanation: string | null;
  plan: TurnPlanStep[];
}

export interface RunEvent {
  id: string;
  threadId: string;
  eventType: string;
  at: string;
  detail?: string;
}

export interface VoiceTranscribeRequest {
  dataBase64: string;
  prompt?: string;
  fileName?: string;
  mimeType?: string;
}

export interface VoiceTranscribeResponse {
  text: string;
}

export interface BridgeCapabilities {
  activeEngine: ChatEngine;
  availableEngines: ChatEngine[];
  unifiedChatList: boolean;
  supports: {
    reviewStart: boolean;
    turnSteer: boolean;
    commandOutputDelta: boolean;
    selfUpdate: boolean;
    browserPreview: boolean;
    genericUiSurface: boolean;
  };
}

export interface BridgeDeviceConnection {
  clientId: number;
  clientType: string;
  clientName: string;
  connectedAt: string;
  lastSeenAt: string;
}

export interface BridgeStatus {
  status: 'ok';
  at: string;
  uptimeSec: number;
  connectedClients: number;
  devices: BridgeDeviceConnection[];
}

export interface BrowserPreviewSession {
  sessionId: string;
  targetUrl: string;
  previewPort: number;
  previewBaseUrl?: string | null;
  bootstrapPath: string;
  createdAt: string;
  lastAccessedAt: string;
}

export interface BrowserPreviewTargetSuggestion {
  targetUrl: string;
  port: number;
  label: string;
}

export interface BrowserPreviewDiscoveryResponse {
  scannedAt: string;
  suggestions: BrowserPreviewTargetSuggestion[];
}

export type BridgeInstallKind = 'publishedCli' | 'sourceCheckout' | 'unknown';

export interface BridgeUpdaterStatus {
  state: string;
  jobId: string;
  targetVersion: string;
  message: string;
  updatedAt: string;
  startedAt?: string | null;
  completedAt?: string | null;
  logPath?: string | null;
}

export interface BridgeRuntimeInfo {
  version: string;
  installKind: BridgeInstallKind;
  selfUpdateSupported: boolean;
  safeRestartSupported: boolean;
  latestVersion?: string | null;
  updaterStatus?: BridgeUpdaterStatus | null;
}

export interface CursorCredentialStatus {
  configured: boolean;
  valid: boolean | null;
  source: 'env' | null;
  apiKeyName: string | null;
  userEmail: string | null;
  createdAt: string | null;
  enabled: boolean;
  runtimeAvailable: boolean;
  active: boolean;
  error: string | null;
}

export interface BridgeUpdateStartResponse {
  ok: boolean;
  jobId: string;
  targetVersion: string;
  message: string;
  logPath?: string | null;
}

export interface BridgeRestartStartResponse {
  ok: boolean;
  jobId: string;
  message: string;
  logPath?: string | null;
}

export interface CodexAppServerRestartResponse {
  ok: boolean;
  message: string;
}

export interface RpcNotification {
  method: string;
  params: Record<string, unknown> | null;
  eventId?: number;
}

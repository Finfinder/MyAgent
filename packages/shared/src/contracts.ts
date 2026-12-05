import { z } from 'zod';

/**
 * Health check response returned by the TypeScript orchestration sidecar.
 */
export const EngineHealthSchema = z.object({
  status: z.enum(['ok', 'degraded']),
  version: z.string(),
  pid: z.number().int().positive(),
  uptimeSeconds: z.number().nonnegative(),
  dataDir: z.string(),
  timestamp: z.string(),
});

export type EngineHealth = z.infer<typeof EngineHealthSchema>;

/**
 * Standard JSON-RPC 2.0 request envelope for Rust <-> Sidecar communication.
 */
export const RpcRequestSchema = z.object({
  jsonrpc: z.literal('2.0'),
  id: z.union([z.string(), z.number()]),
  method: z.string().min(1),
  params: z.record(z.unknown()).optional(),
});

export type RpcRequest = z.infer<typeof RpcRequestSchema>;

/**
 * Standard JSON-RPC 2.0 response envelope.
 */
export const RpcResponseSchema = z.object({
  jsonrpc: z.literal('2.0'),
  id: z.union([z.string(), z.number(), z.null()]),
  result: z.unknown().optional(),
  error: z
    .object({
      code: z.number().int(),
      message: z.string(),
      data: z.unknown().optional(),
    })
    .optional(),
});

export type RpcResponse = z.infer<typeof RpcResponseSchema>;

/**
 * Sidecar supervisor state reported by Rust Core to the UI.
 */
export const SidecarStatusSchema = z.object({
  running: z.boolean(),
  port: z.number().int().nonnegative(),
  pid: z.number().int().nullable(),
  restartCount: z.number().int().nonnegative(),
  lastError: z.string().nullable(),
});

export type SidecarStatus = z.infer<typeof SidecarStatusSchema>;

/**
 * Supported UI languages from Day 1.
 */
export const SupportedLanguageSchema = z.enum(['pl', 'en']);
export type SupportedLanguage = z.infer<typeof SupportedLanguageSchema>;

/**
 * Default language for AI responses and memory consolidation.
 */
export const AiResponseLanguageSchema = z.enum(['auto', 'pl', 'en']);
export type AiResponseLanguage = z.infer<typeof AiResponseLanguageSchema>;

/**
 * Persisted language preferences stored in SQLite app_preferences.
 */
export const LanguagePreferencesSchema = z.object({
  uiLanguage: SupportedLanguageSchema,
  aiLanguage: AiResponseLanguageSchema,
});
export type LanguagePreferences = z.infer<typeof LanguagePreferencesSchema>;

/**
 * Core navigation tab identifiers in default Unsloth-inspired order.
 */
export const CoreNavTabIdSchema = z.enum([
  'models',
  'chats',
  'projects',
  'images',
  'video',
  'translator',
  'rag',
  'agents',
  'kanban',
  'settings',
]);
export type CoreNavTabId = z.infer<typeof CoreNavTabIdSchema>;

/**
 * Persisted sidebar layout state (order, hidden tabs, compact/collapsed mode).
 */
export const SidebarLayoutSchema = z.object({
  order: z.array(z.string().min(1)),
  hiddenIds: z.array(z.string().min(1)),
  collapsed: z.boolean(),
});
export type SidebarLayout = z.infer<typeof SidebarLayoutSchema>;

/**
 * UI theme modes (dark default modeled on Unsloth + light mode).
 */
export const ThemeModeSchema = z.enum(['dark', 'light']);
export type ThemeMode = z.infer<typeof ThemeModeSchema>;

/**
 * Compute backend preference for local inference runtimes (llama.cpp / sd.cpp).
 */
export const ComputeBackendSchema = z.enum(['auto', 'cuda', 'vulkan', 'rocm', 'metal', 'cpu']);
export type ComputeBackend = z.infer<typeof ComputeBackendSchema>;

/**
 * Persisted general and hardware settings stored in SQLite app_preferences.
 */
export const AppSettingsSchema = z.object({
  theme: ThemeModeSchema,
  computeBackend: ComputeBackendSchema,
  vramLimitGb: z.number().nonnegative().nullable(),
});
export type AppSettings = z.infer<typeof AppSettingsSchema>;

/**
 * Telemetry snapshot for a single GPU adapter.
 */
export const GpuTelemetrySchema = z.object({
  name: z.string(),
  utilizationPercent: z.number().min(0).max(100).nullable(),
  vramUsedMb: z.number().nonnegative().nullable(),
  vramTotalMb: z.number().nonnegative().nullable(),
  temperatureCelsius: z.number().nullable(),
  source: z.string(),
});
export type GpuTelemetry = z.infer<typeof GpuTelemetrySchema>;

/**
 * Real-time host hardware telemetry snapshot exposed by Rust Core.
 */
export const HardwareTelemetrySchema = z.object({
  cpuUsagePercent: z.number().min(0).max(100),
  cpuTemperatureCelsius: z.number().nullable(),
  cpuTemperatureSource: z.string().nullable(),
  ramUsedMb: z.number().nonnegative(),
  ramTotalMb: z.number().nonnegative(),
  gpus: z.array(GpuTelemetrySchema),
  sampledAtEpochMs: z.number().int().nonnegative(),
});
export type HardwareTelemetry = z.infer<typeof HardwareTelemetrySchema>;

/**
 * Supported secret categories stored inside the encrypted Credential Vault.
 */
export const VaultEntryTypeSchema = z.enum([
  'api_key',
  'oauth_token',
  'smtp_imap',
  'cloud_storage',
  'website_login',
]);
export type VaultEntryType = z.infer<typeof VaultEntryTypeSchema>;

/**
 * Master key protection mode for the local Credential Vault.
 */
export const VaultProtectionModeSchema = z.enum([
  'os_keychain',
  'master_password',
  'windows_hello',
]);
export type VaultProtectionMode = z.infer<typeof VaultProtectionModeSchema>;

/**
 * Non-secret metadata summary returned to the UI for a stored credential.
 */
export const VaultEntrySummarySchema = z.object({
  id: z.string().min(1),
  handle: z.string().startsWith('vault://'),
  entryType: VaultEntryTypeSchema,
  name: z.string().min(1),
  serviceUrl: z.string().nullable(),
  createdAt: z.string(),
  updatedAt: z.string(),
});
export type VaultEntrySummary = z.infer<typeof VaultEntrySummarySchema>;

/**
 * Current lock state and protection metadata of the Credential Vault.
 */
export const VaultStatusSchema = z.object({
  locked: z.boolean(),
  protectionMode: VaultProtectionModeSchema,
  entryCount: z.number().int().nonnegative(),
  windowsHelloAvailable: z.boolean(),
});
export type VaultStatus = z.infer<typeof VaultStatusSchema>;

/**
 * Output channel inspected by the Secret Scrubber before text enters logs or LLM context.
 */
export const ScrubChannelSchema = z.enum([
  'terminal_stream',
  'browser_output',
  'http_response',
  'tool_result',
  'llm_prompt',
  'log_output',
]);
export type ScrubChannel = z.infer<typeof ScrubChannelSchema>;

/**
 * Non-secret redaction summary produced by the Secret Scrubber.
 */
export const ScrubResultSchema = z.object({
  scrubbedText: z.string(),
  redactionCount: z.number().int().nonnegative(),
  matchedCategories: z.array(z.string()),
  matchedVaultHandles: z.array(z.string().startsWith('vault://')),
});
export type ScrubResult = z.infer<typeof ScrubResultSchema>;

/**
 * Immutable security audit log record stored in SQLite `audit_logs`.
 */
export const AuditLogEntrySchema = z.object({
  id: z.number().int().positive(),
  actor: z.string().min(1),
  action: z.string().min(1),
  target: z.string().nullable(),
  status: z.string().min(1),
  details: z.string().nullable(),
  createdAt: z.string(),
});
export type AuditLogEntry = z.infer<typeof AuditLogEntrySchema>;

/**
 * 3-tier filesystem access policy level enforced by the Rust FS Guard.
 */
export const FsAccessTierSchema = z.enum(['ro', 'rw_no_delete', 'full']);
export type FsAccessTier = z.infer<typeof FsAccessTierSchema>;

/**
 * Persisted directory/drive access policy rule stored in SQLite `fs_policy_rules`.
 */
export const FsPolicyRuleSchema = z.object({
  id: z.string().min(1),
  rootPath: z.string().min(1),
  tier: FsAccessTierSchema,
  softDelete: z.boolean(),
  label: z.string().nullable(),
  createdAt: z.string(),
  updatedAt: z.string(),
});
export type FsPolicyRule = z.infer<typeof FsPolicyRuleSchema>;

/**
 * Automatic Shadow Backup snapshot stored in `.myagent/trash-history/`.
 */
export const ShadowBackupReasonSchema = z.enum(['pre_write', 'soft_delete']);
export type ShadowBackupReason = z.infer<typeof ShadowBackupReasonSchema>;

export const ShadowBackupEntrySchema = z.object({
  id: z.string().min(1),
  policyId: z.string().min(1),
  originalPath: z.string().min(1),
  backupPath: z.string().min(1),
  sizeBytes: z.number().int().nonnegative(),
  reason: ShadowBackupReasonSchema,
  createdAt: z.string(),
  restoredAt: z.string().nullable(),
});
export type ShadowBackupEntry = z.infer<typeof ShadowBackupEntrySchema>;

/**
 * Supported shell dialects parsed by the Rust AST Command Guard.
 */
export const ShellDialectSchema = z.enum(['powershell', 'bash', 'cmd']);
export type ShellDialect = z.infer<typeof ShellDialectSchema>;

/**
 * Risk classification assigned by the Shell AST Command Guard.
 */
export const CommandRiskLevelSchema = z.enum(['read', 'write', 'network', 'destructive']);
export type CommandRiskLevel = z.infer<typeof CommandRiskLevelSchema>;

/**
 * Policy decision returned for an evaluated shell command.
 */
export const CommandDecisionSchema = z.enum(['allow', 'require_approval', 'block']);
export type CommandDecision = z.infer<typeof CommandDecisionSchema>;

/**
 * Full AST risk evaluation result for a shell command.
 */
export const CommandAssessmentSchema = z.object({
  command: z.string(),
  dialect: ShellDialectSchema,
  workingDir: z.string().nullable(),
  effectivePolicyTier: FsAccessTierSchema.nullable(),
  riskLevel: CommandRiskLevelSchema,
  decision: CommandDecisionSchema,
  reasons: z.array(z.string()),
  detectedCommands: z.array(z.string()),
});
export type CommandAssessment = z.infer<typeof CommandAssessmentSchema>;

/**
 * Status of a Human-in-the-Loop (HITL) shell command approval request.
 */
export const HitlApprovalStatusSchema = z.enum(['pending', 'approved', 'rejected', 'expired']);
export type HitlApprovalStatus = z.infer<typeof HitlApprovalStatusSchema>;

/**
 * Persisted HITL command approval request stored in SQLite `hitl_approvals`.
 */
export const HitlApprovalRequestSchema = z.object({
  id: z.string().min(1),
  actor: z.string().min(1),
  dialect: ShellDialectSchema,
  command: z.string(),
  workingDir: z.string().nullable(),
  riskLevel: CommandRiskLevelSchema,
  reasons: z.array(z.string()),
  status: HitlApprovalStatusSchema,
  decisionNote: z.string().nullable(),
  createdAt: z.string(),
  decidedAt: z.string().nullable(),
});
export type HitlApprovalRequest = z.infer<typeof HitlApprovalRequestSchema>;

/**
 * Result of evaluating and optionally queueing a shell command for HITL approval.
 */
export const CommandSubmissionResultSchema = z.object({
  assessment: CommandAssessmentSchema,
  approval: HitlApprovalRequestSchema.nullable(),
});
export type CommandSubmissionResult = z.infer<typeof CommandSubmissionResultSchema>;

/**
 * Status of optional Windows NTFS ACL DENY Delete protection on a policy folder.
 */
export const NtfsAclStatusSchema = z.object({
  supported: z.boolean(),
  policyId: z.string().min(1),
  rootPath: z.string().min(1),
  denyDeleteActive: z.boolean(),
  details: z.string(),
});
export type NtfsAclStatus = z.infer<typeof NtfsAclStatusSchema>;

/**
 * Supported execution sandbox backends.
 */
export const SandboxBackendKindSchema = z.enum([
  'auto',
  'docker',
  'podman',
  'wsl2',
  'windows_native',
]);
export type SandboxBackendKind = z.infer<typeof SandboxBackendKindSchema>;

export const SandboxResolvedBackendSchema = z.enum(['docker', 'podman', 'wsl2', 'windows_native']);
export type SandboxResolvedBackend = z.infer<typeof SandboxResolvedBackendSchema>;

/**
 * Auto-detection probe result for a single sandbox runtime.
 */
export const SandboxBackendProbeSchema = z.object({
  backend: SandboxResolvedBackendSchema,
  available: z.boolean(),
  version: z.string().nullable(),
  details: z.string(),
});
export type SandboxBackendProbe = z.infer<typeof SandboxBackendProbeSchema>;

/**
 * Aggregated host sandbox environment probe (Docker, Podman, WSL2, Windows AppContainer/Job Objects).
 */
export const SandboxEnvironmentStatusSchema = z.object({
  platform: z.string().min(1),
  recommendedBackend: SandboxResolvedBackendSchema.nullable(),
  backends: z.array(SandboxBackendProbeSchema),
});
export type SandboxEnvironmentStatus = z.infer<typeof SandboxEnvironmentStatusSchema>;

/**
 * Persisted sandbox configuration stored in SQLite `app_settings`.
 */
export const SandboxConfigSchema = z.object({
  preferredBackend: SandboxBackendKindSchema,
  memoryLimitMb: z.number().int().min(64).max(32768),
  cpuLimitPercent: z.number().int().min(10).max(100),
  maxProcesses: z.number().int().min(4).max(256),
  timeoutSeconds: z.number().int().min(1).max(600),
  networkEnabled: z.boolean(),
  containerImage: z.string().min(1).max(256),
});
export type SandboxConfig = z.infer<typeof SandboxConfigSchema>;

/**
 * Explicit mount specification (`:ro` or `:rw`) validated against `FsPolicyGuard`.
 */
export const SandboxMountModeSchema = z.enum(['ro', 'rw']);
export type SandboxMountMode = z.infer<typeof SandboxMountModeSchema>;

export const SandboxMountSpecSchema = z.object({
  hostPath: z.string().min(1),
  containerPath: z.string().min(1),
  mode: SandboxMountModeSchema,
});
export type SandboxMountSpec = z.infer<typeof SandboxMountSpecSchema>;

/**
 * Result of executing a command inside an isolated sandbox.
 */
export const SandboxExecutionResultSchema = z.object({
  runId: z.string().min(1),
  backendUsed: SandboxResolvedBackendSchema,
  exitCode: z.number().int().nullable(),
  timedOut: z.boolean(),
  stdout: z.string(),
  stderr: z.string(),
  durationMs: z.number().int().nonnegative(),
  scratchDir: z.string().min(1),
  networkEnabled: z.boolean(),
  mountsApplied: z.array(SandboxMountSpecSchema),
});
export type SandboxExecutionResult = z.infer<typeof SandboxExecutionResultSchema>;

/**
 * Supported precompiled llama-server compute backends.
 */
export const LlamaBackendSchema = z.enum(['cuda', 'vulkan', 'rocm', 'metal', 'cpu']);
export type LlamaBackend = z.infer<typeof LlamaBackendSchema>;

export const LlamaBackendSelectionSchema = z.enum([
  'auto',
  'cuda',
  'vulkan',
  'rocm',
  'metal',
  'cpu',
]);
export type LlamaBackendSelection = z.infer<typeof LlamaBackendSelectionSchema>;

export const LlamaBinaryRecordSchema = z.object({
  backend: LlamaBackendSchema,
  versionTag: z.string().min(1),
  assetName: z.string().min(1),
  binaryPath: z.string().min(1),
  sha256: z.string().min(1),
  installedAt: z.string(),
  updatedAt: z.string(),
  existsOnDisk: z.boolean(),
});
export type LlamaBinaryRecord = z.infer<typeof LlamaBinaryRecordSchema>;

export const LlamaReleaseInfoSchema = z.object({
  backend: LlamaBackendSchema,
  versionTag: z.string().min(1),
  assetName: z.string().min(1),
  downloadUrl: z.string().url(),
  expectedSha256: z.string().nullable(),
  sizeBytes: z.number().int().nonnegative(),
  updateAvailable: z.boolean(),
});
export type LlamaReleaseInfo = z.infer<typeof LlamaReleaseInfoSchema>;

export const LlamaBinaryStatusSchema = z.object({
  recommendedBackend: LlamaBackendSchema,
  supportedBackends: z.array(LlamaBackendSchema).min(1),
  detectedGpuSummary: z.string(),
  installedBinaries: z.array(LlamaBinaryRecordSchema),
  latestRelease: LlamaReleaseInfoSchema.nullable(),
});
export type LlamaBinaryStatus = z.infer<typeof LlamaBinaryStatusSchema>;

export const LlamaInstallStageSchema = z.enum([
  'idle',
  'checking',
  'downloading_binary',
  'verifying_binary',
  'extracting_binary',
  'downloading_cudart',
  'verifying_cudart',
  'extracting_cudart',
  'finalizing',
  'completed',
  'error',
]);
export type LlamaInstallStage = z.infer<typeof LlamaInstallStageSchema>;

export const LlamaInstallProgressSchema = z.object({
  active: z.boolean(),
  backend: LlamaBackendSchema.nullable(),
  versionTag: z.string().nullable(),
  stage: LlamaInstallStageSchema,
  assetName: z.string().nullable(),
  downloadedBytes: z.number().int().nonnegative(),
  totalBytes: z.number().int().nonnegative().nullable(),
  percent: z.number().min(0).max(100),
  speedBytesPerSec: z.number().nonnegative().nullable(),
  stepIndex: z.number().int().nonnegative(),
  stepCount: z.number().int().nonnegative(),
  message: z.string().nullable(),
});
export type LlamaInstallProgress = z.infer<typeof LlamaInstallProgressSchema>;

export const LlamaModelRoleSchema = z.enum([
  'chat',
  'embedding',
  'vision',
  'image_gen',
  'video_gen',
  'custom',
]);
export type LlamaModelRole = z.infer<typeof LlamaModelRoleSchema>;

export const LlamaFlashAttnModeSchema = z.enum(['auto', 'on', 'off']);
export type LlamaFlashAttnMode = z.infer<typeof LlamaFlashAttnModeSchema>;

export const LlamaKvCacheTypeSchema = z.enum(['f16', 'q8_0', 'q4_0']);
export type LlamaKvCacheType = z.infer<typeof LlamaKvCacheTypeSchema>;

export const LlamaSamplingPresetSchema = z.enum([
  'balanced',
  'precise',
  'creative',
  'coding',
  'custom',
]);
export type LlamaSamplingPreset = z.infer<typeof LlamaSamplingPresetSchema>;

export const LlamaGpuMemoryModeSchema = z.enum(['default', 'balanced', 'max_vram', 'cpu_offload']);
export type LlamaGpuMemoryMode = z.infer<typeof LlamaGpuMemoryModeSchema>;

export const LlamaSpeculativeDecodingSchema = z.enum(['off', 'auto']);
export type LlamaSpeculativeDecoding = z.infer<typeof LlamaSpeculativeDecodingSchema>;

export const LlamaMmapModeSchema = z.enum(['auto', 'mmap', 'mlock', 'none']);
export type LlamaMmapMode = z.infer<typeof LlamaMmapModeSchema>;

export const ModelAssignedModuleSchema = z.enum(['chats', 'agents', 'images', 'video', 'rag']);
export type ModelAssignedModule = z.infer<typeof ModelAssignedModuleSchema>;

export const ModelTargetTabSchema = z.enum(['chats', 'agents', 'images', 'video', 'rag', 'models']);
export type ModelTargetTab = z.infer<typeof ModelTargetTabSchema>;

export const LlamaModelConfigInputSchema = z.object({
  id: z.string().min(1).nullable().optional(),
  name: z.string().min(1).max(128),
  role: LlamaModelRoleSchema,
  modelPath: z.string().min(1),
  backend: LlamaBackendSelectionSchema,
  ctxSize: z.number().int().min(256).max(1048576),
  nGpuLayers: z.number().int().min(-1).max(999),
  flashAttn: LlamaFlashAttnModeSchema,
  kvCacheTypeK: LlamaKvCacheTypeSchema,
  kvCacheTypeV: LlamaKvCacheTypeSchema,
  promptCaching: z.boolean(),
  chatTemplate: z.string().nullable(),
  samplingPreset: LlamaSamplingPresetSchema,
  temperature: z.number().min(0).max(2),
  topP: z.number().min(0).max(1),
  topK: z.number().int().min(0).max(500),
  repeatPenalty: z.number().min(0.5).max(2.5),
  parallelSlots: z.number().int().min(1).max(32),
  port: z.number().int().min(1024).max(65535).nullable(),
  repoId: z.string().nullable().optional(),
  quantTag: z.string().nullable().optional(),
  vramBudgetPct: z.number().int().min(10).max(100).optional(),
  gpuMemoryMode: LlamaGpuMemoryModeSchema.optional(),
  visionEnabled: z.boolean().optional(),
  mmprojPath: z.string().nullable().optional(),
  speculativeDecoding: LlamaSpeculativeDecodingSchema.optional(),
  batchSize: z.number().int().min(32).max(65536).nullable().optional(),
  ubatchSize: z.number().int().min(32).max(65536).nullable().optional(),
  tensorParallelism: z.boolean().optional(),
  reasoningBudget: z.number().int().min(-1).max(131072).nullable().optional(),
  reasoningBudgetMessage: z.string().max(512).nullable().optional(),
  mmapMode: LlamaMmapModeSchema.optional(),
  checkpoints: z.number().int().min(0).max(64).nullable().optional(),
  cacheRamMb: z.number().int().min(0).max(1048576).nullable().optional(),
  extraArgs: z.string().max(1024).nullable().optional(),
  alwaysLoadWithSettings: z.boolean().optional(),
  targetTab: ModelTargetTabSchema.optional(),
  assignedModules: z.array(ModelAssignedModuleSchema).optional(),
});
export type LlamaModelConfigInput = z.infer<typeof LlamaModelConfigInputSchema>;

export const LlamaModelConfigSchema = LlamaModelConfigInputSchema.extend({
  id: z.string().min(1),
  repoId: z.string().nullable(),
  quantTag: z.string().nullable(),
  vramBudgetPct: z.number().int().min(10).max(100),
  gpuMemoryMode: LlamaGpuMemoryModeSchema,
  visionEnabled: z.boolean(),
  mmprojPath: z.string().nullable(),
  speculativeDecoding: LlamaSpeculativeDecodingSchema,
  batchSize: z.number().int().nullable(),
  ubatchSize: z.number().int().nullable(),
  tensorParallelism: z.boolean(),
  reasoningBudget: z.number().int().nullable(),
  reasoningBudgetMessage: z.string().nullable(),
  mmapMode: LlamaMmapModeSchema,
  checkpoints: z.number().int().nullable(),
  cacheRamMb: z.number().int().nullable(),
  extraArgs: z.string().nullable(),
  alwaysLoadWithSettings: z.boolean(),
  targetTab: ModelTargetTabSchema,
  assignedModules: z.array(ModelAssignedModuleSchema),
  createdAt: z.string(),
  updatedAt: z.string(),
});
export type LlamaModelConfig = z.infer<typeof LlamaModelConfigSchema>;

export const LlamaSlotStateSchema = z.enum(['starting', 'running', 'stopped', 'error']);
export type LlamaSlotState = z.infer<typeof LlamaSlotStateSchema>;

export const LlamaSlotMetricsSchema = z.object({
  promptTokensPerSec: z.number().nullable(),
  predictedTokensPerSec: z.number().nullable(),
  kvCacheUsedTokens: z.number().int().nonnegative(),
  kvCacheTotalTokens: z.number().int().nonnegative(),
  kvCacheUsagePercent: z.number().min(0).max(100),
  vramUsedMb: z.number().int().nonnegative().nullable(),
  vramTotalMb: z.number().int().nonnegative().nullable(),
  activeRequests: z.number().int().nonnegative(),
  healthOk: z.boolean(),
});
export type LlamaSlotMetrics = z.infer<typeof LlamaSlotMetricsSchema>;

export const LlamaSlotStatusSchema = z.object({
  configId: z.string().min(1),
  name: z.string().min(1),
  role: LlamaModelRoleSchema,
  backend: LlamaBackendSchema,
  state: LlamaSlotStateSchema,
  port: z.number().int().nullable(),
  pid: z.number().int().nullable(),
  endpointUrl: z.string().nullable(),
  startedAtEpochMs: z.number().int().nullable(),
  lastError: z.string().nullable(),
  metrics: LlamaSlotMetricsSchema,
  recentLogs: z.array(z.string()),
});
export type LlamaSlotStatus = z.infer<typeof LlamaSlotStatusSchema>;

// -----------------------------------------------------------------------------
// Hugging Face Model Hub, VRAM Calculator & Resumable Downloader (Phase 3 #12)
// -----------------------------------------------------------------------------

export const HfCapabilitySchema = z.enum([
  'text',
  'reasoning',
  'vision',
  'audio',
  'embeddings',
  'image_gen',
  'video_gen',
]);
export type HfCapability = z.infer<typeof HfCapabilitySchema>;

export const HfNativeFormatSchema = z.enum(['gguf', 'mlx']);
export type HfNativeFormat = z.infer<typeof HfNativeFormatSchema>;

export const HfFormatFilterSchema = z.enum(['all', 'recommended', 'gguf', 'mlx']);
export type HfFormatFilter = z.infer<typeof HfFormatFilterSchema>;

export const HfSortOptionSchema = z.enum([
  'latest',
  'newest',
  'trending',
  'downloads',
  'updated',
  'likes',
]);
export type HfSortOption = z.infer<typeof HfSortOptionSchema>;

export const HfDownloadTransportSchema = z.enum(['auto', 'http', 'xet']);
export type HfDownloadTransport = z.infer<typeof HfDownloadTransportSchema>;

export const VramFitStatusSchema = z.enum([
  'fits_vram',
  'partial_offload',
  'cpu_only',
  'too_large',
]);
export type VramFitStatus = z.infer<typeof VramFitStatusSchema>;

export const HfSupportedFormatsSchema = z.object({
  os: z.string().min(1),
  arch: z.string().min(1),
  recommendedBackend: LlamaBackendSchema,
  supportedBackends: z.array(LlamaBackendSchema).min(1),
  formats: z.array(HfNativeFormatSchema).min(1),
});
export type HfSupportedFormats = z.infer<typeof HfSupportedFormatsSchema>;

export const HfSearchQuerySchema = z.object({
  search: z.string(),
  capabilities: z.array(HfCapabilitySchema),
  minParamsB: z.number().min(0).max(1000).nullable(),
  maxParamsB: z.number().min(0).max(1000).nullable(),
  minContextK: z.number().min(0).max(2048).nullable(),
  maxContextK: z.number().min(0).max(2048).nullable(),
  format: HfFormatFilterSchema,
  sort: HfSortOptionSchema,
  limit: z.number().int().min(1).max(60).optional(),
});
export type HfSearchQuery = z.infer<typeof HfSearchQuerySchema>;

export const HfModelSummarySchema = z.object({
  id: z.string().min(1),
  repoName: z.string().min(1),
  author: z.string().min(1),
  verifiedAuthor: z.boolean(),
  pipelineTag: z.string().nullable(),
  capabilities: z.array(HfCapabilitySchema),
  formats: z.array(HfNativeFormatSchema),
  baseModel: z.string().nullable(),
  likes: z.number().int().nonnegative(),
  downloads: z.number().int().nonnegative(),
  lastModified: z.string().nullable(),
  createdAt: z.string().nullable(),
  paramsBillions: z.number().nonnegative().nullable(),
  contextLength: z.number().int().positive().nullable(),
  license: z.string().nullable(),
  isGated: z.boolean(),
  isPrivate: z.boolean(),
  onDevice: z.boolean(),
  isPinned: z.boolean(),
  localSizeBytes: z.number().int().nonnegative().nullable(),
});
export type HfModelSummary = z.infer<typeof HfModelSummarySchema>;

export const HfQuantizationOptionSchema = z.object({
  id: z.string().min(1),
  filename: z.string().min(1),
  quantTag: z.string().min(1),
  format: HfNativeFormatSchema,
  sizeBytes: z.number().int().nonnegative(),
  partFilenames: z.array(z.string().min(1)).min(1),
  partCount: z.number().int().min(1),
  sha256: z.string().nullable(),
  vramEstimateGb: z.number().nonnegative(),
  ramEstimateGb: z.number().nonnegative(),
  fitStatus: VramFitStatusSchema,
  onDevice: z.boolean(),
  localPath: z.string().nullable(),
  mmprojFilename: z.string().nullable(),
});
export type HfQuantizationOption = z.infer<typeof HfQuantizationOptionSchema>;

export const HfModelDetailSchema = z.object({
  summary: HfModelSummarySchema,
  quantizations: z.array(HfQuantizationOptionSchema),
  readmeMarkdown: z.string(),
  defaultQuantId: z.string().nullable(),
});
export type HfModelDetail = z.infer<typeof HfModelDetailSchema>;

export const HfDownloadStatusSchema = z.enum([
  'idle',
  'downloading',
  'paused',
  'verifying',
  'completed',
  'cancelled',
  'error',
]);
export type HfDownloadStatus = z.infer<typeof HfDownloadStatusSchema>;

export const HfDownloadProgressSchema = z.object({
  downloadId: z.string().nullable(),
  repoId: z.string().nullable(),
  quantId: z.string().nullable(),
  filename: z.string().nullable(),
  transportUsed: HfDownloadTransportSchema,
  status: HfDownloadStatusSchema,
  currentPart: z.number().int().nonnegative(),
  totalParts: z.number().int().nonnegative(),
  downloadedBytes: z.number().int().nonnegative(),
  totalBytes: z.number().int().nonnegative().nullable(),
  speedBytesPerSec: z.number().nonnegative().nullable(),
  percent: z.number().min(0).max(100),
  sha256Verified: z.boolean(),
  localPath: z.string().nullable(),
  error: z.string().nullable(),
});
export type HfDownloadProgress = z.infer<typeof HfDownloadProgressSchema>;

export const LocalModelRecordSchema = z.object({
  id: z.string().min(1),
  repoId: z.string().min(1),
  repoName: z.string().min(1),
  author: z.string().min(1),
  verifiedAuthor: z.boolean(),
  quantTag: z.string().min(1),
  format: HfNativeFormatSchema,
  pipelineTag: z.string().nullable(),
  capabilities: z.array(HfCapabilitySchema),
  paramsBillions: z.number().nonnegative().nullable(),
  contextLength: z.number().int().positive().nullable(),
  license: z.string().nullable(),
  baseModel: z.string().nullable(),
  localPath: z.string().min(1),
  partPaths: z.array(z.string().min(1)),
  mmprojPath: z.string().nullable(),
  sizeBytes: z.number().int().nonnegative(),
  sha256: z.string().nullable(),
  isPinned: z.boolean(),
  createdAt: z.string(),
  updatedAt: z.string(),
});
export type LocalModelRecord = z.infer<typeof LocalModelRecordSchema>;

export const VramEstimateRequestSchema = z.object({
  modelSizeBytes: z.number().int().nonnegative(),
  paramsBillions: z.number().nonnegative().nullable(),
  ctxSize: z.number().int().min(256).max(1048576),
  nGpuLayers: z.number().int().min(-1).max(999),
  kvCacheTypeK: LlamaKvCacheTypeSchema,
  kvCacheTypeV: LlamaKvCacheTypeSchema,
  parallelSlots: z.number().int().min(1).max(32),
  visionEnabled: z.boolean(),
  vramBudgetPct: z.number().int().min(10).max(100),
  gpuMemoryMode: LlamaGpuMemoryModeSchema,
});
export type VramEstimateRequest = z.infer<typeof VramEstimateRequestSchema>;

export const VramEstimateResponseSchema = z.object({
  gpuMemoryGib: z.number().nonnegative(),
  totalMemoryGib: z.number().nonnegative(),
  availableVramGib: z.number().nonnegative(),
  availableRamGib: z.number().nonnegative(),
  weightsGib: z.number().nonnegative(),
  kvCacheGib: z.number().nonnegative(),
  computeOverheadGib: z.number().nonnegative(),
  visionProjectorGib: z.number().nonnegative(),
  fitStatus: VramFitStatusSchema,
  exceedsGpu: z.boolean(),
  recommendedGpuLayers: z.number().int().min(0).max(999),
});
export type VramEstimateResponse = z.infer<typeof VramEstimateResponseSchema>;

export const HfTokenStatusSchema = z.object({
  configured: z.boolean(),
  vaultLocked: z.boolean(),
  username: z.string().nullable(),
  tokenPreview: z.string().nullable(),
  verifiedAt: z.string().nullable(),
});
export type HfTokenStatus = z.infer<typeof HfTokenStatusSchema>;

export const HfDownloadSettingsSchema = z.object({
  transport: HfDownloadTransportSchema,
  modelsDir: z.string().min(1),
});
export type HfDownloadSettings = z.infer<typeof HfDownloadSettingsSchema>;

// ---------------------------------------------------------------------------
// Phase 4: Multi-threaded Chats, Branching, Split View Arena & Attachments (#16)
// ---------------------------------------------------------------------------

export const ChatExecutionModeSchema = z.enum(['sandbox', 'system']);
export type ChatExecutionMode = z.infer<typeof ChatExecutionModeSchema>;

export const ChatMessageRoleSchema = z.enum(['system', 'user', 'assistant', 'tool']);
export type ChatMessageRole = z.infer<typeof ChatMessageRoleSchema>;

export const ChatArenaSideSchema = z.enum(['primary', 'secondary']);
export type ChatArenaSide = z.infer<typeof ChatArenaSideSchema>;

export const ChatMessageStatusSchema = z.enum(['streaming', 'completed', 'stopped', 'error']);
export type ChatMessageStatus = z.infer<typeof ChatMessageStatusSchema>;

export const ChatToolCallStatusSchema = z.enum(['pending', 'running', 'completed', 'error']);
export type ChatToolCallStatus = z.infer<typeof ChatToolCallStatusSchema>;

export const ChatToolCallSchema = z.object({
  id: z.string().min(1),
  name: z.string().min(1),
  argumentsJson: z.string(),
  result: z.string().nullable(),
  status: ChatToolCallStatusSchema,
  durationMs: z.number().int().nonnegative().nullable(),
});
export type ChatToolCall = z.infer<typeof ChatToolCallSchema>;

export const ChatAttachmentKindSchema = z.enum(['image', 'code', 'text', 'pdf']);
export type ChatAttachmentKind = z.infer<typeof ChatAttachmentKindSchema>;

export const ChatAttachmentSchema = z.object({
  id: z.string().min(1),
  name: z.string().min(1),
  mimeType: z.string().min(1),
  kind: ChatAttachmentKindSchema,
  sizeBytes: z.number().int().nonnegative(),
  dataUrl: z.string().nullable(),
  textContent: z.string().nullable(),
  language: z.string().nullable(),
  lineCount: z.number().int().nonnegative().nullable(),
});
export type ChatAttachment = z.infer<typeof ChatAttachmentSchema>;

export const ChatFolderSchema = z.object({
  id: z.string().min(1),
  name: z.string().min(1).max(80),
  color: z.string().min(1).max(32),
  sortOrder: z.number().int(),
  createdAt: z.string(),
  updatedAt: z.string(),
});
export type ChatFolder = z.infer<typeof ChatFolderSchema>;

export const ChatConversationSchema = z.object({
  id: z.string().min(1),
  title: z.string().min(1).max(200),
  folderId: z.string().nullable(),
  isPinned: z.boolean(),
  modelConfigId: z.string().nullable(),
  secondaryModelConfigId: z.string().nullable(),
  splitViewEnabled: z.boolean(),
  executionMode: ChatExecutionModeSchema,
  systemPrompt: z.string().nullable(),
  activeLeafMessageId: z.string().nullable(),
  messageCount: z.number().int().nonnegative(),
  lastMessagePreview: z.string().nullable(),
  createdAt: z.string(),
  updatedAt: z.string(),
});
export type ChatConversation = z.infer<typeof ChatConversationSchema>;

export const ChatMessageSchema = z.object({
  id: z.string().min(1),
  conversationId: z.string().min(1),
  parentId: z.string().nullable(),
  role: ChatMessageRoleSchema,
  content: z.string(),
  reasoningContent: z.string().nullable(),
  toolCalls: z.array(ChatToolCallSchema),
  attachments: z.array(ChatAttachmentSchema),
  modelName: z.string().nullable(),
  arenaSide: ChatArenaSideSchema,
  promptTokens: z.number().int().nonnegative().nullable(),
  completionTokens: z.number().int().nonnegative().nullable(),
  tokensPerSec: z.number().nonnegative().nullable(),
  status: ChatMessageStatusSchema,
  errorMessage: z.string().nullable(),
  createdAt: z.string(),
});
export type ChatMessage = z.infer<typeof ChatMessageSchema>;

export const ChatConversationDetailSchema = z.object({
  conversation: ChatConversationSchema,
  messages: z.array(ChatMessageSchema),
});
export type ChatConversationDetail = z.infer<typeof ChatConversationDetailSchema>;

export const ChatSearchHitSchema = z.object({
  conversationId: z.string().min(1),
  conversationTitle: z.string(),
  messageId: z.string().min(1),
  role: ChatMessageRoleSchema,
  snippet: z.string(),
  createdAt: z.string(),
});
export type ChatSearchHit = z.infer<typeof ChatSearchHitSchema>;

export const ChatStreamStatusSchema = z.object({
  streamId: z.string().min(1),
  conversationId: z.string().min(1),
  messageId: z.string().min(1),
  arenaSide: ChatArenaSideSchema,
  modelName: z.string().nullable(),
  status: ChatMessageStatusSchema,
  content: z.string(),
  reasoningContent: z.string().nullable(),
  toolCalls: z.array(ChatToolCallSchema),
  promptTokens: z.number().int().nonnegative().nullable(),
  completionTokens: z.number().int().nonnegative().nullable(),
  tokensPerSec: z.number().nonnegative().nullable(),
  errorMessage: z.string().nullable(),
});
export type ChatStreamStatus = z.infer<typeof ChatStreamStatusSchema>;

export const ChatSendResultSchema = z.object({
  userMessage: ChatMessageSchema,
  assistantMessages: z.array(ChatMessageSchema),
  streamIds: z.array(z.string().min(1)),
});
export type ChatSendResult = z.infer<typeof ChatSendResultSchema>;

export const ChatExportFormatSchema = z.enum(['markdown', 'json']);
export type ChatExportFormat = z.infer<typeof ChatExportFormatSchema>;

export const ChatExportPayloadSchema = z.object({
  filename: z.string().min(1),
  mimeType: z.string().min(1),
  content: z.string(),
});
export type ChatExportPayload = z.infer<typeof ChatExportPayloadSchema>;

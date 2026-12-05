import type { Page } from '@playwright/test';

export interface MockVaultEntryRecord {
  id: string;
  handle: string;
  entryType: 'api_key' | 'oauth_token' | 'smtp_imap' | 'cloud_storage' | 'website_login';
  name: string;
  serviceUrl: string | null;
  createdAt: string;
  updatedAt: string;
  secrets: Record<string, string>;
}

export interface MockAuditLogRecord {
  id: number;
  actor: string;
  action: string;
  target: string | null;
  status: string;
  details: string | null;
  createdAt: string;
}

export interface MockFsPolicyRecord {
  id: string;
  rootPath: string;
  tier: 'ro' | 'rw_no_delete' | 'full';
  softDelete: boolean;
  label: string | null;
  createdAt: string;
  updatedAt: string;
}

export interface MockShadowBackupRecord {
  id: string;
  policyId: string;
  originalPath: string;
  backupPath: string;
  sizeBytes: number;
  reason: 'pre_write' | 'soft_delete';
  createdAt: string;
  restoredAt: string | null;
}

export interface MockHitlApprovalRecord {
  id: string;
  actor: string;
  dialect: 'powershell' | 'bash' | 'cmd';
  command: string;
  workingDir: string | null;
  riskLevel: 'read' | 'write' | 'network' | 'destructive';
  reasons: string[];
  status: 'pending' | 'approved' | 'rejected' | 'expired';
  decisionNote: string | null;
  createdAt: string;
  decidedAt: string | null;
}

export interface MockTauriState {
  preferences: {
    uiLanguage: 'pl' | 'en';
    aiLanguage: 'auto' | 'pl' | 'en';
  };
  sidebarLayout: {
    order: string[];
    hiddenIds: string[];
    collapsed: boolean;
  };
  appSettings: {
    theme: 'dark' | 'light';
    computeBackend: 'auto' | 'cuda' | 'vulkan' | 'rocm' | 'metal' | 'cpu';
    vramLimitGb: number | null;
  };
  vault: {
    locked: boolean;
    protectionMode: 'os_keychain' | 'master_password' | 'windows_hello';
    masterPassword: string | null;
    windowsHelloAvailable: boolean;
    nextEntryId: number;
    entries: MockVaultEntryRecord[];
  };
  fsPolicies: {
    nextPolicyId: number;
    rules: MockFsPolicyRecord[];
    backups: MockShadowBackupRecord[];
    ntfsDenyDelete: Record<string, boolean>;
  };
  hitl: {
    nextApprovalId: number;
    approvals: MockHitlApprovalRecord[];
  };
  sandbox: {
    config: {
      preferredBackend: 'auto' | 'docker' | 'podman' | 'wsl2' | 'windows_native';
      memoryLimitMb: number;
      cpuLimitPercent: number;
      maxProcesses: number;
      timeoutSeconds: number;
      networkEnabled: boolean;
      containerImage: string;
    };
    nextRunId: number;
  };
  llama: {
    installedBinaries: Array<{
      backend: 'cuda' | 'vulkan' | 'rocm' | 'metal' | 'cpu';
      versionTag: string;
      assetName: string;
      binaryPath: string;
      sha256: string;
      installedAt: string;
      updatedAt: string;
      existsOnDisk: boolean;
    }>;
    nextConfigId: number;
    configs: Array<{
      id: string;
      name: string;
      role: 'chat' | 'embedding' | 'vision' | 'image_gen' | 'video_gen' | 'custom';
      modelPath: string;
      backend: 'auto' | 'cuda' | 'vulkan' | 'rocm' | 'metal' | 'cpu';
      ctxSize: number;
      nGpuLayers: number;
      flashAttn: 'auto' | 'on' | 'off';
      kvCacheTypeK: 'f16' | 'q8_0' | 'q4_0';
      kvCacheTypeV: 'f16' | 'q8_0' | 'q4_0';
      promptCaching: boolean;
      chatTemplate: string | null;
      samplingPreset: 'balanced' | 'precise' | 'creative' | 'coding' | 'custom';
      temperature: number;
      topP: number;
      topK: number;
      repeatPenalty: number;
      parallelSlots: number;
      port: number | null;
      repoId: string | null;
      quantTag: string | null;
      vramBudgetPct: number;
      gpuMemoryMode: 'default' | 'balanced' | 'max_vram' | 'cpu_offload';
      visionEnabled: boolean;
      mmprojPath: string | null;
      speculativeDecoding: 'off' | 'auto';
      batchSize: number | null;
      ubatchSize: number | null;
      tensorParallelism: boolean;
      reasoningBudget: number | null;
      reasoningBudgetMessage: string | null;
      mmapMode: 'auto' | 'mmap' | 'mlock' | 'none';
      checkpoints: number | null;
      cacheRamMb: number | null;
      extraArgs: string | null;
      alwaysLoadWithSettings: boolean;
      targetTab: 'chats' | 'agents' | 'images' | 'video' | 'rag' | 'models';
      assignedModules: Array<'chats' | 'agents' | 'images' | 'video' | 'rag'>;
      createdAt: string;
      updatedAt: string;
    }>;
    runningSlots: Record<
      string,
      {
        port: number;
        pid: number;
        logs: string[];
      }
    >;
    installProgress: {
      active: boolean;
      backend: 'cuda' | 'vulkan' | 'rocm' | 'metal' | 'cpu' | null;
      versionTag: string | null;
      stage:
        | 'idle'
        | 'checking'
        | 'downloading_binary'
        | 'verifying_binary'
        | 'extracting_binary'
        | 'downloading_cudart'
        | 'verifying_cudart'
        | 'extracting_cudart'
        | 'finalizing'
        | 'completed'
        | 'error';
      assetName: string | null;
      downloadedBytes: number;
      totalBytes: number | null;
      percent: number;
      speedBytesPerSec: number | null;
      stepIndex: number;
      stepCount: number;
      message: string | null;
    };
  };
  hf: {
    downloadSettings: {
      transport: 'auto' | 'http' | 'xet';
      modelsDir: string;
    };
    token: {
      configured: boolean;
      username: string | null;
      tokenPreview: string | null;
      verifiedAt: string | null;
    };
    localModels: Array<{
      id: string;
      repoId: string;
      repoName: string;
      author: string;
      verifiedAuthor: boolean;
      quantTag: string;
      format: 'gguf' | 'mlx';
      pipelineTag: string | null;
      capabilities: Array<
        'text' | 'reasoning' | 'vision' | 'audio' | 'embeddings' | 'image_gen' | 'video_gen'
      >;
      paramsBillions: number | null;
      contextLength: number | null;
      license: string | null;
      baseModel: string | null;
      localPath: string;
      partPaths: string[];
      mmprojPath: string | null;
      sizeBytes: number;
      sha256: string | null;
      isPinned: boolean;
      createdAt: string;
      updatedAt: string;
    }>;
    nextLocalId: number;
    nextDownloadId: number;
    downloads: Array<{
      downloadId: string | null;
      repoId: string | null;
      quantId: string | null;
      filename: string | null;
      transportUsed: 'auto' | 'http' | 'xet';
      status: 'idle' | 'downloading' | 'paused' | 'verifying' | 'completed' | 'cancelled' | 'error';
      currentPart: number;
      totalParts: number;
      downloadedBytes: number;
      totalBytes: number | null;
      speedBytesPerSec: number | null;
      percent: number;
      sha256Verified: boolean;
      localPath: string | null;
      error: string | null;
      pollsRemaining?: number;
    }>;
    downloadProgress: {
      downloadId: string | null;
      repoId: string | null;
      quantId: string | null;
      filename: string | null;
      transportUsed: 'auto' | 'http' | 'xet';
      status: 'idle' | 'downloading' | 'paused' | 'verifying' | 'completed' | 'cancelled' | 'error';
      currentPart: number;
      totalParts: number;
      downloadedBytes: number;
      totalBytes: number | null;
      speedBytesPerSec: number | null;
      percent: number;
      sha256Verified: boolean;
      localPath: string | null;
      error: string | null;
    };
  };
  chats: {
    nextFolderId: number;
    nextConvId: number;
    nextMsgId: number;
    nextStreamId: number;
    folders: Array<{
      id: string;
      name: string;
      color: string;
      sortOrder: number;
      createdAt: string;
      updatedAt: string;
    }>;
    conversations: Array<{
      id: string;
      title: string;
      folderId: string | null;
      isPinned: boolean;
      modelConfigId: string | null;
      secondaryModelConfigId: string | null;
      splitViewEnabled: boolean;
      executionMode: 'sandbox' | 'system';
      systemPrompt: string | null;
      activeLeafMessageId: string | null;
      messageCount: number;
      lastMessagePreview: string | null;
      createdAt: string;
      updatedAt: string;
    }>;
    messages: Array<{
      id: string;
      conversationId: string;
      parentId: string | null;
      role: 'system' | 'user' | 'assistant' | 'tool';
      content: string;
      reasoningContent: string | null;
      toolCalls: Array<{
        id: string;
        name: string;
        argumentsJson: string;
        result: string | null;
        status: 'pending' | 'running' | 'completed' | 'error';
        durationMs: number | null;
      }>;
      attachments: Array<{
        id: string;
        name: string;
        mimeType: string;
        kind: 'image' | 'code' | 'text' | 'pdf';
        sizeBytes: number;
        dataUrl: string | null;
        textContent: string | null;
        language: string | null;
        lineCount: number | null;
      }>;
      modelName: string | null;
      arenaSide: 'primary' | 'secondary';
      promptTokens: number | null;
      completionTokens: number | null;
      tokensPerSec: number | null;
      status: 'streaming' | 'completed' | 'stopped' | 'error';
      errorMessage: string | null;
      createdAt: string;
    }>;
  };
  auditLogs: MockAuditLogRecord[];
  invokedCommands: Array<{ cmd: string; args: Record<string, unknown> }>;
}

export interface TauriMockOverrides {
  uiLanguage?: 'pl' | 'en';
  theme?: 'dark' | 'light';
  windowsHelloAvailable?: boolean;
  initialShadowBackups?: MockShadowBackupRecord[];
}

/**
 * Installs a deterministic, stateful Tauri v2 IPC mock (`window.__TAURI_INTERNALS__`)
 * before the desktop React bundle boots. State persists in `sessionStorage` so E2E
 * tests can verify full persistence across `page.reload()`.
 */
export async function installTauriMock(
  page: Page,
  overrides: TauriMockOverrides = {},
): Promise<void> {
  await page.addInitScript((opts: TauriMockOverrides) => {
    const STORAGE_KEY = '__myagent_e2e_mock_state__';

    const defaultState: MockTauriState = {
      preferences: {
        uiLanguage: opts.uiLanguage ?? 'pl',
        aiLanguage: 'auto',
      },
      sidebarLayout: {
        order: [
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
        ],
        hiddenIds: [],
        collapsed: false,
      },
      appSettings: {
        theme: opts.theme ?? 'dark',
        computeBackend: 'auto',
        vramLimitGb: null,
      },
      vault: {
        locked: false,
        protectionMode: 'os_keychain',
        masterPassword: null,
        windowsHelloAvailable: opts.windowsHelloAvailable ?? true,
        nextEntryId: 1,
        entries: [],
      },
      fsPolicies: {
        nextPolicyId: 1,
        rules: [],
        backups: opts.initialShadowBackups ?? [],
        ntfsDenyDelete: {},
      },
      hitl: {
        nextApprovalId: 1,
        approvals: [],
      },
      sandbox: {
        config: {
          preferredBackend: 'auto',
          memoryLimitMb: 512,
          cpuLimitPercent: 50,
          maxProcesses: 32,
          timeoutSeconds: 30,
          networkEnabled: false,
          containerImage: 'alpine:3.20',
        },
        nextRunId: 1,
      },
      llama: {
        installedBinaries: [],
        nextConfigId: 1,
        configs: [],
        runningSlots: {},
        installProgress: {
          active: false,
          backend: null,
          versionTag: null,
          stage: 'idle',
          assetName: null,
          downloadedBytes: 0,
          totalBytes: null,
          percent: 0,
          speedBytesPerSec: null,
          stepIndex: 0,
          stepCount: 0,
          message: null,
        },
      },
      hf: {
        downloadSettings: {
          transport: 'auto',
          modelsDir: 'C:\\Users\\Test\\AppData\\Roaming\\MyAgent\\models',
        },
        token: {
          configured: false,
          username: null,
          tokenPreview: null,
          verifiedAt: null,
        },
        localModels: [],
        nextLocalId: 1,
        nextDownloadId: 1,
        downloads: [],
        downloadProgress: {
          downloadId: null,
          repoId: null,
          quantId: null,
          filename: null,
          transportUsed: 'auto',
          status: 'idle',
          currentPart: 0,
          totalParts: 0,
          downloadedBytes: 0,
          totalBytes: null,
          speedBytesPerSec: null,
          percent: 0,
          sha256Verified: false,
          localPath: null,
          error: null,
        },
      },
      chats: {
        nextFolderId: 1,
        nextConvId: 1,
        nextMsgId: 1,
        nextStreamId: 1,
        folders: [],
        conversations: [],
        messages: [],
      },
      auditLogs: [],
      invokedCommands: [],
    };

    const loadState = (): MockTauriState => {
      try {
        const raw = window.sessionStorage.getItem(STORAGE_KEY);
        if (raw) {
          return JSON.parse(raw) as MockTauriState;
        }
      } catch {
        // Fallback to default state.
      }
      window.sessionStorage.setItem(STORAGE_KEY, JSON.stringify(defaultState));
      return structuredClone(defaultState);
    };

    const saveState = (next: MockTauriState) => {
      window.sessionStorage.setItem(STORAGE_KEY, JSON.stringify(next));
      (window as unknown as { __MYAGENT_MOCK_STATE__?: MockTauriState }).__MYAGENT_MOCK_STATE__ =
        next;
    };

    const state = loadState();
    saveState(state);

    const makeVaultStatus = () => ({
      locked: state.vault.locked,
      protectionMode: state.vault.protectionMode,
      entryCount: state.vault.entries.length,
      windowsHelloAvailable: state.vault.windowsHelloAvailable,
    });

    const appendAudit = (
      actor: string,
      action: string,
      target: string | null,
      status: string,
      details: string | null,
    ) => {
      const nextId = state.auditLogs.length > 0 ? state.auditLogs[0].id + 1 : 1;
      state.auditLogs.unshift({
        id: nextId,
        actor,
        action,
        target,
        status,
        details,
        createdAt: '2026-12-03 15:00:00',
      });
    };

    const invoke = async (cmd: string, args: Record<string, unknown> = {}): Promise<unknown> => {
      state.invokedCommands.push({ cmd, args: structuredClone(args) });

      switch (cmd) {
        case 'get_bootstrap_info':
          return {
            dataDir: 'C:\\Users\\Test\\AppData\\Roaming\\MyAgent',
            dbPath: 'C:\\Users\\Test\\AppData\\Roaming\\MyAgent\\myagent.db',
            sidecar: {
              running: true,
              port: 48291,
              pid: 4242,
              restartCount: 0,
              lastError: null,
            },
          };

        case 'ping_engine':
          return {
            status: 'ok',
            version: '0.1.0',
            pid: 4242,
            uptimeSeconds: 12,
            dataDir: 'C:\\Users\\Test\\AppData\\Roaming\\MyAgent',
            timestamp: '2026-12-03T15:00:00.000Z',
          };

        case 'get_hardware_telemetry':
          return {
            cpuUsagePercent: 24.5,
            cpuTemperatureCelsius: 54.0,
            cpuTemperatureSource: 'hwinfo',
            ramUsedMb: 16384,
            ramTotalMb: 65536,
            gpus: [
              {
                name: 'NVIDIA GeForce RTX 4090',
                utilizationPercent: 42.0,
                vramUsedMb: 6144,
                vramTotalMb: 24576,
                temperatureCelsius: 62.0,
                source: 'nvidia-smi',
              },
            ],
            sampledAtEpochMs: Date.now(),
          };

        case 'get_language_preferences':
          return structuredClone(state.preferences);

        case 'set_language_preferences': {
          const prefs = args.preferences as MockTauriState['preferences'];
          state.preferences = structuredClone(prefs);
          saveState(state);
          return structuredClone(state.preferences);
        }

        case 'get_sidebar_layout':
          return structuredClone(state.sidebarLayout);

        case 'set_sidebar_layout': {
          const layout = args.layout as MockTauriState['sidebarLayout'];
          state.sidebarLayout = structuredClone(layout);
          saveState(state);
          return structuredClone(state.sidebarLayout);
        }

        case 'get_app_settings':
          return structuredClone(state.appSettings);

        case 'set_app_settings': {
          const settings = args.settings as MockTauriState['appSettings'];
          state.appSettings = structuredClone(settings);
          saveState(state);
          return structuredClone(state.appSettings);
        }

        case 'get_vault_status':
          return makeVaultStatus();

        case 'list_vault_entries':
          return state.vault.entries.map((entry) => ({
            id: entry.id,
            handle: entry.handle,
            entryType: entry.entryType,
            name: entry.name,
            serviceUrl: entry.serviceUrl,
            createdAt: entry.createdAt,
            updatedAt: entry.updatedAt,
          }));

        case 'create_vault_entry': {
          if (state.vault.locked) {
            throw new Error('Vault is locked');
          }
          const input = args.input as {
            entryType: MockVaultEntryRecord['entryType'];
            name: string;
            serviceUrl: string | null;
            secrets: Record<string, string>;
          };
          const existingIds = new Set(state.vault.entries.map((entry) => entry.id));
          let seq = state.vault.nextEntryId;
          while (existingIds.has(`entry-${seq}`)) {
            seq += 1;
          }
          const id = `entry-${seq}`;
          state.vault.nextEntryId = seq + 1;
          const now = '2026-12-03 15:00:00';
          const record: MockVaultEntryRecord = {
            id,
            handle: `vault://${id}`,
            entryType: input.entryType,
            name: input.name.trim(),
            serviceUrl: input.serviceUrl,
            createdAt: now,
            updatedAt: now,
            secrets: structuredClone(input.secrets),
          };
          state.vault.entries.unshift(record);
          appendAudit('user', 'vault.create', record.handle, 'ok', record.entryType);
          saveState(state);
          return {
            id: record.id,
            handle: record.handle,
            entryType: record.entryType,
            name: record.name,
            serviceUrl: record.serviceUrl,
            createdAt: record.createdAt,
            updatedAt: record.updatedAt,
          };
        }

        case 'delete_vault_entry': {
          if (state.vault.locked) {
            throw new Error('Vault is locked');
          }
          const id = String(args.id ?? '');
          const idx = state.vault.entries.findIndex((entry) => entry.id === id);
          if (idx === -1) {
            throw new Error(`Vault entry not found: ${id}`);
          }
          state.vault.entries.splice(idx, 1);
          appendAudit('user', 'vault.delete', `vault://${id}`, 'ok', null);
          saveState(state);
          return null;
        }

        case 'lock_vault':
          state.vault.locked = true;
          appendAudit('user', 'vault.lock', null, 'ok', null);
          saveState(state);
          return makeVaultStatus();

        case 'unlock_vault': {
          if (state.vault.protectionMode === 'master_password') {
            const password = args.masterPassword as string | null;
            if (!password || password !== state.vault.masterPassword) {
              appendAudit('user', 'vault.unlock', null, 'denied', 'invalid_master_password');
              saveState(state);
              throw new Error(
                'Authentication failed: invalid master password or verification rejected',
              );
            }
          }
          state.vault.locked = false;
          appendAudit('user', 'vault.unlock', null, 'ok', state.vault.protectionMode);
          saveState(state);
          return makeVaultStatus();
        }

        case 'list_audit_logs': {
          const limit =
            typeof args.limit === 'number' ? Math.max(1, Math.min(500, args.limit)) : 50;
          return structuredClone(state.auditLogs.slice(0, limit));
        }

        case 'scrub_text': {
          const rawText = String(args.text ?? '');
          const channel = String(args.channel ?? 'llm_prompt');
          let scrubbed = rawText;
          let redactionCount = 0;
          const categories = new Set<string>();
          const handles = new Set<string>();

          if (!state.vault.locked) {
            for (const entry of state.vault.entries) {
              for (const [field, value] of Object.entries(entry.secrets)) {
                if (field === 'username' || value.length < 4) continue;
                if (scrubbed.includes(value)) {
                  const parts = scrubbed.split(value);
                  redactionCount += parts.length - 1;
                  scrubbed = parts.join(`[REDACTED:${entry.handle}]`);
                  categories.add('vault_secret');
                  handles.add(entry.handle);
                }
              }
            }
          }

          const openaiRe = /\bsk-(?:proj-|svcacct-|live-)?[A-Za-z0-9_-]{20,}\b/g;
          scrubbed = scrubbed.replace(openaiRe, () => {
            redactionCount += 1;
            categories.add('openai_key');
            return '[REDACTED:openai_key]';
          });

          if (redactionCount > 0) {
            appendAudit(
              'user',
              'scrubber.redact',
              channel,
              'ok',
              `count=${redactionCount};categories=${Array.from(categories).sort().join(',')}`,
            );
            saveState(state);
          }

          return {
            scrubbedText: scrubbed,
            redactionCount,
            matchedCategories: Array.from(categories).sort(),
            matchedVaultHandles: Array.from(handles).sort(),
          };
        }

        case 'list_fs_policies':
          return structuredClone(state.fsPolicies.rules);

        case 'upsert_fs_policy': {
          const rootPath = String(args.rootPath ?? '').trim();
          const tier = args.tier as MockFsPolicyRecord['tier'];
          const softDelete = Boolean(args.softDelete);
          const label =
            typeof args.label === 'string' && args.label.trim() ? args.label.trim() : null;
          const now = '2026-12-03 18:45:00';
          const existing = state.fsPolicies.rules.find(
            (r) => r.rootPath.toLowerCase() === rootPath.toLowerCase(),
          );
          if (existing) {
            existing.tier = tier;
            existing.softDelete = softDelete;
            existing.label = label;
            existing.updatedAt = now;
            appendAudit('user', 'fs.policy.update', existing.rootPath, 'ok', tier);
            saveState(state);
            return structuredClone(existing);
          }
          const existingIds = new Set(state.fsPolicies.rules.map((r) => r.id));
          let seq = state.fsPolicies.nextPolicyId;
          while (existingIds.has(`policy-${seq}`)) {
            seq += 1;
          }
          const id = `policy-${seq}`;
          state.fsPolicies.nextPolicyId = seq + 1;
          const created: MockFsPolicyRecord = {
            id,
            rootPath,
            tier,
            softDelete,
            label,
            createdAt: now,
            updatedAt: now,
          };
          state.fsPolicies.rules.push(created);
          appendAudit('user', 'fs.policy.add', rootPath, 'ok', tier);
          saveState(state);
          return structuredClone(created);
        }

        case 'delete_fs_policy': {
          const id = String(args.id ?? '');
          const idx = state.fsPolicies.rules.findIndex((r) => r.id === id);
          if (idx === -1) {
            throw new Error(`Policy not found: ${id}`);
          }
          if (state.fsPolicies.ntfsDenyDelete[id]) {
            throw new Error(
              'Disable Windows NTFS DENY Delete protection before removing this folder policy',
            );
          }
          const removed = state.fsPolicies.rules[idx];
          state.fsPolicies.rules.splice(idx, 1);
          appendAudit('user', 'fs.policy.delete', removed.rootPath, 'ok', removed.tier);
          saveState(state);
          return null;
        }

        case 'list_shadow_backups': {
          const limit =
            typeof args.limit === 'number' ? Math.max(1, Math.min(500, args.limit)) : 50;
          return structuredClone(state.fsPolicies.backups.slice(0, limit));
        }

        case 'restore_shadow_backup': {
          const backupId = String(args.backupId ?? '');
          const backup = state.fsPolicies.backups.find((b) => b.id === backupId);
          if (!backup) {
            throw new Error(`Shadow backup not found: ${backupId}`);
          }
          backup.restoredAt = '2026-12-03 18:46:00';
          appendAudit('user', 'fs.backup.restore', backup.originalPath, 'ok', backup.id);
          saveState(state);
          return structuredClone(backup);
        }

        case 'get_fs_policy_ntfs_deny_delete': {
          const policyId = String(args.policyId ?? '');
          const rule = state.fsPolicies.rules.find((r) => r.id === policyId);
          if (!rule) {
            throw new Error(`Policy not found: ${policyId}`);
          }
          const active = Boolean(state.fsPolicies.ntfsDenyDelete[policyId]);
          return {
            supported: true,
            policyId: rule.id,
            rootPath: rule.rootPath,
            denyDeleteActive: active,
            details: active ? 'Windows NTFS DENY (DE,DC) ACE active' : 'No DENY Delete ACE',
          };
        }

        case 'set_fs_policy_ntfs_deny_delete': {
          const policyId = String(args.policyId ?? '');
          const enabled = Boolean(args.enabled);
          const rule = state.fsPolicies.rules.find((r) => r.id === policyId);
          if (!rule) {
            throw new Error(`Policy not found: ${policyId}`);
          }
          if (enabled && rule.tier === 'full') {
            throw new Error(
              'NTFS DENY Delete is only applicable to RO or RW-NoDelete policy folders',
            );
          }
          state.fsPolicies.ntfsDenyDelete[policyId] = enabled;
          appendAudit(
            'user',
            enabled ? 'fs.acl.deny_delete_enable' : 'fs.acl.deny_delete_disable',
            rule.rootPath,
            'ok',
            rule.tier,
          );
          saveState(state);
          return {
            supported: true,
            policyId: rule.id,
            rootPath: rule.rootPath,
            denyDeleteActive: enabled,
            details: enabled
              ? 'Applied Windows NTFS DENY (OI)(CI)(DE,DC) ACE'
              : 'Removed app-owned Windows NTFS DENY (OI)(CI)(DE,DC) ACE',
          };
        }

        case 'submit_shell_command':
        case 'evaluate_shell_command': {
          const dialect = args.dialect as MockHitlApprovalRecord['dialect'];
          const rawCommand = String(args.command ?? '').trim();
          const workingDir =
            typeof args.workingDir === 'string' && args.workingDir.trim()
              ? args.workingDir.trim()
              : null;

          const matchedRule = workingDir
            ? state.fsPolicies.rules.find((r) =>
                workingDir.toLowerCase().startsWith(r.rootPath.toLowerCase()),
              )
            : undefined;
          const effectivePolicyTier = matchedRule?.tier ?? null;

          const lower = rawCommand.toLowerCase();
          let riskLevel: MockHitlApprovalRecord['riskLevel'] = 'read';
          const reasons: string[] = [];
          const detectedCommands: string[] = [];

          if (
            lower.includes('remove-item') ||
            /\brm\b/.test(lower) ||
            /\bdel\b/.test(lower) ||
            lower.includes('git clean -fd') ||
            lower.includes('format-volume')
          ) {
            riskLevel = 'destructive';
            reasons.push('destructive_command:remove-item');
            detectedCommands.push('remove-item');
          } else if (lower.includes('curl') || lower.includes('invoke-webrequest')) {
            riskLevel = 'network';
            reasons.push('network_command:curl');
            detectedCommands.push('curl');
          } else if (lower.includes('new-item') || lower.includes('set-content')) {
            riskLevel = 'write';
            reasons.push('write_command:set-content');
            detectedCommands.push('set-content');
          } else {
            detectedCommands.push(lower.split(/\s+/)[0] ?? 'cmd');
          }

          let decision: 'allow' | 'require_approval' | 'block' = 'allow';
          if (effectivePolicyTier === 'ro' && riskLevel !== 'read') {
            decision = 'block';
            reasons.push('ro_policy_blocks_mutation');
          } else if (effectivePolicyTier === 'rw_no_delete' && riskLevel === 'destructive') {
            decision = 'block';
            reasons.push('rw_no_delete_blocks_delete');
          } else if (riskLevel === 'network' || riskLevel === 'destructive') {
            decision = 'require_approval';
          }

          const assessment = {
            command: rawCommand,
            dialect,
            workingDir,
            effectivePolicyTier,
            riskLevel,
            decision,
            reasons,
            detectedCommands,
          };

          if (cmd === 'evaluate_shell_command') {
            return assessment;
          }

          let approval: MockHitlApprovalRecord | null = null;
          if (decision === 'require_approval') {
            const id = `hitl-${state.hitl.nextApprovalId}`;
            state.hitl.nextApprovalId += 1;
            approval = {
              id,
              actor: 'user',
              dialect,
              command: rawCommand,
              workingDir,
              riskLevel,
              reasons,
              status: 'pending',
              decisionNote: null,
              createdAt: '2026-12-03 20:30:00',
              decidedAt: null,
            };
            state.hitl.approvals.unshift(approval);
            appendAudit('user', 'command.hitl_queued', rawCommand, 'pending', reasons.join(','));
          } else {
            appendAudit(
              'user',
              'command.evaluate',
              rawCommand,
              decision === 'block' ? 'denied' : 'ok',
              reasons.join(','),
            );
          }
          saveState(state);
          return { assessment, approval };
        }

        case 'list_hitl_approvals': {
          const statusFilter =
            typeof args.statusFilter === 'string' && args.statusFilter ? args.statusFilter : null;
          const limit =
            typeof args.limit === 'number' ? Math.max(1, Math.min(200, args.limit)) : 50;
          const filtered = statusFilter
            ? state.hitl.approvals.filter((a) => a.status === statusFilter)
            : state.hitl.approvals;
          return structuredClone(filtered.slice(0, limit));
        }

        case 'decide_hitl_approval': {
          const approvalId = String(args.approvalId ?? '');
          const approved = Boolean(args.approved);
          const req = state.hitl.approvals.find((a) => a.id === approvalId);
          if (!req || req.status !== 'pending') {
            throw new Error(`HITL approval '${approvalId}' cannot be decided`);
          }
          req.status = approved ? 'approved' : 'rejected';
          req.decidedAt = '2026-12-03 20:31:00';
          appendAudit(
            'user',
            approved ? 'command.hitl_approve' : 'command.hitl_reject',
            req.command,
            req.status,
            req.id,
          );
          saveState(state);
          return structuredClone(req);
        }

        case 'get_sandbox_environment':
          return {
            platform: 'windows',
            recommendedBackend: 'windows_native',
            backends: [
              {
                backend: 'docker',
                available: false,
                version: null,
                details: 'Docker daemon not running',
              },
              {
                backend: 'podman',
                available: false,
                version: null,
                details: 'Podman CLI not installed',
              },
              {
                backend: 'wsl2',
                available: true,
                version: 'WSL2 (Ubuntu)',
                details: 'WSL2 Linux kernel available',
              },
              {
                backend: 'windows_native',
                available: true,
                version: 'AppContainer + Job Objects',
                details: 'Zero-config Windows kernel isolation (no Docker required)',
              },
            ],
          };

        case 'get_sandbox_config':
          return structuredClone(state.sandbox.config);

        case 'set_sandbox_config': {
          const next = args.config as MockTauriState['sandbox']['config'];
          state.sandbox.config = structuredClone(next);
          appendAudit(
            'user',
            'sandbox.config.update',
            next.preferredBackend,
            'ok',
            `mem=${next.memoryLimitMb}MB;cpu=${next.cpuLimitPercent}%;net=${next.networkEnabled}`,
          );
          saveState(state);
          return structuredClone(state.sandbox.config);
        }

        case 'run_sandbox_command': {
          const command = String(args.command ?? '').trim();
          const mounts = (args.mounts ?? []) as Array<{
            hostPath: string;
            containerPath: string;
            mode: 'ro' | 'rw';
          }>;
          for (const m of mounts) {
            const matched = state.fsPolicies.rules.find(
              (r) => r.rootPath.toLowerCase() === m.hostPath.toLowerCase(),
            );
            if (!matched) {
              throw new Error(
                `Sandbox mount denied: host path is not covered by any configured folder policy: ${m.hostPath}`,
              );
            }
            if (m.mode === 'rw' && matched.tier !== 'full') {
              throw new Error(
                `Sandbox mount denied: :rw mount requires 'full' folder policy (got '${matched.tier}')`,
              );
            }
          }
          const runSeq = state.sandbox.nextRunId++;
          const runId = `sbx-mock-${runSeq}`;
          const cfg =
            (args.configOverride as MockTauriState['sandbox']['config'] | null) ??
            state.sandbox.config;
          const backendUsed =
            cfg.preferredBackend === 'auto' ? 'windows_native' : cfg.preferredBackend;
          appendAudit(
            'user',
            'sandbox.execute',
            command,
            'ok',
            `run_id=${runId};backend=${backendUsed}`,
          );
          saveState(state);
          return {
            runId,
            backendUsed,
            exitCode: 0,
            timedOut: false,
            stdout: `sandbox_out: ${command}\n`,
            stderr: '',
            durationMs: 42,
            scratchDir: `C:\\Temp\\myagent-sandboxes\\${runId}`,
            networkEnabled: cfg.networkEnabled,
            mountsApplied: mounts,
          };
        }

        case 'get_llama_binary_status':
          return {
            recommendedBackend: 'cuda',
            supportedBackends: ['cuda', 'vulkan', 'cpu'],
            detectedGpuSummary: 'NVIDIA GeForce RTX 4090',
            installedBinaries: structuredClone(state.llama.installedBinaries),
            latestRelease: null,
          };

        case 'check_llama_binary_updates': {
          const backend = String(args.backend ?? 'cuda') as
            'cuda' | 'vulkan' | 'rocm' | 'metal' | 'cpu';
          const installed = state.llama.installedBinaries.find((b) => b.backend === backend);
          return {
            backend,
            versionTag: 'b5120',
            assetName: `llama-b5120-bin-win-${backend}-x64.zip`,
            downloadUrl: `https://github.com/ggml-org/llama.cpp/releases/download/b5120/llama-b5120-bin-win-${backend}-x64.zip`,
            expectedSha256: 'a'.repeat(64),
            sizeBytes: 98_500_000,
            updateAvailable: installed?.versionTag !== 'b5120',
          };
        }

        case 'get_llama_install_progress':
          return structuredClone(state.llama.installProgress);

        case 'install_llama_binary': {
          const backend = String(args.backend ?? 'cuda') as
            'cuda' | 'vulkan' | 'rocm' | 'metal' | 'cpu';
          const now = '2026-12-04 01:25:00';
          const rec = {
            backend,
            versionTag: 'b5120',
            assetName: `llama-b5120-bin-win-${backend}-x64.zip`,
            binaryPath: `C:\\Users\\Test\\AppData\\Roaming\\MyAgent\\binaries\\llama-server\\${backend}\\b5120\\llama-server.exe`,
            sha256: 'a'.repeat(64),
            installedAt: now,
            updatedAt: now,
            existsOnDisk: true,
          };
          const idx = state.llama.installedBinaries.findIndex((b) => b.backend === backend);
          if (idx >= 0) {
            state.llama.installedBinaries[idx] = rec;
          } else {
            state.llama.installedBinaries.push(rec);
          }
          state.llama.installProgress = {
            active: false,
            backend,
            versionTag: 'b5120',
            stage: 'completed',
            assetName: rec.assetName,
            downloadedBytes: 98_500_000,
            totalBytes: 98_500_000,
            percent: 100,
            speedBytesPerSec: null,
            stepIndex: backend === 'cuda' ? 2 : 1,
            stepCount: backend === 'cuda' ? 2 : 1,
            message: null,
          };
          appendAudit('user', 'llama.binary.install', rec.assetName, 'ok', `backend=${backend}`);
          saveState(state);
          return structuredClone(rec);
        }

        case 'list_llama_model_configs':
          return structuredClone(state.llama.configs);

        case 'upsert_llama_model_config': {
          const rawInput = args.input as Partial<MockTauriState['llama']['configs'][number]> & {
            id?: string | null;
          };
          const input = {
            repoId: null,
            quantTag: null,
            vramBudgetPct: 95,
            gpuMemoryMode: 'default' as const,
            visionEnabled: false,
            mmprojPath: null,
            speculativeDecoding: 'off' as const,
            batchSize: null,
            ubatchSize: null,
            tensorParallelism: false,
            reasoningBudget: null,
            reasoningBudgetMessage: null,
            mmapMode: 'auto' as const,
            checkpoints: null,
            cacheRamMb: null,
            extraArgs: null,
            alwaysLoadWithSettings: true,
            targetTab: 'chats' as const,
            assignedModules: ['chats' as const],
            ...rawInput,
          } as MockTauriState['llama']['configs'][number] & { id?: string | null };
          const now = '2026-12-04 01:26:00';
          const existingIdx = input.id
            ? state.llama.configs.findIndex((c) => c.id === input.id)
            : -1;
          if (existingIdx >= 0) {
            const updated = {
              ...state.llama.configs[existingIdx],
              ...input,
              id: state.llama.configs[existingIdx].id,
              updatedAt: now,
            };
            state.llama.configs[existingIdx] = updated;
            saveState(state);
            return structuredClone(updated);
          }
          const existingIds = new Set(state.llama.configs.map((c) => c.id));
          let seq = state.llama.nextConfigId;
          while (existingIds.has(`slot-${seq}`)) {
            seq += 1;
          }
          const id = `slot-${seq}`;
          state.llama.nextConfigId = seq + 1;
          const created = {
            ...input,
            id,
            createdAt: now,
            updatedAt: now,
          };
          state.llama.configs.push(created);
          appendAudit('user', 'llama.config.upsert', created.name, 'ok', `role=${created.role}`);
          saveState(state);
          return structuredClone(created);
        }

        case 'delete_llama_model_config': {
          const configId = String(args.configId ?? '');
          delete state.llama.runningSlots[configId];
          state.llama.configs = state.llama.configs.filter((c) => c.id !== configId);
          saveState(state);
          return null;
        }

        case 'list_llama_slots': {
          return state.llama.configs.map((cfg) => {
            const running = state.llama.runningSlots[cfg.id];
            const resolvedBackend = cfg.backend === 'auto' ? 'cuda' : cfg.backend;
            return {
              configId: cfg.id,
              name: cfg.name,
              role: cfg.role,
              backend: resolvedBackend,
              state: running ? 'running' : 'stopped',
              port: running ? running.port : cfg.port,
              pid: running ? running.pid : null,
              endpointUrl: running ? `http://127.0.0.1:${running.port}` : null,
              startedAtEpochMs: running ? 1733275000000 : null,
              lastError: null,
              metrics: {
                promptTokensPerSec: running ? 320.5 : null,
                predictedTokensPerSec: running ? 58.4 : null,
                kvCacheUsedTokens: running ? Math.round(cfg.ctxSize * 0.25) : 0,
                kvCacheTotalTokens: cfg.ctxSize,
                kvCacheUsagePercent: running ? 25.0 : 0,
                vramUsedMb: 6144,
                vramTotalMb: 24576,
                activeRequests: running ? 1 : 0,
                healthOk: Boolean(running),
              },
              recentLogs: running ? running.logs : [],
            };
          });
        }

        case 'start_llama_slot': {
          const configId = String(args.configId ?? '');
          const cfg = state.llama.configs.find((c) => c.id === configId);
          if (!cfg) {
            throw new Error(`Model config not found: ${configId}`);
          }
          if (state.llama.installedBinaries.length === 0) {
            throw new Error('no installed llama-server binary; install one first');
          }
          const idx = state.llama.configs.findIndex((c) => c.id === configId);
          const port = cfg.port ?? 18100 + idx;
          const pid = 9000 + idx;
          state.llama.runningSlots[configId] = {
            port,
            pid,
            logs: [
              `[llama-server] loaded ${cfg.name} (${cfg.role}) on 127.0.0.1:${port}`,
              'slot 0: eval time = 171.2 ms / 10 tokens ( 58.40 tokens per second)',
            ],
          };
          saveState(state);
          return {
            configId: cfg.id,
            name: cfg.name,
            role: cfg.role,
            backend: cfg.backend === 'auto' ? 'cuda' : cfg.backend,
            state: 'running',
            port,
            pid,
            endpointUrl: `http://127.0.0.1:${port}`,
            startedAtEpochMs: 1733275000000,
            lastError: null,
            metrics: {
              promptTokensPerSec: 320.5,
              predictedTokensPerSec: 58.4,
              kvCacheUsedTokens: Math.round(cfg.ctxSize * 0.25),
              kvCacheTotalTokens: cfg.ctxSize,
              kvCacheUsagePercent: 25.0,
              vramUsedMb: 6144,
              vramTotalMb: 24576,
              activeRequests: 1,
              healthOk: true,
            },
            recentLogs: state.llama.runningSlots[configId].logs,
          };
        }

        case 'stop_llama_slot': {
          const configId = String(args.configId ?? '');
          const existed = configId in state.llama.runningSlots;
          delete state.llama.runningSlots[configId];
          saveState(state);
          return existed;
        }

        case 'stop_all_llama_slots': {
          const count = Object.keys(state.llama.runningSlots).length;
          state.llama.runningSlots = {};
          saveState(state);
          return count;
        }

        case 'get_llama_slot_logs': {
          const configId = String(args.configId ?? '');
          return structuredClone(state.llama.runningSlots[configId]?.logs ?? []);
        }

        case 'get_hf_supported_formats':
          return {
            os: 'windows',
            arch: 'x86_64',
            recommendedBackend: 'cuda',
            supportedBackends: ['cuda', 'vulkan', 'cpu'],
            formats: ['gguf'],
          };

        case 'get_hf_download_settings':
          return structuredClone(state.hf.downloadSettings);

        case 'set_hf_download_settings': {
          const next = args.settings as MockTauriState['hf']['downloadSettings'];
          state.hf.downloadSettings = structuredClone(next);
          saveState(state);
          return structuredClone(state.hf.downloadSettings);
        }

        case 'get_hf_token_status':
          return {
            configured: state.hf.token.configured,
            vaultLocked: state.vault.locked,
            username: state.hf.token.username,
            tokenPreview: state.hf.token.tokenPreview,
            verifiedAt: state.hf.token.verifiedAt,
          };

        case 'save_hf_token': {
          if (state.vault.locked) {
            throw new Error('Vault is locked');
          }
          const raw = String(args.token ?? '').trim();
          if (raw.length < 8) {
            throw new Error('Hugging Face token must be at least 8 characters long');
          }
          state.hf.token = {
            configured: true,
            username: null,
            tokenPreview: `${raw.slice(0, 5)}••••••••`,
            verifiedAt: null,
          };
          appendAudit('user', 'hf.token.save', 'huggingface.co', 'ok', null);
          saveState(state);
          return {
            configured: true,
            vaultLocked: false,
            username: null,
            tokenPreview: state.hf.token.tokenPreview,
            verifiedAt: null,
          };
        }

        case 'verify_hf_token': {
          if (!state.hf.token.configured) {
            throw new Error('No unlocked Hugging Face token configured');
          }
          state.hf.token.username = 'rafal_dev';
          state.hf.token.verifiedAt = '2026-12-04 21:40:00';
          appendAudit('user', 'hf.token.verify', 'huggingface.co', 'ok', 'user=rafal_dev');
          saveState(state);
          return {
            configured: true,
            vaultLocked: state.vault.locked,
            username: 'rafal_dev',
            tokenPreview: state.hf.token.tokenPreview,
            verifiedAt: state.hf.token.verifiedAt,
          };
        }

        case 'delete_hf_token': {
          state.hf.token = {
            configured: false,
            username: null,
            tokenPreview: null,
            verifiedAt: null,
          };
          appendAudit('user', 'hf.token.delete', 'huggingface.co', 'ok', null);
          saveState(state);
          return {
            configured: false,
            vaultLocked: state.vault.locked,
            username: null,
            tokenPreview: null,
            verifiedAt: null,
          };
        }

        case 'search_hf_models': {
          const q = (args.query ?? {}) as {
            search?: string;
            capabilities?: string[];
            minParamsB?: number | null;
            maxParamsB?: number | null;
          };
          const catalog = [
            {
              id: 'unsloth/Qwen4-35B-A3B-GGUF',
              repoName: 'Qwen4-35B-A3B-GGUF',
              author: 'unsloth',
              verifiedAuthor: true,
              pipelineTag: 'image-text-to-text',
              capabilities: ['vision', 'reasoning'],
              formats: ['gguf'],
              baseModel: 'Qwen/Qwen4-35B-A3B',
              likes: 1300,
              downloads: 48200,
              lastModified: '2026-12-04T08:00:00Z',
              createdAt: '2026-12-01T08:00:00Z',
              paramsBillions: 35,
              contextLength: 262144,
              license: 'apache-2.0',
              isGated: false,
              isPrivate: false,
            },
            {
              id: 'bartowski/Llama-3.3-8B-Text-GGUF',
              repoName: 'Llama-3.3-8B-Text-GGUF',
              author: 'bartowski',
              verifiedAuthor: true,
              pipelineTag: 'text-generation',
              capabilities: ['text'],
              formats: ['gguf'],
              baseModel: 'meta-llama/Llama-3.3-8B',
              likes: 640,
              downloads: 95000,
              lastModified: '2026-12-03T08:00:00Z',
              createdAt: '2026-11-28T08:00:00Z',
              paramsBillions: 8,
              contextLength: 131072,
              license: 'llama3.3',
              isGated: false,
              isPrivate: false,
            },
            {
              id: 'unsloth/MiniMax-H3-Image-GGUF',
              repoName: 'MiniMax-H3-Image-GGUF',
              author: 'unsloth',
              verifiedAuthor: true,
              pipelineTag: 'text-to-image',
              capabilities: ['image_gen'],
              formats: ['gguf'],
              baseModel: 'MiniMax/H3-Image',
              likes: 57,
              downloads: 363800,
              lastModified: '2026-11-20T08:00:00Z',
              createdAt: '2026-11-10T08:00:00Z',
              paramsBillions: 12,
              contextLength: 4096,
              license: 'apache-2.0',
              isGated: false,
              isPrivate: false,
            },
            {
              id: 'ggml-org/bge-m3-Q8_0-GGUF',
              repoName: 'bge-m3-Q8_0-GGUF',
              author: 'ggml-org',
              verifiedAuthor: true,
              pipelineTag: 'feature-extraction',
              capabilities: ['embeddings'],
              formats: ['gguf'],
              baseModel: 'BAAI/bge-m3',
              likes: 210,
              downloads: 120000,
              lastModified: '2026-11-28T08:00:00Z',
              createdAt: '2026-11-01T08:00:00Z',
              paramsBillions: 0.6,
              contextLength: 8192,
              license: 'mit',
              isGated: false,
              isPrivate: false,
            },
          ];

          const search = (q.search ?? '').toLowerCase();
          const caps = q.capabilities ?? [];
          return catalog
            .filter((item) => {
              if (
                search &&
                !item.repoName.toLowerCase().includes(search) &&
                !item.author.toLowerCase().includes(search)
              ) {
                return false;
              }
              if (caps.length > 0 && !item.capabilities.some((c) => caps.includes(c))) {
                return false;
              }
              if (q.minParamsB != null && item.paramsBillions < q.minParamsB) return false;
              if (q.maxParamsB != null && item.paramsBillions > q.maxParamsB) return false;
              return true;
            })
            .map((item) => {
              const locals = state.hf.localModels.filter((m) => m.repoId === item.id);
              return {
                ...item,
                onDevice: locals.length > 0,
                isPinned: locals.some((m) => m.isPinned),
                localSizeBytes:
                  locals.length > 0 ? locals.reduce((sum, m) => sum + m.sizeBytes, 0) : null,
              };
            });
        }

        case 'get_hf_model_detail': {
          const repoId = String(args.repoId ?? '');
          const locals = state.hf.localModels.filter((m) => m.repoId === repoId);
          const isImage = repoId.includes('Image');
          const isEmbed = repoId.includes('bge-m3');
          const repoName = repoId.split('/')[1] ?? repoId;
          const author = repoId.split('/')[0] ?? 'unsloth';
          const capabilities = isImage
            ? ['image_gen']
            : isEmbed
              ? ['embeddings']
              : ['text', 'vision', 'reasoning'];
          const quants = isImage
            ? [
                {
                  id: 'Q4_K_M',
                  filename: 'MiniMax-H3-Image-Q4_K_M.gguf',
                  quantTag: 'Q4_K_M',
                  format: 'gguf',
                  sizeBytes: 7_500_000_000,
                  partFilenames: ['MiniMax-H3-Image-Q4_K_M.gguf'],
                  partCount: 1,
                  sha256: 'c'.repeat(64),
                  vramEstimateGb: 8.4,
                  ramEstimateGb: 8.8,
                  fitStatus: 'fits_vram',
                  mmprojFilename: null,
                },
              ]
            : [
                {
                  id: 'UD-Q4_K_M',
                  filename: `${repoName}-UD-Q4_K_M-00001-of-00002.gguf`,
                  quantTag: 'UD-Q4_K_M',
                  format: 'gguf',
                  sizeBytes: 18_500_000_000,
                  partFilenames: [
                    `${repoName}-UD-Q4_K_M-00001-of-00002.gguf`,
                    `${repoName}-UD-Q4_K_M-00002-of-00002.gguf`,
                  ],
                  partCount: 2,
                  sha256: 'b'.repeat(64),
                  vramEstimateGb: 19.6,
                  ramEstimateGb: 20.1,
                  fitStatus: 'fits_vram',
                  mmprojFilename: 'mmproj-BF16.gguf',
                },
                {
                  id: 'Q8_0',
                  filename: `${repoName}-Q8_0.gguf`,
                  quantTag: 'Q8_0',
                  format: 'gguf',
                  sizeBytes: 36_000_000_000,
                  partFilenames: [`${repoName}-Q8_0.gguf`],
                  partCount: 1,
                  sha256: 'd'.repeat(64),
                  vramEstimateGb: 38.2,
                  ramEstimateGb: 40.5,
                  fitStatus: 'partial_offload',
                  mmprojFilename: 'mmproj-BF16.gguf',
                },
              ];

          const mappedQuants = quants.map((q) => {
            const match = locals.find((l) => l.quantTag === q.quantTag);
            return {
              ...q,
              onDevice: Boolean(match),
              localPath: match?.localPath ?? null,
            };
          });

          return {
            summary: {
              id: repoId,
              repoName,
              author,
              verifiedAuthor: true,
              pipelineTag: isImage
                ? 'text-to-image'
                : isEmbed
                  ? 'feature-extraction'
                  : 'image-text-to-text',
              capabilities,
              formats: ['gguf'],
              baseModel: isImage ? 'MiniMax/H3-Image' : 'Qwen/Qwen4-35B-A3B',
              likes: isImage ? 57 : 1300,
              downloads: isImage ? 363800 : 48200,
              lastModified: '2026-12-04T08:00:00Z',
              createdAt: '2026-12-01T08:00:00Z',
              paramsBillions: isImage ? 12 : isEmbed ? 0.6 : 35,
              contextLength: isImage ? 4096 : 262144,
              license: 'apache-2.0',
              isGated: false,
              isPrivate: false,
              onDevice: locals.length > 0,
              isPinned: locals.some((m) => m.isPinned),
              localSizeBytes:
                locals.length > 0 ? locals.reduce((s, m) => s + m.sizeBytes, 0) : null,
            },
            quantizations: mappedQuants,
            readmeMarkdown: `# ${repoName}\n\nOptimized GGUF quantizations with SHA-256 verification.\n\n- Supports fast local inference via llama.cpp`,
            defaultQuantId: mappedQuants[0]?.id ?? null,
          };
        }

        case 'estimate_model_vram': {
          const req = args.request as {
            modelSizeBytes: number;
            ctxSize: number;
            nGpuLayers: number;
            visionEnabled: boolean;
          };
          const weightsGib = Number((req.modelSizeBytes / 1024 ** 3).toFixed(2));
          const kvCacheGib = Number(((req.ctxSize / 8192) * 0.55).toFixed(2));
          const computeOverheadGib = 0.45;
          const visionProjectorGib = req.visionEnabled ? 0.65 : 0;
          const totalMemoryGib = Number(
            (weightsGib + kvCacheGib + computeOverheadGib + visionProjectorGib).toFixed(2),
          );
          const gpuMemoryGib = req.nGpuLayers === 0 ? 0 : totalMemoryGib;
          const exceedsGpu = gpuMemoryGib > 24 * 0.95;
          return {
            gpuMemoryGib,
            totalMemoryGib,
            availableVramGib: 24.0,
            availableRamGib: 32.0,
            weightsGib,
            kvCacheGib,
            computeOverheadGib,
            visionProjectorGib,
            fitStatus: exceedsGpu ? 'partial_offload' : 'fits_vram',
            exceedsGpu,
            recommendedGpuLayers: exceedsGpu ? 32 : 999,
          };
        }

        case 'start_hf_download': {
          const repoId = String(args.repoId ?? '');
          const quantId = String(args.quantId ?? 'UD-Q4_K_M');
          const repoName = repoId.split('/')[1] ?? repoId;
          const isImage = repoId.includes('Image');
          const localPath = `${state.hf.downloadSettings.modelsDir}\\${repoId.replace('/', '--')}\\${repoName}-${quantId}.gguf`;
          const sizeBytes = isImage ? 7_500_000_000 : 18_500_000_000;
          const entry = {
            downloadId: `dl-mock-${state.hf.nextDownloadId++}`,
            repoId,
            quantId,
            filename: `${repoName}-${quantId}.gguf`,
            transportUsed: state.hf.downloadSettings.transport,
            status: 'downloading' as const,
            currentPart: 1,
            totalParts: isImage ? 1 : 2,
            downloadedBytes: Math.round(sizeBytes * 0.35),
            totalBytes: sizeBytes,
            speedBytesPerSec: 42_000_000,
            percent: 35,
            sha256Verified: false,
            localPath,
            error: null,
            pollsRemaining: 3,
          };
          state.hf.downloads = state.hf.downloads.filter(
            (d) => !(d.repoId === repoId && d.quantId === quantId),
          );
          state.hf.downloads.push(entry);
          state.hf.downloadProgress = {
            downloadId: entry.downloadId,
            repoId: entry.repoId,
            quantId: entry.quantId,
            filename: entry.filename,
            transportUsed: entry.transportUsed,
            status: entry.status,
            currentPart: entry.currentPart,
            totalParts: entry.totalParts,
            downloadedBytes: entry.downloadedBytes,
            totalBytes: entry.totalBytes,
            speedBytesPerSec: entry.speedBytesPerSec,
            percent: entry.percent,
            sha256Verified: entry.sha256Verified,
            localPath: entry.localPath,
            error: entry.error,
          };
          saveState(state);
          return structuredClone(state.hf.downloadProgress);
        }

        case 'list_hf_downloads': {
          for (const dl of state.hf.downloads) {
            if (dl.status === 'downloading') {
              const rem = (dl.pollsRemaining ?? 1) - 1;
              dl.pollsRemaining = rem;
              const total = dl.totalBytes ?? 10_000_000_000;
              if (rem <= 0) {
                dl.status = 'completed';
                dl.currentPart = dl.totalParts;
                dl.downloadedBytes = total;
                dl.speedBytesPerSec = null;
                dl.percent = 100;
                dl.sha256Verified = true;
                const repoId = dl.repoId ?? '';
                const quantId = dl.quantId ?? 'UD-Q4_K_M';
                const repoName = repoId.split('/')[1] ?? repoId;
                const author = repoId.split('/')[0] ?? 'unsloth';
                const isImage = repoId.includes('Image');
                const localPath =
                  dl.localPath ??
                  `${state.hf.downloadSettings.modelsDir}\\${repoId.replace('/', '--')}\\${repoName}-${quantId}.gguf`;
                const existing = state.hf.localModels.find(
                  (m) => m.repoId === repoId && m.quantTag === quantId,
                );
                if (!existing && repoId) {
                  state.hf.localModels.push({
                    id: `local-${state.hf.nextLocalId++}`,
                    repoId,
                    repoName,
                    author,
                    verifiedAuthor: true,
                    quantTag: quantId,
                    format: 'gguf',
                    pipelineTag: isImage ? 'text-to-image' : 'image-text-to-text',
                    capabilities: isImage ? ['image_gen'] : ['text', 'vision', 'reasoning'],
                    paramsBillions: isImage ? 12 : 35,
                    contextLength: isImage ? 4096 : 262144,
                    license: 'apache-2.0',
                    baseModel: isImage ? 'MiniMax/H3-Image' : 'Qwen/Qwen4-35B-A3B',
                    localPath,
                    partPaths: [localPath],
                    mmprojPath: isImage
                      ? null
                      : `${state.hf.downloadSettings.modelsDir}\\mmproj-BF16.gguf`,
                    sizeBytes: total,
                    sha256: 'b'.repeat(64),
                    isPinned: false,
                    createdAt: '2026-12-04 21:42:00',
                    updatedAt: '2026-12-04 21:42:00',
                  });
                }
              } else if (rem === 1) {
                dl.percent = 75;
                dl.downloadedBytes = Math.round(total * 0.75);
                dl.currentPart = dl.totalParts;
              } else {
                dl.percent = 45;
                dl.downloadedBytes = Math.round(total * 0.45);
              }
            }
          }
          const latest = state.hf.downloads[state.hf.downloads.length - 1];
          if (latest) {
            state.hf.downloadProgress = {
              downloadId: latest.downloadId,
              repoId: latest.repoId,
              quantId: latest.quantId,
              filename: latest.filename,
              transportUsed: latest.transportUsed,
              status: latest.status,
              currentPart: latest.currentPart,
              totalParts: latest.totalParts,
              downloadedBytes: latest.downloadedBytes,
              totalBytes: latest.totalBytes,
              speedBytesPerSec: latest.speedBytesPerSec,
              percent: latest.percent,
              sha256Verified: latest.sha256Verified,
              localPath: latest.localPath,
              error: latest.error,
            };
          }
          saveState(state);
          return state.hf.downloads.map((d) => ({
            downloadId: d.downloadId,
            repoId: d.repoId,
            quantId: d.quantId,
            filename: d.filename,
            transportUsed: d.transportUsed,
            status: d.status,
            currentPart: d.currentPart,
            totalParts: d.totalParts,
            downloadedBytes: d.downloadedBytes,
            totalBytes: d.totalBytes,
            speedBytesPerSec: d.speedBytesPerSec,
            percent: d.percent,
            sha256Verified: d.sha256Verified,
            localPath: d.localPath,
            error: d.error,
          }));
        }

        case 'get_hf_download_progress':
          return structuredClone(state.hf.downloadProgress);

        case 'pause_hf_download': {
          const id = (args.downloadId as string | null | undefined) ?? null;
          const target = id
            ? state.hf.downloads.find((d) => d.downloadId === id)
            : state.hf.downloads[state.hf.downloads.length - 1];
          if (target) {
            target.status = 'paused';
            target.speedBytesPerSec = null;
          }
          state.hf.downloadProgress.status = 'paused';
          saveState(state);
          return structuredClone(state.hf.downloadProgress);
        }

        case 'cancel_hf_download': {
          const id = (args.downloadId as string | null | undefined) ?? null;
          const target = id
            ? state.hf.downloads.find((d) => d.downloadId === id)
            : state.hf.downloads[state.hf.downloads.length - 1];
          if (target) {
            target.status = 'cancelled';
            target.speedBytesPerSec = null;
          }
          state.hf.downloadProgress.status = 'cancelled';
          saveState(state);
          return structuredClone(state.hf.downloadProgress);
        }

        case 'list_local_models':
          return structuredClone(
            [...state.hf.localModels].sort((a, b) => Number(b.isPinned) - Number(a.isPinned)),
          );

        case 'toggle_pin_local_model': {
          const id = String(args.id ?? '');
          const pinned = Boolean(args.pinned);
          const item = state.hf.localModels.find((m) => m.id === id);
          if (!item) throw new Error(`Local model not found: ${id}`);
          item.isPinned = pinned;
          saveState(state);
          return structuredClone(item);
        }

        case 'delete_local_model': {
          const id = String(args.id ?? '');
          state.hf.localModels = state.hf.localModels.filter((m) => m.id !== id);
          saveState(state);
          return null;
        }

        case 'import_local_gguf_model': {
          const filePath = String(args.filePath ?? '').trim();
          const name = (filePath.split(/[\\/]/).pop() ?? 'local-model.gguf').replace(
            /\.gguf$/i,
            '',
          );
          const created = {
            id: `local-${state.hf.nextLocalId++}`,
            repoId: `local/${name}`,
            repoName: name,
            author: 'local',
            verifiedAuthor: false,
            quantTag: 'Q4_K_M',
            format: 'gguf' as const,
            pipelineTag: 'text-generation',
            capabilities: ['text' as const],
            paramsBillions: 7,
            contextLength: 32768,
            license: null,
            baseModel: null,
            localPath: filePath,
            partPaths: [filePath],
            mmprojPath: null,
            sizeBytes: 4_500_000_000,
            sha256: null,
            isPinned: false,
            createdAt: '2026-12-04 21:44:00',
            updatedAt: '2026-12-04 21:44:00',
          };
          state.hf.localModels.push(created);
          saveState(state);
          return structuredClone(created);
        }

        case 'reveal_model_in_explorer':
          return null;

        case 'open_models_directory':
          return state.hf.downloadSettings.modelsDir;

        case 'pick_models_directory': {
          state.hf.downloadSettings.modelsDir = 'D:\\AI\\Models';
          appendAudit('user', 'hf.models_dir.update', 'D:\\AI\\Models', 'ok', null);
          saveState(state);
          return structuredClone(state.hf.downloadSettings);
        }

        case 'list_chat_folders':
          return structuredClone(state.chats.folders);

        case 'create_chat_folder': {
          const name = String(args.name ?? '').trim();
          const color = String(args.color ?? 'indigo');
          const folder = {
            id: `folder-${state.chats.nextFolderId++}`,
            name,
            color,
            sortOrder: state.chats.folders.length,
            createdAt: '2026-12-05 02:00:00',
            updatedAt: '2026-12-05 02:00:00',
          };
          state.chats.folders.push(folder);
          saveState(state);
          return structuredClone(folder);
        }

        case 'update_chat_folder': {
          const id = String(args.id ?? '');
          const f = state.chats.folders.find((item) => item.id === id);
          if (!f) throw new Error(`Folder not found: ${id}`);
          f.name = String(args.name ?? f.name).trim();
          if (typeof args.color === 'string') f.color = args.color;
          saveState(state);
          return structuredClone(f);
        }

        case 'delete_chat_folder': {
          const id = String(args.id ?? '');
          state.chats.folders = state.chats.folders.filter((f) => f.id !== id);
          for (const c of state.chats.conversations) {
            if (c.folderId === id) c.folderId = null;
          }
          saveState(state);
          return true;
        }

        case 'list_chat_conversations': {
          const folderId = (args.folderId as string | null | undefined) ?? null;
          const items = state.chats.conversations
            .filter((c) => !folderId || c.folderId === folderId)
            .map((c) => {
              const msgs = state.chats.messages.filter((m) => m.conversationId === c.id);
              const last = msgs[msgs.length - 1];
              return {
                ...c,
                messageCount: msgs.length,
                lastMessagePreview: last ? last.content.slice(0, 100) : null,
              };
            })
            .sort((a, b) => Number(b.isPinned) - Number(a.isPinned));
          return structuredClone(items);
        }

        case 'create_chat_conversation': {
          const conv = {
            id: `conv-${state.chats.nextConvId++}`,
            title: String(args.title ?? 'Nowy czat').trim() || 'Nowy czat',
            folderId: (args.folderId as string | null | undefined) ?? null,
            isPinned: false,
            modelConfigId: (args.modelConfigId as string | null | undefined) ?? null,
            secondaryModelConfigId:
              (args.secondaryModelConfigId as string | null | undefined) ?? null,
            splitViewEnabled: Boolean(args.splitViewEnabled),
            executionMode:
              args.executionMode === 'system' ? ('system' as const) : ('sandbox' as const),
            systemPrompt: (args.systemPrompt as string | null | undefined) ?? null,
            activeLeafMessageId: null,
            messageCount: 0,
            lastMessagePreview: null,
            createdAt: '2026-12-05 02:00:00',
            updatedAt: '2026-12-05 02:00:00',
          };
          state.chats.conversations.unshift(conv);
          saveState(state);
          return structuredClone(conv);
        }

        case 'update_chat_conversation': {
          const id = String(args.id ?? '');
          const patch = (args.patch ?? {}) as Record<string, unknown>;
          const conv = state.chats.conversations.find((c) => c.id === id);
          if (!conv) throw new Error(`Conversation not found: ${id}`);
          if (typeof patch.title === 'string' && patch.title.trim()) conv.title = patch.title;
          if ('folderId' in patch) conv.folderId = (patch.folderId as string | null) ?? null;
          if (typeof patch.isPinned === 'boolean') conv.isPinned = patch.isPinned;
          if ('modelConfigId' in patch)
            conv.modelConfigId = (patch.modelConfigId as string | null) ?? null;
          if ('secondaryModelConfigId' in patch)
            conv.secondaryModelConfigId = (patch.secondaryModelConfigId as string | null) ?? null;
          if (typeof patch.splitViewEnabled === 'boolean')
            conv.splitViewEnabled = patch.splitViewEnabled;
          if (patch.executionMode === 'sandbox' || patch.executionMode === 'system')
            conv.executionMode = patch.executionMode;
          if ('systemPrompt' in patch)
            conv.systemPrompt = (patch.systemPrompt as string | null) ?? null;
          if ('activeLeafMessageId' in patch)
            conv.activeLeafMessageId = (patch.activeLeafMessageId as string | null) ?? null;
          saveState(state);
          return structuredClone(conv);
        }

        case 'delete_chat_conversation': {
          const id = String(args.id ?? '');
          state.chats.conversations = state.chats.conversations.filter((c) => c.id !== id);
          state.chats.messages = state.chats.messages.filter((m) => m.conversationId !== id);
          saveState(state);
          return true;
        }

        case 'get_chat_conversation_detail': {
          const cid = String(args.conversationId ?? '');
          const conv = state.chats.conversations.find((c) => c.id === cid);
          if (!conv) throw new Error(`Conversation not found: ${cid}`);
          const msgs = state.chats.messages.filter((m) => m.conversationId === cid);
          return structuredClone({
            conversation: {
              ...conv,
              messageCount: msgs.length,
              lastMessagePreview: msgs[msgs.length - 1]?.content.slice(0, 100) ?? null,
            },
            messages: msgs,
          });
        }

        case 'search_chat_messages': {
          const fold = (s: string) =>
            s
              .toLowerCase()
              .replace(/ł/g, 'l')
              .normalize('NFD')
              .replace(/[\u0300-\u036f]/g, '');
          const q = fold(String(args.query ?? '').trim());
          if (!q) return [];
          const hits = [];
          for (const m of state.chats.messages) {
            const conv = state.chats.conversations.find((c) => c.id === m.conversationId);
            const hay = fold(`${conv?.title ?? ''} ${m.content} ${m.reasoningContent ?? ''}`);
            if (hay.includes(q)) {
              hits.push({
                conversationId: m.conversationId,
                conversationTitle: conv?.title ?? 'Chat',
                messageId: m.id,
                role: m.role,
                snippet: m.content.slice(0, 120),
                createdAt: m.createdAt,
              });
            }
          }
          return hits;
        }

        case 'export_chat_conversation': {
          const cid = String(args.conversationId ?? '');
          const format = String(args.format ?? 'markdown');
          const conv = state.chats.conversations.find((c) => c.id === cid);
          if (!conv) throw new Error(`Conversation not found: ${cid}`);
          const msgs = state.chats.messages.filter((m) => m.conversationId === cid);
          if (format === 'json') {
            return {
              filename: `${conv.title.replace(/\W+/g, '-')}.json`,
              mimeType: 'application/json',
              content: JSON.stringify(
                { version: 1, conversation: conv, allMessages: msgs },
                null,
                2,
              ),
            };
          }
          const md = `# ${conv.title}\n\n${msgs.map((m) => `## ${m.role}\n\n${m.content}`).join('\n\n---\n\n')}`;
          return {
            filename: `${conv.title.replace(/\W+/g, '-')}.md`,
            mimeType: 'text/markdown;charset=utf-8',
            content: md,
          };
        }

        case 'send_chat_message': {
          const req = args.request as {
            conversationId: string;
            parentId: string | null;
            content: string;
            attachments: MockTauriState['chats']['messages'][number]['attachments'];
            modelConfigId: string | null;
            secondaryModelConfigId: string | null;
            splitViewEnabled: boolean;
          };
          const conv = state.chats.conversations.find((c) => c.id === req.conversationId);
          if (!conv) throw new Error(`Conversation not found: ${req.conversationId}`);
          if (
            state.chats.messages.filter((m) => m.conversationId === conv.id).length === 0 &&
            (conv.title === 'Nowy czat' || conv.title === 'New Chat')
          ) {
            conv.title = req.content.slice(0, 48);
          }
          const userMsg = {
            id: `msg-${state.chats.nextMsgId++}`,
            conversationId: conv.id,
            parentId: req.parentId,
            role: 'user' as const,
            content: req.content,
            reasoningContent: null,
            toolCalls: [],
            attachments: req.attachments ?? [],
            modelName: null,
            arenaSide: 'primary' as const,
            promptTokens: null,
            completionTokens: null,
            tokensPerSec: null,
            status: 'completed' as const,
            errorMessage: null,
            createdAt: '2026-12-05 02:05:00',
          };
          state.chats.messages.push(userMsg);

          const makeReply = (side: 'primary' | 'secondary', modelName: string) => ({
            id: `msg-${state.chats.nextMsgId++}`,
            conversationId: conv.id,
            parentId: userMsg.id,
            role: 'assistant' as const,
            content:
              side === 'primary'
                ? `### Odpowiedź (${modelName})\n\nAnaliza dla: **${req.content}**\n\n\`\`\`rust\nfn main() { println!("Hello MyAgent"); }\n\`\`\`\n\n$$E = mc^2$$\n\n\`\`\`mermaid\ngraph LR\n  A[User] --> B[MyAgent]\n\`\`\``
                : `### Porównanie (${modelName})\n\nAlternatywna odpowiedź dla: **${req.content}** z wzorem $a^2 + b^2 = c^2$.`,
            reasoningContent: `Sprawdzam kontekst dla "${req.content}" i weryfikuję narzędzia.`,
            toolCalls: [
              {
                id: `call-${state.chats.nextMsgId}`,
                name: 'read_file',
                argumentsJson: '{"path":"Cargo.toml"}',
                result: 'name = "myagent-desktop"',
                status: 'completed' as const,
                durationMs: 14,
              },
            ],
            attachments: [],
            modelName,
            arenaSide: side,
            promptTokens: 48,
            completionTokens: 96,
            tokensPerSec: side === 'primary' ? 58.4 : 71.2,
            status: 'completed' as const,
            errorMessage: null,
            createdAt: '2026-12-05 02:05:02',
          });

          const primaryMsg = makeReply('primary', 'Qwen4-35B-A3B-GGUF');
          state.chats.messages.push(primaryMsg);
          const assistantMessages = [primaryMsg];
          const streamIds = [`stream-${state.chats.nextStreamId++}`];

          if (req.splitViewEnabled) {
            const secMsg = makeReply('secondary', 'Llama-3.3-8B-Text-GGUF');
            state.chats.messages.push(secMsg);
            assistantMessages.push(secMsg);
            streamIds.push(`stream-${state.chats.nextStreamId++}`);
          }
          conv.activeLeafMessageId = primaryMsg.id;
          conv.splitViewEnabled = req.splitViewEnabled;
          saveState(state);
          return structuredClone({
            userMessage: userMsg,
            assistantMessages,
            streamIds,
          });
        }

        case 'regenerate_chat_message': {
          const cid = String(args.conversationId ?? '');
          const targetId = String(args.targetMessageId ?? '');
          const target = state.chats.messages.find((m) => m.id === targetId);
          if (!target) throw new Error(`Message not found: ${targetId}`);
          const parentUserId = target.role === 'assistant' ? target.parentId : target.id;
          const userMsg = state.chats.messages.find((m) => m.id === parentUserId) ?? target;
          const regenMsg = {
            id: `msg-${state.chats.nextMsgId++}`,
            conversationId: cid,
            parentId: userMsg.id,
            role: 'assistant' as const,
            content: `Wygenerowana ponownie odpowiedź v2 dla: **${userMsg.content}**`,
            reasoningContent: 'Nowa iteracja rozumowania po regeneracji.',
            toolCalls: [],
            attachments: [],
            modelName: target.modelName ?? 'Qwen4-35B-A3B-GGUF',
            arenaSide: target.arenaSide,
            promptTokens: 42,
            completionTokens: 64,
            tokensPerSec: 61.5,
            status: 'completed' as const,
            errorMessage: null,
            createdAt: '2026-12-05 02:06:00',
          };
          state.chats.messages.push(regenMsg);
          const conv = state.chats.conversations.find((c) => c.id === cid);
          if (conv) conv.activeLeafMessageId = regenMsg.id;
          saveState(state);
          return structuredClone({
            userMessage: userMsg,
            assistantMessages: [regenMsg],
            streamIds: [`stream-${state.chats.nextStreamId++}`],
          });
        }

        case 'list_chat_streams':
          return [];

        case 'stop_chat_stream':
          return true;

        case 'stop_conversation_chat_streams':
          return 0;

        case 'pick_chat_attachments':
          return [
            {
              id: `att-img-${state.chats.nextMsgId++}`,
              name: 'arch-diagram.png',
              mimeType: 'image/png',
              kind: 'image',
              sizeBytes: 4096,
              dataUrl:
                'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=',
              textContent: null,
              language: null,
              lineCount: null,
            },
            {
              id: `att-code-${state.chats.nextMsgId++}`,
              name: 'main.rs',
              mimeType: 'text/plain',
              kind: 'code',
              sizeBytes: 128,
              dataUrl: null,
              textContent: 'fn main() { println!("hi"); }',
              language: 'rust',
              lineCount: 1,
            },
            {
              id: `att-pdf-${state.chats.nextMsgId++}`,
              name: 'spec.pdf',
              mimeType: 'application/pdf',
              kind: 'pdf',
              sizeBytes: 2048,
              dataUrl: null,
              textContent: 'MyAgent Phase 4 specification excerpt.',
              language: null,
              lineCount: 1,
            },
          ];

        case 'parse_chat_attachment': {
          const name = String(args.name ?? 'file.txt');
          const mimeType = String(args.mimeType ?? 'text/plain');
          const kind = name.endsWith('.pdf')
            ? 'pdf'
            : mimeType.startsWith('image/')
              ? 'image'
              : name.endsWith('.ts') || name.endsWith('.rs')
                ? 'code'
                : 'text';
          return {
            id: `att-web-${state.chats.nextMsgId++}`,
            name,
            mimeType,
            kind,
            sizeBytes: 512,
            dataUrl:
              kind === 'image' ? `data:${mimeType};base64,${String(args.base64Data ?? '')}` : null,
            textContent: kind === 'image' ? null : 'Parsed file contents',
            language: name.endsWith('.rs') ? 'rust' : null,
            lineCount: kind === 'image' ? null : 1,
          };
        }

        case 'set_vault_master_password': {
          if (state.vault.locked) {
            throw new Error('Vault is locked');
          }
          const newPassword = String(args.newPassword ?? '');
          const currentPassword = args.currentPassword as string | null;
          if (newPassword.length < 8) {
            throw new Error('Invalid vault input: master password must be at least 8 characters');
          }
          if (
            state.vault.protectionMode === 'master_password' &&
            currentPassword !== state.vault.masterPassword
          ) {
            throw new Error(
              'Authentication failed: invalid master password or verification rejected',
            );
          }
          state.vault.protectionMode = 'master_password';
          state.vault.masterPassword = newPassword;
          saveState(state);
          return makeVaultStatus();
        }

        case 'disable_vault_master_password': {
          const currentPassword = String(args.currentPassword ?? '');
          if (
            state.vault.protectionMode !== 'master_password' ||
            currentPassword !== state.vault.masterPassword
          ) {
            throw new Error(
              'Authentication failed: invalid master password or verification rejected',
            );
          }
          state.vault.protectionMode = 'os_keychain';
          state.vault.masterPassword = null;
          state.vault.locked = false;
          saveState(state);
          return makeVaultStatus();
        }

        case 'set_vault_windows_hello': {
          if (state.vault.locked) {
            throw new Error('Vault is locked');
          }
          if (state.vault.protectionMode === 'master_password') {
            throw new Error('disable master password before changing Windows Hello mode');
          }
          const enabled = Boolean(args.enabled);
          if (enabled && !state.vault.windowsHelloAvailable) {
            throw new Error('Windows Hello is not available on this device');
          }
          state.vault.protectionMode = enabled ? 'windows_hello' : 'os_keychain';
          saveState(state);
          return makeVaultStatus();
        }

        default:
          throw new Error(`Unhandled mocked Tauri IPC command: ${cmd}`);
      }
    };

    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {
      invoke,
      transformCallback: () => 1,
    };
  }, overrides);
}

export async function readMockState(page: Page): Promise<MockTauriState> {
  return page.evaluate(
    () => (window as unknown as { __MYAGENT_MOCK_STATE__: MockTauriState }).__MYAGENT_MOCK_STATE__,
  );
}

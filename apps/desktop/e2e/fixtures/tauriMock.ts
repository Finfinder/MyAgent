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
      role: 'chat' | 'embedding' | 'vision' | 'custom';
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
          const input = args.input as MockTauriState['llama']['configs'][number] & {
            id?: string | null;
          };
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

import { invoke } from '@tauri-apps/api/core';
import {
  Cpu,
  Download,
  Pencil,
  Play,
  RefreshCw,
  Save,
  Server,
  Square,
  Terminal,
  Trash2,
} from 'lucide-react';
import { useCallback, useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import {
  LlamaBinaryRecordSchema,
  LlamaBinaryStatusSchema,
  LlamaInstallProgressSchema,
  LlamaModelConfigSchema,
  LlamaReleaseInfoSchema,
  LlamaSlotStatusSchema,
  type LlamaBackend,
  type LlamaBackendSelection,
  type LlamaBinaryRecord,
  type LlamaBinaryStatus,
  type LlamaFlashAttnMode,
  type LlamaInstallProgress,
  type LlamaKvCacheType,
  type LlamaModelConfig,
  type LlamaModelConfigInput,
  type LlamaModelRole,
  type LlamaReleaseInfo,
  type LlamaSamplingPreset,
  type LlamaSlotStatus,
} from '@myagent/shared';

const BACKENDS: readonly LlamaBackend[] = ['cuda', 'vulkan', 'rocm', 'metal', 'cpu'];
const BACKEND_SELECTIONS: readonly LlamaBackendSelection[] = [
  'auto',
  'cuda',
  'vulkan',
  'rocm',
  'metal',
  'cpu',
];
const ROLES: readonly LlamaModelRole[] = ['chat', 'embedding', 'vision', 'custom'];
const FLASH_ATTN_MODES: readonly LlamaFlashAttnMode[] = ['auto', 'on', 'off'];
const KV_TYPES: readonly LlamaKvCacheType[] = ['f16', 'q8_0', 'q4_0'];
const PRESETS: readonly LlamaSamplingPreset[] = [
  'balanced',
  'precise',
  'creative',
  'coding',
  'custom',
];

const PRESET_VALUES: Record<
  Exclude<LlamaSamplingPreset, 'custom'>,
  { temperature: number; topP: number; topK: number; repeatPenalty: number }
> = {
  balanced: { temperature: 0.7, topP: 0.9, topK: 40, repeatPenalty: 1.1 },
  precise: { temperature: 0.2, topP: 0.85, topK: 20, repeatPenalty: 1.05 },
  creative: { temperature: 1.0, topP: 0.95, topK: 80, repeatPenalty: 1.15 },
  coding: { temperature: 0.15, topP: 0.9, topK: 40, repeatPenalty: 1.05 },
};

function createDefaultForm(): LlamaModelConfigInput {
  return {
    id: null,
    name: '',
    role: 'chat',
    modelPath: '',
    backend: 'auto',
    ctxSize: 8192,
    nGpuLayers: 999,
    flashAttn: 'auto',
    kvCacheTypeK: 'q8_0',
    kvCacheTypeV: 'q8_0',
    promptCaching: true,
    chatTemplate: null,
    samplingPreset: 'balanced',
    temperature: 0.7,
    topP: 0.9,
    topK: 40,
    repeatPenalty: 1.1,
    parallelSlots: 1,
    port: null,
  };
}

function isTauriRuntime(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

function slotStateBadgeClass(state: LlamaSlotStatus['state']): string {
  switch (state) {
    case 'running':
      return 'border-emerald-400/60 bg-emerald-50 text-emerald-700 dark:bg-emerald-950/50 dark:text-emerald-300';
    case 'starting':
      return 'border-amber-400/60 bg-amber-50 text-amber-700 dark:bg-amber-950/50 dark:text-amber-300';
    case 'error':
      return 'border-red-400/60 bg-red-50 text-red-700 dark:bg-red-950/50 dark:text-red-300';
    case 'stopped':
      return 'border-zinc-300 bg-zinc-100 text-zinc-600 dark:border-zinc-700 dark:bg-zinc-800 dark:text-zinc-400';
  }
}

export function ModelsWorkspace() {
  const { t } = useTranslation(['models', 'nav']);
  const [binaryStatus, setBinaryStatus] = useState<LlamaBinaryStatus | null>(null);
  const [selectedBackend, setSelectedBackend] = useState<LlamaBackend>('cuda');
  const [releaseInfo, setReleaseInfo] = useState<LlamaReleaseInfo | null>(null);
  const [installProgress, setInstallProgress] = useState<LlamaInstallProgress | null>(null);
  const [installingBinary, setInstallingBinary] = useState(false);

  const [configs, setConfigs] = useState<LlamaModelConfig[]>([]);
  const [slots, setSlots] = useState<LlamaSlotStatus[]>([]);
  const [expandedLogSlotId, setExpandedLogSlotId] = useState<string | null>(null);

  const [form, setForm] = useState<LlamaModelConfigInput>(createDefaultForm);
  const [busy, setBusy] = useState(false);
  const [errorMessage, setErrorMessage] = useState<string | null>(null);
  const backendInitializedRef = useRef(false);

  const refreshAll = useCallback(async () => {
    if (!isTauriRuntime()) {
      return;
    }
    try {
      const [rawBin, rawConfigs, rawSlots, rawProg] = await Promise.all([
        invoke<LlamaBinaryStatus>('get_llama_binary_status'),
        invoke<LlamaModelConfig[]>('list_llama_model_configs'),
        invoke<LlamaSlotStatus[]>('list_llama_slots'),
        invoke<LlamaInstallProgress>('get_llama_install_progress'),
      ]);
      const parsedBin = LlamaBinaryStatusSchema.parse(rawBin);
      setBinaryStatus(parsedBin);
      if (!backendInitializedRef.current) {
        backendInitializedRef.current = true;
        setSelectedBackend(parsedBin.recommendedBackend);
      }
      if (parsedBin.latestRelease) {
        setReleaseInfo(parsedBin.latestRelease);
      }
      const parsedProg = LlamaInstallProgressSchema.parse(rawProg);
      if (parsedProg.active || parsedProg.stage === 'completed') {
        setInstallProgress(parsedProg);
        setInstallingBinary(parsedProg.active);
      }
      setConfigs(rawConfigs.map((c) => LlamaModelConfigSchema.parse(c)));
      setSlots(rawSlots.map((s) => LlamaSlotStatusSchema.parse(s)));
    } catch (err) {
      setErrorMessage(err instanceof Error ? err.message : String(err));
    }
  }, []);

  useEffect(() => {
    void refreshAll();
  }, [refreshAll]);

  // Poll live download/verification/extraction progress every 250ms while installing a binary
  useEffect(() => {
    if (!isTauriRuntime() || !installingBinary) {
      return;
    }
    let active = true;
    const poll = async () => {
      try {
        const raw = await invoke<LlamaInstallProgress>('get_llama_install_progress');
        if (!active) return;
        const parsed = LlamaInstallProgressSchema.parse(raw);
        setInstallProgress(parsed);
        if (!parsed.active) {
          setInstallingBinary(false);
        }
      } catch {
        // Non-fatal during polling
      }
    };
    void poll();
    const id = window.setInterval(() => void poll(), 250);
    return () => {
      active = false;
      window.clearInterval(id);
    };
  }, [installingBinary]);

  // Poll running slot telemetry (tok/s, KV-cache, VRAM, logs) every 2.5s while any slot is active
  const hasRunningSlot = slots.some((s) => s.state === 'running' || s.state === 'starting');
  useEffect(() => {
    if (!isTauriRuntime() || !hasRunningSlot) {
      return;
    }
    let active = true;
    const id = window.setInterval(async () => {
      try {
        const rawSlots = await invoke<LlamaSlotStatus[]>('list_llama_slots');
        if (!active) return;
        setSlots(rawSlots.map((s) => LlamaSlotStatusSchema.parse(s)));
      } catch {
        // Keep last telemetry snapshot on transient polling error
      }
    }, 2500);
    return () => {
      active = false;
      window.clearInterval(id);
    };
  }, [hasRunningSlot]);

  const handleCheckUpdates = async () => {
    if (!isTauriRuntime()) return;
    setBusy(true);
    setErrorMessage(null);
    try {
      const raw = await invoke<LlamaReleaseInfo>('check_llama_binary_updates', {
        backend: selectedBackend,
      });
      setReleaseInfo(LlamaReleaseInfoSchema.parse(raw));
    } catch (err) {
      setErrorMessage(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleInstallBinary = async () => {
    if (!isTauriRuntime()) return;
    setBusy(true);
    setInstallingBinary(true);
    setErrorMessage(null);
    setInstallProgress({
      active: true,
      backend: selectedBackend,
      versionTag: releaseInfo?.versionTag ?? null,
      stage: 'checking',
      assetName: releaseInfo?.assetName ?? null,
      downloadedBytes: 0,
      totalBytes: releaseInfo?.sizeBytes ?? null,
      percent: 0,
      speedBytesPerSec: null,
      stepIndex: 1,
      stepCount: selectedBackend === 'cuda' ? 2 : 1,
      message: null,
    });
    try {
      const raw = await invoke<LlamaBinaryRecord>('install_llama_binary', {
        backend: selectedBackend,
      });
      LlamaBinaryRecordSchema.parse(raw);
      const finalProg = await invoke<LlamaInstallProgress>('get_llama_install_progress');
      setInstallProgress(LlamaInstallProgressSchema.parse(finalProg));
      await refreshAll();
    } catch (err) {
      setErrorMessage(err instanceof Error ? err.message : String(err));
      try {
        const errProg = await invoke<LlamaInstallProgress>('get_llama_install_progress');
        setInstallProgress(LlamaInstallProgressSchema.parse(errProg));
      } catch {
        // Ignore
      }
    } finally {
      setInstallingBinary(false);
      setBusy(false);
    }
  };

  const handleSaveConfig = async (event: React.FormEvent) => {
    event.preventDefault();
    if (!isTauriRuntime() || !form.name.trim() || !form.modelPath.trim()) {
      return;
    }
    setBusy(true);
    setErrorMessage(null);
    try {
      await invoke<LlamaModelConfig>('upsert_llama_model_config', {
        input: {
          ...form,
          name: form.name.trim(),
          modelPath: form.modelPath.trim(),
          chatTemplate: form.chatTemplate?.trim() ? form.chatTemplate : null,
        },
      });
      setForm(createDefaultForm());
      await refreshAll();
    } catch (err) {
      setErrorMessage(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleEditConfig = (configId: string) => {
    const found = configs.find((c) => c.id === configId);
    if (!found) return;
    setForm({
      id: found.id,
      name: found.name,
      role: found.role,
      modelPath: found.modelPath,
      backend: found.backend,
      ctxSize: found.ctxSize,
      nGpuLayers: found.nGpuLayers,
      flashAttn: found.flashAttn,
      kvCacheTypeK: found.kvCacheTypeK,
      kvCacheTypeV: found.kvCacheTypeV,
      promptCaching: found.promptCaching,
      chatTemplate: found.chatTemplate,
      samplingPreset: found.samplingPreset,
      temperature: found.temperature,
      topP: found.topP,
      topK: found.topK,
      repeatPenalty: found.repeatPenalty,
      parallelSlots: found.parallelSlots,
      port: found.port,
    });
  };

  const handleDeleteConfig = async (configId: string) => {
    if (!isTauriRuntime()) return;
    setBusy(true);
    setErrorMessage(null);
    try {
      await invoke('delete_llama_model_config', { configId });
      if (form.id === configId) {
        setForm(createDefaultForm());
      }
      await refreshAll();
    } catch (err) {
      setErrorMessage(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleStartSlot = async (configId: string) => {
    if (!isTauriRuntime()) return;
    setBusy(true);
    setErrorMessage(null);
    try {
      await invoke<LlamaSlotStatus>('start_llama_slot', { configId });
      await refreshAll();
    } catch (err) {
      setErrorMessage(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleStopSlot = async (configId: string) => {
    if (!isTauriRuntime()) return;
    setBusy(true);
    setErrorMessage(null);
    try {
      await invoke<boolean>('stop_llama_slot', { configId });
      await refreshAll();
    } catch (err) {
      setErrorMessage(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const handleStopAll = async () => {
    if (!isTauriRuntime()) return;
    setBusy(true);
    setErrorMessage(null);
    try {
      await invoke<number>('stop_all_llama_slots');
      await refreshAll();
    } catch (err) {
      setErrorMessage(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  };

  const installedForSelected = binaryStatus?.installedBinaries.find(
    (b) => b.backend === selectedBackend && b.existsOnDisk,
  );

  return (
    <div className="mx-auto max-w-5xl space-y-6">
      <header>
        <h1 className="text-2xl font-semibold tracking-tight text-zinc-900 dark:text-white">
          {t('nav:tabs.models.label')}
        </h1>
        <p className="mt-1 text-sm text-zinc-500 dark:text-zinc-400">{t('models:subtitle')}</p>
      </header>

      {errorMessage && (
        <div
          role="alert"
          className="rounded-lg border border-red-300 bg-red-50 p-3 text-xs text-red-700 dark:border-red-900/60 dark:bg-red-950/40 dark:text-red-300"
        >
          {errorMessage}
        </div>
      )}

      {/* 1. llama-server Binary Manager */}
      <section className="space-y-4 rounded-xl border border-zinc-200 bg-white p-4 shadow-xs dark:border-zinc-800 dark:bg-zinc-950/70">
        <div className="flex flex-wrap items-start justify-between gap-2">
          <div>
            <h2 className="flex items-center gap-2 text-base font-medium text-zinc-900 dark:text-white">
              <Cpu className="h-4 w-4 text-indigo-500" />
              {t('models:binary.title')}
            </h2>
            <p className="mt-1 text-xs text-zinc-500 dark:text-zinc-400">
              {t('models:binary.description')}
            </p>
          </div>
          {binaryStatus && (
            <div className="flex flex-wrap items-center gap-2 text-[11px]">
              <span className="rounded-full border border-indigo-400/50 bg-indigo-50 px-2.5 py-0.5 font-medium text-indigo-700 dark:bg-indigo-950/40 dark:text-indigo-300">
                {t('models:binary.recommendedBackend', {
                  backend: t(`models:backends.${binaryStatus.recommendedBackend}`),
                })}
              </span>
              <span className="rounded-full border border-zinc-300 bg-zinc-50 px-2.5 py-0.5 font-mono text-zinc-600 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-300">
                {t('models:binary.detectedGpu', { gpu: binaryStatus.detectedGpuSummary })}
              </span>
            </div>
          )}
        </div>

        <div className="flex flex-wrap items-end gap-3 rounded-lg border border-zinc-200 bg-zinc-50/70 p-3 dark:border-zinc-800 dark:bg-zinc-900/40">
          <div className="min-w-[200px]">
            <label
              htmlFor="llama-binary-backend"
              className="block text-xs font-medium text-zinc-600 dark:text-zinc-400"
            >
              {t('models:binary.backendSelectLabel')}
            </label>
            <select
              id="llama-binary-backend"
              disabled={busy}
              value={selectedBackend}
              onChange={(e) => {
                setSelectedBackend(e.target.value as LlamaBackend);
                setReleaseInfo(null);
              }}
              className="mt-1 w-full rounded-lg border border-zinc-300 bg-white px-2.5 py-1.5 text-xs text-zinc-900 dark:border-zinc-700 dark:bg-zinc-950 dark:text-zinc-100"
            >
              {BACKENDS.map((b) => (
                <option key={b} value={b}>
                  {t(`models:backends.${b}`)}
                </option>
              ))}
            </select>
          </div>

          <button
            type="button"
            disabled={busy}
            onClick={() => void handleCheckUpdates()}
            className="inline-flex items-center gap-1.5 rounded-lg border border-zinc-300 bg-white px-3 py-1.5 text-xs font-medium text-zinc-700 hover:bg-zinc-100 disabled:opacity-50 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-200 dark:hover:bg-zinc-800"
          >
            <RefreshCw className="h-3.5 w-3.5" />
            {t('models:binary.checkUpdatesButton')}
          </button>

          <button
            type="button"
            disabled={busy}
            onClick={() => void handleInstallBinary()}
            className="inline-flex items-center gap-1.5 rounded-lg bg-indigo-600 px-3 py-1.5 text-xs font-medium text-white hover:bg-indigo-500 disabled:opacity-50"
          >
            <Download className="h-3.5 w-3.5" />
            {installedForSelected
              ? t('models:binary.updateButton')
              : t('models:binary.installButton')}
          </button>

          <div className="ml-auto flex flex-wrap items-center gap-2 text-xs">
            {installedForSelected ? (
              <span
                data-testid="llama-binary-installed-badge"
                className="rounded-full border border-emerald-400/60 bg-emerald-50 px-2.5 py-0.5 text-[11px] font-medium text-emerald-700 dark:bg-emerald-950/40 dark:text-emerald-300"
              >
                {t('models:binary.installedBadge', { version: installedForSelected.versionTag })}
              </span>
            ) : (
              <span className="rounded-full border border-zinc-300 bg-zinc-100 px-2.5 py-0.5 text-[11px] text-zinc-600 dark:border-zinc-700 dark:bg-zinc-800 dark:text-zinc-400">
                {t('models:binary.notInstalledBadge', {
                  backend: t(`models:backends.${selectedBackend}`),
                })}
              </span>
            )}

            {releaseInfo && releaseInfo.backend === selectedBackend && (
              <span className="rounded-full border border-sky-400/50 bg-sky-50 px-2.5 py-0.5 text-[11px] font-medium text-sky-700 dark:bg-sky-950/40 dark:text-sky-300">
                {releaseInfo.updateAvailable
                  ? t('models:binary.updateAvailableBadge', { version: releaseInfo.versionTag })
                  : t('models:binary.upToDateBadge', { version: releaseInfo.versionTag })}
              </span>
            )}
          </div>
        </div>

        {/* Live Binary Download / Verification / Extraction Progress */}
        {installProgress && installProgress.stage !== 'idle' && (
          <div
            data-testid="llama-install-progress"
            className="space-y-2 rounded-lg border border-indigo-200/80 bg-indigo-50/50 p-3 text-xs dark:border-indigo-900/60 dark:bg-indigo-950/30"
          >
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="flex flex-wrap items-center gap-2">
                {installProgress.stepCount > 0 && (
                  <span className="rounded bg-indigo-100 px-1.5 py-0.5 font-mono text-[10px] font-semibold text-indigo-700 dark:bg-indigo-900/60 dark:text-indigo-300">
                    {t('models:binary.progress.stepLabel', {
                      current: installProgress.stepIndex,
                      total: installProgress.stepCount,
                    })}
                  </span>
                )}
                <span className="font-medium text-zinc-900 dark:text-zinc-100">
                  {t(`models:binary.progress.stages.${installProgress.stage}`)}
                </span>
              </div>
              <div className="flex items-center gap-2 font-mono text-[11px] text-zinc-600 dark:text-zinc-300">
                {installProgress.totalBytes && installProgress.totalBytes > 0 ? (
                  <span>
                    {t('models:binary.progress.bytesRatio', {
                      downloaded: (installProgress.downloadedBytes / (1024 * 1024)).toFixed(1),
                      total: (installProgress.totalBytes / (1024 * 1024)).toFixed(1),
                    })}
                  </span>
                ) : installProgress.downloadedBytes > 0 ? (
                  <span>
                    {t('models:binary.progress.bytesOnly', {
                      downloaded: (installProgress.downloadedBytes / (1024 * 1024)).toFixed(1),
                    })}
                  </span>
                ) : null}
                {installProgress.speedBytesPerSec != null &&
                  installProgress.speedBytesPerSec > 0 && (
                    <span>
                      {t('models:binary.progress.speed', {
                        speed: (installProgress.speedBytesPerSec / (1024 * 1024)).toFixed(1),
                      })}
                    </span>
                  )}
                <span className="font-semibold text-indigo-700 dark:text-indigo-300">
                  {t('models:binary.progress.percent', {
                    percent: Math.round(installProgress.percent),
                  })}
                </span>
              </div>
            </div>

            <div
              role="progressbar"
              aria-valuemin={0}
              aria-valuemax={100}
              aria-valuenow={Math.round(installProgress.percent)}
              className="h-2 w-full overflow-hidden rounded-full bg-indigo-200/70 dark:bg-zinc-800"
            >
              <div
                className={`h-full rounded-full transition-all duration-150 ${
                  installProgress.stage === 'error'
                    ? 'bg-red-500'
                    : installProgress.stage === 'completed'
                      ? 'bg-emerald-500'
                      : 'bg-indigo-600'
                }`}
                style={{ width: `${Math.min(100, Math.max(0, installProgress.percent))}%` }}
              />
            </div>

            {installProgress.assetName && (
              <div className="truncate font-mono text-[10px] text-zinc-500 dark:text-zinc-400">
                {installProgress.assetName}
              </div>
            )}
          </div>
        )}
      </section>

      {/* 2. Multi-Slot Process Supervisor & Live Telemetry */}
      <section className="space-y-4 rounded-xl border border-zinc-200 bg-white p-4 shadow-xs dark:border-zinc-800 dark:bg-zinc-950/70">
        <div className="flex flex-wrap items-start justify-between gap-2">
          <div>
            <h2 className="flex items-center gap-2 text-base font-medium text-zinc-900 dark:text-white">
              <Server className="h-4 w-4 text-emerald-500" />
              {t('models:slots.title')}
            </h2>
            <p className="mt-1 text-xs text-zinc-500 dark:text-zinc-400">
              {t('models:slots.description')}
            </p>
          </div>
          <div className="flex items-center gap-2">
            <button
              type="button"
              disabled={busy}
              onClick={() => void refreshAll()}
              className="inline-flex items-center gap-1.5 rounded-lg border border-zinc-300 bg-white px-2.5 py-1 text-xs font-medium text-zinc-700 hover:bg-zinc-100 disabled:opacity-50 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-200 dark:hover:bg-zinc-800"
            >
              <RefreshCw className="h-3.5 w-3.5" />
              {t('models:slots.refreshButton')}
            </button>
            <button
              type="button"
              disabled={busy || !hasRunningSlot}
              onClick={() => void handleStopAll()}
              className="inline-flex items-center gap-1.5 rounded-lg border border-red-300/70 bg-red-50 px-2.5 py-1 text-xs font-medium text-red-700 hover:bg-red-100 disabled:opacity-50 dark:border-red-900/60 dark:bg-red-950/40 dark:text-red-300"
            >
              <Square className="h-3 w-3" />
              {t('models:slots.stopAllButton')}
            </button>
          </div>
        </div>

        {slots.length === 0 ? (
          <p className="text-xs text-zinc-500 dark:text-zinc-400">{t('models:slots.emptySlots')}</p>
        ) : (
          <div className="space-y-3">
            {slots.map((slot) => {
              const isRunning = slot.state === 'running' || slot.state === 'starting';
              const logsOpen = expandedLogSlotId === slot.configId;
              return (
                <div
                  key={slot.configId}
                  data-testid={`llama-slot-${slot.configId}`}
                  className="space-y-2 rounded-lg border border-zinc-200 bg-zinc-50/70 p-3 text-xs dark:border-zinc-800 dark:bg-zinc-900/50"
                >
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <div className="flex flex-wrap items-center gap-2">
                      <span
                        className={`rounded-full border px-2 py-0.5 text-[10px] font-semibold ${slotStateBadgeClass(slot.state)}`}
                      >
                        {t(`models:slots.states.${slot.state}`)}
                      </span>
                      <span className="font-semibold text-zinc-900 dark:text-zinc-100">
                        {slot.name}
                      </span>
                      <span className="rounded bg-zinc-200 px-1.5 py-0.5 font-mono text-[10px] text-zinc-700 dark:bg-zinc-800 dark:text-zinc-300">
                        {t(`models:config.roles.${slot.role}`)}
                      </span>
                      <span className="rounded bg-indigo-50 px-1.5 py-0.5 font-mono text-[10px] text-indigo-700 dark:bg-indigo-950/40 dark:text-indigo-300">
                        {t(`models:backends.${slot.backend}`)}
                      </span>
                    </div>

                    <div className="flex items-center gap-1.5">
                      {isRunning ? (
                        <button
                          type="button"
                          disabled={busy}
                          onClick={() => void handleStopSlot(slot.configId)}
                          className="inline-flex items-center gap-1 rounded-md border border-red-400/60 bg-red-50 px-2.5 py-1 text-[11px] font-medium text-red-700 hover:bg-red-100 disabled:opacity-50 dark:bg-red-950/50 dark:text-red-300"
                        >
                          <Square className="h-3 w-3" />
                          {t('models:slots.stopButton')}
                        </button>
                      ) : (
                        <button
                          type="button"
                          disabled={busy}
                          onClick={() => void handleStartSlot(slot.configId)}
                          className="inline-flex items-center gap-1 rounded-md bg-emerald-600 px-2.5 py-1 text-[11px] font-medium text-white hover:bg-emerald-500 disabled:opacity-50"
                        >
                          <Play className="h-3 w-3" />
                          {t('models:slots.startButton')}
                        </button>
                      )}
                      <button
                        type="button"
                        disabled={busy}
                        onClick={() => handleEditConfig(slot.configId)}
                        className="inline-flex items-center gap-1 rounded-md border border-zinc-300 bg-white px-2 py-1 text-[11px] text-zinc-700 hover:bg-zinc-100 dark:border-zinc-700 dark:bg-zinc-950 dark:text-zinc-300"
                      >
                        <Pencil className="h-3 w-3" />
                        {t('models:slots.editButton')}
                      </button>
                      <button
                        type="button"
                        disabled={busy}
                        aria-label={`${t('models:slots.deleteButton')} ${slot.name}`}
                        onClick={() => void handleDeleteConfig(slot.configId)}
                        className="rounded-md border border-red-300/60 bg-white p-1 text-red-600 hover:bg-red-50 disabled:opacity-50 dark:border-red-900/60 dark:bg-zinc-950 dark:text-red-400"
                      >
                        <Trash2 className="h-3.5 w-3.5" />
                      </button>
                    </div>
                  </div>

                  {/* Live Telemetry Strip: Endpoint, tok/s, KV-Cache, VRAM */}
                  <div className="flex flex-wrap items-center gap-3 font-mono text-[11px] text-zinc-600 dark:text-zinc-400">
                    {slot.endpointUrl && (
                      <span>{t('models:slots.endpointLabel', { url: slot.endpointUrl })}</span>
                    )}
                    {slot.pid && <span>{t('models:slots.pidLabel', { pid: slot.pid })}</span>}
                    <span>
                      {slot.metrics.predictedTokensPerSec != null
                        ? t('models:slots.genTps', {
                            tps: slot.metrics.predictedTokensPerSec.toFixed(1),
                          })
                        : t('models:slots.tpsPending')}
                    </span>
                    {slot.metrics.promptTokensPerSec != null && (
                      <span>
                        {t('models:slots.promptTps', {
                          tps: slot.metrics.promptTokensPerSec.toFixed(1),
                        })}
                      </span>
                    )}
                    <span>
                      {t('models:slots.kvCacheLabel', {
                        percent: slot.metrics.kvCacheUsagePercent.toFixed(1),
                        used: slot.metrics.kvCacheUsedTokens,
                        total: slot.metrics.kvCacheTotalTokens,
                      })}
                    </span>
                    {slot.metrics.vramUsedMb != null && slot.metrics.vramTotalMb != null && (
                      <span>
                        {t('models:slots.vramLabel', {
                          used: slot.metrics.vramUsedMb,
                          total: slot.metrics.vramTotalMb,
                        })}
                      </span>
                    )}
                  </div>

                  <div className="h-1.5 w-full overflow-hidden rounded-full bg-zinc-200 dark:bg-zinc-800">
                    <div
                      className="h-full rounded-full bg-indigo-500 transition-all"
                      style={{
                        width: `${Math.min(100, Math.max(0, slot.metrics.kvCacheUsagePercent))}%`,
                      }}
                    />
                  </div>

                  <div>
                    <button
                      type="button"
                      onClick={() => setExpandedLogSlotId(logsOpen ? null : slot.configId)}
                      className="inline-flex items-center gap-1 text-[11px] font-medium text-indigo-600 hover:underline dark:text-indigo-400"
                    >
                      <Terminal className="h-3 w-3" />
                      {t('models:slots.logsToggle', { count: slot.recentLogs.length })}
                    </button>
                    {logsOpen && (
                      <pre
                        data-testid={`llama-slot-logs-${slot.configId}`}
                        className="mt-2 max-h-40 overflow-auto rounded-md bg-zinc-950 p-2.5 font-mono text-[11px] text-emerald-300"
                      >
                        {slot.recentLogs.length > 0
                          ? slot.recentLogs.join('\n')
                          : t('models:slots.emptyLogs')}
                      </pre>
                    )}
                  </div>
                </div>
              );
            })}
          </div>
        )}
      </section>

      {/* 3. Per-Model Configuration Editor */}
      <form
        onSubmit={(e) => void handleSaveConfig(e)}
        className="space-y-4 rounded-xl border border-zinc-200 bg-white p-4 shadow-xs dark:border-zinc-800 dark:bg-zinc-950/70"
      >
        <div className="flex flex-wrap items-center justify-between gap-2">
          <h2 className="text-base font-medium text-zinc-900 dark:text-white">
            {t('models:config.title')}
          </h2>
          {form.id && (
            <div className="flex items-center gap-2">
              <span className="rounded-full bg-indigo-50 px-2.5 py-0.5 text-[11px] font-medium text-indigo-700 dark:bg-indigo-950/40 dark:text-indigo-300">
                {t('models:config.editingBadge', { name: form.name })}
              </span>
              <button
                type="button"
                onClick={() => setForm(createDefaultForm())}
                className="text-xs text-zinc-500 hover:underline dark:text-zinc-400"
              >
                {t('models:config.resetButton')}
              </button>
            </div>
          )}
        </div>

        <div className="grid gap-3 sm:grid-cols-3">
          <div>
            <label
              htmlFor="llama-cfg-name"
              className="block text-xs font-medium text-zinc-600 dark:text-zinc-400"
            >
              {t('models:config.nameLabel')}
            </label>
            <input
              id="llama-cfg-name"
              type="text"
              required
              disabled={busy}
              value={form.name}
              onChange={(e) => setForm((p) => ({ ...p, name: e.target.value }))}
              placeholder={t('models:config.namePlaceholder')}
              className="mt-1 w-full rounded-lg border border-zinc-300 bg-white px-2.5 py-1.5 text-xs text-zinc-900 dark:border-zinc-700 dark:bg-zinc-950 dark:text-zinc-100"
            />
          </div>

          <div>
            <label
              htmlFor="llama-cfg-role"
              className="block text-xs font-medium text-zinc-600 dark:text-zinc-400"
            >
              {t('models:config.roleLabel')}
            </label>
            <select
              id="llama-cfg-role"
              disabled={busy}
              value={form.role}
              onChange={(e) => setForm((p) => ({ ...p, role: e.target.value as LlamaModelRole }))}
              className="mt-1 w-full rounded-lg border border-zinc-300 bg-white px-2.5 py-1.5 text-xs text-zinc-900 dark:border-zinc-700 dark:bg-zinc-950 dark:text-zinc-100"
            >
              {ROLES.map((r) => (
                <option key={r} value={r}>
                  {t(`models:config.roles.${r}`)}
                </option>
              ))}
            </select>
          </div>

          <div>
            <label
              htmlFor="llama-cfg-backend"
              className="block text-xs font-medium text-zinc-600 dark:text-zinc-400"
            >
              {t('models:config.backendLabel')}
            </label>
            <select
              id="llama-cfg-backend"
              disabled={busy}
              value={form.backend}
              onChange={(e) =>
                setForm((p) => ({ ...p, backend: e.target.value as LlamaBackendSelection }))
              }
              className="mt-1 w-full rounded-lg border border-zinc-300 bg-white px-2.5 py-1.5 text-xs text-zinc-900 dark:border-zinc-700 dark:bg-zinc-950 dark:text-zinc-100"
            >
              {BACKEND_SELECTIONS.map((b) => (
                <option key={b} value={b}>
                  {t(`models:backends.${b}`)}
                </option>
              ))}
            </select>
          </div>
        </div>

        <div>
          <label
            htmlFor="llama-cfg-path"
            className="block text-xs font-medium text-zinc-600 dark:text-zinc-400"
          >
            {t('models:config.modelPathLabel')}
          </label>
          <input
            id="llama-cfg-path"
            type="text"
            required
            disabled={busy}
            value={form.modelPath}
            onChange={(e) => setForm((p) => ({ ...p, modelPath: e.target.value }))}
            placeholder={t('models:config.modelPathPlaceholder')}
            className="mt-1 w-full rounded-lg border border-zinc-300 bg-white px-2.5 py-1.5 font-mono text-xs text-zinc-900 dark:border-zinc-700 dark:bg-zinc-950 dark:text-zinc-100"
          />
        </div>

        <div className="grid gap-3 sm:grid-cols-3 lg:grid-cols-6">
          <div>
            <label
              htmlFor="llama-cfg-ctx"
              className="block text-xs font-medium text-zinc-600 dark:text-zinc-400"
            >
              {t('models:config.ctxSizeLabel')}
            </label>
            <input
              id="llama-cfg-ctx"
              type="number"
              min={256}
              max={1048576}
              disabled={busy}
              value={form.ctxSize}
              onChange={(e) => setForm((p) => ({ ...p, ctxSize: Number(e.target.value) || 256 }))}
              className="mt-1 w-full rounded-lg border border-zinc-300 bg-white px-2.5 py-1.5 font-mono text-xs text-zinc-900 dark:border-zinc-700 dark:bg-zinc-950 dark:text-zinc-100"
            />
          </div>

          <div>
            <label
              htmlFor="llama-cfg-ngl"
              className="block text-xs font-medium text-zinc-600 dark:text-zinc-400"
            >
              {t('models:config.gpuLayersLabel')}
            </label>
            <input
              id="llama-cfg-ngl"
              type="number"
              min={-1}
              max={999}
              disabled={busy}
              value={form.nGpuLayers}
              onChange={(e) => setForm((p) => ({ ...p, nGpuLayers: Number(e.target.value) }))}
              className="mt-1 w-full rounded-lg border border-zinc-300 bg-white px-2.5 py-1.5 font-mono text-xs text-zinc-900 dark:border-zinc-700 dark:bg-zinc-950 dark:text-zinc-100"
            />
          </div>

          <div>
            <label
              htmlFor="llama-cfg-fa"
              className="block text-xs font-medium text-zinc-600 dark:text-zinc-400"
            >
              {t('models:config.flashAttnLabel')}
            </label>
            <select
              id="llama-cfg-fa"
              disabled={busy}
              value={form.flashAttn}
              onChange={(e) =>
                setForm((p) => ({ ...p, flashAttn: e.target.value as LlamaFlashAttnMode }))
              }
              className="mt-1 w-full rounded-lg border border-zinc-300 bg-white px-2.5 py-1.5 text-xs text-zinc-900 dark:border-zinc-700 dark:bg-zinc-950 dark:text-zinc-100"
            >
              {FLASH_ATTN_MODES.map((m) => (
                <option key={m} value={m}>
                  {t(`models:config.flashAttnModes.${m}`)}
                </option>
              ))}
            </select>
          </div>

          <div>
            <label
              htmlFor="llama-cfg-kv-k"
              className="block text-xs font-medium text-zinc-600 dark:text-zinc-400"
            >
              {t('models:config.kvCacheKLabel')}
            </label>
            <select
              id="llama-cfg-kv-k"
              disabled={busy}
              value={form.kvCacheTypeK}
              onChange={(e) =>
                setForm((p) => ({ ...p, kvCacheTypeK: e.target.value as LlamaKvCacheType }))
              }
              className="mt-1 w-full rounded-lg border border-zinc-300 bg-white px-2.5 py-1.5 font-mono text-xs text-zinc-900 dark:border-zinc-700 dark:bg-zinc-950 dark:text-zinc-100"
            >
              {KV_TYPES.map((k) => (
                <option key={k} value={k}>
                  {k}
                </option>
              ))}
            </select>
          </div>

          <div>
            <label
              htmlFor="llama-cfg-kv-v"
              className="block text-xs font-medium text-zinc-600 dark:text-zinc-400"
            >
              {t('models:config.kvCacheVLabel')}
            </label>
            <select
              id="llama-cfg-kv-v"
              disabled={busy}
              value={form.kvCacheTypeV}
              onChange={(e) =>
                setForm((p) => ({ ...p, kvCacheTypeV: e.target.value as LlamaKvCacheType }))
              }
              className="mt-1 w-full rounded-lg border border-zinc-300 bg-white px-2.5 py-1.5 font-mono text-xs text-zinc-900 dark:border-zinc-700 dark:bg-zinc-950 dark:text-zinc-100"
            >
              {KV_TYPES.map((k) => (
                <option key={k} value={k}>
                  {k}
                </option>
              ))}
            </select>
          </div>

          <div>
            <label
              htmlFor="llama-cfg-parallel"
              className="block text-xs font-medium text-zinc-600 dark:text-zinc-400"
            >
              {t('models:config.parallelSlotsLabel')}
            </label>
            <input
              id="llama-cfg-parallel"
              type="number"
              min={1}
              max={32}
              disabled={busy}
              value={form.parallelSlots}
              onChange={(e) =>
                setForm((p) => ({ ...p, parallelSlots: Number(e.target.value) || 1 }))
              }
              className="mt-1 w-full rounded-lg border border-zinc-300 bg-white px-2.5 py-1.5 font-mono text-xs text-zinc-900 dark:border-zinc-700 dark:bg-zinc-950 dark:text-zinc-100"
            />
          </div>
        </div>

        {/* Sampling Presets & Parameters */}
        <div className="grid gap-3 sm:grid-cols-5">
          <div>
            <label
              htmlFor="llama-cfg-preset"
              className="block text-xs font-medium text-zinc-600 dark:text-zinc-400"
            >
              {t('models:config.samplingPresetLabel')}
            </label>
            <select
              id="llama-cfg-preset"
              disabled={busy}
              value={form.samplingPreset}
              onChange={(e) => {
                const next = e.target.value as LlamaSamplingPreset;
                if (next === 'custom') {
                  setForm((p) => ({ ...p, samplingPreset: next }));
                } else {
                  setForm((p) => ({ ...p, samplingPreset: next, ...PRESET_VALUES[next] }));
                }
              }}
              className="mt-1 w-full rounded-lg border border-zinc-300 bg-white px-2.5 py-1.5 text-xs text-zinc-900 dark:border-zinc-700 dark:bg-zinc-950 dark:text-zinc-100"
            >
              {PRESETS.map((preset) => (
                <option key={preset} value={preset}>
                  {t(`models:config.presets.${preset}`)}
                </option>
              ))}
            </select>
          </div>

          <div>
            <label
              htmlFor="llama-cfg-temp"
              className="block text-xs font-medium text-zinc-600 dark:text-zinc-400"
            >
              {t('models:config.temperatureLabel')}
            </label>
            <input
              id="llama-cfg-temp"
              type="number"
              step="0.05"
              min={0}
              max={2}
              disabled={busy}
              value={form.temperature}
              onChange={(e) =>
                setForm((p) => ({
                  ...p,
                  samplingPreset: 'custom',
                  temperature: Number(e.target.value),
                }))
              }
              className="mt-1 w-full rounded-lg border border-zinc-300 bg-white px-2.5 py-1.5 font-mono text-xs text-zinc-900 dark:border-zinc-700 dark:bg-zinc-950 dark:text-zinc-100"
            />
          </div>

          <div>
            <label
              htmlFor="llama-cfg-topp"
              className="block text-xs font-medium text-zinc-600 dark:text-zinc-400"
            >
              {t('models:config.topPLabel')}
            </label>
            <input
              id="llama-cfg-topp"
              type="number"
              step="0.05"
              min={0}
              max={1}
              disabled={busy}
              value={form.topP}
              onChange={(e) =>
                setForm((p) => ({
                  ...p,
                  samplingPreset: 'custom',
                  topP: Number(e.target.value),
                }))
              }
              className="mt-1 w-full rounded-lg border border-zinc-300 bg-white px-2.5 py-1.5 font-mono text-xs text-zinc-900 dark:border-zinc-700 dark:bg-zinc-950 dark:text-zinc-100"
            />
          </div>

          <div>
            <label
              htmlFor="llama-cfg-topk"
              className="block text-xs font-medium text-zinc-600 dark:text-zinc-400"
            >
              {t('models:config.topKLabel')}
            </label>
            <input
              id="llama-cfg-topk"
              type="number"
              min={0}
              max={500}
              disabled={busy}
              value={form.topK}
              onChange={(e) =>
                setForm((p) => ({
                  ...p,
                  samplingPreset: 'custom',
                  topK: Number(e.target.value),
                }))
              }
              className="mt-1 w-full rounded-lg border border-zinc-300 bg-white px-2.5 py-1.5 font-mono text-xs text-zinc-900 dark:border-zinc-700 dark:bg-zinc-950 dark:text-zinc-100"
            />
          </div>

          <div>
            <label
              htmlFor="llama-cfg-repeat"
              className="block text-xs font-medium text-zinc-600 dark:text-zinc-400"
            >
              {t('models:config.repeatPenaltyLabel')}
            </label>
            <input
              id="llama-cfg-repeat"
              type="number"
              step="0.05"
              min={0.5}
              max={2.5}
              disabled={busy}
              value={form.repeatPenalty}
              onChange={(e) =>
                setForm((p) => ({
                  ...p,
                  samplingPreset: 'custom',
                  repeatPenalty: Number(e.target.value),
                }))
              }
              className="mt-1 w-full rounded-lg border border-zinc-300 bg-white px-2.5 py-1.5 font-mono text-xs text-zinc-900 dark:border-zinc-700 dark:bg-zinc-950 dark:text-zinc-100"
            />
          </div>
        </div>

        <div>
          <label
            htmlFor="llama-cfg-template"
            className="block text-xs font-medium text-zinc-600 dark:text-zinc-400"
          >
            {t('models:config.chatTemplateLabel')}
          </label>
          <textarea
            id="llama-cfg-template"
            rows={3}
            disabled={busy}
            value={form.chatTemplate ?? ''}
            onChange={(e) => setForm((p) => ({ ...p, chatTemplate: e.target.value || null }))}
            placeholder={t('models:config.chatTemplatePlaceholder')}
            className="mt-1 w-full rounded-lg border border-zinc-300 bg-white px-2.5 py-1.5 font-mono text-xs text-zinc-900 dark:border-zinc-700 dark:bg-zinc-950 dark:text-zinc-100"
          />
        </div>

        <div className="flex flex-wrap items-center justify-between gap-3">
          <label className="inline-flex items-center gap-2 text-xs text-zinc-700 dark:text-zinc-300">
            <input
              id="llama-cfg-prompt-cache"
              type="checkbox"
              disabled={busy}
              checked={form.promptCaching}
              onChange={(e) => setForm((p) => ({ ...p, promptCaching: e.target.checked }))}
              className="rounded border-zinc-300 dark:border-zinc-700"
            />
            {t('models:config.promptCachingLabel')}
          </label>

          <button
            type="submit"
            disabled={busy || !form.name.trim() || !form.modelPath.trim()}
            className="inline-flex items-center gap-1.5 rounded-lg bg-indigo-600 px-3.5 py-1.5 text-xs font-medium text-white hover:bg-indigo-500 disabled:opacity-50"
          >
            <Save className="h-3.5 w-3.5" />
            {t('models:config.saveButton')}
          </button>
        </div>
      </form>
    </div>
  );
}

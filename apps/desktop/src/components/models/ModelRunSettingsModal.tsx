import { useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Check, ChevronLeft, ChevronRight, Pencil, RotateCcw, Share } from 'lucide-react';
import { useTranslation } from 'react-i18next';
import {
  VramEstimateResponseSchema,
  type HfCapability,
  type LlamaBackend,
  type LlamaBackendSelection,
  type LlamaFlashAttnMode,
  type LlamaGpuMemoryMode,
  type LlamaKvCacheType,
  type LlamaMmapMode,
  type LlamaModelConfig,
  type LlamaModelConfigInput,
  type LlamaSamplingPreset,
  type LlamaSpeculativeDecoding,
  type ModelAssignedModule,
  type ModelTargetTab,
  type VramEstimateResponse,
} from '@myagent/shared';
import {
  buildCliPreview,
  getCompatibleModulesForCapabilities,
  getCompatibleTargetTabsForCapabilities,
} from './modelUiHelpers';

const SAMPLING_PRESETS: Record<
  Exclude<LlamaSamplingPreset, 'custom'>,
  { temperature: number; topP: number; topK: number; repeatPenalty: number }
> = {
  balanced: { temperature: 0.7, topP: 0.9, topK: 40, repeatPenalty: 1.1 },
  precise: { temperature: 0.2, topP: 0.85, topK: 20, repeatPenalty: 1.05 },
  creative: { temperature: 1.0, topP: 0.95, topK: 80, repeatPenalty: 1.12 },
  coding: { temperature: 0.15, topP: 0.9, topK: 40, repeatPenalty: 1.05 },
};

const KV_OPTIONS: readonly LlamaKvCacheType[] = ['f16', 'q8_0', 'q4_0'];
const FLASH_OPTIONS: readonly LlamaFlashAttnMode[] = ['auto', 'on', 'off'];
const GPU_MEM_OPTIONS: readonly LlamaGpuMemoryMode[] = [
  'default',
  'balanced',
  'max_vram',
  'cpu_offload',
];
const MMAP_OPTIONS: readonly LlamaMmapMode[] = ['auto', 'mmap', 'mlock', 'none'];
const SPECULATIVE_OPTIONS: readonly LlamaSpeculativeDecoding[] = ['off', 'auto'];

export interface RunSettingsTarget {
  title: string;
  quantTag: string | null;
  capabilities: HfCapability[];
  supportedBackends: LlamaBackend[];
  modelSizeBytes: number;
  paramsBillions: number | null;
  defaultContextLength: number;
  initialConfig: LlamaModelConfigInput;
  savedPresets: LlamaModelConfig[];
}

interface ModelRunSettingsModalProps {
  target: RunSettingsTarget | null;
  busy: boolean;
  onClose: () => void;
  onSaveOnly: (input: LlamaModelConfigInput) => Promise<void>;
  onLoadModel: (input: LlamaModelConfigInput) => Promise<void>;
}

function isTauriRuntime(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

export function ModelRunSettingsModal({
  target,
  busy,
  onClose,
  onSaveOnly,
  onLoadModel,
}: ModelRunSettingsModalProps) {
  const { t } = useTranslation('models');
  const [form, setForm] = useState<LlamaModelConfigInput | null>(null);
  const [advancedOpen, setAdvancedOpen] = useState(false);
  const [breakdownOpen, setBreakdownOpen] = useState(false);
  const [editingTemplate, setEditingTemplate] = useState(false);
  const [renamingPreset, setRenamingPreset] = useState(false);
  const [estimate, setEstimate] = useState<VramEstimateResponse | null>(null);
  const [copiedCli, setCopiedCli] = useState(false);

  useEffect(() => {
    if (target) {
      const compatibleModules = getCompatibleModulesForCapabilities(target.capabilities);
      const compatibleTabs = getCompatibleTargetTabsForCapabilities(target.capabilities);
      const existingModules = (target.initialConfig.assignedModules ?? []).filter((m) =>
        compatibleModules.includes(m),
      );
      const normalizedModules: ModelAssignedModule[] =
        existingModules.length > 0 ? existingModules : [compatibleModules[0] ?? 'chats'];
      const rawTab = target.initialConfig.targetTab ?? compatibleTabs[0] ?? 'chats';
      const normalizedTab: ModelTargetTab = compatibleTabs.includes(rawTab)
        ? rawTab
        : (compatibleTabs[0] ?? 'models');
      const allowedBackends: LlamaBackendSelection[] = ['auto', ...target.supportedBackends];
      const normalizedBackend: LlamaBackendSelection = allowedBackends.includes(
        target.initialConfig.backend,
      )
        ? target.initialConfig.backend
        : 'auto';

      setForm({
        ...target.initialConfig,
        backend: normalizedBackend,
        assignedModules: normalizedModules,
        targetTab: normalizedTab,
      });
      setAdvancedOpen(false);
      setBreakdownOpen(false);
      setEditingTemplate(false);
      setRenamingPreset(false);
    } else {
      setForm(null);
    }
  }, [target]);

  // Live VRAM / RAM memory estimation whenever memory-affecting settings change
  useEffect(() => {
    if (!target || !form || !isTauriRuntime()) {
      return;
    }
    let active = true;
    const timer = window.setTimeout(async () => {
      try {
        const res = VramEstimateResponseSchema.parse(
          await invoke<VramEstimateResponse>('estimate_model_vram', {
            request: {
              modelSizeBytes: target.modelSizeBytes,
              paramsBillions: target.paramsBillions,
              ctxSize: form.ctxSize,
              nGpuLayers: form.nGpuLayers,
              kvCacheTypeK: form.kvCacheTypeK,
              kvCacheTypeV: form.kvCacheTypeV,
              parallelSlots: form.parallelSlots,
              visionEnabled: Boolean(form.visionEnabled),
              vramBudgetPct: form.vramBudgetPct ?? 95,
              gpuMemoryMode: form.gpuMemoryMode ?? 'default',
            },
          }),
        );
        if (active) setEstimate(res);
      } catch {
        // Non-fatal fallback
      }
    }, 80);

    return () => {
      active = false;
      window.clearTimeout(timer);
    };
  }, [
    target,
    form?.ctxSize,
    form?.nGpuLayers,
    form?.kvCacheTypeK,
    form?.kvCacheTypeV,
    form?.parallelSlots,
    form?.visionEnabled,
    form?.vramBudgetPct,
    form?.gpuMemoryMode,
  ]);

  if (!target || !form) {
    return null;
  }

  const compatibleModules = getCompatibleModulesForCapabilities(target.capabilities);
  const compatibleTargetTabs = getCompatibleTargetTabsForCapabilities(target.capabilities);
  const compatibleBackends: LlamaBackendSelection[] = ['auto', ...target.supportedBackends];
  const activeAssignedModules = form.assignedModules ?? [compatibleModules[0] ?? 'chats'];
  const maxCtxSlider = Math.max(target.defaultContextLength, 131072, form.ctxSize);

  const toggleAssignedModule = (mod: ModelAssignedModule) => {
    const exists = activeAssignedModules.includes(mod);
    if (exists) {
      // Always keep at least one assigned module active
      if (activeAssignedModules.length <= 1) return;
      const next = activeAssignedModules.filter((m) => m !== mod);
      setForm((prev) => (prev ? { ...prev, assignedModules: next } : prev));
    } else {
      setForm((prev) =>
        prev ? { ...prev, assignedModules: [...activeAssignedModules, mod] } : prev,
      );
    }
  };

  const applySamplingPreset = (preset: LlamaSamplingPreset) => {
    if (preset === 'custom') {
      setForm((prev) => (prev ? { ...prev, samplingPreset: 'custom' } : prev));
      return;
    }
    const vals = SAMPLING_PRESETS[preset];
    setForm((prev) => (prev ? { ...prev, samplingPreset: preset, ...vals } : prev));
  };

  const handleCopyCli = async () => {
    try {
      await navigator.clipboard.writeText(buildCliPreview(form));
      setCopiedCli(true);
      window.setTimeout(() => setCopiedCli(false), 1800);
    } catch {
      // Ignore if clipboard unavailable
    }
  };

  const gpuToneClass = estimate?.exceedsGpu
    ? 'text-rose-500 dark:text-rose-400'
    : estimate?.fitStatus === 'fits_vram'
      ? 'text-emerald-600 dark:text-emerald-400'
      : 'text-amber-600 dark:text-amber-400';

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-label={t('runSettings.eyebrow')}
      data-testid="run-settings-modal"
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/65 p-4 backdrop-blur-xs"
    >
      <div className="flex max-h-[90vh] w-full max-w-xl flex-col overflow-hidden rounded-2xl border border-zinc-200 bg-white shadow-2xl dark:border-zinc-800 dark:bg-zinc-950">
        {/* Header */}
        <div className="flex items-center gap-3 border-b border-zinc-200 px-5 py-4 dark:border-zinc-800">
          <button
            type="button"
            onClick={onClose}
            aria-label={t('runSettings.closeLabel')}
            className="rounded-lg p-1.5 text-zinc-500 hover:bg-zinc-100 hover:text-zinc-900 dark:text-zinc-400 dark:hover:bg-zinc-800 dark:hover:text-white"
          >
            <ChevronLeft className="h-5 w-5" />
          </button>
          <div className="min-w-0 flex-1">
            <div className="text-[11px] font-semibold uppercase tracking-wider text-zinc-500 dark:text-zinc-400">
              {t('runSettings.eyebrow')}
            </div>
            <h3 className="truncate text-base font-semibold text-zinc-900 dark:text-white">
              {target.title}
              {target.quantTag ? ` · ${target.quantTag}` : ''}
            </h3>
          </div>
        </div>

        {/* Scrollable Body */}
        <div className="flex-1 space-y-5 overflow-y-auto px-5 py-4">
          {/* Estimated Memory Usage Card */}
          <div
            data-testid="run-settings-memory-card"
            className="space-y-2.5 rounded-xl border border-zinc-200 bg-zinc-50 p-3.5 dark:border-zinc-800 dark:bg-zinc-900/60"
          >
            <button
              type="button"
              onClick={() => setBreakdownOpen((v) => !v)}
              className="flex w-full items-center justify-between text-left"
            >
              <span className="text-sm font-semibold text-zinc-900 dark:text-white">
                {t('runSettings.estimatedMemoryTitle')}
              </span>
              <ChevronRight
                className={`h-4 w-4 text-zinc-400 transition-transform ${
                  breakdownOpen ? 'rotate-90' : ''
                }`}
              />
            </button>

            <div className="flex items-center justify-between text-sm">
              <span className="text-zinc-500 dark:text-zinc-400">{t('runSettings.gpuLabel')}</span>
              <span
                data-testid="est-gpu-memory"
                className={`rounded-full border border-zinc-200 bg-white px-3 py-0.5 font-mono text-sm font-semibold dark:border-zinc-800 dark:bg-zinc-950 ${gpuToneClass}`}
              >
                {estimate ? `${estimate.gpuMemoryGib.toFixed(2)} GiB` : '—'}
              </span>
            </div>

            <div className="flex items-center justify-between text-sm">
              <span className="text-zinc-500 dark:text-zinc-400">
                {t('runSettings.totalLabel')}
              </span>
              <span
                data-testid="est-total-memory"
                className="rounded-full border border-zinc-200 bg-white px-3 py-0.5 font-mono text-sm font-semibold text-zinc-800 dark:border-zinc-800 dark:bg-zinc-950 dark:text-zinc-100"
              >
                {estimate ? `${estimate.totalMemoryGib.toFixed(2)} GiB` : '—'}
              </span>
            </div>

            {estimate && (
              <div className="text-[11px] text-zinc-500 dark:text-zinc-400">
                {t('runSettings.availableHint', {
                  vram: estimate.availableVramGib.toFixed(1),
                  ram: estimate.availableRamGib.toFixed(1),
                })}
              </div>
            )}

            {breakdownOpen && estimate && (
              <div className="grid grid-cols-2 gap-1.5 border-t border-zinc-200 pt-2 font-mono text-[11px] text-zinc-600 dark:border-zinc-800 dark:text-zinc-300">
                <span>
                  {t('runSettings.weightsBreakdown', {
                    value: estimate.weightsGib.toFixed(2),
                  })}
                </span>
                <span>
                  {t('runSettings.kvCacheBreakdown', {
                    value: estimate.kvCacheGib.toFixed(2),
                  })}
                </span>
                <span>
                  {t('runSettings.overheadBreakdown', {
                    value: estimate.computeOverheadGib.toFixed(2),
                  })}
                </span>
                <span>
                  {t('runSettings.visionBreakdown', {
                    value: estimate.visionProjectorGib.toFixed(2),
                  })}
                </span>
              </div>
            )}

            {estimate?.exceedsGpu && (
              <div
                data-testid="est-vram-warning"
                className="rounded-lg border border-amber-500/40 bg-amber-500/10 px-3 py-2 text-xs text-amber-700 dark:text-amber-300"
              >
                {t('runSettings.exceedsGpuWarning', {
                  gpu: estimate.gpuMemoryGib.toFixed(2),
                  avail: estimate.availableVramGib.toFixed(1),
                  layers: estimate.recommendedGpuLayers,
                })}
              </div>
            )}
          </div>

          {/* BASIC SETTINGS GROUP */}
          <div className="space-y-4">
            <div className="text-[11px] font-semibold uppercase tracking-wider text-zinc-500 dark:text-zinc-400">
              {t('runSettings.basicSection')}
            </div>

            {/* Context slider + number input */}
            <div className="space-y-1.5">
              <div className="flex items-center justify-between gap-3">
                <div className="flex items-center gap-2">
                  <label className="text-sm font-medium text-zinc-800 dark:text-zinc-100">
                    {t('runSettings.contextLabel')}
                  </label>
                  <button
                    type="button"
                    onClick={() =>
                      setForm({ ...form, ctxSize: Math.min(target.defaultContextLength, 32768) })
                    }
                    title={t('runSettings.resetField')}
                    aria-label={t('runSettings.resetField')}
                    className="text-zinc-400 hover:text-zinc-700 dark:hover:text-zinc-200"
                  >
                    <RotateCcw className="h-3.5 w-3.5" />
                  </button>
                </div>
                <input
                  type="number"
                  min={256}
                  max={1048576}
                  step={512}
                  value={form.ctxSize}
                  data-testid="run-ctx-input"
                  onChange={(e) =>
                    setForm({ ...form, ctxSize: Math.max(256, Number(e.target.value) || 8192) })
                  }
                  className="w-28 rounded-full border border-zinc-300 bg-zinc-50 px-3 py-1 text-center font-mono text-sm text-zinc-900 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-100"
                />
              </div>
              <input
                type="range"
                min={1024}
                max={maxCtxSlider}
                step={1024}
                value={Math.min(form.ctxSize, maxCtxSlider)}
                aria-label={t('runSettings.contextLabel')}
                onChange={(e) => setForm({ ...form, ctxSize: Number(e.target.value) })}
                className="w-full accent-emerald-500"
              />
            </div>

            {/* Assigned Modules (multi-select compatible pills, replacing duplicate Role combo) */}
            <div className="space-y-1.5">
              <div className="flex items-center justify-between gap-2">
                <span className="text-xs font-medium text-zinc-600 dark:text-zinc-400">
                  {t('runSettings.assignedModulesLabel')}
                </span>
              </div>
              <div data-testid="run-assigned-modules" className="flex flex-wrap items-center gap-2">
                {compatibleModules.map((mod) => {
                  const selected = activeAssignedModules.includes(mod);
                  return (
                    <button
                      key={mod}
                      type="button"
                      onClick={() => toggleAssignedModule(mod)}
                      aria-pressed={selected}
                      data-testid={`run-module-${mod}`}
                      className={`inline-flex items-center gap-1.5 rounded-full border px-3 py-1 text-xs font-medium transition-colors ${
                        selected
                          ? 'border-indigo-500 bg-indigo-600/15 text-indigo-700 dark:border-indigo-400 dark:bg-indigo-500/20 dark:text-indigo-200'
                          : 'border-zinc-200 bg-zinc-50 text-zinc-700 hover:bg-zinc-100 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-300 dark:hover:bg-zinc-800'
                      }`}
                    >
                      {selected && <Check className="h-3.5 w-3.5" />}
                      {t(`runSettings.modules.${mod}`)}
                    </button>
                  );
                })}
              </div>
              <p className="text-[11px] text-zinc-500 dark:text-zinc-400">
                {t('runSettings.assignedModulesHint')}
              </p>
            </div>

            {/* Target tab (strictly compatible options) & Backend & GPU Layers */}
            <div className="grid gap-3 sm:grid-cols-2">
              <label className="space-y-1 sm:col-span-2">
                <span className="block text-xs font-medium text-zinc-600 dark:text-zinc-400">
                  {t('runSettings.targetTabLabel')}
                </span>
                <select
                  value={form.targetTab ?? compatibleTargetTabs[0] ?? 'models'}
                  data-testid="run-target-tab-select"
                  onChange={(e) =>
                    setForm({ ...form, targetTab: e.target.value as ModelTargetTab })
                  }
                  className="w-full rounded-lg border border-zinc-300 bg-white px-2.5 py-1.5 text-sm text-zinc-900 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-100"
                >
                  {compatibleTargetTabs.map((tabId) => (
                    <option key={tabId} value={tabId}>
                      {t(`runSettings.targetTabs.${tabId}`)}
                    </option>
                  ))}
                </select>
              </label>

              <label className="space-y-1">
                <span className="block text-xs font-medium text-zinc-600 dark:text-zinc-400">
                  {t('config.backendLabel')}
                </span>
                <select
                  value={form.backend}
                  data-testid="run-backend-select"
                  onChange={(e) =>
                    setForm({ ...form, backend: e.target.value as LlamaBackendSelection })
                  }
                  className="w-full rounded-lg border border-zinc-300 bg-white px-2.5 py-1.5 text-sm text-zinc-900 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-100"
                >
                  {compatibleBackends.map((b) => (
                    <option key={b} value={b}>
                      {t(`backends.${b}`)}
                    </option>
                  ))}
                </select>
              </label>

              <label className="space-y-1">
                <span className="block text-xs font-medium text-zinc-600 dark:text-zinc-400">
                  {t('config.gpuLayersLabel')}
                </span>
                <input
                  type="number"
                  min={-1}
                  max={999}
                  value={form.nGpuLayers}
                  onChange={(e) => setForm({ ...form, nGpuLayers: Number(e.target.value) || 0 })}
                  className="w-full rounded-lg border border-zinc-300 bg-white px-2.5 py-1.5 font-mono text-sm text-zinc-900 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-100"
                />
              </label>
            </div>

            {/* Sampling preset & basic sampling controls */}
            <div className="grid gap-2.5 sm:grid-cols-5 items-end">
              <label className="space-y-1 sm:col-span-2">
                <span className="block text-xs font-medium text-zinc-600 dark:text-zinc-400">
                  {t('config.samplingPresetLabel')}
                </span>
                <select
                  value={form.samplingPreset}
                  onChange={(e) => applySamplingPreset(e.target.value as LlamaSamplingPreset)}
                  className="w-full rounded-lg border border-zinc-300 bg-white px-2.5 py-1.5 text-sm text-zinc-900 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-100"
                >
                  {(['balanced', 'precise', 'creative', 'coding', 'custom'] as const).map((p) => (
                    <option key={p} value={p}>
                      {t(`config.presets.${p}`)}
                    </option>
                  ))}
                </select>
              </label>
              <label className="space-y-1">
                <span className="block text-xs text-zinc-500 dark:text-zinc-400">
                  {t('config.temperatureLabel')}
                </span>
                <input
                  type="number"
                  min={0}
                  max={2}
                  step={0.05}
                  value={form.temperature}
                  onChange={(e) =>
                    setForm({
                      ...form,
                      samplingPreset: 'custom',
                      temperature: Number(e.target.value) || 0,
                    })
                  }
                  className="w-full rounded-lg border border-zinc-300 bg-white px-2 py-1.5 font-mono text-xs text-zinc-900 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-100"
                />
              </label>
              <label className="space-y-1">
                <span className="block text-xs text-zinc-500 dark:text-zinc-400">
                  {t('config.topPLabel')}
                </span>
                <input
                  type="number"
                  min={0}
                  max={1}
                  step={0.05}
                  value={form.topP}
                  onChange={(e) =>
                    setForm({
                      ...form,
                      samplingPreset: 'custom',
                      topP: Number(e.target.value) || 0.9,
                    })
                  }
                  className="w-full rounded-lg border border-zinc-300 bg-white px-2 py-1.5 font-mono text-xs text-zinc-900 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-100"
                />
              </label>
              <label className="space-y-1">
                <span className="block text-xs text-zinc-500 dark:text-zinc-400">
                  {t('config.topKLabel')}
                </span>
                <input
                  type="number"
                  min={0}
                  max={500}
                  value={form.topK}
                  onChange={(e) =>
                    setForm({
                      ...form,
                      samplingPreset: 'custom',
                      topK: Number(e.target.value) || 40,
                    })
                  }
                  className="w-full rounded-lg border border-zinc-300 bg-white px-2 py-1.5 font-mono text-xs text-zinc-900 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-100"
                />
              </label>
            </div>
          </div>

          {/* ADVANCED SETTINGS TOGGLE */}
          <div className="flex items-center justify-between border-t border-zinc-200 pt-4 dark:border-zinc-800">
            <span className="text-sm font-medium text-zinc-700 dark:text-zinc-300">
              {t('runSettings.advancedToggle')}
            </span>
            <button
              type="button"
              role="switch"
              aria-checked={advancedOpen}
              data-testid="run-advanced-toggle"
              onClick={() => setAdvancedOpen((v) => !v)}
              className={`relative inline-flex h-6 w-11 items-center rounded-full transition-colors ${
                advancedOpen ? 'bg-emerald-500' : 'bg-zinc-300 dark:bg-zinc-700'
              }`}
            >
              <span
                className={`inline-block h-4 w-4 transform rounded-full bg-white transition-transform ${
                  advancedOpen ? 'translate-x-6' : 'translate-x-1'
                }`}
              />
            </button>
          </div>

          {/* ADVANCED SECTIONS (MEMORY / SPEED / OUTPUT / SERVER) */}
          {advancedOpen && (
            <div data-testid="run-advanced-sections" className="space-y-6 pb-2">
              {/* MEMORY */}
              <div className="space-y-3">
                <div className="text-[11px] font-semibold uppercase tracking-wider text-zinc-500 dark:text-zinc-400">
                  {t('runSettings.memorySection')}
                </div>

                <div className="flex items-center justify-between gap-3">
                  <span className="text-sm text-zinc-800 dark:text-zinc-100">
                    {t('runSettings.kvCacheDtypeLabel')}
                  </span>
                  <div className="flex items-center gap-1.5">
                    <select
                      value={form.kvCacheTypeK}
                      aria-label={t('config.kvCacheKLabel')}
                      onChange={(e) => {
                        const val = e.target.value as LlamaKvCacheType;
                        setForm({ ...form, kvCacheTypeK: val, kvCacheTypeV: val });
                      }}
                      className="rounded-full border border-zinc-300 bg-zinc-50 px-3 py-1 font-mono text-xs text-zinc-900 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-100"
                    >
                      {KV_OPTIONS.map((kv) => (
                        <option key={kv} value={kv}>
                          {kv}
                        </option>
                      ))}
                    </select>
                  </div>
                </div>

                <div className="flex items-center justify-between gap-3">
                  <span className="text-sm text-zinc-800 dark:text-zinc-100">
                    {t('config.flashAttnLabel')}
                  </span>
                  <select
                    value={form.flashAttn}
                    onChange={(e) =>
                      setForm({ ...form, flashAttn: e.target.value as LlamaFlashAttnMode })
                    }
                    className="rounded-full border border-zinc-300 bg-zinc-50 px-3 py-1 text-xs text-zinc-900 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-100"
                  >
                    {FLASH_OPTIONS.map((m) => (
                      <option key={m} value={m}>
                        {t(`config.flashAttnModes.${m}`)}
                      </option>
                    ))}
                  </select>
                </div>

                <div className="flex items-center justify-between gap-3">
                  <span className="text-sm text-zinc-800 dark:text-zinc-100">
                    {t('runSettings.gpuMemoryLabel')}
                  </span>
                  <select
                    value={form.gpuMemoryMode ?? 'default'}
                    onChange={(e) =>
                      setForm({ ...form, gpuMemoryMode: e.target.value as LlamaGpuMemoryMode })
                    }
                    className="rounded-full border border-zinc-300 bg-zinc-50 px-3 py-1 text-xs text-zinc-900 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-100"
                  >
                    {GPU_MEM_OPTIONS.map((mode) => (
                      <option key={mode} value={mode}>
                        {t(`runSettings.gpuMemoryModes.${mode}`)}
                      </option>
                    ))}
                  </select>
                </div>

                <div className="space-y-1.5">
                  <div className="flex items-center justify-between">
                    <span className="text-sm text-zinc-800 dark:text-zinc-100">
                      {t('runSettings.vramBudgetLabel')}
                    </span>
                    <span className="rounded-full border border-zinc-300 bg-zinc-50 px-3 py-0.5 font-mono text-xs text-zinc-900 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-100">
                      {form.vramBudgetPct ?? 95}%
                    </span>
                  </div>
                  <input
                    type="range"
                    min={50}
                    max={99}
                    value={form.vramBudgetPct ?? 95}
                    aria-label={t('runSettings.vramBudgetLabel')}
                    onChange={(e) => setForm({ ...form, vramBudgetPct: Number(e.target.value) })}
                    className="w-full accent-emerald-500"
                  />
                </div>

                <div className="flex items-center justify-between">
                  <span className="text-sm text-zinc-800 dark:text-zinc-100">
                    {t('runSettings.visionLabel')}
                  </span>
                  <button
                    type="button"
                    role="switch"
                    aria-checked={Boolean(form.visionEnabled)}
                    onClick={() => setForm({ ...form, visionEnabled: !form.visionEnabled })}
                    className={`relative inline-flex h-6 w-11 items-center rounded-full transition-colors ${
                      form.visionEnabled ? 'bg-emerald-500' : 'bg-zinc-300 dark:bg-zinc-700'
                    }`}
                  >
                    <span
                      className={`inline-block h-4 w-4 transform rounded-full bg-white transition-transform ${
                        form.visionEnabled ? 'translate-x-6' : 'translate-x-1'
                      }`}
                    />
                  </button>
                </div>

                <label className="flex items-center justify-between gap-3 text-sm text-zinc-800 dark:text-zinc-100">
                  <span>{t('config.promptCachingLabel')}</span>
                  <input
                    type="checkbox"
                    checked={form.promptCaching}
                    onChange={(e) => setForm({ ...form, promptCaching: e.target.checked })}
                    className="h-4 w-4 accent-emerald-500"
                  />
                </label>
              </div>

              {/* SPEED */}
              <div className="space-y-3 border-t border-zinc-200 pt-4 dark:border-zinc-800">
                <div className="text-[11px] font-semibold uppercase tracking-wider text-zinc-500 dark:text-zinc-400">
                  {t('runSettings.speedSection')}
                </div>

                <div className="flex items-center justify-between gap-3">
                  <span className="text-sm text-zinc-800 dark:text-zinc-100">
                    {t('runSettings.speculativeDecodingLabel')}
                  </span>
                  <select
                    value={form.speculativeDecoding ?? 'off'}
                    onChange={(e) =>
                      setForm({
                        ...form,
                        speculativeDecoding: e.target.value as LlamaSpeculativeDecoding,
                      })
                    }
                    className="rounded-full border border-zinc-300 bg-zinc-50 px-3 py-1 text-xs text-zinc-900 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-100"
                  >
                    {SPECULATIVE_OPTIONS.map((opt) => (
                      <option key={opt} value={opt}>
                        {t(`runSettings.speculativeModes.${opt}`)}
                      </option>
                    ))}
                  </select>
                </div>

                <div className="flex items-center justify-between gap-3">
                  <span className="text-sm text-zinc-800 dark:text-zinc-100">
                    {t('runSettings.parallelSlotsLabel')}
                  </span>
                  <input
                    type="number"
                    min={1}
                    max={32}
                    value={form.parallelSlots}
                    onChange={(e) =>
                      setForm({ ...form, parallelSlots: Math.max(1, Number(e.target.value) || 1) })
                    }
                    className="w-24 rounded-full border border-zinc-300 bg-zinc-50 px-3 py-1 text-center font-mono text-xs text-zinc-900 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-100"
                  />
                </div>

                <div className="flex items-center justify-between gap-3">
                  <span className="text-sm text-zinc-800 dark:text-zinc-100">
                    {t('runSettings.batchSizeLabel')}
                  </span>
                  <input
                    type="number"
                    min={32}
                    max={65536}
                    value={form.batchSize ?? ''}
                    placeholder={t('runSettings.autoPlaceholder')}
                    onChange={(e) =>
                      setForm({
                        ...form,
                        batchSize: e.target.value.trim() ? Number(e.target.value) : null,
                      })
                    }
                    className="w-24 rounded-full border border-zinc-300 bg-zinc-50 px-3 py-1 text-center font-mono text-xs text-zinc-900 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-100"
                  />
                </div>

                <div className="flex items-center justify-between gap-3">
                  <span className="text-sm text-zinc-800 dark:text-zinc-100">
                    {t('runSettings.microBatchSizeLabel')}
                  </span>
                  <input
                    type="number"
                    min={32}
                    max={65536}
                    value={form.ubatchSize ?? ''}
                    placeholder={t('runSettings.autoPlaceholder')}
                    onChange={(e) =>
                      setForm({
                        ...form,
                        ubatchSize: e.target.value.trim() ? Number(e.target.value) : null,
                      })
                    }
                    className="w-24 rounded-full border border-zinc-300 bg-zinc-50 px-3 py-1 text-center font-mono text-xs text-zinc-900 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-100"
                  />
                </div>

                <div className="flex items-center justify-between">
                  <span className="text-sm text-zinc-800 dark:text-zinc-100">
                    {t('runSettings.tensorParallelismLabel')}
                  </span>
                  <button
                    type="button"
                    role="switch"
                    aria-checked={Boolean(form.tensorParallelism)}
                    onClick={() => setForm({ ...form, tensorParallelism: !form.tensorParallelism })}
                    className={`relative inline-flex h-6 w-11 items-center rounded-full transition-colors ${
                      form.tensorParallelism ? 'bg-emerald-500' : 'bg-zinc-300 dark:bg-zinc-700'
                    }`}
                  >
                    <span
                      className={`inline-block h-4 w-4 transform rounded-full bg-white transition-transform ${
                        form.tensorParallelism ? 'translate-x-6' : 'translate-x-1'
                      }`}
                    />
                  </button>
                </div>
              </div>

              {/* OUTPUT */}
              <div className="space-y-3 border-t border-zinc-200 pt-4 dark:border-zinc-800">
                <div className="text-[11px] font-semibold uppercase tracking-wider text-zinc-500 dark:text-zinc-400">
                  {t('runSettings.outputSection')}
                </div>

                <div className="flex items-center justify-between gap-3">
                  <span className="text-sm text-zinc-800 dark:text-zinc-100">
                    {t('runSettings.reasoningBudgetLabel')}
                  </span>
                  <input
                    type="number"
                    min={-1}
                    max={131072}
                    value={form.reasoningBudget ?? ''}
                    placeholder={t('runSettings.reasoningUnlimited')}
                    onChange={(e) =>
                      setForm({
                        ...form,
                        reasoningBudget: e.target.value.trim() ? Number(e.target.value) : null,
                      })
                    }
                    className="w-28 rounded-full border border-zinc-300 bg-zinc-50 px-3 py-1 text-center font-mono text-xs text-zinc-900 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-100"
                  />
                </div>

                <div className="flex items-center justify-between gap-3">
                  <span className="text-sm text-zinc-800 dark:text-zinc-100">
                    {t('runSettings.reasoningBudgetMessageLabel')}
                  </span>
                  <input
                    type="text"
                    value={form.reasoningBudgetMessage ?? ''}
                    placeholder={t('runSettings.reasoningNone')}
                    onChange={(e) =>
                      setForm({ ...form, reasoningBudgetMessage: e.target.value || null })
                    }
                    className="w-40 rounded-full border border-zinc-300 bg-zinc-50 px-3 py-1 text-center text-xs text-zinc-900 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-100"
                  />
                </div>

                <div className="space-y-2">
                  <div className="flex items-center justify-between gap-3">
                    <span className="text-sm text-zinc-800 dark:text-zinc-100">
                      {t('runSettings.chatTemplateLabel')}
                    </span>
                    <div className="flex items-center gap-2">
                      <span className="text-xs text-zinc-500 dark:text-zinc-400">
                        {form.chatTemplate?.trim()
                          ? t('runSettings.chatTemplateCustom')
                          : t('runSettings.chatTemplateDefault')}
                      </span>
                      <button
                        type="button"
                        onClick={() => setEditingTemplate((v) => !v)}
                        className="rounded-full border border-zinc-300 bg-zinc-100 px-3 py-1 text-xs font-medium text-zinc-700 hover:bg-zinc-200 dark:border-zinc-700 dark:bg-zinc-800 dark:text-zinc-200"
                      >
                        {t('runSettings.editTemplateButton')}
                      </button>
                    </div>
                  </div>
                  {editingTemplate && (
                    <textarea
                      rows={3}
                      value={form.chatTemplate ?? ''}
                      onChange={(e) => setForm({ ...form, chatTemplate: e.target.value || null })}
                      placeholder={t('config.chatTemplatePlaceholder')}
                      className="w-full rounded-xl border border-zinc-300 bg-zinc-50 px-3 py-2 font-mono text-xs text-zinc-900 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-100"
                    />
                  )}
                </div>
              </div>

              {/* SERVER */}
              <div className="space-y-3 border-t border-zinc-200 pt-4 dark:border-zinc-800">
                <div className="text-[11px] font-semibold uppercase tracking-wider text-zinc-500 dark:text-zinc-400">
                  {t('runSettings.serverSection')}
                </div>

                <div className="flex items-center justify-between gap-3">
                  <span className="text-sm text-zinc-800 dark:text-zinc-100">
                    {t('runSettings.mmapMlockLabel')}
                  </span>
                  <select
                    value={form.mmapMode ?? 'auto'}
                    onChange={(e) =>
                      setForm({ ...form, mmapMode: e.target.value as LlamaMmapMode })
                    }
                    className="rounded-full border border-zinc-300 bg-zinc-50 px-3 py-1 text-xs text-zinc-900 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-100"
                  >
                    {MMAP_OPTIONS.map((m) => (
                      <option key={m} value={m}>
                        {t(`runSettings.mmapModes.${m}`)}
                      </option>
                    ))}
                  </select>
                </div>

                <div className="flex items-center justify-between gap-3">
                  <span className="text-sm text-zinc-800 dark:text-zinc-100">
                    {t('runSettings.checkpointsLabel')}
                  </span>
                  <input
                    type="number"
                    min={0}
                    max={64}
                    value={form.checkpoints ?? ''}
                    placeholder={t('runSettings.autoPlaceholder')}
                    onChange={(e) =>
                      setForm({
                        ...form,
                        checkpoints: e.target.value.trim() ? Number(e.target.value) : null,
                      })
                    }
                    className="w-24 rounded-full border border-zinc-300 bg-zinc-50 px-3 py-1 text-center font-mono text-xs text-zinc-900 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-100"
                  />
                </div>

                <div className="flex items-center justify-between gap-3">
                  <span className="text-sm text-zinc-800 dark:text-zinc-100">
                    {t('runSettings.cacheRamLabel')}
                  </span>
                  <input
                    type="number"
                    min={0}
                    max={1048576}
                    value={form.cacheRamMb ?? ''}
                    placeholder={t('runSettings.autoPlaceholder')}
                    onChange={(e) =>
                      setForm({
                        ...form,
                        cacheRamMb: e.target.value.trim() ? Number(e.target.value) : null,
                      })
                    }
                    className="w-24 rounded-full border border-zinc-300 bg-zinc-50 px-3 py-1 text-center font-mono text-xs text-zinc-900 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-100"
                  />
                </div>

                <label className="block space-y-1.5">
                  <span className="block text-sm text-zinc-800 dark:text-zinc-100">
                    {t('runSettings.extraArgsLabel')}
                  </span>
                  <textarea
                    rows={2}
                    value={form.extraArgs ?? ''}
                    onChange={(e) => setForm({ ...form, extraArgs: e.target.value || null })}
                    placeholder={t('runSettings.extraArgsPlaceholder')}
                    className="w-full rounded-xl border border-zinc-300 bg-zinc-50 px-3 py-2 font-mono text-xs text-zinc-900 placeholder:text-zinc-400 dark:border-zinc-700 dark:bg-zinc-900 dark:text-zinc-100"
                  />
                </label>
              </div>
            </div>
          )}
        </div>

        {/* Sticky Footer */}
        <div className="space-y-3 border-t border-zinc-200 bg-zinc-50 px-5 py-4 dark:border-zinc-800 dark:bg-zinc-900/80">
          {/* Preset selector + Rename */}
          <div className="flex items-center gap-2">
            {renamingPreset ? (
              <input
                type="text"
                value={form.name}
                onChange={(e) => setForm({ ...form, name: e.target.value })}
                onBlur={() => setRenamingPreset(false)}
                autoFocus
                className="flex-1 rounded-full border border-indigo-500 bg-white px-3.5 py-1.5 text-sm text-zinc-900 dark:bg-zinc-950 dark:text-zinc-100"
              />
            ) : (
              <select
                value={form.id ?? '__current__'}
                aria-label={t('runSettings.presetLabel')}
                onChange={(e) => {
                  const preset = target.savedPresets.find((p) => p.id === e.target.value);
                  if (preset) {
                    setForm({ ...preset });
                  }
                }}
                className="flex-1 rounded-full border border-zinc-300 bg-white px-3.5 py-1.5 text-sm text-zinc-900 dark:border-zinc-700 dark:bg-zinc-950 dark:text-zinc-100"
              >
                <option value={form.id ?? '__current__'}>{form.name}</option>
                {target.savedPresets
                  .filter((p) => p.id !== form.id)
                  .map((p) => (
                    <option key={p.id} value={p.id}>
                      {p.name}
                    </option>
                  ))}
              </select>
            )}
            <button
              type="button"
              onClick={() => setRenamingPreset((v) => !v)}
              aria-label={t('runSettings.renamePresetLabel')}
              className="rounded-full p-2 text-zinc-500 hover:bg-zinc-200 dark:text-zinc-400 dark:hover:bg-zinc-800"
            >
              <Pencil className="h-4 w-4" />
            </button>
          </div>

          {/* Always load checkbox */}
          <label className="flex items-center justify-between text-xs">
            <span className="flex items-center gap-2 text-zinc-700 dark:text-zinc-200">
              <input
                type="checkbox"
                checked={form.alwaysLoadWithSettings ?? true}
                onChange={(e) => setForm({ ...form, alwaysLoadWithSettings: e.target.checked })}
                className="h-4 w-4 accent-emerald-500"
              />
              {t('runSettings.alwaysLoadLabel')}
            </span>
            <span className="text-zinc-500 dark:text-zinc-400">
              {t('runSettings.alwaysLoadHint')}
            </span>
          </label>

          {/* Primary Actions */}
          <div className="flex flex-wrap items-center gap-2">
            <button
              type="button"
              disabled={busy}
              onClick={() => void onLoadModel(form)}
              data-testid="run-load-model-btn"
              className="inline-flex items-center justify-center rounded-full bg-emerald-600 px-5 py-2 text-sm font-semibold text-white shadow-xs transition-colors hover:bg-emerald-500 disabled:opacity-50"
            >
              {busy ? t('runSettings.loadingModelButton') : t('runSettings.loadModelButton')}
            </button>
            <button
              type="button"
              disabled={busy}
              onClick={() => void onSaveOnly(form)}
              data-testid="run-save-btn"
              className="rounded-full border border-zinc-300 bg-white px-4 py-2 text-sm font-medium text-zinc-700 hover:bg-zinc-100 disabled:opacity-50 dark:border-zinc-700 dark:bg-zinc-800 dark:text-zinc-200 dark:hover:bg-zinc-700"
            >
              {t('runSettings.saveButton')}
            </button>
            <button
              type="button"
              disabled={busy}
              onClick={() => setForm({ ...target.initialConfig })}
              className="rounded-full border border-zinc-300 bg-white px-4 py-2 text-sm font-medium text-zinc-700 hover:bg-zinc-100 disabled:opacity-50 dark:border-zinc-700 dark:bg-zinc-800 dark:text-zinc-200 dark:hover:bg-zinc-700"
            >
              {t('runSettings.resetAllButton')}
            </button>
            <button
              type="button"
              onClick={() => void handleCopyCli()}
              title={copiedCli ? t('runSettings.copiedCliNotice') : t('runSettings.copyCliLabel')}
              aria-label={t('runSettings.copyCliLabel')}
              className="ml-auto rounded-full border border-zinc-300 bg-white p-2 text-zinc-600 hover:bg-zinc-100 dark:border-zinc-700 dark:bg-zinc-800 dark:text-zinc-300 dark:hover:bg-zinc-700"
            >
              {copiedCli ? (
                <Check className="h-4 w-4 text-emerald-500" />
              ) : (
                <Share className="h-4 w-4" />
              )}
            </button>
          </div>
        </div>
      </div>
    </div>
  );
}
